//! `xmem.dll`: console memory, served from host memory. The GPU side works
//! from CPU addresses (unified memory), so memory types and bandwidth
//! classes change nothing here; what constrains addresses (alignment,
//! 2 MiB pages, address-bit limits) is honoured.
#![allow(non_snake_case)]
// Title code calls these through its import table, passing pointers the real
// API would trust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::{Layout, alloc, dealloc};
use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_COMMITMENT_LIMIT, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MEM_ADDRESS_REQUIREMENTS, MEM_COMMIT, MEM_EXTENDED_PARAMETER,
    MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE,
    MEM_RESERVE_PLACEHOLDER, MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3,
    MemExtendedParameterAddressRequirements, PAGE_NOACCESS, PAGE_READWRITE, ResetWriteWatch,
    SEC_COMMIT, SEC_RESERVE, UnmapViewOfFile2, VirtualAlloc, VirtualAlloc2, VirtualFree,
    VirtualQueryEx,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION,
    PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::core::BOOL;

use crate::{HleModule, hle_export};

mod bind;

const MIB: usize = 1 << 20;

/// Whether we run under Wine (its ntdll exports `wine_get_version`).
pub(crate) fn on_wine() -> bool {
    victory_gpu::on_wine()
}

/// Standard memory the title has handed to the system.
static TRANSFERRED: AtomicUsize = AtomicUsize::new(0);

// Console additions to the host's flags.
/// 2 MiB pages; the host reads this bit as large pages, which need a
/// privilege.
const PAGES_2M: u32 = 0x2000_0000;
/// With `PAGES_2M`: 64 KiB pages; the host reads it as AWE memory.
const PAGES_64K_BIT: u32 = 0x40_0000;
const PAGES_64K: u32 = PAGES_2M | PAGES_64K_BIT;
/// The host's protection constants and `PAGE_GUARD`. Above them the console
/// adds GPU access bits (0x800-0x40000). Write-combining and uncached are
/// dropped too: our GPU side reads this memory through the CPU.
const HOST_PROTECTION: u32 = 0x1ff;
/// XMem flags of memory both processors reach: all of ours.
const GRAPHICS: u64 = 3;
/// XMem flag bit of 32-bit graphics memory.
const ADDRESS_32BIT: u64 = 4;
/// The host's write watching (not in windows-sys' memory module).
const MEM_WRITE_WATCH: u32 = 0x20_0000;

/// The addresses XMem `flags` allow, first and last: the low 4 GiB for
/// 32-bit memory; else from 4 GiB (kept for 32-bit requests, which the
/// title's big pools would otherwise crowd out) up to 46 down to 40 bits
/// from the field at bit 12, or 40 bits without one: the console keeps
/// title memory there, and its ray-tracing structures must be (
/// the title's BVH builder refuses one above; the title asks for its GPU heap
/// with no field). Decision 0001.
fn address_range(flags: u64) -> (usize, usize) {
    let space = victory_gpu::um::enabled().then_some(victory_gpu::um::SPACE);
    let bits = match (flags & ADDRESS_32BIT, flags >> 12 & 7) {
        (0, 0) => 40,
        (0, field) => 47 - field,
        _ => return (space.map_or(0, |s| s.0), u32::MAX as usize),
    };
    (
        1 << 32,
        ((1 << bits) - 1).min(space.map_or(usize::MAX, |s| s.1 - 1)),
    )
}

/// Console GPU-read-only protection bits (`0x1000` read-only, `0x8000`
/// execute-read) without any GPU-write bit (`0x2000` read-write, `0x10000`
/// execute-read-write), on CPU-writable (`PAGE_READWRITE`) memory.
///
/// Matches CPU-only-written constant/table rings (e.g. `0x8404`) while
/// conservatively excluding placeholders (`0x1`, `0x801`) and all GPU-RW
/// pools (`0x2004`, `0x2404`, `0x22004`, `0x42404`, `0x10404`).
fn is_gpu_readonly(protect: u32) -> bool {
    const GPU_RO_BITS: u32 = 0x1000 | 0x8000;
    const GPU_RW_BITS: u32 = 0x2000 | 0x1_0000;
    protect & PAGE_READWRITE != 0 && protect & GPU_RO_BITS != 0 && protect & GPU_RW_BITS == 0
}

pub extern "system" fn XMemVirtualAlloc(
    base: *mut c_void,
    size: usize,
    kind: u32,
    flags: u64,
    protect: u32,
) -> *mut c_void {
    let (lowest, highest) = address_range(flags);
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: highest as *mut c_void,
        Alignment: if kind & (PAGES_2M | PAGES_64K_BIT) == PAGES_2M {
            2 * MIB
        } else {
            0
        },
    };
    let asked = protect;
    let mut protect = match protect & HOST_PROTECTION {
        0 => PAGE_NOACCESS,
        p => p,
    };
    // A reservation of 64 KiB pages takes physical pages later
    // (`XMemMapPhysicalPages`); on the host only a placeholder can.
    // shortcut: committing part of such a reservation later would fail
    // (the title's 23 calls never do); replace that part of the
    // placeholder then.
    let placeholder = kind & PAGES_64K == PAGES_64K && kind & MEM_COMMIT == 0;
    if placeholder {
        if kind & MEM_REPLACE_PLACEHOLDER != 0 {
            // Part of a placeholder the title split: it stays one, recording
            // its sub-region console GPU-RO protection for hybrid pool split.
            if !base.is_null() && size > 0 {
                victory_gpu::title_memory_gpu_readonly(base as usize, size, is_gpu_readonly(asked));
            }
            return base;
        }
        protect = PAGE_NOACCESS;
    }
    let um_on = victory_gpu::um::enabled();
    let combined = asked & 0x400 != 0;
    let mut kind = kind & !(PAGES_2M | PAGES_64K_BIT);
    if placeholder {
        kind |= MEM_RESERVE | MEM_RESERVE_PLACEHOLDER;
    }
    let backed = um_on
        && !placeholder
        && base.is_null()
        && kind & MEM_COMMIT != 0
        && kind & MEM_RESERVE_PLACEHOLDER == 0
        && protect == PAGE_READWRITE
        && size >= PAGE
        && size.is_multiple_of(4096);
    let reserved = um_on && kind & MEM_RESERVE_PLACEHOLDER != 0;
    let spanned = um_on && base.is_null() && (backed || reserved);
    let asked_size = size;
    let size = if spanned {
        size.next_multiple_of(victory_gpu::um::CELL)
    } else {
        size
    };
    if spanned {
        requirements.Alignment = victory_gpu::um::CELL;
    }
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    // Address requirements apply to reservations at an address of our choice.
    let constrained = base.is_null();
    if constrained {
        kind |= MEM_RESERVE;
        // The GPU side copies only the pages the title wrote since its last
        // copy (`victory_gpu`, decision 0007); placeholders cannot be
        // watched (their physical-page views are copied whole).
        if kind & MEM_RESERVE_PLACEHOLDER == 0 {
            kind |= MEM_WRITE_WATCH;
        }
    }
    // SAFETY: the title's own arguments, cleaned of console bits; the
    // parameter points at `requirements`, which outlives the call.
    let at = unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            base,
            size,
            kind,
            protect,
            if constrained {
                &mut parameter
            } else {
                std::ptr::null_mut()
            },
            constrained.into(),
        )
    };
    if at.is_null() {
        let error = std::io::Error::last_os_error();
        if kind & MEM_COMMIT != 0 {
            commit_refused(size, "virtual memory", error);
        } else {
            tracing::warn!(
                size,
                kind = format_args!("{kind:#x}"),
                flags = format_args!("{flags:#x}"),
                %error,
                "XMemVirtualAlloc refused"
            );
        }
    }
    if base.is_null() {
        tracing::debug!(
            size,
            kind = format_args!("{kind:#x}"),
            flags = format_args!("{flags:#x}"),
            at = format_args!("{at:p}"),
            "XMemVirtualAlloc"
        );
    }
    if !at.is_null() {
        if placeholder || (kind & MEM_RESERVE_PLACEHOLDER != 0 && kind & MEM_REPLACE_PLACEHOLDER == 0) {
            victory_gpu::title_memory_placeholder(at as usize, size, true);
        } else {
            if kind & MEM_REPLACE_PLACEHOLDER != 0 {
                victory_gpu::title_memory_placeholder(at as usize, size, false);
            }
            victory_gpu::title_memory_allocated(at as usize, size);
        }
        victory_gpu::title_memory_gpu_readonly(at as usize, size, is_gpu_readonly(asked));
        // Write-combined: memory the title's CPU writes and does not read.
        if combined {
            victory_gpu::title_memory_write_combined(at as usize, size);
        }
        if spanned {
            victory_gpu::um::span(at as usize, size);
            if reserved {
                victory_gpu::um::lazy::reserved(at as usize, size);
            }
        }
        if !base.is_null() && kind & MEM_COMMIT != 0 {
            victory_gpu::um::lazy::eager(at as usize, size, true);
        }
        if backed {
            back(at as usize, asked_size.next_multiple_of(4096), combined);
        }
        if um_on && placeholder && combined {
            COMBINED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(at as usize, size);
        }
    }
    let size = asked_size;
    // (Grand Theft Auto VI asks for its 32-bit heap with kind 0x42000,
    // without the 64 KiB page bits: not `placeholder` above, though the host
    // makes a placeholder of it all the same.)
    if !at.is_null() && constrained && kind & MEM_COMMIT == 0 && flags & ADDRESS_32BIT != 0 {
        LOW_RESERVATIONS.lock().unwrap_or_else(|e| e.into_inner()).push((at as usize, size));
    }
    note_protection(asked, kind, flags, at as usize, size);
    at
}

static BACKED: Mutex<BTreeMap<usize, (usize, u32)>> = Mutex::new(BTreeMap::new());

/// The title's reservations for physical pages that it asked for as
/// write-combined: base and bytes.
static COMBINED: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

fn combined_at(at: usize) -> bool {
    COMBINED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .range(..=at)
        .next_back()
        .is_some_and(|(&base, &size)| at - base < size)
}

fn back(at: usize, size: usize, combined: bool) {
    let Some((id, _)) = victory_gpu::um::pool(size as u64, combined, combined) else {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            size,
            "unified memory: no pool for committed graphics memory; copies there as before"
        );
        victory_gpu::um::refuse();
        return;
    };
    if !victory_gpu::um::alias(id, 0, size, at) {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            size,
            "unified memory: committed graphics memory not shown by the driver; copies there as before"
        );
        victory_gpu::um::pool_gone(id);
        victory_gpu::um::refuse();
        return;
    }
    // SAFETY: `at..at+size` is write-watched committed memory we just aliased.
    unsafe { ResetWriteWatch(at as *const c_void, size) };
    BACKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(at, (size, id));
}

fn unback(at: usize) {
    let Some((size, id)) = BACKED.lock().unwrap_or_else(|e| e.into_inner()).remove(&at) else {
        return;
    };
    victory_gpu::um::unalias(at, size);
    victory_gpu::um::pool_gone(id);
}

/// What the title asks its memory to be (the console's protection, with the
/// bits that say how each processor reaches it: 0x200 uncached, 0x400
/// write-combined, 0x800 and on the GPU's): said for the 1st, 2nd, 4th.. time of
/// each, with how much so far. (For placing it: memory the CPU reaches
/// uncached or write-combined is memory it does not read.)
fn note_protection(protect: u32, kind: u32, flags: u64, at: usize, size: usize) {
    type Seen = std::collections::HashMap<(u32, u32, u64), (u64, usize)>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let (n, bytes) = {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let e = seen.get_or_insert_with(Default::default).entry((protect, kind, flags)).or_default();
        *e = (e.0 + 1, e.1 + size);
        *e
    };
    if n.is_power_of_two() {
        tracing::info!(
            "title memory asked for as protection {protect:#x}, kind {kind:#x}, flags {flags:#x}: {n} times, {} MB, last {at:#x}+{size:#x}",
            bytes >> 20
        );
    }
}

/// `MEMORY_BASIC_INFORMATION` (the console's first 0x30 bytes are the
/// same), then the XMem flags and tag.
#[repr(C)]
pub struct BasicInformation {
    host: MEMORY_BASIC_INFORMATION,
    flags: u64,
    tag_code: u32,
    tag: [u8; 4],
}

// shortcut: every committed page reports graphics memory and no tag, since
// all of it is GPU-reachable here (the title's BVH builder, the
// only caller, wants graphics memory); remember the flags of
// `XMemVirtualAlloc` regions if a title tells CPU-only memory apart.
pub extern "system" fn XMemVirtualQuery(
    process: HANDLE,
    address: *const c_void,
    out: *mut BasicInformation,
) -> BOOL {
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: the title passes room for the whole structure; the host
    // fails on a null one.
    unsafe {
        if VirtualQueryEx(process, address, out.cast(), size) == 0 {
            return 0;
        }
        let info = &mut *out;
        let page = address as usize & !(PAGE - 1);
        if info.host.State != MEM_COMMIT
            && process == GetCurrentProcess()
            && victory_gpu::um::lazy::state(page) == victory_gpu::um::lazy::Kind::Pending
        {
            const MEM_PRIVATE: u32 = 0x2_0000;
            info.host.BaseAddress = page as *mut c_void;
            info.host.RegionSize = victory_gpu::um::lazy::bound_run(page, 1 << 30).max(PAGE);
            info.host.State = MEM_COMMIT;
            info.host.Protect = PAGE_READWRITE;
            info.host.Type = MEM_PRIVATE;
        }
        info.flags = if info.host.State == MEM_COMMIT {
            GRAPHICS
        } else {
            0
        };
        info.tag_code = 0;
        info.tag = [0; 4];
    }
    1
}

// `XMemAlloc` attributes: alignment as log2 (5 bits at 24, 4 bytes and up
// from 2), then the memory type, then bit 33: a 32-bit address.
const ALIGNMENT_SHIFT: u64 = 24;
const ALLOC_32BIT: u64 = 1 << 33;
/// Our block header: the block's size and alignment, just below the
/// pointer handed out.
const HEADER: usize = 2 * size_of::<usize>();

fn layout(size: usize, attributes: u64) -> Option<Layout> {
    // An alignment of at least 16 leaves room for the header.
    let align = 1usize << (attributes >> ALIGNMENT_SHIFT & 0x1f).max(4);
    Layout::from_size_align(size.checked_add(align)?, align).ok()
}

type AllocRoutine = extern "system" fn(usize, u64) -> *mut c_void;
type FreeRoutine = extern "system" fn(*mut c_void, u64);

/// The allocation and free routines the title's exe exports as
/// `__XMemAllocationHooks__` (the title does): `XMemAlloc` and
/// `XMemFree` call them, for the title's own calls and its middleware's;
/// the `…Default` exports do not.
fn hooks() -> [usize; 2] {
    static AT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let at = match AT.get() {
        Some(&at) => at,
        // Looked up once the title is mapped, which is before it runs.
        None => match crate::runtime::main_image() {
            Some(base) => *AT.get_or_init(|| {
                use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
                // SAFETY: a mapped image and a NUL-terminated name.
                let at = unsafe {
                    GetProcAddress(base as _, c"__XMemAllocationHooks__".as_ptr().cast())
                }
                .map_or(0, |f| f as usize);
                tracing::info!(found = at != 0, "xmem allocation hooks");
                at
            }),
            None => 0,
        },
    };
    if at == 0 {
        return [0; 2];
    }
    // SAFETY: the export is two routine pointers.
    unsafe { (at as *const [usize; 2]).read() }
}

/// The title's general allocator, for middleware too: its hook if it has
/// one, else [`XMemAllocDefault`].
pub extern "system" fn XMemAlloc(size: usize, attributes: u64) -> *mut c_void {
    match hooks()[0] {
        0 => XMemAllocDefault(size, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let alloc: AllocRoutine = unsafe { std::mem::transmute(hook) };
            alloc(size, attributes)
        }
    }
}

/// See [`XMemAlloc`].
pub extern "system" fn XMemFree(address: *mut c_void, attributes: u64) {
    match hooks()[1] {
        0 => XMemFreeDefault(address, attributes),
        hook => {
            // SAFETY: the title's own routine of this type.
            let free: FreeRoutine = unsafe { std::mem::transmute(hook) };
            free(address, attributes)
        }
    }
}

/// The system allocator behind [`XMemAlloc`].
pub extern "system" fn XMemAllocDefault(size: usize, attributes: u64) -> *mut c_void {
    if victory_gpu::um::enabled() && attributes & ALLOC_32BIT == 0 && size >= PAGE {
        let align = 1usize << (attributes >> ALIGNMENT_SHIFT & 0x1f).max(4);
        if align <= victory_gpu::um::CELL
            && let Some(total) = size.checked_add(align)
        {
            let block = allocate_unified(total);
            if !block.is_null() {
                // SAFETY: `block` holds `align` (at least `HEADER`) + `size` bytes.
                unsafe {
                    let user = block.cast::<u8>().add(align);
                    user.sub(HEADER)
                        .cast::<[usize; 2]>()
                        .write([UNIFIED_BLOCK, align]);
                    return user.cast();
                }
            }
        }
    }
    if attributes & ALLOC_32BIT != 0 {
        return XMemVirtualAlloc(
            std::ptr::null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT,
            GRAPHICS | ADDRESS_32BIT,
            PAGE_READWRITE,
        );
    }
    let Some(layout) = layout(size, attributes) else {
        return std::ptr::null_mut();
    };
    // shortcut: the host heap's addresses lie above 2^40, unlike the
    // console's; nothing seen builds ray-tracing structures in this memory
    // (the title uses its GPU heap). Sub-allocate from a
    // reservation below 2^40 if one does.
    // SAFETY: the layout has a non-zero size.
    let block = unsafe { alloc(layout) };
    if block.is_null() {
        tracing::warn!(size, "XMemAllocDefault: the host heap is out of memory");
        return block.cast();
    }
    // SAFETY: the block holds the alignment (at least the header) and then
    // `size` bytes.
    unsafe {
        let user = block.add(layout.align());
        user.sub(HEADER)
            .cast::<[usize; 2]>()
            .write([layout.size(), layout.align()]);
        user.cast()
    }
}

/// Frees what [`XMemAllocDefault`] returned, given the same attributes.
pub extern "system" fn XMemFreeDefault(address: *mut c_void, attributes: u64) {
    if address.is_null() {
        return;
    }
    // SAFETY: the address came from `XMemAlloc` with these attributes: a
    // whole reservation, or a header-prefixed block.
    unsafe {
        if attributes & ALLOC_32BIT != 0 {
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQueryEx(GetCurrentProcess(), address, &mut info, size_of_val(&info)) != 0
                && info.RegionSize > 0
            {
                victory_gpu::title_memory_freeing(address as usize, info.RegionSize);
            }
            victory_gpu::title_memory_freed(address as usize, 0);
            VirtualFree(address, 0, MEM_RELEASE);
            return;
        }
        let user = address.cast::<u8>();
        let [size, align] = user.sub(HEADER).cast::<[usize; 2]>().read();
        if size == UNIFIED_BLOCK {
            let block = user.sub(align);
            victory_gpu::title_memory_freed(block as usize, 0);
            unback(block as usize);
            victory_gpu::um::span_gone(block as usize);
            VirtualFree(block.cast(), 0, MEM_RELEASE);
            return;
        }
        dealloc(
            user.sub(align),
            Layout::from_size_align_unchecked(size, align),
        );
    }
}

/// A retail console has no tools memory.
pub extern "system" fn XMemIsToolsMemAvailable() -> BOOL {
    0
}

// Physical pages: on the console, 64 KiB frames a title maps into its own
// reservations, at more than one address if it likes. Here each allocation
// is a pagefile-backed section, its pages are 64 KiB slices of it, and a
// mapping is a view of consecutive slices in place of a host placeholder.

const PAGE: usize = 64 << 10;
const UNIFIED_HANDLE: usize = 0x7556_0000_0000;
const UNIFIED_BLOCK: usize = usize::MAX;

/// Where a Unified Memory section's pool lies: it may still move to the card
/// until its pages are first mapped or written.
struct UmHome {
    window: usize,
    settled: bool,
}

struct Section {
    handle: HANDLE,
    um: Option<u32>,
    um_home: Mutex<UmHome>,
    pages: usize,
    /// A view of the whole section, kept ([`Section::window`]); 0 if the
    /// host gave none.
    window: std::sync::OnceLock<usize>,
    /// A bit per page: committed, as far as [`Section::window`] asked.
    committed: Box<[std::sync::atomic::AtomicU64]>,
    /// A bit per page: has non-zero or externally written data in `Section`.
    has_section_data: Box<[std::sync::atomic::AtomicU64]>,
    /// A bit per page: currently backed by an un-aliased private `VirtualAlloc2` allocation.
    private_mapped: Box<[std::sync::atomic::AtomicU64]>,
    /// Number of active `write_physical` / live `PageWindow` writers targeting this section.
    active_writes: std::sync::atomic::AtomicUsize,
}

impl Section {
    fn page_bit(bits: &[std::sync::atomic::AtomicU64], index: usize) -> bool {
        use std::sync::atomic::Ordering;
        bits.get(index / 64).is_some_and(|w| (w.load(Ordering::Acquire) >> (index % 64)) & 1 != 0)
    }

