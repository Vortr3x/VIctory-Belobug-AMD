//! Places our Rust (`mimalloc`) heap above `um::SPACE.1` (128 GiB) so emulator
//! allocations never collide with Unified Memory's `[4 MiB, 128 GiB)` alias
//! address range.
//!
//! Switch-gated via `VICTORY_PORT_HEAP` (default `auto`, active unless
//! `VICTORY_PORT_HEAP=0` or `VICTORY_UM=0`). Links directly against the static
//! mimalloc v3 C library already provided by `mimalloc` (`libmimalloc-sys`
//! 0.1.49) without modifying `Cargo.toml` or `Cargo.lock`.

use std::alloc::{GlobalAlloc, Layout};
use std::ffi::{c_int, c_long, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use mimalloc::MiMalloc;
use windows_sys::Win32::System::Environment::GetEnvironmentVariableA;
use windows_sys::Win32::System::Memory as mem;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const FLOOR: usize = crate::um::SPACE.1;
const CEILING: usize = 1 << 40;
const ARENA: usize = 8 << 30;
const SLICE: usize = 64 << 10;
const APART: usize = 1 << 30;

const UNSET: u8 = 0;
const BUSY: u8 = 1;
const ABOVE: u8 = 2;
const ANYWHERE: u8 = 3;

/// `mi_option_disallow_os_alloc` / `mi_option_limit_os_alloc` in mimalloc v3
/// (`libmimalloc-sys-0.1.49/c_src/mimalloc/v3/include/mimalloc.h`).
const MI_OPTION_LIMIT_OS_ALLOC: c_int = 17;

unsafe extern "C" {
    fn mi_option_set(option: c_int, value: c_long);
    fn mi_manage_os_memory_ex(
        start: *mut c_void,
        size: usize,
        is_committed: bool,
        is_pinned: bool,
        is_zero: bool,
        numa_node: c_int,
        exclusive: bool,
        arena_id: *mut c_int,
    ) -> bool;
}

static PLACE: AtomicU8 = AtomicU8::new(UNSET);
static GROWING: AtomicBool = AtomicBool::new(false);
static ARENAS: AtomicUsize = AtomicUsize::new(0);
static FIRST: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct PortHeap;

/// Checks whether an env var is explicitly `"0"` without allocating on the heap
/// (safe to call inside `GlobalAlloc::alloc`).
fn env_is_zero(name: &std::ffi::CStr) -> bool {
    let mut value = [0u8; 16];
    // SAFETY: NUL-terminated ASCII name and writable stack buffer.
    let len = unsafe { GetEnvironmentVariableA(name.as_ptr().cast(), value.as_mut_ptr(), value.len() as u32) };
    let len = len as usize;
    len == 1 && value[0] == b'0'
}

/// Whether high-address arena placement is disabled (`VICTORY_PORT_HEAP=0` or
/// `VICTORY_UM=0`).
fn disabled() -> bool {
    env_is_zero(c"VICTORY_PORT_HEAP") || env_is_zero(c"VICTORY_UM")
}

fn reserve(bytes: usize, align: usize, kind: u32, bounds: (usize, usize)) -> *mut c_void {
    let mut requirements = mem::MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: bounds.0 as *mut c_void,
        HighestEndingAddress: bounds.1.wrapping_sub(1) as *mut c_void,
        Alignment: if align > SLICE { align } else { 0 },
    };
    if bounds.1 == 0 {
        requirements.HighestEndingAddress = std::ptr::null_mut();
    }
    let mut parameter = mem::MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = mem::MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    // SAFETY: stack-local parameter outlives `VirtualAlloc2`.
    unsafe {
        mem::VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null_mut(),
            bytes,
            kind,
            mem::PAGE_READWRITE,
            &mut parameter,
            1,
        )
    }
}

fn grow() -> bool {
    let at = reserve(ARENA, 0, mem::MEM_RESERVE, (FLOOR, CEILING));
    if at.is_null() {
        return false;
    }
    // SAFETY: `at` is an uncommitted, zero-on-commit OS reservation of `ARENA` bytes.
    let managed = unsafe {
        mi_manage_os_memory_ex(at, ARENA, false, false, true, -1, false, std::ptr::null_mut())
    };
    if !managed {
        // SAFETY: `at` was reserved above and rejected by mimalloc.
        unsafe { mem::VirtualFree(at, 0, mem::MEM_RELEASE) };
        return false;
    }
    let _ = FIRST.compare_exchange(0, at as usize, Ordering::Relaxed, Ordering::Relaxed);
    ARENAS.fetch_add(1, Ordering::Release);
    true
}