    fn set_page_bit(bits: &[std::sync::atomic::AtomicU64], index: usize, value: bool) {
        use std::sync::atomic::Ordering;
        if let Some(word) = bits.get(index / 64) {
            let mask = 1u64 << (index % 64);
            if value {
                word.fetch_or(mask, Ordering::Release);
            } else {
                word.fetch_and(!mask, Ordering::Release);
            }
        }
    }

    fn has_section_data(&self, index: usize) -> bool {
        Self::page_bit(&self.has_section_data, index)
    }

    fn mark_section_data(&self, index: usize) {
        Self::set_page_bit(&self.has_section_data, index, true);
    }

    fn is_private(&self, index: usize) -> bool {
        Self::page_bit(&self.private_mapped, index)
    }

    fn set_private(&self, index: usize, value: bool) {
        Self::set_page_bit(&self.private_mapped, index, value);
    }
}

impl Section {
    /// Where bytes of `n` pages from page `index` on can be written,
    /// whether or not the pages are mapped anywhere, committed.
    ///
    /// Every DirectStorage write mapped a view of its pages, committed it,
    /// faulted each of its 4 KiB pages in and unmapped it again, all of it
    /// under the process's one address-space lock, with 24 workers, the
    /// title's own mapping calls (about 100,000 views of one page) and our
    /// guards asking for the same lock. One view of the section, kept,
    /// costs that once per page.
    /// `VICTORY_SECTION_WINDOW=0`: a view for each write, as before.
    fn window(&self, index: usize, n: usize) -> Option<usize> {
        if self.um.is_some() {
            let mut home = self.um_home.lock().unwrap_or_else(|e| e.into_inner());
            home.settled = true;
            return (index + n <= self.pages && home.window != 0).then(|| home.window + index * PAGE);
        }
        use std::sync::atomic::Ordering;
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        static ON: LazyLock<bool> =
            LazyLock::new(|| std::env::var_os("VICTORY_SECTION_WINDOW").is_none_or(|v| v != "0"));
        if !*ON || index + n > self.pages {
            return None;
        }
        let base = *self.window.get_or_init(|| {
            // SAFETY: the whole of a section we own.
            unsafe { MapViewOfFile(self.handle, FILE_MAP_WRITE, 0, 0, self.pages * PAGE) }.Value as usize
        });
        if base == 0 {
            return None;
        }
        let missing = |page: usize| self.committed[page / 64].load(Ordering::Acquire) >> (page % 64) & 1 == 0;
        let mut page = index;
        while page < index + n {
            if !missing(page) {
                page += 1;
                continue;
            }
            let run = (page..index + n).take_while(|&p| missing(p)).count();
            if run == 0 {
                continue; // another worker committed it meanwhile
            }
            // Sections on Wine are already created with SEC_COMMIT.
            if !on_wine() && !commit(base + page * PAGE, run * PAGE) {
                return None;
            }
            for p in page..page + run {
                self.committed[p / 64].fetch_or(1 << (p % 64), Ordering::AcqRel);
            }
            page += run;
        }
        Some(base + index * PAGE)
    }
}

impl Section {
    /// Called before pages of a Unified Memory section are first mapped at `at`:
    /// memory the title maps write-combined moves to the card before first use.
    fn settle(&self, at: usize) {
        let Some(id) = self.um else {
            return;
        };
        let mut home = self.um_home.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::replace(&mut home.settled, true) || !combined_at(at) {
            return;
        }
        if let Some(window) = victory_gpu::um::pool_to_card(id) {
            home.window = window;
            victory_gpu::um::lazy::warm_pool(id);
        }
    }

    /// Commits the pages from `index` on that a view at `base` shows, unless
    /// all of them are ([`lean`]): committed for one view is for all.
    fn commit_shown(&self, index: usize, base: usize, len: usize) -> bool {
        use std::sync::atomic::Ordering;
        let pages = index..(index + len / PAGE).min(self.pages);
        let bit = |p: usize| (&self.committed[p / 64], 1 << (p % 64));
        let done = || {
            pages.clone().all(|p| {
                let (word, bit) = bit(p);
                word.load(Ordering::Acquire) & bit != 0
            })
        };
        if lean() && done() {
            return true;
        }
        // Sections on Wine are already created with SEC_COMMIT.
        if !on_wine() && !counted(Call::Commit, || commit(base, len)) {
            return false;
        }
        for p in pages {
            let (word, bit) = bit(p);
            word.fetch_or(bit, Ordering::AcqRel);
        }
        true
    }
}

// SAFETY: a section handle may be used from any thread.
unsafe impl Send for Section {}
// SAFETY: as above.
unsafe impl Sync for Section {}

impl Drop for Section {
    fn drop(&mut self) {
        if let Some(id) = self.um {
            victory_gpu::title_memory_section_gone(self.handle as usize);
            victory_gpu::um::pool_gone(id);
            return;
        }
        use windows_sys::Win32::System::Memory::UnmapViewOfFile;
        if let Some(&base) = self.window.get()
            && base != 0
        {
            // SAFETY: our view; whoever writes through it holds the section.
            unsafe {
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: base as *mut c_void,
                })
            };
        }
        victory_gpu::title_memory_section_gone(self.handle as usize);
        // SAFETY: our handle; views keep the section alive on their own.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Where a page lives, or what a view starts with: a section and a page
/// index in it.
#[derive(Clone)]
struct Slice {
    section: Arc<Section>,
    index: usize,
}

/// Sentinel `section` argument passed to `victory_gpu::title_memory_view` for
/// un-aliased anonymous `MEM_PRIVATE` mappings (matches `inplace::PRIVATE_SECTION`).
const PRIVATE_SECTION: usize = 0;

/// How a privately-backed physical-page view was allocated on Wine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PrivateKind {
    /// Replaced an exact placeholder in-place via
    /// `VirtualAlloc2(..., MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER)`.
    Placeholder,
    /// Released an exact placeholder and re-allocated at the exact address via
    /// `VirtualAlloc(..., MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH)` so both
    /// `GetWriteWatch` (`watch::track` for `<4 GiB` descriptor heaps) and
    /// `OpenExistingHeapFromAddress1` (`AMDGPU_GEM_USERPTR`) succeed on Wine.
    WriteWatch,
}

#[derive(Default)]
struct Physical {
    /// Mapped views by address: their length and what they show.
    views: BTreeMap<usize, (usize, Slice)>,
    /// Mapped 64 KiB pages when Unified Memory (`um::lazy`) is active.
    um_views: HashMap<usize, Slice>,
    /// Placeholders that are some view's own, left by its unmapping: address
    /// and length. The title may have joined one with others since.
    holes: HashMap<usize, usize>,
    /// Base addresses of active un-aliased private views on Wine, with how
    /// each was allocated (length is in `views[&base].0`).
    privates: HashMap<usize, PrivateKind>,
}

impl Physical {
    /// What the page at `at` shows.
    fn slice_at(&self, at: usize) -> Option<Slice> {
        self.views
            .range(..=at)
            .next_back()
            .filter(|(base, (size, _))| at < **base + size)
            .map(|(base, (_, s))| Slice {
                index: s.index + (at - base) / PAGE,
                section: s.section.clone(),
            })
    }

    /// Whether `at` already maps `want` (or is already unmapped when `None`).
    fn already_mapped(&self, at: usize, want: Option<&Slice>) -> bool {
        let there = self
            .views
            .range(..=at)
            .next_back()
            .filter(|(base, (size, _))| at < **base + size)
            .map(|(&base, (_, s))| (base, s));
        match (there, want) {
            (None, None) => true,
            (Some((base, s)), Some(w)) => {
                Arc::ptr_eq(&s.section, &w.section) && s.index + (at - base) / PAGE == w.index
            }
            _ => false,
        }
    }
}

/// The title's pages by number.
struct Pages {
    next_page: usize,
    pages: HashMap<usize, Slice>,
}

/// Where the title sees its pages: [`Physical::views`] the other way.
/// Locked apart from them, and only for a moment ([`PAGES`]).
#[derive(Default)]
struct Shown {
    /// The addresses that show a page, by the page's section and index.
    /// Views of more than [`SHORT`] pages are in `long`.
    pages: HashMap<(usize, usize), Vec<usize>>,
    /// Address, bytes, section, first page.
    long: Vec<(usize, usize, usize, usize)>,
}

/// Pages of a view noted page by page in [`Shown::pages`].
const SHORT: usize = 64;

/// Taken after [`PHYSICAL`] where both are.
static SHOWN: LazyLock<RwLock<Shown>> = LazyLock::new(Default::default);

fn shown_mut() -> RwLockWriteGuard<'static, Shown> {
    SHOWN.write().unwrap_or_else(|e| e.into_inner())
}

impl Shown {
    fn note(&mut self, base: usize, len: usize, slice: &Slice) {
        let section = Arc::as_ptr(&slice.section) as usize;
        if len / PAGE > SHORT {
            self.long.push((base, len, section, slice.index));
            return;
        }
        for k in 0..len / PAGE {
            self.pages.entry((section, slice.index + k)).or_default().push(base + k * PAGE);
        }
    }

    fn forget(&mut self, base: usize, len: usize, slice: &Slice) {
        if len / PAGE > SHORT {
            self.long.retain(|view| view.0 != base);
            return;
        }
        let section = Arc::as_ptr(&slice.section) as usize;
        for k in 0..len / PAGE {
            let key = (section, slice.index + k);
            if let Some(at) = self.pages.get_mut(&key) {
                at.retain(|&at| at != base + k * PAGE);
                if at.is_empty() {
                    self.pages.remove(&key);
                }
            }
        }
    }

    /// Where the title sees the page at `slice`: addresses and bytes.
    fn at(&self, slice: &Slice) -> Vec<(usize, usize)> {
        let section = Arc::as_ptr(&slice.section) as usize;
        let mut out: Vec<(usize, usize)> =
            self.pages.get(&(section, slice.index)).into_iter().flatten().map(|&at| (at, PAGE)).collect();
        for &(base, len, of, index) in &self.long {
            if of == section && (index..index + len / PAGE).contains(&slice.index) {
                out.push((base + (slice.index - index) * PAGE, PAGE));
            }
        }
        out
    }

    /// Whether any of `count` consecutive pages starting at `slice` is mapped anywhere.
    fn has_any(&self, slice: &Slice, count: usize) -> bool {
        if count == 0 {
            return false;
        }
        let section = Arc::as_ptr(&slice.section) as usize;
        let end_idx = slice.index + count;
        for &(_, len, of, index) in &self.long {
            if of == section && index < end_idx && slice.index < index + len / PAGE {
                return true;
            }
        }
        for idx in slice.index..end_idx {
            if self.pages.get(&(section, idx)).is_some_and(|v| !v.is_empty()) {
                return true;
            }
        }
        false
    }
}

/// See [`pages_written`].
pub(crate) fn stream_notice() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("VICTORY_STREAM_NOTICE").is_none_or(|v| v != "0"));
    *ON
}

/// The views, changed by the title's mapping calls; held for as long as
/// those take (the host maps, commits and unmaps under it).
static PHYSICAL: LazyLock<Mutex<Physical>> = LazyLock::new(Default::default);

fn physical() -> MutexGuard<'static, Physical> {
    PHYSICAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's pages. Apart from the views: DirectStorage looks pages up at
/// every request, from 24 workers, and used to wait there for the title's
/// mapping calls (12,000 waits of 1 to 170 ms in a load of 90 s). Written
/// only where the title allocates or frees pages. Taken after [`PHYSICAL`]
/// where both are.
static PAGES: LazyLock<RwLock<Pages>> = LazyLock::new(|| {
    RwLock::new(Pages {
        // Page numbers are opaque to titles; 0 stays unused.
        next_page: 0x10_0000,
        pages: HashMap::new(),
    })
});

fn page_table() -> RwLockReadGuard<'static, Pages> {
    PAGES.read().unwrap_or_else(|e| e.into_inner())
}

fn page_table_mut() -> RwLockWriteGuard<'static, Pages> {
    PAGES.write().unwrap_or_else(|e| e.into_inner())
}

/// `count` is in and out (pages wanted, pages given); all or nothing here.
pub extern "system" fn XMemAllocatePhysicalPages(
    flags: u64,
    count: *mut usize,
    pages: *mut usize,
) -> BOOL {
    if count.is_null() || pages.is_null() {
        return 0;
    }
    // SAFETY: checked non-null.
    let n = unsafe { *count };
    let Some(size) = n.checked_mul(PAGE).filter(|&s| s > 0) else {
        return 0;
    };
    if victory_gpu::um::enabled() {
        let Some((id, window)) = victory_gpu::um::pool(size as u64, false, true) else {
            victory_gpu::um::refuse();
            tracing::warn!(
                mb = size >> 20,
                flags = format_args!("{flags:#x}"),
                "XMemAllocatePhysicalPages: the card driver could not back the pages"
            );
            // SAFETY: checked non-null.
            unsafe { count.write(0) };
            return 0;
        };
        tracing::info!(
            mb = size >> 20,
            flags = format_args!("{flags:#x}"),
            "XMemAllocatePhysicalPages (unified memory)"
        );
        let handle = (UNIFIED_HANDLE | id as usize) as HANDLE;
        victory_gpu::title_memory_section(handle as usize, size as u64, true);
        victory_gpu::um::lazy::warm_pool(id);
        let section = Arc::new(Section {
            handle,
            um: Some(id),
            um_home: Mutex::new(UmHome { window, settled: false }),
            pages: n,
            window: std::sync::OnceLock::new(),
            committed: Box::new([]),
            has_section_data: Box::new([]),
            private_mapped: Box::new([]),
            active_writes: std::sync::atomic::AtomicUsize::new(0),
        });
        let mut table = page_table_mut();
        let first = table.next_page;
        table.next_page += n * FRAMES;
        for index in 0..n {
            let slice = Slice {
                section: section.clone(),
                index,
            };
            table.pages.insert(first + index * FRAMES, slice);
        }
        drop(table);
        for index in 0..n {
            // SAFETY: the title passes room for `n` page numbers.
            unsafe { pages.add(index).write(first + index * FRAMES) };
        }
        return 1;
    }
    // A pagefile-backed section of `size` bytes, its pages committed when
    // first mapped or written (`commit`): the title asks for 6.1
    // GiB at once, which a busy host often cannot commit (error 1450).
    // SAFETY: plain section creation.
    let handle = unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            // Under Wine a committed section is a sparse file, free until
            // touched, and committing a reserved one page by page costs a
            // wineserver request each that scans every range committed so
            // far: commit it whole there.
            PAGE_READWRITE | if on_wine() { SEC_COMMIT } else { SEC_RESERVE },
            (size as u64 >> 32) as u32,
            size as u32,
            std::ptr::null(),
        )
    };
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        tracing::warn!(n, %error, "XMemAllocatePhysicalPages failed");
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
        return 0;
    }
    tracing::debug!(
        n,
        flags = format_args!("{flags:#x}"),
        "XMemAllocatePhysicalPages"
    );
    // For the GPU side's in-place census: only a committed section can be
    // opened as a host heap.
    victory_gpu::title_memory_section(handle as usize, size as u64, on_wine());
    let section = Arc::new(Section {
        handle,
        um: None,
        um_home: Mutex::new(UmHome { window: 0, settled: true }),
        pages: n,
        window: std::sync::OnceLock::new(),
        committed: (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(0)).collect(),
        has_section_data: (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(0)).collect(),
        private_mapped: (0..n.div_ceil(64)).map(|_| std::sync::atomic::AtomicU64::new(0)).collect(),
        active_writes: std::sync::atomic::AtomicUsize::new(0),
    });
    let mut table = page_table_mut();
    let first = table.next_page;
    table.next_page += n * FRAMES;
    for index in 0..n {
        let slice = Slice {
            section: section.clone(),
            index,
        };
        table.pages.insert(first + index * FRAMES, slice);
    }
    // Title memory is touched without our locks: a fault there may wait for
    // a mapping call, which takes them.
    drop(table);
    for index in 0..n {
        // SAFETY: the title passes room for `n` page numbers.
        unsafe { pages.add(index).write(first + index * FRAMES) };
    }
    1
}

/// Page numbers count 4 KiB frames, so a 64 KiB page's is a multiple of
/// 16: the title keeps them as 21-bit `number >> 4` and rebuilds
/// them with `<< 4` (128 GiB of pages at most).
const FRAMES: usize = PAGE >> 12;

/// Pages still mapped stay readable through their views until unmapped.
pub extern "system" fn XMemFreePhysicalPages(n: usize, pages: *const usize) -> BOOL {
    if pages.is_null() {
        return 0;
    }
    // SAFETY: the title passes `n` page numbers.
    let numbers = unsafe { std::slice::from_raw_parts(pages, n) }.to_vec();
    let mut table = page_table_mut();
    // Dropped without the lock: the last page of a section unmaps its window.
    let gone: Vec<Slice> = numbers.iter().filter_map(|number| table.pages.remove(number)).collect();
    drop(table);
    drop(gone);
    1
}

/// A view of our own on consecutive slices of one section, committed and
/// writable, unmapped when dropped.
struct View {
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

impl View {
    /// Maps `n` slices from `slice` on.
    fn map(slice: &Slice, n: usize) -> Option<View> {
        use windows_sys::Win32::System::Memory::{FILE_MAP_WRITE, MapViewOfFile};
        let (offset, len) = ((slice.index * PAGE) as u64, n * PAGE);
        // SAFETY: slices of a section we own; the view is ours until dropped.
        let at = unsafe {
            MapViewOfFile(
                slice.section.handle,
                FILE_MAP_WRITE,
                (offset >> 32) as u32,
                offset as u32,
                len,
            )
        };
        if at.Value.is_null() {
            tracing::warn!(error = %std::io::Error::last_os_error(), n, "physical pages not mapped for a write");
            return None;
        }
        let view = View { at, len };
        if !commit(at.Value as usize, len) {
            tracing::warn!(error = %std::io::Error::last_os_error(), n, "physical pages not committed for a write");
            return None;
        }
        Some(view)
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: the view holds `len` committed read-write bytes, ours
        // alone while `self` lives (other views of the slices only alias
        // them, as the console's do).
        unsafe { std::slice::from_raw_parts_mut(self.at.Value.cast(), self.len) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::UnmapViewOfFile;
        // SAFETY: our view.
        unsafe { UnmapViewOfFile(self.at) };
    }
}

/// The pages behind bytes `[offset, offset + len)` of `pages` (64 KiB
/// each), as runs of consecutive slices of one section: each run's first
/// slice and its length in pages. One look at the page table. `None`
/// if a page is unknown or `pages` ends early.
fn runs(pages: &[usize], offset: usize, len: usize) -> Option<Vec<(Slice, usize)>> {
    let end = offset.checked_add(len)?;
    let pages = pages.get(offset / PAGE..end.div_ceil(PAGE))?;
    let table = page_table();
    let mut runs: Vec<(Slice, usize)> = Vec::new();
    for page in pages {
        let Some(slice) = table.pages.get(page) else {
            tracing::warn!(page, offset, len, "a physical page the title does not own (any more)");
            return None;
        };
        match runs.last_mut() {
            Some((first, n))
                if Arc::ptr_eq(&first.section, &slice.section)
                    && slice.index == first.index + *n =>
            {
                *n += 1;
            }
            _ => runs.push((slice.clone(), 1)),
        }
    }
    Some(runs)
}

/// Whether the title owns every page under bytes `[offset, offset + len)`.
pub(crate) fn pages_known(pages: &[usize], offset: usize, len: usize) -> bool {
    let table = page_table();
    pages
        .get(offset / PAGE..(offset + len).div_ceil(PAGE))
        .is_some_and(|pages| pages.iter().all(|page| table.pages.contains_key(page)))
}

/// Where the title sees the pages under bytes `[offset, offset + len)` now,
/// in order (for the streaming trace: whether that changed while a request
/// wrote them).
pub(crate) fn pages_shown(pages: &[usize], offset: usize, len: usize) -> Vec<(usize, usize)> {
    let numbers = pages.get(offset / PAGE..(offset + len).div_ceil(PAGE)).unwrap_or_default();
    let slices: Vec<Slice> = {
        let table = page_table();
        numbers.iter().filter_map(|n| table.pages.get(n)).cloned().collect()
    };
    let shown = SHOWN.read().unwrap_or_else(|e| e.into_inner());
    let mut at: Vec<(usize, usize)> = slices.iter().flat_map(|slice| shown.at(slice)).collect();
    at.sort_unstable();
    at
}

/// Copies `data` into physical pages, from `offset` bytes into the first,
/// whether or not they are mapped anywhere (DirectStorage destinations).
/// One view per run of consecutive pages, not one per page: each view
/// costs a map, a commit and an unmap (which flushes every core's TLB).
/// False if a page is unknown or the host fails.
struct SectionWriteGuard(Vec<Arc<Section>>);

impl Drop for SectionWriteGuard {
    fn drop(&mut self) {
        for s in &self.0 {
            s.active_writes.fetch_sub(1, Ordering::Release);
        }
    }
}

pub(crate) fn write_physical(pages: &[usize], offset: usize, data: &[u8]) -> bool {
    let Some(runs) = runs(pages, offset, data.len()) else {
        return false;
    };
    let _write_guard = if runs.iter().any(|(s, _)| s.section.um.is_none()) {
        Some(ensure_section_runs(&runs))
    } else {
        None
    };
    let (mut within, mut done) = (offset % PAGE, 0);
    for (slice, n) in &runs {
        let k = (n * PAGE - within).min(data.len() - done);
        if let Some(at) = slice.section.window(slice.index, *n) {
            // SAFETY: committed bytes of the section's view, which `runs`
            // holds; the title's other uses of them race as on the console.
            unsafe { std::ptr::copy_nonoverlapping(data[done..].as_ptr(), (at + within) as *mut u8, k) };
        } else {
            let Some(mut view) = View::map(slice, *n) else {
                return false;
            };
            view.bytes()[within..within + k].copy_from_slice(&data[done..done + k]);
        }
        (within, done) = (0, done + k);
    }
    true
}

/// Bytes `[offset, offset + len)` of physical pages, writable in place
/// until dropped: DirectStorage decodes into it instead of a buffer it
/// would then copy.
pub(crate) struct PageWindow {
    view: Window,
    within: usize,
    len: usize,
    _write_guard: Option<SectionWriteGuard>,
}

enum Window {
    /// In the section's own view, which the section holds.
    Kept(usize, #[expect(dead_code, reason = "held for the view")] Arc<Section>),
    Own(View),
}

impl PageWindow {
    pub(crate) fn on_card(&self) -> bool {
        match &self.view {
            Window::Kept(at, _) => victory_gpu::um::window_on_card(*at + self.within, self.len),
            Window::Own(_) => false,
        }
    }

    pub(crate) fn bytes(&mut self) -> &mut [u8] {
        let (within, len) = (self.within, self.len);
        match &mut self.view {
            // SAFETY: committed bytes of the section's view, ours alone as
            // far as the runtime goes (other views alias them, as the
            // console's do).
            Window::Kept(at, _) => unsafe { std::slice::from_raw_parts_mut((*at + within) as *mut u8, len) },
            Window::Own(view) => &mut view.bytes()[within..within + len],
        }
    }
}

/// A window on bytes `[offset, offset + len)` of `pages` when they are
/// consecutive pages of one allocation (how titles usually hand them out);
/// `None` otherwise (pages of several allocations, out of order, or
/// unknown, or a host failure), which `write_physical` then handles or
/// reports.
pub(crate) fn page_window(pages: &[usize], offset: usize, len: usize) -> Option<PageWindow> {
    let runs = runs(pages, offset, len)?;
    let write_guard = if runs.iter().any(|(s, _)| s.section.um.is_none()) {
        Some(ensure_section_runs(&runs))
    } else {
        None
    };
    let [(slice, n)] = runs.as_slice() else {
        return None;
    };
    let view = match slice.section.window(slice.index, *n) {
        Some(at) => Window::Kept(at, slice.section.clone()),
        None => Window::Own(View::map(slice, *n)?),
    };
    Some(PageWindow {
        view,
        within: offset % PAGE,
        len,
        _write_guard: write_guard,
    })
}

/// The title addresses that show bytes `[offset, offset + len)` of `pages`
/// now, byte for byte, as runs (address, bytes) in address order: a write
/// to the pages through a view of our own ([`page_window`],
/// [`write_physical`]) lands there too, and nothing that watches those
/// addresses sees it. Empty if no view shows them. Byte for byte, not by
/// whole pages: the title packs several small textures into one page and
/// fills each with a request of its own.
pub(crate) fn shown_at(pages: &[usize], offset: usize, len: usize) -> Vec<(usize, usize)> {
    let Some(end) = offset.checked_add(len) else {
        return Vec::new();
    };
    let first = offset / PAGE;
    let Some(touched) = pages.get(first..end.div_ceil(PAGE)) else {
        return Vec::new();
    };
    let slices: Vec<Option<Slice>> = {
        let table = page_table();
        touched.iter().map(|page| table.pages.get(page).cloned()).collect()
    };
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    {
        let shown = SHOWN.read().unwrap_or_else(|e| e.into_inner());
        for (i, slice) in slices.iter().enumerate() {
            let Some(slice) = slice else { continue };
            // The bytes of this page that the write covers.
            let lo = if i == 0 { offset % PAGE } else { 0 };
            let hi = (end - (first + i) * PAGE).min(PAGE);
            pieces.extend(shown.at(slice).into_iter().map(|(at, _)| (at + lo, hi - lo)));
        }
    }
    pieces.sort_unstable();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (at, bytes) in pieces {
        match runs.last_mut() {
            Some((start, n)) if *start + *n == at => *n += bytes,
            _ => runs.push((at, bytes)),
        }
    }
    runs
}

/// DirectStorage has put bytes `[offset, offset + len)` of `pages` into
/// memory, through a view of our own: the GPU side is told where the title
/// sees them, so that what it copied there before they arrived (a texture
/// uploaded when its view was written holds whatever the pages held then)
/// is copied again. Call when the bytes are there.
/// `VICTORY_STREAM_NOTICE=0`: not told; what is then done is
/// `VICTORY_PAGE_WRITES`' to say (`victory_gpu::title_memory_written`).
pub(crate) fn pages_written(pages: &[usize], offset: usize, len: usize) {
    if len == 0 {
        return;
    }
    for (at, bytes) in shown_at(pages, offset, len) {
        if stream_notice() {
            victory_gpu::kernel_will_write(at, bytes);
        } else {
            victory_gpu::title_memory_written(at, bytes, true);
        }
    }
}

/// What the title's mapping calls cost since the last asking, for the
/// streaming log, counted only while that log is on: calls, pages,
/// milliseconds in all, the longest one's and waiting for the lock; the same
/// of the GPU's page-mapping copies ([`map_alias`]; calls and milliseconds);
/// and by system call (unmap, split, map, commit) how many and their
/// milliseconds.
static MAPPING: [std::sync::atomic::AtomicU64; 15] = [const { std::sync::atomic::AtomicU64::new(0) }; 15];

pub(crate) fn map_costs() -> Option<String> {
    let n: [u64; 15] = std::array::from_fn(|i| MAPPING[i].swap(0, Ordering::Relaxed));
    let time = |i: usize| matches!(i, 2 | 3 | 4 | 6 | 8 | 10 | 12 | 14);
    (n[0] + n[5] > 0).then(|| {
        #[cfg(feature = "diagnostics")]
        {
            static LAST_VIEW_LOG: AtomicU64 = AtomicU64::new(0);
            let calls = LAST_VIEW_LOG.fetch_add(1, Ordering::Relaxed);
            if calls.is_multiple_of(5)
                && let Ok(phys) = PHYSICAL.try_lock()
            {
                let total = phys.views.len();
                let one_page = phys.views.values().filter(|(sz, _)| *sz == PAGE).count();
                let ad = phys.views.range(0xad0000000..0xb50000000).count();
                let sparse_tex = phys.views.range(0x540000000..0x950000000).count();
                let privates = phys.privates.len();
                tracing::info!(total, one_page, ad, sparse_tex, privates, "xmem live views");
            }
        }
        let all: Vec<String> = n
            .iter()
            .enumerate()
            .map(|(i, &n)| if time(i) { n / 1_000_000 } else { n })
            .map(|n| n.to_string())
            .collect();
        all.join("\t")
    })
}

/// The system calls that change a mapping, as [`MAPPING`] counts them.
#[derive(Clone, Copy)]
enum Call {
    Unmap = 7,
    Split = 9,
    Map = 11,
    Commit = 13,
}

/// Runs `f`, a system call, and counts it while the streaming log is on.
fn counted<T>(call: Call, f: impl FnOnce() -> T) -> T {
    if !super::dstorage::stream_log::on() {
        return f();
    }
    let started = std::time::Instant::now();
    let done = f();
    MAPPING[call as usize].fetch_add(1, Ordering::Relaxed);
    MAPPING[call as usize + 1].fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    done
}

/// Counts a mapping call when dropped.
struct Costed {
    started: std::time::Instant,
    /// `None`: a copy of mappings.
    pages: Option<usize>,
    waited: u64,
}

impl Costed {
    fn begin(pages: Option<usize>) -> Option<Costed> {
        super::dstorage::stream_log::on().then(|| Costed { started: std::time::Instant::now(), pages, waited: 0 })
    }
}

impl Drop for Costed {
    fn drop(&mut self) {
        let ns = self.started.elapsed().as_nanos() as u64;
        let Some(pages) = self.pages else {
            MAPPING[5].fetch_add(1, Ordering::Relaxed);
            MAPPING[6].fetch_add(ns, Ordering::Relaxed);
            return;
        };
        for (i, n) in [1, pages as u64, ns].into_iter().enumerate() {
            MAPPING[i].fetch_add(n, Ordering::Relaxed);
        }
        MAPPING[3].fetch_max(ns, Ordering::Relaxed);
        MAPPING[4].fetch_add(self.waited, Ordering::Relaxed);
    }
}

/// Whether a mapping change asks the host only for what it needs: no split
/// of a placeholder that is already the view's own, no commit of section
/// pages that are committed (`VICTORY_MAP_LEAN=0`: both every time, as
/// before).
///
/// All of the title's streaming goes through one thread, which maps the
/// pages of a batch and then submits it. Each call waits for the process's
/// one address-space lock, behind the guards' and the driver's: 200 to 400
/// us a page in the world against 10 in a menu, 2 to 4 s of every 5 s of
/// that thread (runs stream-1 and -2; all six stacks taken of it in the
/// opening were in these calls), so that models came as fast as their pages
/// could be mapped. A page took up to four calls (unmap, split, map,
/// commit), twice: the title maps a page into its pool and then has the GPU
/// map it into its tiled heap.
fn lean() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("VICTORY_MAP_LEAN").is_none_or(|v| v != "0"));
    *ON
}

/// The title's streaming thread runs below normal priority, as do sixteen
/// workers of ours when pipelines are made; on the console nothing else
/// wants its core. Called where that thread maps and submits: lifts a
/// thread that is below normal to above it (`VICTORY_STREAM_PRIORITY=0`:
/// left as the title set it).
pub(crate) fn lift_thread() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("VICTORY_STREAM_PRIORITY").is_none_or(|v| v != "0"));
    if !*ON {
        return;
    }
    // SAFETY: plain calls on this thread.
    unsafe {
        let thread = GetCurrentThread();
        if matches!(GetThreadPriority(thread), -2..0) {
            SetThreadPriority(thread, THREAD_PRIORITY_ABOVE_NORMAL);
        }
    }
}