fn place() -> u8 {
    loop {
        match PLACE.compare_exchange_weak(UNSET, BUSY, Ordering::Acquire, Ordering::Acquire) {
            Ok(_) => {
                if disabled() {
                    PLACE.store(ANYWHERE, Ordering::Release);
                    return ANYWHERE;
                }
                // SAFETY: static mimalloc option before first managed allocation.
                unsafe { mi_option_set(MI_OPTION_LIMIT_OS_ALLOC, 1) };
                let place = if grow() {
                    ABOVE
                } else {
                    // SAFETY: fallback to OS-placed mimalloc arenas.
                    unsafe { mi_option_set(MI_OPTION_LIMIT_OS_ALLOC, 0) };
                    ANYWHERE
                };
                PLACE.store(place, Ordering::Release);
                return place;
            }
            Err(UNSET | BUSY) => std::hint::spin_loop(),
            Err(place) => return place,
        }
    }
}

fn more(arenas: usize) -> bool {
    while GROWING.swap(true, Ordering::Acquire) {
        std::hint::spin_loop();
    }
    let grown = ARENAS.load(Ordering::Acquire) != arenas || grow();
    GROWING.store(false, Ordering::Release);
    grown
}

fn retried(make: impl Fn() -> *mut u8) -> *mut u8 {
    let above = match PLACE.load(Ordering::Relaxed) {
        ABOVE => true,
        ANYWHERE => false,
        _ => place() == ABOVE,
    };
    let arenas = ARENAS.load(Ordering::Acquire);
    let at = make();
    if at.is_null() && above && more(arenas) {
        make()
    } else {
        at
    }
}

fn apart(layout: Layout) -> bool {
    layout.size() > APART || layout.align() > SLICE
}

fn whole(layout: Layout) -> *mut u8 {
    let kind = mem::MEM_RESERVE | mem::MEM_COMMIT;
    let bounds = if place() == ABOVE { (FLOOR, CEILING) } else { (0, 0) };
    let at = reserve(layout.size(), layout.align(), kind, bounds);
    if at.is_null() && bounds.0 != 0 {
        reserve(layout.size(), layout.align(), kind, (0, 0)).cast()
    } else {
        at.cast()
    }
}

pub(crate) fn said() {
    let first = FIRST.load(Ordering::Relaxed);
    if place() == ABOVE {
        tracing::info!(
            at = format_args!("{first:#x}"),
            "port heap: our own memory lies above the title's address space"
        );
    } else {
        tracing::info!(
            "port heap: our own memory lies where the system puts it"
        );
    }
}

// SAFETY: delegates consistently to `MiMalloc` (or `VirtualAlloc2` for >1 GiB /
// >64 KiB aligned allocations) using the same `apart` predicate on alloc & free.
unsafe impl GlobalAlloc for PortHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if apart(layout) {
            return whole(layout);
        }
        retried(|| unsafe { MiMalloc.alloc(layout) })
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if apart(layout) {
            return whole(layout);
        }
        retried(|| unsafe { MiMalloc.alloc_zeroed(layout) })
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if apart(layout) {
            // SAFETY: `ptr` came from `whole` via `VirtualAlloc2`.
            unsafe { mem::VirtualFree(ptr.cast(), 0, mem::MEM_RELEASE) };
        } else {
            // SAFETY: `ptr` came from `MiMalloc`.
            unsafe { MiMalloc.dealloc(ptr, layout) }
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: caller upholds `GlobalAlloc::realloc` invariants.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        if !apart(layout) && !apart(new) {
            return retried(|| unsafe { MiMalloc.realloc(ptr, layout, size) });
        }
        // SAFETY: allocates `new`, copies overlapping prefix, frees `ptr`.
        let moved = unsafe { self.alloc(new) };
        if !moved.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, moved, layout.size().min(size));
                self.dealloc(ptr, layout);
            }
        }
        moved
    }
}