fn env_tri(name: &str) -> Option<bool> {
    match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// Per-test override for [`port_private_on`] so unit tests can exercise
    /// private `<4 GiB` backing deterministically without mutating process env.
    static TEST_PORT_PRIVATE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `VICTORY_PORT_PRIVATE`: Wine-only switch (default `0` when unset and
/// `VICTORY_PORT_CONSTANTS` is not `1`; auto-enabled on Wine when
/// `VICTORY_PORT_CONSTANTS=1` unless `VICTORY_PORT_PRIVATE=0`). Backs `<4 GiB`
/// `LOW_RESERVATIONS` commits with anonymous `MEM_PRIVATE` (`MEM_WRITE_WATCH`)
/// memory so RADV `AMDGPU_GEM_USERPTR` (`OpenExistingHeapFromAddress1`) and
/// `GetWriteWatch` (`watch::track` for `<4 GiB` descriptor heaps) both succeed,
/// lazily promoting back to a section view if anything ever aliases or calls
/// `write_physical` on those pages.
fn port_private_on() -> bool {
    #[cfg(test)]
    if let Some(forced) = TEST_PORT_PRIVATE.get() {
        return forced;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Read once, here: Wine private-memory backing for renderer port #1.
    *ON.get_or_init(|| {
        if !on_wine() {
            return false;
        }
        match env_tri("VICTORY_PORT_PRIVATE") {
            Some(v) => v,
            None => matches!(env_tri("VICTORY_PORT_CONSTANTS"), Some(true)),
        }
    })
}

/// Renderer port 1 (`VICTORY_PORT_CONSTANTS`, off by default to match
/// `victory_gpu::port`; `1` turns it on, or `VICTORY_PORT_PRIVATE=1` on Wine
/// unless `VICTORY_PORT_CONSTANTS=0`): xmem's part, [`arrange`].
fn port_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Read once, here: the switch of renderer port #1.
    *ON.get_or_init(|| match env_tri("VICTORY_PORT_CONSTANTS") {
        Some(v) => v,
        None => on_wine() && matches!(env_tri("VICTORY_PORT_PRIVATE"), Some(true)),
    })
}

/// The title's reservations of 64 KiB pages for 32-bit graphics memory:
/// base and bytes (one, of 185 MB, in Grand Theft Auto VI).
static LOW_RESERVATIONS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// The `<4 GiB` reservation containing `[base, base + len)`, if any.
fn low_reservation_for(base: usize, len: usize) -> Option<(usize, usize)> {
    let end = base.checked_add(len)?;
    LOW_RESERVATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .copied()
        .find(|&(at, bytes)| at <= base && end <= at + bytes)
}

/// Pages given another place in their section so far by [`arrange`], and
/// the times it found a page that was not fresh.
static ARRANGED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Before `pages` are mapped at `base`: if `base` lies in a 32-bit graphics
/// reservation ([`LOW_RESERVATIONS`]) whose pages are all one section of
/// the same size, the page numbers are given the slices of that section in
/// the reservation's address order (each page at its offset in the
/// reservation), so that the reservation becomes one stretch of the section
/// and the GPU side can open it as one heap.
///
/// Grand Theft Auto VI takes all the pages of its 185 MB heap in one call
/// and maps its five pieces in another order than their addresses (run
/// port1-1: "Scattered"). Only fresh slices are exchanged: never mapped,
/// never written (no commit bit), so every page still reads as zeros and
/// which slice a number names is not observable by the title.
fn arrange(base: usize, pages: &[usize]) {
    let Some((first, bytes)) = low_reservation_for(base, pages.len() * PAGE) else {
        return;
    };
    let mut table = page_table_mut();
    let Some(section) = pages.first().and_then(|p| table.pages.get(p)).map(|s| s.section.clone()) else {
        return;
    };
    if section.pages * PAGE < bytes
        || !pages.iter().all(|p| table.pages.get(p).is_some_and(|s| Arc::ptr_eq(&s.section, &section)))
    {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 4 {
            tracing::warn!(
                at = format_args!("{base:#x}"),
                pages = pages.len(),
                section_pages = section.pages,
                reservation = bytes / PAGE,
                "renderer port 1: pages mapped into the 32-bit heap are not of one section as big as it: left where they are"
            );
        }
        return;
    }
    let fresh = |index: usize| {
        section.committed[index / 64].load(Ordering::Acquire) >> (index % 64) & 1 == 0
            && !section.is_private(index)
            && !section.has_section_data(index)
    };
    // Which number has which slice of the section.
    let mut owner: HashMap<usize, usize> = table
        .pages
        .iter()
        .filter(|(_, s)| Arc::ptr_eq(&s.section, &section))
        .map(|(&number, s)| (s.index, number))
        .collect();
    let mut moved = 0u64;
    for (i, number) in pages.iter().enumerate() {
        let want = (base - first) / PAGE + i;
        let Some(have) = table.pages.get(number).map(|s| s.index) else {
            continue;
        };
        if have == want {
            continue;
        }
        if !fresh(have) || !fresh(want) {
            ARRANGED[1].fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if let Some(other) = owner.get(&want).copied()
            && let Some(slice) = table.pages.get_mut(&other)
        {
            slice.index = have;
            owner.insert(have, other);
        }
        if let Some(slice) = table.pages.get_mut(number) {
            slice.index = want;
        }
        owner.insert(want, *number);
        moved += 1;
    }
    if moved > 0 {
        let all = ARRANGED[0].fetch_add(moved, Ordering::Relaxed) + moved;
        tracing::info!(
            at = format_args!("{base:#x}"),
            pages = pages.len(),
            moved,
            all,
            not_fresh = ARRANGED[1].load(Ordering::Relaxed),
            "renderer port 1: the title's 32-bit graphics pages given their section's slices in address order"
        );
    }
}

/// Maps `n` pages at `address`, in place of what is mapped there; null
/// `pages` unmaps. Returns `address`, or null if a page or the host fails.
pub extern "system" fn XMemMapPhysicalPages(
    address: *mut c_void,
    n: usize,
    pages: *const usize,
) -> *mut c_void {
    let base = address as usize;
    // Read before any lock is taken: a fault in title memory may wait for
    // the mapping call that holds them.
    // SAFETY: the title passes `n` page numbers, or null.
    let pages = (!pages.is_null()).then(|| unsafe { std::slice::from_raw_parts(pages, n) }.to_vec());
    if victory_gpu::um::enabled() {
        let mut costed = Costed::begin(Some(n));
        let _called = victory_gpu::timeline::span("the title's XMemMapPhysicalPages");
        let _busy = Busy::begin();
        let mut physical = physical();
        if let Some(costed) = &mut costed {
            costed.waited = costed.started.elapsed().as_nanos() as u64;
        }
        let _changing = victory_gpu::title_memory_remapping();
        if !base.is_multiple_of(PAGE) || n == 0 {
            if n == 0 {
                return address;
            }
            tracing::warn!(
                address = format_args!("{base:#x}"),
                n,
                "XMemMapPhysicalPages: not whole pages"
            );
            return std::ptr::null_mut();
        }
        let ops = match &pages {
            Some(numbers) => {
                let table = page_table();
                let ops = numbers
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        table
                            .pages
                            .get(p)
                            .cloned()
                            .map(|s| UmOp::new(base + i * PAGE, Some(s)))
                    })
                    .collect::<Option<Vec<_>>>();
                let Some(ops) = ops else {
                    tracing::warn!("XMemMapPhysicalPages: unknown page");
                    return std::ptr::null_mut();
                };
                ops
            }
            None => (0..n).map(|i| UmOp::new(base + i * PAGE, None)).collect(),
        };
        return if bind::apply(&mut physical, ops) {
            address
        } else {
            std::ptr::null_mut()
        };
    }
    if (port_on() || port_private_on())
        && let Some(pages) = &pages
    {
        arrange(base, pages);
    }
    let mut costed = Costed::begin(Some(n));
    let _called = victory_gpu::timeline::span("the title's XMemMapPhysicalPages");
    let _busy = Busy::begin();
    let Some(pages) = pages else {
        let mut physical = physical();
        if let Some(costed) = &mut costed {
            costed.waited = costed.started.elapsed().as_nanos() as u64;
        }
        let has_any = n > 0
            && (physical.views.range(..=base).next_back().is_some_and(|(&b, (sz, _))| b + sz > base)
                || physical.views.range(base..base + n * PAGE).next().is_some());
        if has_any {
            let _changing = victory_gpu::title_memory_remapping();
            unmap(&mut physical, base, n * PAGE);
        }
        return address;
    };
    let slices: Vec<Option<Slice>> = {
        let table = page_table();
        pages.iter().map(|page| table.pages.get(page).cloned()).collect()
    };
    let mut valid_slices: Vec<Slice> = Vec::with_capacity(n);
    for (idx, s) in slices.into_iter().enumerate() {
        let Some(s) = s else {
            tracing::warn!(page = pages[idx], "XMemMapPhysicalPages: unknown page");
            return std::ptr::null_mut();
        };
        valid_slices.push(s);
    }
    let mut physical = physical();
    if let Some(costed) = &mut costed {
        costed.waited = costed.started.elapsed().as_nanos() as u64;
    }
    if valid_slices.iter().enumerate().all(|(i, s)| physical.already_mapped(base + i * PAGE, Some(s))) {
        return address;
    }
    // Until the pages are mapped again: `unmap` takes whole views away and
    // maps what stays of them again, and a mapped view is a reservation
    // until it is committed. A read of title memory in place must not fall
    // into that gap (`victory_gpu::title_memory_remapping`).
    let _changing = victory_gpu::title_memory_remapping();
    let mut i = 0;
    while i < n {
        if physical.already_mapped(base + i * PAGE, Some(&valid_slices[i])) {
            i += 1;
            continue;
        }
        let first = &valid_slices[i];
        // One view per run of consecutive slices of one section not already mapped there.
        let run = 1 + valid_slices[i + 1..]
            .iter()
            .zip(1..)
            .take_while(|&(slice, k)| {
                Arc::ptr_eq(&slice.section, &first.section)
                    && slice.index == first.index + k
                    && !physical.already_mapped(base + (i + k) * PAGE, Some(slice))
            })
            .count();
        unmap(&mut physical, base + i * PAGE, run * PAGE);
        if !map_coalesced(&mut physical, base + i * PAGE, run * PAGE, first.clone(), PlaceholderState::NeedsSplit) {
            return std::ptr::null_mut();
        }
        i += run;
    }
    address
}

/// One page at each address; null `pages`, or a page number 0, unmaps
/// (the title passes 0 for addresses to clear).
pub extern "system" fn XMemMapPhysicalPagesScatter(
    addresses: *const *mut c_void,
    n: usize,
    pages: *const usize,
) -> BOOL {
    if addresses.is_null() {
        return 0;
    }
    lift_thread();
    if victory_gpu::um::enabled() && n > 1 {
        let wanted: Vec<(usize, usize)> = (0..n)
            // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
            .map(|i| unsafe {
                (
                    *addresses.add(i) as usize,
                    if pages.is_null() { 0 } else { *pages.add(i) },
                )
            })
            .collect();
        if wanted.iter().all(|(at, _)| at.is_multiple_of(PAGE)) {
            let mut i = 0;
            while i < n {
                let (base, page) = wanted[i];
                let mut j = i + 1;
                while j < n
                    && j - i < GROUP
                    && wanted[j].0 == base + (j - i) * PAGE
                    && (wanted[j].1 == 0) == (page == 0)
                {
                    j += 1;
                }
                let numbers =
                    (page != 0).then(|| wanted[i..j].iter().map(|v| v.1).collect::<Vec<_>>());
                if XMemMapPhysicalPages(
                    base as *mut _,
                    j - i,
                    numbers.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                )
                .is_null()
                {
                    return 0;
                }
                i = j;
            }
            return 1;
        }
    }
    if side_by_side() > 1 && n > 1 {
        // Read before any lock is taken, as in `XMemMapPhysicalPages`.
        let wanted: Vec<(usize, usize)> = (0..n)
            // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
            .map(|i| unsafe { (*addresses.add(i) as usize, if pages.is_null() { 0 } else { *pages.add(i) }) })
            .collect();
        if wanted.iter().all(|w| w.0 % PAGE == 0) {
            return scatter(&wanted).into();
        }
    }
    for i in 0..n {
        // SAFETY: the title passes `n` addresses and, unless null, `n` pages.
        let (address, page) = unsafe {
            (
                *addresses.add(i),
                if pages.is_null() || *pages.add(i) == 0 {
                    std::ptr::null()
                } else {
                    pages.add(i)
                },
            )
        };
        if XMemMapPhysicalPages(address, 1, page).is_null() {
            return 0;
        }
    }
    1
}

/// Maps the physical pages shown at `[from, from + len)` at `to` as well,
/// in place of what `to` shows; `from` 0 unmaps. The GPU's page-mapping
/// copies (`victory_gpu`, queue `CopyPageMappingsBatchX`):
/// the title maps pages into a pool view, then has the GPU map them into its tiled
/// heap. Coalesces contiguous runs; false if a source page is not mapped physical memory.
pub fn map_alias(to: u64, from: u64, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    map_aliases(&[(to, from, len)])
}

/// [`map_alias`] of many ranges, in order.
pub fn map_aliases(ranges: &[(u64, u64, u64)]) -> bool {
    let _costed = Costed::begin(None);
    lift_thread();
    if ranges.is_empty() {
        return true;
    }
    for &(to, from, len) in ranges {
        if !(to as usize).is_multiple_of(PAGE)
            || !(from as usize).is_multiple_of(PAGE)
            || !(len as usize).is_multiple_of(PAGE)
        {
            return false;
        }
    }
    if victory_gpu::um::enabled() {
        let mut ok = true;
        let planned: Vec<(usize, Option<Slice>)> = {
            let physical = physical();
            let mut given: HashMap<usize, Option<Slice>> = HashMap::new();
            let mut list = Vec::new();
            for &(to, from, len) in ranges {
                let (to, from, len) = (to as usize, from as usize, len as usize);
                for k in (0..len).step_by(PAGE) {
                    let dst = to + k;
                    let src = (from != 0).then_some(from + k);
                    let slice = src.and_then(|src| match given.get(&src) {
                        Some(slice) => slice.clone(),
                        None => physical.um_views.get(&src).cloned(),
                    });
                    ok &= src.is_none() || slice.is_some();
                    given.insert(dst, slice.clone());
                    list.push((dst, slice));
                }
            }
            list
        };
        let mut at = 0;
        while at < planned.len() {
            let mut physical = physical();
            let mut ops: Vec<UmOp> = Vec::new();
            let mut touched = std::collections::HashSet::new();
            for (to, slice) in &planned[at..] {
                if ops.len() == GROUP || !touched.insert(*to) {
                    break;
                }
                ops.push(UmOp::new(*to, slice.clone()));
                at += 1;
            }
            let _changing = victory_gpu::title_memory_remapping();
            ok &= bind::apply(&mut physical, ops);
        }
        return ok;
    }
    let mut ok = true;
    let todo: BTreeMap<usize, Option<Slice>> = {
        let physical = physical();
        let mut staged: BTreeMap<usize, Option<Slice>> = BTreeMap::new();
        for &(to, from, len) in ranges {
            let (to, from, len) = (to as usize, from as usize, len as usize);
            for k in (0..len).step_by(PAGE) {
                let dst = to + k;
                let slice = if from == 0 {
                    None
                } else {
                    let src = from + k;
                    let resolved = match staged.get(&src) {
                        Some(entry) => entry.clone(),
                        None => physical.slice_at(src),
                    };
                    if resolved.is_none() {
                        ok = false;
                    }
                    resolved
                };
                staged.insert(dst, slice);
            }
        }
        staged.into_iter().filter(|(at, slice)| !physical.already_mapped(*at, slice.as_ref())).collect()
    };
    ok &= apply_changes(todo, false);
    ok
}

enum BulkAction {
    Unmap(usize, usize),
    Run(usize, usize, Slice),
}

/// Applies a deduplicated map of `(address, target_slice_or_unmap)` by
/// coalescing contiguous unmaps and contiguous slice runs, and running remaining
/// scattered 1-page ops in [`GROUP`] batches across worker threads.
fn apply_changes(mut todo: BTreeMap<usize, Option<Slice>>, count_pages: bool) -> bool {
    {
        let physical = physical();
        todo.retain(|&at, want| !physical.already_mapped(at, want.as_ref()));
    }
    if todo.is_empty() {
        return true;
    }
    let entries: Vec<(usize, Option<Slice>)> = todo.into_iter().collect();
    let mut bulk: Vec<BulkAction> = Vec::new();
    let mut singles: Vec<Op> = Vec::new();
    {
        let phys = physical();
        let mut i = 0;
        while i < entries.len() {
            let (start, ref first) = entries[i];
            match first {
                None => {
                    let mut run = 1;
                    while i + run < entries.len()
                        && entries[i + run].0 == start + run * PAGE
                        && entries[i + run].1.is_none()
                    {
                        run += 1;
                    }
                    bulk.push(BulkAction::Unmap(start, run * PAGE));
                    i += run;
                }
                Some(first_slice) => {
                    let mut run = 1;
                    while i + run < entries.len() && entries[i + run].0 == start + run * PAGE {
                        if let Some(next_slice) = &entries[i + run].1
                            && Arc::ptr_eq(&first_slice.section, &next_slice.section)
                            && next_slice.index == first_slice.index + run
                        {
                            run += 1;
                        } else {
                            break;
                        }
                    }
                    if run >= 2 || has_coalesce_neighbor(&phys, start, first_slice) {
                        bulk.push(BulkAction::Run(start, run * PAGE, first_slice.clone()));
                    } else {
                        singles.push(Op::new(start, Some(first_slice.clone())));
                    }
                    i += run;
                }
            }
        }
    }
    let mut ok = true;
    for chunk in bulk.chunks(GROUP) {
        let _busy = Busy::begin();
        let mut costed = Costed::begin(count_pages.then_some(chunk.len()));
        let mut physical = physical();
        if let Some(costed) = &mut costed {
            costed.waited = costed.started.elapsed().as_nanos() as u64;
        }
        let _changing = victory_gpu::title_memory_remapping();
        for action in chunk {
            match action {
                BulkAction::Unmap(start, len) => unmap(&mut physical, *start, *len),
                BulkAction::Run(start, len, first) => {
                    unmap(&mut physical, *start, *len);
                    ok &= map_coalesced(&mut physical, *start, *len, first.clone(), PlaceholderState::NeedsSplit);
                }
            }
        }
    }
    let mut ops_iter = singles.into_iter();
    loop {
        let batch: Vec<Op> = ops_iter.by_ref().take(GROUP).collect();
        if batch.is_empty() {
            break;
        }
        let _busy = Busy::begin();
        let mut costed = Costed::begin(count_pages.then_some(batch.len()));
        let mut physical = physical();
        if let Some(costed) = &mut costed {
            costed.waited = costed.started.elapsed().as_nanos() as u64;
        }
        let _changing = victory_gpu::title_memory_remapping();
        ok &= change(&mut physical, batch);
    }
    ok
}

/// Maps (page number not 0) or unmaps each address; false if a page is not
/// the title's or the host refuses one.
fn scatter(wanted: &[(usize, usize)]) -> bool {
    let mut ok = true;
    let todo: BTreeMap<usize, Option<Slice>> = {
        let table = page_table();
        let mut dedup: BTreeMap<usize, Option<Slice>> = BTreeMap::new();
        for &(to, page) in wanted {
            let slice = (page != 0).then(|| table.pages.get(&page).cloned()).flatten();
            if page != 0 && slice.is_none() {
                tracing::warn!(page, "XMemMapPhysicalPagesScatter: unknown page");
                ok = false;
            }
            dedup.insert(to, slice);
        }
        dedup
    };
    ok &= apply_changes(todo, true);
    ok
}

/// Pages changed under the locks at once.
const GROUP: usize = 64;

/// How many threads map a group of pages side by side (`VICTORY_MAP_THREADS`;
/// 8 unless set; 1: the caller alone, a page after the other; `auto`: 1 while
/// mapping takes little of the time, [`WIDE`] while the title streams as fast
/// as its pages are mapped, [`Busy`]).
///
/// shortcut: `auto` is not the default. The intro's diner was there in time
/// with it (one run, textures-d3), but in the dorm, where each call takes 0.3
/// ms of something that only one at a time gets (until a step of the mission,
/// after which it takes 0.01), 16 threads map no more pages than one, and the
/// groups hold the mapping lock: 260 ms a frame against 125 (textures-d4, -d2).
///
/// Mapping and unmapping a view wait for a lock that every protection change
/// of a view takes too, and our guards make 100,000 of those a second, from
/// many threads, in the world: 0.2 to 4 ms a page. One thread stands in that
/// queue once at a time. In a bench (60,000 views, five threads changing
/// protections) one thread mapped 1,500 pages a second, eight 30,000.
fn side_by_side() -> usize {
    // Diagnostics: 1 and 8 by turns.
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some(on) = victory_gpu::switched("VICTORY_MAP_THREADS") {
        return if on { 8 } else { 1 };
    }
    match asked_threads() {
        Some(n) => n,
        None if BUSY.2.load(Ordering::Relaxed) => WIDE,
        None => 1,
    }
}

/// Threads while the title streams fast: they stand in the host's queue side
/// by side, each for a millisecond or two a page in the world's first seconds.
const WIDE: usize = 16;

/// `VICTORY_MAP_THREADS` as a number; `None`: by how much there is to map.
fn asked_threads() -> Option<usize> {
    static ASKED: LazyLock<Option<usize>> = LazyLock::new(|| {
        let default = if on_wine() { 1 } else { 8 };
        match std::env::var("VICTORY_MAP_THREADS") {
            Ok(v) if v.trim() == "auto" => None,
            v => Some(v.ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default).clamp(1, 32)),
        }
    });
    *ASKED
}

/// Of the window under way: when it began, the nanoseconds spent mapping in
/// it; and whether the last one was busy.
static BUSY: (Mutex<Option<std::time::Instant>>, AtomicU64, std::sync::atomic::AtomicBool) =
    (Mutex::new(None), AtomicU64::new(0), std::sync::atomic::AtomicBool::new(false));

/// Counts the time a mapping call of the title's takes, as long as it lives.
/// More than a quarter of a window, and the calls are what loading waits for
/// (one thread of the title's makes them); less than a twentieth, they are
/// not any more.
struct Busy(std::time::Instant);

impl Busy {
    fn begin() -> Busy {
        Busy(std::time::Instant::now())
    }
}

/// Whether mapping is busy after a window of `window` with `spent` in it.
fn busy_after(was: bool, spent: std::time::Duration, window: std::time::Duration) -> bool {
    spent * if was { 20 } else { 4 } > window
}

impl Drop for Busy {
    fn drop(&mut self) {
        const WINDOW: std::time::Duration = std::time::Duration::from_millis(250);
        let now = std::time::Instant::now();
        let all = BUSY.1.fetch_add((now - self.0).as_nanos() as u64, Ordering::Relaxed) + (now - self.0).as_nanos() as u64;
        let mut began = BUSY.0.lock().unwrap_or_else(|e| e.into_inner());
        let window = now - *began.get_or_insert(self.0);
        if window < WINDOW {
            return;
        }
        *began = Some(now);
        BUSY.1.store(0, Ordering::Relaxed);
        let was = BUSY.2.load(Ordering::Relaxed);
        let is = busy_after(was, std::time::Duration::from_nanos(all), window);
        if was != is {
            BUSY.2.store(is, Ordering::Relaxed);
            static SAID: AtomicU64 = AtomicU64::new(0);
            if asked_threads().is_none() && SAID.fetch_add(1, Ordering::Relaxed) < 200 {
                tracing::info!(
                    "title pages are mapped by {} (VICTORY_MAP_THREADS): {:.0} ms of the last {:.0} ms went into mapping calls",
                    if is { "several threads" } else { "the caller alone" },
                    all as f64 / 1e6,
                    window.as_secs_f64() * 1e3
                );
            }
        }
    }
}

/// A page of address space to unmap and, with a slice, map anew.
struct Op {
    at: usize,
    slice: Option<Slice>,
    /// A view of this page alone is there, to be unmapped.
    had: bool,
    /// If the view being replaced at `at` was privately backed, how it was allocated.
    had_private: Option<PrivateKind>,
    /// Map the new page as an un-aliased private allocation on Wine.
    use_private: Option<PrivateKind>,
    /// Copy non-zero section contents into the new private page after allocation.
    copy_from_section: bool,
    /// The placeholder is the page's own (or will be, after the unmapping).
    own: bool,
}

impl Op {
    fn new(at: usize, slice: Option<Slice>) -> Op {
        Op {
            at,
            slice,
            had: false,
            had_private: None,
            use_private: None,
            copy_from_section: false,
            own: false,
        }
    }

    /// The system calls; whether the host did as asked.
    fn run(&self) -> bool {
        if self.had {
            let gone = if let Some(kind) = self.had_private {
                i32::from(private_unmap_sys(self.at, PAGE, kind))
            } else {
                // SAFETY: a view we mapped; it becomes a placeholder again.
                counted(Call::Unmap, || unsafe {
                    UnmapViewOfFile2(
                        GetCurrentProcess(),
                        MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at as *mut c_void },
                        MEM_PRESERVE_PLACEHOLDER,
                    )
                })
            };
            if gone == 0 {
                return false;
            }
        }
        let Some(slice) = &self.slice else {
            return true;
        };
        if let Some(kind) = self.use_private {
            let state = if self.own { PlaceholderState::KnownWhole } else { PlaceholderState::NeedsSplit };
            show_private_range(self.at, PAGE, state, kind)
                && (!self.copy_from_section || copy_section_page_to(self.at, slice))
        } else {
            show(self.at, PAGE, slice, self.own)
        }
    }
}

/// Whether [`change`] passes over pages already mapped to the exact same
/// section and page index (`VICTORY_MAP_SAME=0`: remap them anyway).
fn map_same_skip() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MAP_SAME").is_none_or(|v| v != "0"))
}

/// Pages passed over by [`change`] since the start ([`map_same_skip`]).
pub(crate) static MAP_SAME: AtomicU64 = AtomicU64::new(0);

/// Does `ops`, each of another page, side by side: first what is noted of
/// the pages goes, then the system calls, then what is there now is noted.
/// With [`PHYSICAL`] and the change of mapping (`title_memory_remapping`)
/// held.
fn change(physical: &mut Physical, mut ops: Vec<Op>) -> bool {
    if map_same_skip() {
        let before = ops.len();
        ops.retain(|op| {
            let Some(want) = &op.slice else { return true };
            !matches!(
                physical.views.get(&op.at),
                Some((PAGE, have)) if Arc::ptr_eq(&have.section, &want.section) && have.index == want.index
            )
        });
        MAP_SAME.fetch_add((before - ops.len()) as u64, Ordering::Relaxed);
        if ops.is_empty() {
            return true;
        }
    }
    let mut slice_counts: HashMap<(usize, usize), usize> = HashMap::new();
    for op in &ops {
        if let Some(slice) = &op.slice {
            *slice_counts
                .entry((Arc::as_ptr(&slice.section) as usize, slice.index))
                .or_default() += 1;
        }
    }
    for op in &mut ops {
        let there = physical
            .views
            .range(..=op.at)
            .next_back()
            .filter(|(base, view)| op.at < **base + view.0)
            .map(|(base, view)| (*base, view.0));
        match there {
            Some((base, PAGE)) if base == op.at => {
                if let Some((size, slice)) = physical.views.remove(&op.at) {
                    shown_mut().forget(op.at, size, &slice);
                    if let Some(kind) = physical.privates.remove(&op.at) {
                        victory_gpu::title_memory_unmapping(op.at, PAGE);
                        save_private_to_section(op.at, PAGE, &slice);
                        slice.section.set_private(slice.index, false);
                        op.had_private = Some(kind);
                    } else {
                        victory_gpu::title_memory_unmapping(op.at, PAGE);
                    }
                } else {
                    victory_gpu::title_memory_unmapping(op.at, PAGE);
                }
                physical.holes.remove(&op.at);
                (op.had, op.own) = (true, lean());
            }
            // Part of a larger view.
            Some(_) => {
                unmap(physical, op.at, PAGE);
            }
            None => {}
        }
        if op.had {
            continue;
        }
        op.own = physical.holes.remove(&op.at) == Some(PAGE) && lean();
        if op.slice.is_some() && !op.own {
            // Cut out of a larger placeholder here, not side by side: a
            // thread that maps a piece while others cut the same one can
            // fail.
            split(op.at, PAGE);
            op.own = true;
        }
    }
    for op in &mut ops {
        let Some(slice) = &op.slice else {
            continue;
        };
        let multi_in_batch = slice_counts
            .get(&(Arc::as_ptr(&slice.section) as usize, slice.index))
            .is_some_and(|&n| n > 1);
        if slice.section.is_private(slice.index) {
            for va in shown_vas(slice) {
                promote_private_at(physical, va);
            }
        }
        let active_write = slice.section.active_writes.load(Ordering::Acquire) > 0;
        let private_kind = if port_private_on() && low_reservation_for(op.at, PAGE).is_some() {
            Some(PrivateKind::WriteWatch)
        } else if private_enabled() {
            Some(PrivateKind::Placeholder)
        } else {
            None
        };
        if let Some(kind) = private_kind
            && !multi_in_batch
            && !active_write
            && !has_shown(slice)
        {
            op.use_private = Some(kind);
            op.copy_from_section = slice.section.has_section_data(slice.index);
        } else {
            slice.section.mark_section_data(slice.index);
        }
    }
    let done = pool::all(ops);
    let mut ok = true;
    for (op, done) in done {
        match op.slice {
            Some(slice) if done => {
                // As in `map`.
                if let Some(kind) = op.use_private {
                    slice.section.set_private(slice.index, true);
                    physical.privates.insert(op.at, kind);
                    if kind == PrivateKind::WriteWatch {
                        victory_gpu::title_memory_placeholder(op.at, PAGE, false);
                        victory_gpu::title_memory_allocated(op.at, PAGE);
                    }
                    shown_mut().note(op.at, PAGE, &slice);
                    victory_gpu::title_memory_remapped(op.at, PAGE);
                    victory_gpu::title_memory_view(op.at, PAGE, PRIVATE_SECTION, 0);
                } else {
                    shown_mut().note(op.at, PAGE, &slice);
                    victory_gpu::title_memory_remapped(op.at, PAGE);
                    victory_gpu::title_memory_view(op.at, PAGE, slice.section.handle as usize, (slice.index * PAGE) as u64);
                }
                physical.views.insert(op.at, (PAGE, slice));
            }
            None if op.had && done => {
                physical.holes.insert(op.at, PAGE);
            }
            _ => ok &= done,
        }
    }
    ok
}

/// The threads that do the system calls of [`change`].
mod pool {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};

    use super::{Op, side_by_side};

    struct Batch {
        ops: Vec<(Op, AtomicBool)>,
        next: AtomicUsize,
        /// Ops not done yet.
        left: AtomicUsize,
        over: (Mutex<bool>, Condvar),
    }

    impl Batch {
        /// Does ops until none is left to begin.
        fn work(&self) {
            loop {
                let i = self.next.fetch_add(1, Ordering::Relaxed);
                let Some((op, done)) = self.ops.get(i) else {
                    return;
                };
                done.store(op.run(), Ordering::Release);
                if self.left.fetch_sub(1, Ordering::AcqRel) == 1 {
                    *self.over.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    self.over.1.notify_all();
                }
            }
        }
    }

    struct Pool {
        batches: Mutex<VecDeque<Arc<Batch>>>,
        more: Condvar,
    }

    fn pool() -> &'static Pool {
        static POOL: OnceLock<Pool> = OnceLock::new();
        static STARTED: std::sync::Once = std::sync::Once::new();
        let pool = POOL.get_or_init(|| Pool { batches: Mutex::default(), more: Condvar::new() });
        STARTED.call_once(|| {
            let started = (1..super::asked_threads().unwrap_or(super::WIDE).max(side_by_side()))
                .filter(|i| std::thread::Builder::new().name(format!("mapping {i}")).spawn(|| serve(pool)).is_ok())
                .count();
            tracing::info!(started, "threads that map pages side by side (VICTORY_MAP_THREADS=1: none)");
        });
        pool
    }

    fn serve(pool: &Pool) {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        // SAFETY: a plain call on our own thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        let mut batches = pool.batches.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let Some(batch) = batches.front().cloned() else {
                batches = pool.more.wait(batches).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            if batch.next.load(Ordering::Relaxed) >= batch.ops.len() {
                // All begun: nobody needs to see it any more.
                if batches.front().is_some_and(|b| Arc::ptr_eq(b, &batch)) {
                    batches.pop_front();
                }
                continue;
            }
            drop(batches);
            batch.work();
            batches = pool.batches.lock().unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Runs `ops`; each with whether the host did it.
    pub(super) fn all(ops: Vec<Op>) -> Vec<(Op, bool)> {
        // Waking the others takes longer than a few quick calls.
        if ops.len() < 3 {
            return ops
                .into_iter()
                .map(|op| {
                    let done = op.run();
                    (op, done)
                })
                .collect();
        }
        let n = ops.len();
        let batch = Arc::new(Batch {
            ops: ops.into_iter().map(|op| (op, AtomicBool::new(false))).collect(),
            next: AtomicUsize::new(0),
            left: AtomicUsize::new(n),
            over: Default::default(),
        });
        let pool = pool();
        pool.batches.lock().unwrap_or_else(|e| e.into_inner()).push_back(batch.clone());
        if n > side_by_side() {
            pool.more.notify_all();
        } else {
            (1..n).for_each(|_| pool.more.notify_one());
        }
        batch.work();
        let mut over = batch.over.0.lock().unwrap_or_else(|e| e.into_inner());
        while !*over {
            over = batch.over.1.wait(over).unwrap_or_else(|e| e.into_inner());
        }
        drop(over);
        // No worker changes it any more (one may still hold it for a moment).
        batch
            .ops
            .iter()
            .map(|(op, done)| {
                let op = Op {
                    at: op.at,
                    slice: op.slice.clone(),
                    had: op.had,
                    had_private: op.had_private,
                    use_private: op.use_private,
                    copy_from_section: op.copy_from_section,
                    own: op.own,
                };
                (op, done.load(Ordering::Acquire))
            })
            .collect()
    }
}

/// Maximum contiguous view length built by merging adjacent views across calls.
const COALESCE_CAP: usize = 256 * PAGE;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlaceholderState {
    KnownWhole,
    NeedsSplit,
    NeedsCoalesce,
}

fn can_merge_left(p_base: usize, p_len: usize, p_slice: &Slice, base: usize, len: usize, slice: &Slice) -> bool {
    p_base + p_len == base
        && Arc::ptr_eq(&p_slice.section, &slice.section)
        && p_slice.index + p_len / PAGE == slice.index
        && p_len + len <= COALESCE_CAP
}

fn can_merge_right(n_base: usize, n_len: usize, n_slice: &Slice, base: usize, len: usize, slice: &Slice) -> bool {
    base + len == n_base
        && Arc::ptr_eq(&slice.section, &n_slice.section)
        && slice.index + len / PAGE == n_slice.index
        && len + n_len <= COALESCE_CAP
}

fn has_coalesce_neighbor(physical: &Physical, start: usize, slice: &Slice) -> bool {
    physical
        .views
        .range(..start)
        .next_back()
        .is_some_and(|(&pb, &(pl, ref ps))| can_merge_left(pb, pl, ps, start, PAGE, slice))
        || physical
            .views
            .range(start + PAGE..)
            .next()
            .is_some_and(|(&nb, &(nl, ref ns))| can_merge_right(nb, nl, ns, start, PAGE, slice))
}

fn shown_vas(slice: &Slice) -> Vec<usize> {
    SHOWN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .at(slice)
        .into_iter()
        .map(|(at, _)| at)
        .collect()
}

fn has_shown(slice: &Slice) -> bool {
    !SHOWN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .at(slice)
        .is_empty()
}

fn range_has_shown(slice: &Slice, pages: usize) -> bool {
    SHOWN
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .has_any(slice, pages)
}

fn private_unmap_sys(at: usize, len: usize, kind: PrivateKind) -> bool {
    match kind {
        PrivateKind::Placeholder => {
            // SAFETY: `[at, at + len)` is an active private placeholder replacement.
            counted(Call::Unmap, || unsafe {
                VirtualFree(at as *mut c_void, len, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER)
            }) != 0
        }
        PrivateKind::WriteWatch => {
            // SAFETY: `[at, at + len)` is an active `VirtualAlloc(..., MEM_WRITE_WATCH)`
            // replacement inside a placeholder reservation; release it and restore
            // the exact placeholder so future `MapViewOfFile3` / mappings succeed.
            let freed = counted(Call::Unmap, || unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) }) != 0;
            if !freed {
                return false;
            }
            let ph = unsafe {
                VirtualAlloc2(
                    GetCurrentProcess(),
                    at as *const c_void,
                    len,
                    MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                    PAGE_NOACCESS,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ph as usize == at {
                victory_gpu::title_memory_placeholder(at, len, true);
                true
            } else {
                tracing::warn!(
                    address = format_args!("{at:#x}"),
                    len,
                    error = %std::io::Error::last_os_error(),
                    "failed to restore placeholder after releasing private write-watch view"
                );
                false
            }
        }
    }
}

fn is_exact_placeholder(base: usize, len: usize) -> bool {
    // SAFETY: plain query into our own process.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let n = unsafe { VirtualQueryEx(GetCurrentProcess(), base as *const c_void, &mut info, size_of_val(&info)) };
    n != 0 && info.BaseAddress as usize == base && info.State == MEM_RESERVE && info.RegionSize == len
}

fn prepare_exact_placeholder(base: usize, len: usize, state: PlaceholderState) -> bool {
    const MEM_COALESCE_PLACEHOLDERS: u32 = 1;
    if is_exact_placeholder(base, len) {
        return true;
    }
    match state {
        PlaceholderState::KnownWhole => {}
        PlaceholderState::NeedsSplit => split(base, len),
        PlaceholderState::NeedsCoalesce if len > PAGE => {
            counted(Call::Split, || unsafe {
                VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
            });
        }
        PlaceholderState::NeedsCoalesce => {}
    }
    if is_exact_placeholder(base, len) {
        return true;
    }
    split(base, len);
    if is_exact_placeholder(base, len) {
        return true;
    }
    if len > PAGE {
        counted(Call::Split, || unsafe {
            VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
        });
        if is_exact_placeholder(base, len) {
            return true;
        }
        for k in (0..len).step_by(PAGE) {
            split(base + k, PAGE);
        }
        counted(Call::Split, || unsafe {
            VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
        });
        if is_exact_placeholder(base, len) {
            return true;
        }
    }
    false
}

fn show_private_range(base: usize, len: usize, state: PlaceholderState, kind: PrivateKind) -> bool {
    const MEM_COALESCE_PLACEHOLDERS: u32 = 1;
    match kind {
        PrivateKind::Placeholder => {
            let alloc = || {
                // SAFETY: `[base, base + len)` is a placeholder of `len` bytes.
                counted(Call::Map, || unsafe {
                    VirtualAlloc2(
                        GetCurrentProcess(),
                        base as *const c_void,
                        len,
                        MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER,
                        PAGE_READWRITE,
                        std::ptr::null_mut(),
                        0,
                    )
                })
            };
            let mut view = match state {
                PlaceholderState::KnownWhole => alloc(),
                PlaceholderState::NeedsSplit => {
                    split(base, len);
                    alloc()
                }
                PlaceholderState::NeedsCoalesce if len > PAGE => {
                    counted(Call::Split, || unsafe {
                        VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
                    });
                    alloc()
                }
                PlaceholderState::NeedsCoalesce => alloc(),
            };
            if view as usize != base && state == PlaceholderState::NeedsCoalesce {
                split(base, len);
                view = alloc();
            }
            if view as usize != base && len > PAGE {
                if state != PlaceholderState::NeedsCoalesce {
                    counted(Call::Split, || unsafe {
                        VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
                    });
                    view = alloc();
                }
                if view as usize != base {
                    for k in (0..len).step_by(PAGE) {
                        split(base + k, PAGE);
                    }
                    counted(Call::Split, || unsafe {
                        VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
                    });
                    view = alloc();
                }
            }
            view as usize == base
        }
        PrivateKind::WriteWatch => {
            if !prepare_exact_placeholder(base, len, state) {
                return false;
            }
            // SAFETY: `[base, base + len)` was just verified to be one exact free
            // placeholder view; releasing it frees only `[base, base + len)` and
            // `VirtualAlloc` immediately claims the exact same address with
            // `MEM_WRITE_WATCH` (registering in Wine's `ww_ranges` so both
            // `GetWriteWatch` and `OpenExistingHeapFromAddress1` succeed).
            if counted(Call::Unmap, || unsafe { VirtualFree(base as *mut c_void, 0, MEM_RELEASE) }) == 0 {
                return false;
            }
            let view = counted(Call::Map, || unsafe {
                VirtualAlloc(
                    base as *const c_void,
                    len,
                    MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH,
                    PAGE_READWRITE,
                )
            });
            if view as usize == base {
                return true;
            }
            tracing::warn!(
                address = format_args!("{base:#x}"),
                len,
                error = %std::io::Error::last_os_error(),
                "VirtualAlloc(MEM_WRITE_WATCH) at 32-bit placeholder failed; restoring placeholder"
            );
            // Restore placeholder so caller can fall back cleanly to `MapViewOfFile3`.
            unsafe {
                VirtualAlloc2(
                    GetCurrentProcess(),
                    base as *const c_void,
                    len,
                    MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                    PAGE_NOACCESS,
                    std::ptr::null_mut(),
                    0,
                );
            }
            false
        }
    }
}

fn copy_section_page_to(at: usize, slice: &Slice) -> bool {
    if let Some(src) = slice.section.window(slice.index, 1) {
        // SAFETY: `src..src+PAGE` is committed section memory and `at..at+PAGE` is writable private memory.
        unsafe { std::ptr::copy_nonoverlapping(src as *const u8, at as *mut u8, PAGE) };
        true
    } else if let Some(mut view) = View::map(slice, 1) {
        // SAFETY: `at..at+PAGE` is writable private memory of `PAGE` bytes.
        unsafe { std::ptr::copy_nonoverlapping(view.bytes().as_ptr(), at as *mut u8, PAGE) };
        true
    } else {
        tracing::warn!(at = format_args!("{at:#x}"), "failed to seed private page from section");
        false
    }
}

fn copy_section_range_to(base: usize, len: usize, slice: &Slice) -> bool {
    for k in 0..len / PAGE {
        let idx = slice.index + k;
        if slice.section.has_section_data(idx) {
            let page_slice = Slice {
                section: slice.section.clone(),
                index: idx,
            };
            if !copy_section_page_to(base + k * PAGE, &page_slice) {
                return false;
            }
        }
    }
    true
}

fn private_enabled() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        on_wine() && std::env::var_os("VICTORY_XMEM_PRIVATE").is_some_and(|v| v == "1")
    });
    *ON
}

/// Flushes non-zero private pages in `[base, base + len)` back to `slice.section`.
/// Caller must invoke `victory_gpu::title_memory_unmapping(base, len)` beforehand
/// so in-place port heaps, views, watch guards, and GPU readers are torn down.
fn save_private_to_section(base: usize, len: usize, slice: &Slice) {
    for k in 0..len / PAGE {
        let at = base + k * PAGE;
        let idx = slice.index + k;
        // SAFETY: `at..at+PAGE` is readable private memory owned by `physical` lock; GPU readers drained above.
        let non_zero = unsafe {
            std::slice::from_raw_parts(at as *const u64, PAGE / size_of::<u64>())
                .iter()
                .any(|&w| w != 0)
        };
        if !non_zero && !slice.section.has_section_data(idx) {
            continue;
        }
        if non_zero {
            slice.section.mark_section_data(idx);
        }
        let page_slice = Slice {
            section: slice.section.clone(),
            index: idx,
        };
        // SAFETY: `at..at+PAGE` is readable source memory of one physical page.
        let src = unsafe { std::slice::from_raw_parts(at as *const u8, PAGE) };
        if let Some(dst) = page_slice.section.window(idx, 1) {
            // SAFETY: `dst..dst+PAGE` is committed section memory for `page_slice`.
            unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), dst as *mut u8, PAGE) };
        } else if let Some(mut view) = View::map(&page_slice, 1) {
            view.bytes().copy_from_slice(src);
        } else {
            tracing::warn!(at = format_args!("{at:#x}"), "failed to flush private page to section");
        }
    }
}

fn promote_private_at(physical: &mut Physical, va: usize) {
    let Some(base) = physical
        .views
        .range(..=va)
        .next_back()
        .filter(|(b, (sz, _))| va < **b + *sz)
        .map(|(&b, _)| b)
    else {
        return;
    };
    let Some(kind) = physical.privates.remove(&base) else {
        return;
    };
    let Some((size, slice)) = physical.views.remove(&base) else {
        return;
    };
    shown_mut().forget(base, size, &slice);
    // Tear down in-place port heaps, `VIEWS.privates`, watch guards, and caches
    // before flushing and unmapping the private backing pages.
    victory_gpu::title_memory_unmapping(base, size);
    save_private_to_section(base, size, &slice);
    for idx in slice.index..slice.index + size / PAGE {
        slice.section.set_private(idx, false);
        slice.section.mark_section_data(idx);
    }
    if !private_unmap_sys(base, size, kind) {
        return;
    }
    if show_with(base, size, &slice, PlaceholderState::KnownWhole) {
        shown_mut().note(base, size, &slice);
        victory_gpu::title_memory_remapped(base, size);
        victory_gpu::title_memory_view(base, size, slice.section.handle as usize, (slice.index * PAGE) as u64);
        physical.views.insert(base, (size, slice));
        if kind == PrivateKind::WriteWatch {
            tracing::info!(
                base = format_args!("{base:#x}"),
                size,
                "renderer port 1 (VICTORY_PORT_PRIVATE): lazily promoted private 32-bit range to section view"
            );
        }
    }
}

fn ensure_section_runs(runs: &[(Slice, usize)]) -> SectionWriteGuard {
    let mut active: Vec<Arc<Section>> = Vec::with_capacity(runs.len());
    let mut to_promote: Vec<(Arc<Section>, usize)> = Vec::new();
    for (slice, n) in runs {
        if !active.iter().any(|s| Arc::ptr_eq(s, &slice.section)) {
            slice.section.active_writes.fetch_add(1, Ordering::AcqRel);
            active.push(slice.section.clone());
        }
        for idx in slice.index..slice.index + *n {
            slice.section.mark_section_data(idx);
            if slice.section.is_private(idx) {
                to_promote.push((slice.section.clone(), idx));
            }
        }
    }
    if !to_promote.is_empty() {
        let mut phys = physical();
        let _changing = victory_gpu::title_memory_remapping();
        for (section, idx) in to_promote {
            if section.is_private(idx) {
                let s = Slice { section, index: idx };
                for va in shown_vas(&s) {
                    promote_private_at(&mut phys, va);
                }
            }
        }
    }
    SectionWriteGuard(active)
}

fn map_private_range(
    physical: &mut Physical,
    base: usize,
    len: usize,
    slice: Slice,
    state: PlaceholderState,
    kind: PrivateKind,
) -> bool {
    let eff_state = if state == PlaceholderState::NeedsSplit && physical.holes.get(&base) == Some(&len) && lean() {
        PlaceholderState::KnownWhole
    } else {
        state
    };
    physical.holes.retain(|&h, _| h < base || h >= base + len);
    if !show_private_range(base, len, eff_state, kind) {
        return false;
    }
    if !copy_section_range_to(base, len, &slice) {
        private_unmap_sys(base, len, kind);
        return false;
    }
    for idx in slice.index..slice.index + len / PAGE {
        slice.section.set_private(idx, true);
    }
    physical.privates.insert(base, kind);
    if kind == PrivateKind::WriteWatch {
        victory_gpu::title_memory_placeholder(base, len, false);
        victory_gpu::title_memory_allocated(base, len);
    }
    shown_mut().note(base, len, &slice);
    victory_gpu::title_memory_remapped(base, len);
    victory_gpu::title_memory_view(base, len, PRIVATE_SECTION, 0);
    physical.views.insert(base, (len, slice));
    if kind == PrivateKind::WriteWatch {
        tracing::info!(
            base = format_args!("{base:#x}"),
            len,
            "renderer port 1 (VICTORY_PORT_PRIVATE): 32-bit graphics range backed by anonymous MEM_PRIVATE (MEM_WRITE_WATCH)"
        );
    }
    true
}

/// Unmaps an exact existing view at `at` without touching adjacent placeholders.
fn unmap_exact_neighbor(physical: &mut Physical, at: usize) -> Option<(usize, Slice)> {
    let (size, slice) = physical.views.remove(&at)?;
    shown_mut().forget(at, size, &slice);
    if let Some(kind) = physical.privates.remove(&at) {
        victory_gpu::title_memory_unmapping(at, size);
        save_private_to_section(at, size, &slice);
        for idx in slice.index..slice.index + size / PAGE {
            slice.section.set_private(idx, false);
        }
        let gone = private_unmap_sys(at, size, kind);
        if !gone {
            for idx in slice.index..slice.index + size / PAGE {
                slice.section.set_private(idx, true);
            }
            physical.privates.insert(at, kind);
            shown_mut().note(at, size, &slice);
            victory_gpu::title_memory_remapped(at, size);
            victory_gpu::title_memory_view(at, size, PRIVATE_SECTION, 0);
            physical.views.insert(at, (size, slice));
            return None;
        }
        return Some((size, slice));
    }
    victory_gpu::title_memory_unmapping(at, size);
    // SAFETY: `at..at+size` is an exact view mapped by us.
    let gone = counted(Call::Unmap, || unsafe {
        UnmapViewOfFile2(
            GetCurrentProcess(),
            MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut c_void },
            MEM_PRESERVE_PLACEHOLDER,
        )
    });
    if gone == 0 {
        shown_mut().note(at, size, &slice);
        victory_gpu::title_memory_remapped(at, size);
        victory_gpu::title_memory_view(at, size, slice.section.handle as usize, (slice.index * PAGE) as u64);
        physical.views.insert(at, (size, slice));
        return None;
    }
    Some((size, slice))
}

/// Maps `[base, base + len)` with `slice`, coalescing with contiguous left/right neighbor views
/// when doing so avoids accumulating fragmented single-page views (notably on Wine).
fn map_coalesced(
    physical: &mut Physical,
    mut base: usize,
    mut len: usize,
    mut slice: Slice,
    state: PlaceholderState,
) -> bool {
    // Renderer port 1 (`VICTORY_PORT_PRIVATE=1` on Wine): back `<4 GiB`
    // `LOW_RESERVATIONS` commits with anonymous `MEM_PRIVATE` (`MEM_WRITE_WATCH`)
    // instead of a Wine `memfd` section view so RADV `AMDGPU_GEM_USERPTR`
    // (`OpenExistingHeapFromAddress1`) and `GetWriteWatch` (`watch::track`) both
    // succeed. Never coalesce these into a `MapViewOfFile3` section view.
    if port_private_on() && low_reservation_for(base, len).is_some() {
        let pages = len / PAGE;
        if slice.section.active_writes.load(Ordering::Acquire) == 0
            && !range_has_shown(&slice, pages)
            && map_private_range(physical, base, len, slice.clone(), state, PrivateKind::WriteWatch)
        {
            return true;
        }
        return map_with(physical, base, len, slice, state);
    }
    let left_base = physical
        .views
        .range(..base)
        .next_back()
        .and_then(|(&pb, &(pl, ref ps))| {
            (can_merge_left(pb, pl, ps, base, len, &slice)
                && !matches!(physical.privates.get(&pb), Some(PrivateKind::WriteWatch)))
            .then_some(pb)
        });
    let left_extra = left_base.and_then(|pb| physical.views.get(&pb)).map_or(0, |&(pl, _)| pl);
    let right_base = physical
        .views
        .range(base + len..)
        .next()
        .and_then(|(&nb, &(nl, ref ns))| {
            (can_merge_right(nb, nl, ns, base, len, &slice)
                && !matches!(physical.privates.get(&nb), Some(PrivateKind::WriteWatch))
                && left_extra + len + nl <= COALESCE_CAP)
                .then_some(nb)
        });
    if left_base.is_none() && right_base.is_none() {
        if private_enabled()
            && len == PAGE
            && slice.section.active_writes.load(Ordering::Acquire) == 0
            && !has_shown(&slice)
        {
            return map_private_range(physical, base, PAGE, slice, state, PrivateKind::Placeholder);
        }
        return map_with(physical, base, len, slice, state);
    }
    // Isolate `[base, base + len)` from any unsplit tail placeholder before unmapping neighbors.
    if state == PlaceholderState::NeedsSplit && physical.holes.get(&base) != Some(&len) {
        split(base, len);
    }
    let mut coalesced = false;
    if let Some(pb) = left_base
        && let Some((pl, ps)) = unmap_exact_neighbor(physical, pb)
    {
        base = pb;
        len += pl;
        slice = ps;
        coalesced = true;
    }
    if let Some(nb) = right_base
        && let Some((nl, _)) = unmap_exact_neighbor(physical, nb)
    {
        len += nl;
        coalesced = true;
    }
    let next_state = if coalesced { PlaceholderState::NeedsCoalesce } else { state };
    map_with(physical, base, len, slice, next_state)
}

/// Maps `slice` and the slices after it over `[base, base + len)`, which
/// must lie in one placeholder.
fn map(physical: &mut Physical, base: usize, len: usize, slice: Slice) -> bool {
    let own = physical.holes.get(&base) == Some(&len) && lean();
    map_with(physical, base, len, slice, if own { PlaceholderState::KnownWhole } else { PlaceholderState::NeedsSplit })
}

fn map_with(
    physical: &mut Physical,
    base: usize,
    len: usize,
    slice: Slice,
    state: PlaceholderState,
) -> bool {
    for idx in slice.index..slice.index + len / PAGE {
        slice.section.mark_section_data(idx);
        if slice.section.is_private(idx) {
            let s = Slice {
                section: slice.section.clone(),
                index: idx,
            };
            for va in shown_vas(&s) {
                promote_private_at(physical, va);
            }
        }
    }
    physical.holes.retain(|&h, _| h < base || h >= base + len);
    if !show_with(base, len, &slice, state) {
        return false;
    }
    // Noted before the GPU side is told: bytes DirectStorage put in earlier,
    // without notice at these addresses ([`pages_written`]), are there by
    // the time the copies of them go.
    shown_mut().note(base, len, &slice);
    // New contents, read-write: the GPU side's copies no longer guard it.
    victory_gpu::title_memory_remapped(base, len);
    // What the range shows now, for the GPU side's in-place census.
    victory_gpu::title_memory_view(base, len, slice.section.handle as usize, (slice.index * PAGE) as u64);
    physical.views.insert(base, (len, slice));
    true
}

/// Cuts `[base, base + len)` out of the placeholder it is in (which fails
/// harmlessly when the range is the whole placeholder).
fn split(base: usize, len: usize) {
    // SAFETY: acts only on a placeholder.
    counted(Call::Split, || unsafe {
        VirtualFree(
            base as *mut c_void,
            len,
            MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER,
        )
    });
}

fn show(base: usize, len: usize, slice: &Slice, own: bool) -> bool {
    show_with(
        base,
        len,
        slice,
        if own { PlaceholderState::KnownWhole } else { PlaceholderState::NeedsSplit },
    )
}

/// The system calls of [`map`], handling already-split, unsplit, or multi-placeholder ranges.
fn show_with(base: usize, len: usize, slice: &Slice, state: PlaceholderState) -> bool {
    const MEM_COALESCE_PLACEHOLDERS: u32 = 1;
    let map_view = || {
        // SAFETY: maps the section over a placeholder; acts only on one.
        counted(Call::Map, || unsafe {
            MapViewOfFile3(
                slice.section.handle,
                GetCurrentProcess(),
                base as *const c_void,
                (slice.index * PAGE) as u64,
                len,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            )
        })
    };
    let mut view = match state {
        PlaceholderState::KnownWhole => map_view(),
        PlaceholderState::NeedsSplit => {
            split(base, len);
            map_view()
        }
        PlaceholderState::NeedsCoalesce if len > PAGE => {
            counted(Call::Split, || unsafe {
                VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
            });
            map_view()
        }
        PlaceholderState::NeedsCoalesce => map_view(),
    };
    if view.Value as usize != base && state == PlaceholderState::NeedsCoalesce {
        split(base, len);
        view = map_view();
    }
    if view.Value as usize != base && len > PAGE {
        if state != PlaceholderState::NeedsCoalesce {
            // Adjacent unmaps may leave adjacent smaller placeholders that must coalesce before mapping a run.
            // SAFETY: acts only on placeholders covering `[base, base + len)`.
            counted(Call::Split, || unsafe {
                VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
            });
            view = map_view();
        }
        if view.Value as usize != base {
            for k in (0..len).step_by(PAGE) {
                split(base + k, PAGE);
            }
            // SAFETY: as above; all pages in `[base, base + len)` were split to single-page placeholders.
            counted(Call::Split, || unsafe {
                VirtualFree(base as *mut c_void, len, MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS)
            });
            view = map_view();
        }
    }
    if view.Value as usize != base {
        tracing::warn!(
            address = format_args!("{base:#x}"),
            len,
            error = %std::io::Error::last_os_error(),
            "mapping physical pages failed (not a placeholder?)"
        );
        return false;
    }
    if !slice.section.commit_shown(slice.index, base, len) {
        // SAFETY: the view just mapped, back to a placeholder.
        unsafe { UnmapViewOfFile2(GetCurrentProcess(), view, MEM_PRESERVE_PLACEHOLDER) };
        return false;
    }
    true
}

/// Commits the section pages a view shows (once per page, whichever view).
fn commit(base: usize, len: usize) -> bool {
    if on_wine() {
        return true; // sections are committed whole there
    }
    // SAFETY: `[base, base + len)` is a view of a reserved section.
    if !unsafe { VirtualAlloc(base as *const c_void, len, MEM_COMMIT, PAGE_READWRITE) }.is_null() {
        return true;
    }
    commit_refused(len, "physical pages", std::io::Error::last_os_error());
    false
}

/// Reports memory the host would not give: at the Windows commit limit to
/// `crashes.log`, since the title usually faults soon after on the null it
/// gets; otherwise as a warning.
fn commit_refused(len: usize, what: &str, error: std::io::Error) {
    if error.raw_os_error() == Some(ERROR_COMMITMENT_LIMIT as i32) {
        let mut info = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        // SAFETY: the buffer and size describe a writable PERFORMANCE_INFORMATION.
        let queried = unsafe { K32GetPerformanceInfo(&mut info, info.cb) } != 0;
        victory_loader::log_crash(&commit_limit_message(
            len,
            what,
            &error,
            queried.then_some(&info),
        ));
    } else {
        tracing::warn!(len, %error, "committing {what} failed");
    }
}

fn commit_limit_message(
    len: usize,
    what: &str,
    error: &std::io::Error,
    info: Option<&PERFORMANCE_INFORMATION>,
) -> String {
    let mut message = format!(
        "VIctory: Windows commit limit reached while committing {len} bytes of {what}: {error}.\n"
    );
    if let Some(info) = info {
        use std::fmt::Write;

        let committed = info.CommitTotal * info.PageSize / MIB;
        let limit = info.CommitLimit * info.PageSize / MIB;
        let _ = writeln!(
            message,
            "System commit: {committed} MiB of {limit} MiB in use."
        );
    }
    message.push_str(
        "Close other applications or increase the Windows paging file size, then retry.\n",
    );
    message
}

/// Returns `[base, base + len)` to placeholders; views reaching past it
/// are mapped again outside it.
fn unmap(physical: &mut Physical, base: usize, len: usize) {
    // No bytes: no view to return. The search below would still find the
    // view holding `base` and cut it in two there, and its range of views
    // starting inside would run backwards (which `BTreeMap` panics on).
    if len == 0 {
        return;
    }
    let end = base + len;
    // Views do not overlap: the one holding `base`, then those starting
    // inside (the GPU's page mappings make one view per page).
    let first = physical
        .views
        .range(..=base)
        .next_back()
        .filter(|(at, (size, _))| *at + size > base)
        .map(|(at, _)| *at);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(physical.views.range(base + 1..end).map(|(at, _)| *at))
        .collect();
    for at in hit {
        let Some((size, slice)) = physical.views.remove(&at) else {
            continue;
        };
        shown_mut().forget(at, size, &slice);
        if let Some(kind) = physical.privates.remove(&at) {
            if at < base || at + size > end {
                // Parts of it stay, and are mapped again below.
                victory_gpu::title_memory_splitting(at, size);
            }
            victory_gpu::title_memory_unmapping(at, size);
            save_private_to_section(at, size, &slice);
            for idx in slice.index..slice.index + size / PAGE {
                slice.section.set_private(idx, false);
            }
            let gone = private_unmap_sys(at, size, kind);
            if gone && at >= base && at + size <= end {
                physical.holes.insert(at, size);
            }
            if at < base {
                map_coalesced(physical, at, base - at, slice.clone(), PlaceholderState::NeedsSplit);
            }
            if at + size > end {
                let index = slice.index + (end - at) / PAGE;
                map_coalesced(
                    physical,
                    end,
                    at + size - end,
                    Slice { index, ..slice },
                    PlaceholderState::NeedsSplit,
                );
            }
            continue;
        }
        if at < base || at + size > end {
            // Parts of it stay, and are mapped again below.
            victory_gpu::title_memory_splitting(at, size);
        }
        victory_gpu::title_memory_unmapping(at, size);
        // SAFETY: a view we mapped; it becomes a placeholder again.
        let gone = counted(Call::Unmap, || unsafe {
            UnmapViewOfFile2(
                GetCurrentProcess(),
                MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: at as *mut c_void,
                },
                MEM_PRESERVE_PLACEHOLDER,
            )
        });
        if gone != 0 && at >= base && at + size <= end {
            physical.holes.insert(at, size);
        }
        if at < base {
            map(physical, at, base - at, slice.clone());
        }
        if at + size > end {
            let index = slice.index + (end - at) / PAGE;
            map(physical, end, at + size - end, Slice { index, ..slice });
        }
    }
}

/// The oldest layout we know; newer titles pass other flag values (Minecraft
/// 0x20000001) and read the same leading fields.
#[repr(C)]
#[derive(Debug, Default)]
pub struct WorkingSet {
    pub title_limit: usize,
    pub title_used: usize,
    pub tools_limit: usize,
    pub tools_used: usize,
    pub stack_used: u32,
    pub physical_pages: u32,
    pub gpu_optimal_limit: usize,
    pub gpu_optimal_used: usize,
    pub tools_gpu_optimal_limit: usize,
    pub tools_gpu_optimal_used: usize,
    pub kernel_pool_used: u32,
    pub kernel_pool_limit: u32,
}

/// The title's budget and our process's commit as what it uses. No tools
/// memory: a retail console.
// shortcut: all fields are filled whatever the flags ask for, and use is
// not split by bandwidth class (GPU-optimal use reads 0); track
// allocations per class if a title budgets from that field.
pub extern "system" fn XMemGetWorkingSetStatistics(_which: u32, out: *mut WorkingSet) -> BOOL {
    if out.is_null() {
        return 0;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    let (gpu_optimal, standard) = victory_gpu::console::current().title_memory();
    let stats = WorkingSet {
        title_limit: gpu_optimal + standard - TRANSFERRED.load(Ordering::Relaxed),
        title_used: counters.PagefileUsage,
        gpu_optimal_limit: gpu_optimal,
        ..Default::default()
    };
    // What the title is told, logged at the first asking and at every
    // 1,024th: "used" is all the process has committed, the layer's own
    // memory and the card's included (27 GB in run 60's gameplay against a
    // limit of 13.5 GB). A title that budgets its streaming from these two
    // figures believes it is far over its limit.
    // shortcut: the figure is not yet the title's own memory alone (its
    // heaps and the pages it mapped); count those if this line shows the
    // title asking.
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let asked = ASKED.fetch_add(1, Ordering::Relaxed);
    if asked.is_multiple_of(1024) {
        tracing::info!(
            asked = asked + 1,
            which = _which,
            limit_mb = stats.title_limit >> 20,
            used_mb = stats.title_used >> 20,
            "the title asks how much memory it uses"
        );
    }
    // SAFETY: checked non-null; the title passes room for the structure.
    unsafe { out.write(stats) };
    1
}

/// Hands title memory (standard, in 2 MiB pages) to the system. The other
/// transfers involve tools memory, which a retail console has none of.
pub extern "system" fn XMemTransferMemory(kind: u32, size: usize) -> BOOL {
    const TITLE_TO_SYSTEM: u32 = 0;
    tracing::info!(kind, size, "XMemTransferMemory");
    if size == 0 {
        return 1;
    }
    let Some(size) = size.checked_next_multiple_of(2 * MIB) else {
        return 0;
    };
    let standard = victory_gpu::console::current().title_memory().1;
    let moved = kind == TITLE_TO_SYSTEM
        && TRANSFERRED
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |t| {
                t.checked_add(size).filter(|&t| t <= standard)
            })
            .is_ok();
    moved.into()
}

/// A page of address space to bind or unbind under Unified Memory.
struct UmOp {
    at: usize,
    slice: Option<Slice>,
}

impl UmOp {
    fn new(at: usize, slice: Option<Slice>) -> UmOp {
        UmOp { at, slice }
    }
}

/// The title's own `VirtualFree`. What the GPU side noted of the memory goes
/// first: the address may be other memory's the moment it is free.
extern "system" fn title_virtual_free(address: *mut c_void, size: usize, kind: u32) -> BOOL {
    const MEM_COALESCE_PLACEHOLDERS: u32 = 1;
    // Splitting and joining placeholders changes nothing they show.
    if kind & (MEM_PRESERVE_PLACEHOLDER | MEM_COALESCE_PLACEHOLDERS) == 0 {
        let at = address as usize;
        let mut free_len = size;
        if free_len == 0 && !address.is_null() {
            // SAFETY: plain query into our own process.
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            if unsafe { VirtualQueryEx(GetCurrentProcess(), address, &mut info, size_of_val(&info)) } != 0 {
                free_len = info.RegionSize;
            }
        }
        if free_len > 0 {
            victory_gpu::title_memory_freeing(at, free_len);
        }
        if kind & MEM_RELEASE != 0 {
            unback(at);
            victory_gpu::um::span_gone(at);
            COMBINED.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
        }
        victory_gpu::um::lazy::eager(at, size, false);
        LOW_RESERVATIONS.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(r_at, r_len)| {
            if free_len == 0 {
                r_at != at
            } else {
                r_at + r_len <= at || r_at >= at.saturating_add(free_len)
            }
        });
        victory_gpu::title_memory_freed(at, size);
    }
    // SAFETY: the title's own arguments.
    unsafe { VirtualFree(address, size, kind) }
}

fn reserve_unified(size: usize, kind: u32) -> *mut c_void {
    let space = victory_gpu::um::SPACE;
    let mut requirements = MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: (1usize << 32) as *mut c_void,
        HighestEndingAddress: (space.1 - 1) as *mut c_void,
        Alignment: victory_gpu::um::CELL,
    };
    let mut parameter = MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    // SAFETY: stack-local parameter outlives `VirtualAlloc2`.
    unsafe {
        VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null_mut(),
            size.next_multiple_of(victory_gpu::um::CELL),
            kind,
            PAGE_READWRITE,
            &mut parameter,
            1,
        )
    }
}

fn allocate_unified(size: usize) -> *mut c_void {
    let at = reserve_unified(size, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH);
    if !at.is_null() {
        victory_gpu::title_memory_allocated(at as usize, size);
        victory_gpu::um::span(at as usize, size.next_multiple_of(victory_gpu::um::CELL));
        back(at as usize, size.next_multiple_of(4096), false);
    }
    at
}

extern "system" fn title_virtual_alloc(
    address: *mut c_void,
    size: usize,
    kind: u32,
    protect: u32,
) -> *mut c_void {
    if victory_gpu::um::enabled() {
        let backed = address.is_null()
            && kind & MEM_COMMIT != 0
            && kind & !(MEM_COMMIT | MEM_RESERVE | MEM_WRITE_WATCH | 0x10_0000) == 0
            && protect == PAGE_READWRITE
            && size >= PAGE;
        if backed {
            let at = allocate_unified(size);
            if !at.is_null() {
                return at;
            }
        }
    }
    // SAFETY: the title's own arguments.
    let at = unsafe { VirtualAlloc(address, size, kind, protect) };
    if !at.is_null() && !address.is_null() && kind & MEM_COMMIT != 0 {
        victory_gpu::um::lazy::eager(at as usize, size, true);
    }
    at
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "xmem",
        dlls: &["xmem.dll", "kernel32.dll", "kernelbase.dll", "api-ms-win-core-memory-*"],
        exports: vec![
            crate::HleExport { name: "VirtualFree", address: title_virtual_free as *const () as usize },
            crate::HleExport { name: "VirtualAlloc", address: title_virtual_alloc as *const () as usize },
            hle_export!(XMemAlloc),
            hle_export!(XMemFree),
            hle_export!(XMemAllocDefault),
            hle_export!(XMemFreeDefault),
            hle_export!(XMemIsToolsMemAvailable),
            hle_export!(XMemAllocatePhysicalPages),
            hle_export!(XMemFreePhysicalPages),
            hle_export!(XMemMapPhysicalPages),
            hle_export!(XMemMapPhysicalPagesScatter),
            hle_export!(XMemVirtualAlloc),
            hle_export!(XMemVirtualQuery),
            hle_export!(XMemGetWorkingSetStatistics),
            hle_export!(XMemTransferMemory),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(address: *const c_void) -> BasicInformation {
        // SAFETY: plain data; zero is a valid value.
        let mut info: BasicInformation = unsafe { std::mem::zeroed() };
        // SAFETY: a pseudo handle needs no closing.
        let process = unsafe { GetCurrentProcess() };
        assert_eq!(XMemVirtualQuery(process, address, &mut info), 1);
        info
    }

    #[test]
    fn alloc_honours_alignment_and_frees() {
        for (field, align) in [(0, 16), (4, 16), (0xc, 4096), (0x10, 64 * 1024)] {
            let attributes = field << ALIGNMENT_SHIFT | 1 << 29; // a graphics type
            let p = XMemAlloc(100, attributes);
            assert!(!p.is_null());
            assert_eq!(p as usize % align, 0, "field {field:#x}");
            // SAFETY: 100 bytes were allocated.
            unsafe { p.cast::<u8>().write_bytes(0xab, 100) };
            XMemFree(p, attributes);
        }
        let p = XMemAlloc(4096, ALLOC_32BIT);
        assert!(!p.is_null() && (p as usize) < 1 << 32);
        XMemFree(p, ALLOC_32BIT);
    }

    #[test]
    fn virtual_alloc_meets_console_constraints() {
        const GPU_READ_WRITE: u32 = 0x2000;
        let p = XMemVirtualAlloc(
            std::ptr::null_mut(),
            4 * MIB,
            PAGES_2M | MEM_RESERVE | MEM_COMMIT,
            GRAPHICS | 7 << 12, // 40-bit addresses
            PAGE_READWRITE | GPU_READ_WRITE,
        );
        assert!(!p.is_null());
        assert_eq!(p as usize % (2 * MIB), 0);
        assert!((p as usize) < 1 << 40);
        let info = query(p);
        assert_eq!(info.host.State, MEM_COMMIT);
        assert_eq!(info.host.Protect, PAGE_READWRITE);
        assert_eq!(info.flags & GRAPHICS, GRAPHICS);
        // Write-watched, for the GPU side's copies.
        let (mut found, mut count, mut granularity) = ([0usize; 4], 4, 0);
        // SAFETY: room for `count` addresses.
        let watched = unsafe {
            windows_sys::Win32::System::Memory::GetWriteWatch(
                0,
                p,
                4 * MIB,
                found.as_mut_ptr().cast(),
                &mut count,
                &mut granularity,
            )
        };
        assert_eq!(watched, 0);
        // SAFETY: our own reservation.
        assert_ne!(unsafe { VirtualFree(p, 0, MEM_RELEASE) }, 0);
        assert_eq!(query(p).flags, 0);
        // No address field: above the 32-bit range and below 2^40, where
        // the console keeps it.
        let p = XMemVirtualAlloc(
            std::ptr::null_mut(),
            16 << 30,
            MEM_RESERVE,
            GRAPHICS,
            PAGE_NOACCESS,
        );
        assert!(!p.is_null() && (p as usize) >= 1 << 32, "{p:p}");
        assert!((p as usize) + (16 << 30) <= 1 << 40, "{p:p}");
        // SAFETY: our own reservation.
        assert_ne!(unsafe { VirtualFree(p, 0, MEM_RELEASE) }, 0);
    }

    #[test]
    fn transfers_shrink_the_title_budget() {
        let mut before = WorkingSet::default();
        assert_eq!(XMemGetWorkingSetStatistics(0x2000_0001, &mut before), 1);
        assert!(before.title_used > 0);
        assert_eq!(XMemTransferMemory(0, 128 * MIB - 1), 1);
        assert_eq!(XMemTransferMemory(2, MIB), 0, "no tools memory");
        let standard = victory_gpu::console::current().title_memory().1;
        assert_eq!(XMemTransferMemory(0, standard), 0, "over budget");
        let mut after = WorkingSet::default();
        XMemGetWorkingSetStatistics(0x2000_0001, &mut after);
        assert_eq!(before.title_limit - after.title_limit, 128 * MIB);
    }

    #[test]
    fn statistics_have_the_console_layout() {
        assert_eq!(size_of::<WorkingSet>(), 0x50);
        assert_eq!(size_of::<BasicInformation>(), 0x40);
        assert_eq!(std::mem::offset_of!(WorkingSet, gpu_optimal_limit), 0x28);
    }

    #[test]
    fn commit_limit_report_includes_request_and_system_commit() {
        let error = std::io::Error::from_raw_os_error(ERROR_COMMITMENT_LIMIT as i32);
        let info = PERFORMANCE_INFORMATION {
            CommitTotal: 512,
            CommitLimit: 768,
            PageSize: 4096,
            ..Default::default()
        };
        let report = commit_limit_message(4 * MIB, "physical pages", &error, Some(&info));
        assert!(report.contains("4194304 bytes of physical pages"));
        assert!(report.contains("2 MiB of 3 MiB in use"));
        let fallback = commit_limit_message(4 * MIB, "virtual memory", &error, None);
        assert!(fallback.contains("4194304 bytes of virtual memory"));
        for report in [&report, &fallback] {
            assert!(report.contains("os error 1455"));
            assert!(report.contains("Windows paging file size"));
        }
        assert!(!fallback.contains("System commit:"));
    }

    #[test]
    fn the_32_bit_heap_gets_its_slices_in_address_order() {
        // As the title's heap: a 32-bit reservation of 64 KiB pages, all of
        // its pages from one call, mapped piece by piece in another order.
        // The title's own kind: reserve and 0x40000, no 64 KiB page bits.
        let base = XMemVirtualAlloc(std::ptr::null_mut(), 4 * PAGE, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, GRAPHICS | ADDRESS_32BIT, PAGE_NOACCESS);
        assert!(!base.is_null() && (base as usize) < 1 << 32);
        assert!(LOW_RESERVATIONS.lock().unwrap().iter().any(|r| r.0 == base as usize), "the reservation is known");
        let pages = allocate(4);
        let index = |number: usize| page_table().pages.get(&number).map(|s| s.index);
        let at = |page: usize| base.wrapping_byte_add(page * PAGE);
        // The last two pages' place first, from the array's start.
        arrange(at(2) as usize, &pages[..2]);
        assert_eq!(XMemMapPhysicalPages(at(2), 2, pages.as_ptr()), at(2));
        arrange(base as usize, &pages[2..]);
        assert_eq!(XMemMapPhysicalPages(base, 2, pages[2..].as_ptr()), base);
        assert_eq!([index(pages[0]), index(pages[1]), index(pages[2]), index(pages[3])], [Some(2), Some(3), Some(0), Some(1)]);
        // Mapped already: nothing moves any more.
        arrange(base as usize, &pages[..2]);
        assert_eq!(index(pages[0]), Some(2));
        // SAFETY: mapped read-write.
        unsafe { at(3).cast::<u32>().write(7) };
        assert_eq!(XMemMapPhysicalPages(base, 4, std::ptr::null()), base);
        assert_eq!(XMemFreePhysicalPages(4, pages.as_ptr()), 1);
    }

    #[test]
    fn physical_pages_map_alias_and_unmap() {
        let mut pages = [0usize; 3];
        let mut n = 3;
        assert_eq!(XMemAllocatePhysicalPages(0, &mut n, pages.as_mut_ptr()), 1);
        assert_eq!(n, 3);
        // Packed into 21 bits as `number >> 4`, as the title keeps them.
        for p in pages {
            assert_eq!((p >> 4 & 0x1f_ffff) << 4, p);
        }
        // Reservations of 64 KiB pages, as titles make them for mapping.
        let reserve = || {
            XMemVirtualAlloc(
                std::ptr::null_mut(),
                3 * PAGE,
                MEM_RESERVE | PAGES_64K,
                0,
                PAGE_READWRITE,
            )
        };
        let (a, b) = (reserve(), reserve());
        assert!(!a.is_null() && !b.is_null());
        let at = |p: *mut c_void, page: usize| p.wrapping_byte_add(page * PAGE);
        assert_eq!(XMemMapPhysicalPages(a, 3, pages.as_ptr()), a);

        // The same page at a second address shows the same bytes.
        assert_eq!(
            XMemMapPhysicalPages(at(b, 1), 1, pages[2..].as_ptr()),
            at(b, 1)
        );
        // SAFETY: both pages are mapped read-write.
        unsafe {
            at(a, 2).cast::<u8>().write(7);
            assert_eq!(at(b, 1).cast::<u8>().read(), 7);
            a.cast::<u8>().write(1);
        }
        // Writes into pages (DirectStorage's) show through their views.
        assert!(write_physical(&pages[2..], 1, &[9]));
        // SAFETY: mapped read-write.
        assert_eq!(unsafe { at(b, 1).cast::<u8>().add(1).read() }, 9);

        // Unmapping the middle page keeps its neighbours.
        assert_eq!(
            XMemMapPhysicalPages(at(a, 1), 1, std::ptr::null()),
            at(a, 1)
        );
        assert_eq!(query(at(a, 1)).host.State, MEM_RESERVE);
        assert_eq!(query(a).host.State, MEM_COMMIT);
        assert_eq!(query(at(a, 2)).host.State, MEM_COMMIT);
        // SAFETY: still mapped.
        assert_eq!(unsafe { at(a, 2).cast::<u8>().read() }, 7);

        // A scattered page lands in the hole.
        let addresses = [at(a, 1)];
        assert_eq!(
            XMemMapPhysicalPagesScatter(addresses.as_ptr(), 1, pages.as_ptr()),
            1
        );
        // SAFETY: page 0 is now mapped at both `a` and `a + PAGE`.
        assert_eq!(unsafe { at(a, 1).cast::<u8>().read() }, 1);
        // Page number 0 unmaps.
        assert_eq!(
            XMemMapPhysicalPagesScatter(addresses.as_ptr(), 1, [0usize].as_ptr()),
            1
        );
        assert_eq!(query(at(a, 1)).host.State, MEM_RESERVE);
        // The GPU's page-mapping copy: what `a + 2 pages` shows, at `b`.
        assert!(map_alias(b as u64, at(a, 2) as u64, PAGE as u64));
        // SAFETY: mapped read-write.
        assert_eq!(unsafe { b.cast::<u8>().read() }, 7);
        assert!(map_alias(b as u64, 0, PAGE as u64));
        assert_eq!(query(b).host.State, MEM_RESERVE);
        assert!(!map_alias(b as u64, at(a, 1) as u64, PAGE as u64));
        assert_eq!(XMemFreePhysicalPages(3, pages.as_ptr()), 1);
        assert_eq!(XMemIsToolsMemAvailable(), 0);
    }

    /// A thread that reads a mapped page in place, as the GPU side reads a
    /// texture, never meets the moment in which the runtime has taken the
    /// page's view away to map it again: mapping the same pages at the same
    /// address unmaps the view and maps a new one, and without the lock the
    /// reader faults on a page "reserved, never committed" (the crashes of
    /// runs 71 and 74).
    #[test]
    fn a_read_in_place_never_meets_the_gap_of_a_remapping() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut pages = [0usize; 3];
        let mut n = 3;
        assert_eq!(XMemAllocatePhysicalPages(0, &mut n, pages.as_mut_ptr()), 1);
        let a = XMemVirtualAlloc(
            std::ptr::null_mut(),
            3 * PAGE,
            MEM_RESERVE | PAGES_64K,
            0,
            PAGE_READWRITE,
        );
        assert!(!a.is_null());
        assert_eq!(XMemMapPhysicalPages(a, 3, pages.as_ptr()), a);
        // SAFETY: mapped read-write.
        unsafe { a.cast::<u8>().write(1) };
        let first = a as usize;
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let reader = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut reads = 0u64;
                // (Once at least: the mapping thread may be done before this
                // one's first turn.)
                while reads == 0 || !stop.load(Ordering::Relaxed) {
                    let _reading = victory_gpu::title_memory_reading();
                    // SAFETY: the page is mapped whenever no change of
                    // mapping is under way, and none is while `_reading`
                    // is held.
                    assert_eq!(unsafe { (first as *const u8).read_volatile() }, 1);
                    reads += 1;
                }
                reads
            })
        };
        for _ in 0..2000 {
            // The same pages at the same address: the view goes and comes
            // back, with the same bytes.
            assert_eq!(XMemMapPhysicalPages(a, 3, pages.as_ptr()), a);
        }
        stop.store(true, Ordering::Relaxed);
        assert!(reader.join().expect("the reader never faulted") > 0);
        assert_eq!(XMemMapPhysicalPages(a, 3, std::ptr::null()), a);
        assert_eq!(XMemFreePhysicalPages(3, pages.as_ptr()), 1);
    }

    /// A title thread that reads and writes a page of a view while other
    /// pages of the view are unmapped and mapped again, as the console lets
    /// it: the page was never given up.
    #[test]
    fn a_title_thread_goes_on_using_the_rest_of_a_view() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let pages = allocate(4);
        for _ in 0..200 {
            // A new reservation each time: the pieces of a view cut up stay
            // cut up.
            let a = XMemVirtualAlloc(
                std::ptr::null_mut(),
                4 * PAGE,
                MEM_RESERVE | PAGES_64K,
                0,
                PAGE_READWRITE,
            );
            assert!(!a.is_null());
            assert_eq!(XMemMapPhysicalPages(a, 4, pages.as_ptr()), a);
            let (first, stop) = (a as usize, AtomicBool::new(false));
            // SAFETY: mapped read-write.
            unsafe { (first as *mut u64).write_volatile(0) };
            std::thread::scope(|s| {
                let title = s.spawn(|| {
                    let mut n = 0u64;
                    // SAFETY (the block): the first page is the title's all
                    // the time; a fault would end the process.
                    unsafe {
                        while !stop.load(Ordering::Relaxed) {
                            assert_eq!((first as *const u64).read_volatile(), n);
                            n += 1;
                            (first as *mut u64).write_volatile(n);
                        }
                    }
                    n
                });
                // SAFETY: as above.
                while !title.is_finished() && unsafe { (first as *const u64).read_volatile() } < 100 {}
                for page in [3, 2, 1] {
                    let at = a.wrapping_byte_add(page * PAGE);
                    assert_eq!(XMemMapPhysicalPages(at, 1, std::ptr::null()), at);
                    assert_eq!(XMemMapPhysicalPages(at, 1, pages[page..].as_ptr()), at);
                }
                stop.store(true, Ordering::Relaxed);
                assert!(title.join().expect("the title's thread never faulted") > 0);
            });
            assert_eq!(XMemMapPhysicalPages(a, 4, std::ptr::null()), a);
        }
        assert_eq!(XMemFreePhysicalPages(4, pages.as_ptr()), 1);
    }

    /// Many pages in one call: mapped, moved over each other's addresses,
    /// given twice in one list, copied by the GPU's mappings and unmapped.
    #[test]
    fn a_scatter_of_many_pages_is_what_one_after_the_other_is() {
        const N: usize = 200;
        let pages = allocate(N);
        let a = XMemVirtualAlloc(std::ptr::null_mut(), 2 * N * PAGE, MEM_RESERVE | PAGES_64K, 0, PAGE_READWRITE) as usize;
        let at = |k: usize| (a + k * PAGE) as *mut c_void;
        let first = |k: usize| at(k).cast::<u64>();
        for round in 0..4_usize {
            // Every address shows another page each round.
            let to: Vec<*mut c_void> = (0..N).map(|i| at((i + 7 * round) % N)).collect();
            assert_eq!(XMemMapPhysicalPagesScatter(to.as_ptr(), N, pages.as_ptr()), 1);
            for i in 0..N {
                // SAFETY: mapped read-write.
                unsafe {
                    if round > 0 {
                        assert_eq!(first((i + 7 * round) % N).read(), (1000 * (round - 1) + i) as u64);
                    }
                    first((i + 7 * round) % N).write((1000 * round + i) as u64);
                }
            }
        }
        // The GPU's copies of the mappings, in ranges and one by one; a page
        // mapped from one the same call has mapped shows the same.
        let half = (N / 2 * PAGE) as u64;
        let (from, to) = (a as u64, at(N) as u64);
        assert!(map_aliases(&[(to, from, half), (to + half, to, half)]));
        for k in 0..N / 2 {
            // SAFETY: mapped read-write.
            unsafe {
                assert_eq!(first(N + k).read(), first(k).read());
                assert_eq!(first(N + N / 2 + k).read(), first(k).read());
                first(N + k).write(5);
                assert_eq!(first(k).read(), 5);
            }
        }
        // An address twice: the last one counts; page 0 unmaps.
        let to = [at(0), at(1), at(0), at(2), at(3), at(0)];
        let what = [pages[5], pages[6], 0, 0, pages[7], pages[8]];
        assert_eq!(XMemMapPhysicalPagesScatter(to.as_ptr(), 6, what.as_ptr()), 1);
        assert_eq!(query(at(2)).host.State, MEM_RESERVE);
        // SAFETY: mapped read-write; the same page at both.
        unsafe {
            first(0).write(77);
            assert_eq!(XMemMapPhysicalPagesScatter([at(2), at(4), at(6)].as_ptr(), 3, [pages[8]; 3].as_ptr()), 1);
            assert_eq!((first(2).read(), first(4).read(), first(6).read()), (77, 77, 77));
        }
        // A page the title does not own.
        assert_eq!(XMemMapPhysicalPagesScatter([at(0), at(1)].as_ptr(), 2, [pages[0], 1].as_ptr()), 0);
        // All gone, also parts of a larger view.
        assert_eq!(XMemMapPhysicalPages(at(0), 4, std::ptr::null()), at(0));
        // SAFETY: placeholders of ours, nothing mapped in them.
        unsafe { VirtualFree(at(0), 4 * PAGE, MEM_RELEASE | 1 /* MEM_COALESCE_PLACEHOLDERS */) };
        assert_eq!(XMemMapPhysicalPages(at(0), 4, pages.as_ptr()), at(0));
        assert!(map_aliases(&[(a as u64, 0, (2 * N * PAGE) as u64)]));
        assert!((0..2 * N).all(|k| query(at(k)).host.State == MEM_RESERVE));
        assert!(physical().views.range(a..a + 2 * N * PAGE).next().is_none());
        assert_eq!(XMemFreePhysicalPages(N, pages.as_ptr()), 1);
    }

    /// Pages keep what they hold however often they are mapped, moved and
    /// unmapped without a commit or a split of their own.
    #[test]
    fn pages_mapped_again_hold_what_they_held() {
        let pages = allocate(3);
        let a = XMemVirtualAlloc(std::ptr::null_mut(), 8 * PAGE, MEM_RESERVE | PAGES_64K, 0, PAGE_READWRITE);
        assert!(!a.is_null());
        let at = |k: usize| a.wrapping_byte_add(k * PAGE);
        for round in 0..6_usize {
            for (k, page) in pages.iter().enumerate() {
                let to = at((round + 2 * k) % 8);
                assert_eq!(XMemMapPhysicalPages(to, 1, page), to);
                let first = to.cast::<u64>();
                // SAFETY: mapped read-write; the far end of the page too.
                unsafe {
                    if round > 0 {
                        assert_eq!(first.read(), (round * 16 + k - 16) as u64);
                        assert_eq!(first.add(PAGE / 8 - 1).read(), k as u64);
                    }
                    first.write((round * 16 + k) as u64);
                    first.add(PAGE / 8 - 1).write(k as u64);
                }
            }
            for k in 0..pages.len() {
                let to = at((round + 2 * k) % 8);
                assert_eq!(XMemMapPhysicalPages(to, 1, std::ptr::null()), to);
                assert_eq!(query(to).host.State, MEM_RESERVE);
            }
            // The title joins what it unmapped: the next view splits it anew.
            if round == 3 {
                // SAFETY: placeholders of ours, nothing mapped in them.
                unsafe {
                    VirtualFree(a, 8 * PAGE, MEM_RELEASE | 1 /* MEM_COALESCE_PLACEHOLDERS */)
                };
            }
        }
        assert_eq!(XMemFreePhysicalPages(3, pages.as_ptr()), 1);
    }

    #[test]
    fn mapping_no_pages_changes_nothing() {
        let pages = allocate(2);
        let a = XMemVirtualAlloc(
            std::ptr::null_mut(),
            2 * PAGE,
            MEM_RESERVE | PAGES_64K,
            0,
            PAGE_READWRITE,
        );
        assert!(!a.is_null());
        assert_eq!(XMemMapPhysicalPages(a, 2, pages.as_ptr()), a);
        // SAFETY: both pages are mapped read-write.
        unsafe { a.cast::<u8>().write(5) };
        let second = a.wrapping_byte_add(PAGE);

        // A count of 0 at the start of a view, inside it and past it: with
        // pages, without (an unmap), and as the GPU's page-mapping copy.
        for at in [a, second, a.wrapping_byte_add(2 * PAGE)] {
            assert_eq!(XMemMapPhysicalPages(at, 0, pages.as_ptr()), at);
            assert_eq!(XMemMapPhysicalPages(at, 0, std::ptr::null()), at);
            assert!(map_alias(at as u64, a as u64, 0));
            assert!(map_alias(at as u64, 0, 0));
        }

        // The view is still the one view it was.
        let view = physical().views.get(&(a as usize)).map(|v| v.0);
        assert_eq!(view, Some(2 * PAGE));
        assert_eq!(query(a).host.State, MEM_COMMIT);
        assert_eq!(query(second).host.State, MEM_COMMIT);
        // SAFETY: still mapped.
        assert_eq!(unsafe { a.cast::<u8>().read() }, 5);

        // A count of 1 still unmaps that page alone.
        assert_eq!(XMemMapPhysicalPages(second, 1, std::ptr::null()), second);
        assert_eq!(query(second).host.State, MEM_RESERVE);
        assert_eq!(query(a).host.State, MEM_COMMIT);
        assert_eq!(XMemMapPhysicalPages(a, 1, std::ptr::null()), a);
        assert_eq!(XMemFreePhysicalPages(2, pages.as_ptr()), 1);
    }

    /// What a title that maps and unmaps pages all the time costs the
    /// workers that write others: 24 threads look pages up, fill one and
    /// tell of it, as a request does, while one maps.
    /// `cargo test --release -p victory-hle --lib map_bench -- --ignored --nocapture`
    #[test]
    #[ignore = "a benchmark"]
    fn map_bench() {
        use std::sync::atomic::AtomicU64;
        use std::time::{Duration, Instant};
        let pages = allocate(1024);
        let a = XMemVirtualAlloc(std::ptr::null_mut(), 1024 * PAGE, MEM_RESERVE | PAGES_64K, 0, PAGE_READWRITE) as usize;
        for mapping in [false, true] {
            let (done, waited, worst, maps) =
                (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
            let until = Instant::now() + Duration::from_secs(3);
            std::thread::scope(|s| {
                if mapping {
                    s.spawn(|| {
                        let at: Vec<*mut c_void> = (0..256).map(|i| (a + i * PAGE) as *mut c_void).collect();
                        while Instant::now() < until {
                            assert_eq!(XMemMapPhysicalPagesScatter(at.as_ptr(), 256, pages.as_ptr()), 1);
                            assert_eq!(XMemMapPhysicalPagesScatter(at.as_ptr(), 256, std::ptr::null()), 1);
                            maps.fetch_add(512, Ordering::Relaxed);
                        }
                    });
                }
                for t in 0..24 {
                    let (pages, done, waited, worst) = (&pages, &done, &waited, &worst);
                    s.spawn(move || {
                        let mut i = 256 + t * 16;
                        while Instant::now() < until {
                            let page = &pages[i..=i];
                            i = if i == 256 + t * 16 + 15 { 256 + t * 16 } else { i + 1 };
                            let began = Instant::now();
                            assert!(pages_known(page, 0, PAGE));
                            let mut window = page_window(page, 0, PAGE).unwrap();
                            let looked = began.elapsed();
                            window.bytes().fill(t as u8);
                            let began = Instant::now();
                            pages_written(page, 0, PAGE);
                            let took = (looked + began.elapsed()).as_nanos() as u64;
                            waited.fetch_add(took, Ordering::Relaxed);
                            worst.fetch_max(took, Ordering::Relaxed);
                            done.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                }
            });
            let n = done.load(Ordering::Relaxed).max(1);
            println!(
                "mapping {mapping}: {:.0} requests/s, {:.1} us of each on lookups and notices (worst {:.1} ms); {:.0} maps/s",
                n as f64 / 3.0,
                waited.load(Ordering::Relaxed) as f64 / n as f64 / 1e3,
                worst.load(Ordering::Relaxed) as f64 / 1e6,
                maps.load(Ordering::Relaxed) as f64 / 3.0
            );
        }
        assert_eq!(XMemFreePhysicalPages(1024, pages.as_ptr()), 1);
    }

    /// `n` pages of one new allocation.
    fn allocate(n: usize) -> Vec<usize> {
        let (mut pages, mut given) = (vec![0; n], n);
        assert_eq!(
            XMemAllocatePhysicalPages(0, &mut given, pages.as_mut_ptr()),
            1
        );
        assert_eq!(given, n);
        pages
    }

    /// The bytes of one page, through a view of our own.
    fn page_bytes(page: usize) -> Vec<u8> {
        let slice = page_table().pages.get(&page).cloned().expect("known page");
        View::map(&slice, 1).expect("mapped").bytes().to_vec()
    }

    #[test]
    fn runs_group_consecutive_pages_of_one_allocation() {
        let (a, b) = (allocate(3), allocate(1));
        let lengths = |pages: &[usize], offset, len| {
            runs(pages, offset, len).map(|r| r.iter().map(|&(_, n)| n).collect::<Vec<_>>())
        };
        assert_eq!(lengths(&a, 0, 3 * PAGE), Some(vec![3]));
        // Only the pages the bytes reach.
        assert_eq!(lengths(&a, PAGE + 5, 10), Some(vec![1]));
        assert_eq!(lengths(&a, PAGE - 1, 2), Some(vec![2]));
        assert_eq!(lengths(&a, 0, 0), Some(vec![]));
        // Out of order, or across allocations: one run each.
        assert_eq!(
            lengths(&[a[0], a[2], a[1]], 0, 3 * PAGE),
            Some(vec![1, 1, 1])
        );
        assert_eq!(lengths(&[a[1], a[2], b[0]], 0, 3 * PAGE), Some(vec![2, 1]));
        // A slice that follows on in another section starts a run.
        assert_eq!(lengths(&[b[0], a[1]], 0, 2 * PAGE), Some(vec![1, 1]));
        // Too few pages for the bytes, or an unknown one.
        assert_eq!(lengths(&a, 0, 3 * PAGE + 1), None);
        assert_eq!(lengths(&[a[0], 0x10], 0, 2 * PAGE), None);
        assert_eq!(lengths(&a, usize::MAX, 2), None);
        assert_eq!(XMemFreePhysicalPages(3, a.as_ptr()), 1);
        assert_eq!(XMemFreePhysicalPages(1, b.as_ptr()), 1);
    }

    #[test]
    fn writes_cross_runs_and_allocations() {
        let (a, b) = (allocate(2), allocate(1));
        let pages = [a[0], a[1], b[0]];
        let data: Vec<u8> = (0..2 * PAGE + 64).map(|i| (i * 7 % 251) as u8).collect();
        let offset = PAGE - 32;
        // Past the third page: the second run is too short.
        assert!(!write_physical(&pages, offset, &data));
        assert!(write_physical(&pages, offset, &data[..2 * PAGE]));
        let seen: Vec<u8> = pages.iter().flat_map(|&p| page_bytes(p)).collect();
        assert!(seen[..offset].iter().all(|&b| b == 0), "before the offset");
        assert_eq!(seen[offset..offset + 2 * PAGE], data[..2 * PAGE]);
        assert!(seen[offset + 2 * PAGE..].iter().all(|&b| b == 0), "after");
        assert!(
            !write_physical(&[a[0], 0x10], 0, &data[..PAGE + 1]),
            "unknown page"
        );
        assert_eq!(XMemFreePhysicalPages(2, a.as_ptr()), 1);
        assert_eq!(XMemFreePhysicalPages(1, b.as_ptr()), 1);
    }

    /// Pages say where the title has them mapped, byte for byte (after
    /// fork PR #571's test; its runs are whole pages).
    #[test]
    fn pages_say_where_they_are_mapped() {
        let pages = allocate(3);
        let reserve = |n: usize| {
            let at = XMemVirtualAlloc(std::ptr::null_mut(), n * PAGE, MEM_RESERVE | PAGES_64K, 0, PAGE_READWRITE);
            assert!(!at.is_null());
            at
        };
        // `b` keeps a page unmapped at either end, so that no run at `b`
        // ever touches one at `a`, wherever the host puts the two.
        let (a, b) = (reserve(3), reserve(4));
        assert!(shown_at(&pages, 0, 3 * PAGE).is_empty(), "mapped nowhere");
        // All three at `a`; the last two at `b`, from its second page on.
        assert_eq!(XMemMapPhysicalPages(a, 3, pages.as_ptr()), a);
        let second = b.wrapping_byte_add(PAGE);
        assert_eq!(XMemMapPhysicalPages(second, 2, pages[1..].as_ptr()), second);
        let (a, second) = (a as usize, second as usize);
        let sorted = |mut runs: Vec<(usize, usize)>| {
            runs.sort_unstable();
            runs
        };
        assert_eq!(shown_at(&pages, 0, PAGE), vec![(a, PAGE)]);
        // A request for part of a page names those bytes alone.
        assert_eq!(shown_at(&pages, 0x4000, 0x3000), vec![(a + 0x4000, 0x3000)]);
        // Across two pages, shown at two addresses each: one run at each.
        assert_eq!(
            shown_at(&pages, PAGE + 1, PAGE),
            sorted(vec![(a + PAGE + 1, PAGE), (second + 1, PAGE)])
        );
        // A page unmapped in the middle of a view: the rest still shows.
        let middle = (a + PAGE) as *mut c_void;
        assert_eq!(XMemMapPhysicalPages(middle, 1, std::ptr::null()), middle);
        assert_eq!(
            shown_at(&pages, 0, 3 * PAGE),
            sorted(vec![(a, PAGE), (a + 2 * PAGE, PAGE), (second, 2 * PAGE)])
        );
        // Too few pages for the bytes: nothing (the write fails too).
        assert!(shown_at(&pages, 0, 3 * PAGE + 1).is_empty());
        for (at, n) in [(a, 3), (second, 2)] {
            let at = at as *mut c_void;
            assert_eq!(XMemMapPhysicalPages(at, n, std::ptr::null()), at);
        }
        assert!(shown_at(&pages, 0, 3 * PAGE).is_empty());
        assert_eq!(XMemFreePhysicalPages(3, pages.as_ptr()), 1);
    }

    #[test]
    fn mapping_is_busy_from_a_quarter_of_the_time_to_a_twentieth() {
        let ms = std::time::Duration::from_millis;
        assert!(!busy_after(false, ms(60), ms(250)) && busy_after(false, ms(70), ms(250)));
        assert!(busy_after(true, ms(15), ms(250)) && !busy_after(true, ms(12), ms(250)));
        // A window without a call, then one short one.
        assert!(!busy_after(true, ms(5), ms(4000)));
    }

    #[test]
    fn page_windows_cover_one_run_in_place() {
        let (a, b) = (allocate(3), allocate(1));
        let mut window = page_window(&a, PAGE + 3, PAGE).expect("one run");
        assert_eq!(window.bytes().len(), PAGE);
        window.bytes().fill(0x5a);
        drop(window);
        let (second, third) = (page_bytes(a[1]), page_bytes(a[2]));
        assert!(second[..3].iter().all(|&b| b == 0));
        assert!(second[3..].iter().all(|&b| b == 0x5a));
        assert!(third[..3].iter().all(|&b| b == 0x5a));
        assert!(third[3..].iter().all(|&b| b == 0));
        // Several runs, or an unknown page: no window.
        assert!(page_window(&[a[0], b[0]], 0, PAGE + 1).is_none());
        assert!(page_window(&[a[1], a[0]], 0, PAGE + 1).is_none());
        assert!(page_window(&[0x10], 0, 1).is_none());
        // One page of several is still one run.
        assert!(page_window(&[a[0], b[0]], 0, PAGE).is_some());
        assert_eq!(XMemFreePhysicalPages(3, a.as_ptr()), 1);
        assert_eq!(XMemFreePhysicalPages(1, b.as_ptr()), 1);
    }

    #[test]
    fn sequential_single_page_mappings_coalesce_into_one_view() {
        const N: usize = 8;
        let pages = allocate(N);
        let base = XMemVirtualAlloc(
            std::ptr::null_mut(),
            N * PAGE,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            GRAPHICS,
            PAGE_NOACCESS,
        ) as usize;
        assert_ne!(base, 0);
        for (i, &p) in pages.iter().enumerate() {
            let at = (base + i * PAGE) as *mut c_void;
            assert_eq!(XMemMapPhysicalPages(at, 1, &p), at);
            // SAFETY: page `i` is mapped read-write.
            unsafe { at.cast::<usize>().write(i + 1) };
        }
        {
            let phys = physical();
            let views: Vec<(usize, usize)> = phys
                .views
                .range(base..base + N * PAGE)
                .map(|(&a, &(sz, _))| (a, sz))
                .collect();
            assert_eq!(views, vec![(base, N * PAGE)], "adjacent single-page calls must coalesce into one view");
        }
        for i in 0..N {
            // SAFETY: entire coalesced view is readable.
            let got = unsafe { ((base + i * PAGE) as *const usize).read() };
            assert_eq!(got, i + 1);
        }
        // Unmap the middle page, then verify re-mapping it re-coalesces cleanly.
        let mid = (base + 3 * PAGE) as *mut c_void;
        assert_eq!(XMemMapPhysicalPages(mid, 1, std::ptr::null()), mid);
        assert_eq!(XMemMapPhysicalPages(mid, 1, &pages[3]), mid);
        {
            let phys = physical();
            let views: Vec<(usize, usize)> = phys
                .views
                .range(base..base + N * PAGE)
                .map(|(&a, &(sz, _))| (a, sz))
                .collect();
            assert_eq!(views, vec![(base, N * PAGE)]);
        }
        assert_eq!(XMemMapPhysicalPages(base as *mut c_void, N, std::ptr::null()), base as *mut c_void);
        assert_eq!(XMemFreePhysicalPages(N, pages.as_ptr()), 1);
    }

    #[test]
    fn private_single_pages_promote_for_dstorage_aliasing_and_unmap() {
        let pages = allocate(4);
        let reserve = |n: usize| {
            XMemVirtualAlloc(
                std::ptr::null_mut(),
                n * PAGE,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                GRAPHICS,
                PAGE_NOACCESS,
            ) as usize
        };
        let va_base = reserve(8);
        assert_ne!(va_base, 0);
        let scatter_at = [(va_base) as *mut c_void, (va_base + 2 * PAGE) as *mut c_void, (va_base + 4 * PAGE) as *mut c_void];
        // Non-adjacent pages via scatter -> routed through `apply_changes` -> `Private` when enabled.
        assert_eq!(XMemMapPhysicalPagesScatter(scatter_at.as_ptr(), 3, pages.as_ptr()), 1);
        if private_enabled() {
            let phys = physical();
            assert!(
                scatter_at.iter().all(|&a| phys.privates.contains_key(&(a as usize))),
                "non-adjacent single pages should use private backing when enabled"
            );
        }
        // 1) Write to page 0, unmap, and remap elsewhere -> contents preserved via `save_private_to_section`.
        // SAFETY: mapped RW page.
        unsafe { (scatter_at[0] as *mut usize).write(0xDEAD_BEEF_1234_5678) };
        assert_eq!(XMemMapPhysicalPages(scatter_at[0], 1, std::ptr::null()), scatter_at[0]);
        assert_eq!(
            XMemMapPhysicalPages((va_base + 6 * PAGE) as *mut c_void, 1, &pages[0]),
            (va_base + 6 * PAGE) as *mut c_void
        );
        // SAFETY: remapped page.
        assert_eq!(unsafe { ((va_base + 6 * PAGE) as *const usize).read() }, 0xDEAD_BEEF_1234_5678);

        // 2) Alias page 1 at another VA -> promotes first mapping so writes synchronize.
        let alias_target = (va_base + 7 * PAGE) as *mut c_void;
        assert_eq!(XMemMapPhysicalPagesScatter([alias_target].as_ptr(), 1, &pages[1]), 1);
        // SAFETY: both VAs alias `pages[1]` via promoted section views.
        unsafe { (scatter_at[1] as *mut u32).write(0xCAFE_BABE) };
        assert_eq!(unsafe { (alias_target as *const u32).read() }, 0xCAFE_BABE);

        // 3) DirectStorage write (`write_physical`) to page 2 while privately mapped -> promotes so VA sees it.
        assert!(write_physical(&[pages[2]], 128, b"VICTORY_DSTORAGE"));
        // SAFETY: `scatter_at[2]` is promoted to section view.
        let got = unsafe { std::slice::from_raw_parts((scatter_at[2] as *const u8).add(128), 16) };
        assert_eq!(got, b"VICTORY_DSTORAGE");

        // 4) DirectStorage write BEFORE first mapping (`page 3` unmapped) -> still maps as Private on Wine & seeds bytes.
        let extra = allocate(1);
        assert!(write_physical(&[extra[0]], 256, b"PRELOADED_TILE"));
        let seed_va = (va_base + 5 * PAGE) as *mut c_void;
        assert_eq!(XMemMapPhysicalPagesScatter([seed_va].as_ptr(), 1, extra.as_ptr()), 1);
        if private_enabled() {
            assert!(physical().privates.contains_key(&(seed_va as usize)), "preloaded un-aliased page should use Private backing");
        }
        // SAFETY: `seed_va` contains seeded section bytes.
        let got2 = unsafe { std::slice::from_raw_parts((seed_va as *const u8).add(256), 14) };
        assert_eq!(got2, b"PRELOADED_TILE");

        for &a in &[scatter_at[1], scatter_at[2], (va_base + 6 * PAGE) as *mut c_void, alias_target, seed_va] {
            assert_eq!(XMemMapPhysicalPages(a, 1, std::ptr::null()), a);
        }
        assert_eq!(XMemFreePhysicalPages(1, extra.as_ptr()), 1);
        assert_eq!(XMemFreePhysicalPages(4, pages.as_ptr()), 1);
    }

    /// Renderer port 1 (`VICTORY_PORT_PRIVATE=1`): `<4 GiB` `LOW_RESERVATIONS`
    /// split into multiple placeholders and mapped out of order (matching GTA VI's
    /// 185 MiB 32-bit graphics heap) are backed by anonymous `MEM_PRIVATE`
    /// (`MEM_WRITE_WATCH`) memory, support `GetWriteWatch`, never coalesce back
    /// into section views, and lazily promote via `promote_private_at` on interior
    /// aliasing, `write_physical`, or partial unmap.
    #[test]
    fn port_private_low_reservation_backs_privately_and_promotes_lazily() {
        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                TEST_PORT_PRIVATE.set(None);
            }
        }
        TEST_PORT_PRIVATE.set(Some(true));
        let _reset = ResetGuard;

        const TOTAL: usize = 12;
        let base = XMemVirtualAlloc(
            std::ptr::null_mut(),
            TOTAL * PAGE,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            GRAPHICS | ADDRESS_32BIT,
            PAGE_NOACCESS,
        );
        assert!(!base.is_null() && (base as usize) + TOTAL * PAGE <= (1usize << 32));
        let at = |p: usize| base.wrapping_byte_add(p * PAGE);

        // Split into 4 placeholders: [0..2), [2..3), [3..7), [7..12).
        // SAFETY: splitting our own placeholder reservation.
        unsafe {
            assert_ne!(VirtualFree(at(0), 2 * PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER), 0);
            assert_ne!(VirtualFree(at(2), PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER), 0);
            assert_ne!(VirtualFree(at(3), 4 * PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER), 0);
        }

        let pages = allocate(TOTAL);
        // Map the 4 pieces out of order (as GTA VI does for its 5 pieces).
        assert_eq!(XMemMapPhysicalPages(at(7), 5, pages[0..5].as_ptr()), at(7));
        assert_eq!(XMemMapPhysicalPages(at(0), 2, pages[5..7].as_ptr()), at(0));
        assert_eq!(XMemMapPhysicalPages(at(3), 4, pages[7..11].as_ptr()), at(3));
        assert_eq!(XMemMapPhysicalPages(at(2), 1, pages[11..12].as_ptr()), at(2));

        // All 4 pieces must stay privately backed (`PrivateKind::WriteWatch`),
        // `MEM_PRIVATE | MEM_COMMIT | PAGE_READWRITE`, with live `GetWriteWatch`.
        {
            let phys = physical();
            for p in [0, 2, 3, 7] {
                assert_eq!(
                    phys.privates.get(&(at(p) as usize)),
                    Some(&PrivateKind::WriteWatch),
                    "piece at page {p} must be WriteWatch private"
                );
            }
        }
        for p in 0..TOTAL {
            let info = query(at(p));
            assert_eq!(info.host.State, MEM_COMMIT, "page {p} committed");
            assert_eq!(info.host.Type, windows_sys::Win32::System::Memory::MEM_PRIVATE, "page {p} MEM_PRIVATE");
            assert_eq!(info.host.Protect, PAGE_READWRITE, "page {p} RW");
        }
        // Verify GetWriteWatch works on piece 0 (descriptor heap piece).
        // SAFETY: committed write-watched memory at `at(0)`.
        unsafe {
            windows_sys::Win32::System::Memory::ResetWriteWatch(at(0), 2 * PAGE);
            at(0).cast::<u64>().write_volatile(0x1122_3344_5566_7788);
            let (mut addrs, mut count, mut gran) = ([std::ptr::null_mut::<c_void>(); 16], 16usize, 0u32);
            let r = windows_sys::Win32::System::Memory::GetWriteWatch(0, at(0), 2 * PAGE, addrs.as_mut_ptr(), &mut count, &mut gran);
            assert_eq!(r, 0, "GetWriteWatch must succeed on <4 GiB private piece");
            assert!(count >= 1, "GetWriteWatch must detect CPU write");
        }

        // Write sentinel values into interior pages of pieces 2 ([3..7)) and 3 ([7..12)).
        // SAFETY: mapped RW memory.
        unsafe {
            at(5).cast::<u64>().write(0xAABB_CCDD_EEFF_0011);
            at(9).cast::<u64>().write(0x1234_5678_9ABC_DEF0);
        }

        // 1) Alias an INTERIOR page (page 5 = offset +2 inside piece [3..7)) into
        //    another reservation -> must promote entire piece [3..7) lazily and preserve data!
        let alias_res = XMemVirtualAlloc(std::ptr::null_mut(), PAGE, MEM_RESERVE | PAGES_64K, GRAPHICS, PAGE_READWRITE);
        assert!(!alias_res.is_null());
        let page5_num = pages[9]; // pages[7..11] mapped at at(3..7) -> index +2 is pages[9]
        assert_eq!(XMemMapPhysicalPages(alias_res, 1, &page5_num), alias_res);
        // SAFETY: both VAs now alias the promoted section view.
        unsafe {
            assert_eq!(alias_res.cast::<u64>().read(), 0xAABB_CCDD_EEFF_0011, "flushed private bytes visible in alias");
            alias_res.cast::<u64>().write(0x55AA_55AA_1234_5678);
            assert_eq!(at(5).cast::<u64>().read(), 0x55AA_55AA_1234_5678, "write through alias visible at original VA");
        }
        assert!(
            !physical().privates.contains_key(&(at(3) as usize)),
            "aliased piece [3..7) must be promoted out of privates"
        );
        assert_eq!(
            physical().privates.get(&(at(7) as usize)),
            Some(&PrivateKind::WriteWatch),
            "unaliased piece [7..12) must remain private"
        );

        // 2) `write_physical` (DirectStorage) into an INTERIOR page (page 9 = offset +2 inside [7..12))
        //    -> must lazily promote piece [7..12), keep existing bytes at offset 0, and show new bytes at +64!
        let page9_num = pages[2]; // pages[0..5] mapped at at(7..12) -> index +2 is pages[2]
        assert!(write_physical(&[page9_num], 64, b"PORT_PRIVATE_DS!"));
        // SAFETY: promoted section view at `at(9)`.
        unsafe {
            assert_eq!(at(9).cast::<u64>().read(), 0x1234_5678_9ABC_DEF0, "existing bytes preserved on promotion");
            let got = std::slice::from_raw_parts(at(9).cast::<u8>().add(64), 16);
            assert_eq!(got, b"PORT_PRIVATE_DS!");
        }
        assert!(
            !physical().privates.contains_key(&(at(7) as usize)),
            "write_physical target piece [7..12) must be promoted out of privates"
        );

        // 3) Partial unmap of 1 page inside a multi-page private piece ([0..2) -> unmap page 1)
        //    must preserve surviving page 0's data!
        assert_eq!(XMemMapPhysicalPages(at(1), 1, std::ptr::null()), at(1));
        assert_eq!(query(at(1)).host.State, MEM_RESERVE);
        assert_eq!(query(at(0)).host.State, MEM_COMMIT);
        // SAFETY: surviving page 0 is still mapped and retains its data.
        assert_eq!(unsafe { at(0).cast::<u64>().read() }, 0x1122_3344_5566_7788);

        // Clean up.
        assert_eq!(XMemMapPhysicalPages(alias_res, 1, std::ptr::null()), alias_res);
        assert_eq!(XMemMapPhysicalPages(base, TOTAL, std::ptr::null()), base);
        assert_eq!(XMemFreePhysicalPages(TOTAL, pages.as_ptr()), 1);
    }
}
