//! The allocator of our own Rust code: mimalloc, or the system's heap with
//! `VICTORY_ALLOCATOR=system`.
//!
//! Avoids Wine/Windows process-heap (`RtlAllocateHeap` / `RtlFreeHeap`) lock
//! contention across our worker threads while leaving the title's, C runtime's,
//! and graphics driver's heaps untouched.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU8, Ordering};

/// 0: not chosen yet; [`MIMALLOC`]; [`SYSTEM`].
static CHOICE: AtomicU8 = AtomicU8::new(0);
const MIMALLOC: u8 = 1;
const SYSTEM: u8 = 2;

/// Whether `VICTORY_ALLOCATOR` is `system`, read without allocating.
fn system_asked() -> bool {
    use windows_sys::Win32::System::Environment::GetEnvironmentVariableA;
    let mut value = [0u8; 16];
    // SAFETY: a NUL-terminated name and a buffer of the length given.
    let len = unsafe { GetEnvironmentVariableA(c"VICTORY_ALLOCATOR".as_ptr().cast(), value.as_mut_ptr(), value.len() as u32) };
    let len = len as usize;
    len > 0 && len < value.len() && value[..len].eq_ignore_ascii_case(b"system")
}

#[inline]
fn choice() -> u8 {
    let c = CHOICE.load(Ordering::Relaxed);
    if c != 0 {
        return c;
    }
    let c = if system_asked() { SYSTEM } else { MIMALLOC };
    CHOICE.store(c, Ordering::Relaxed);
    c
}

/// The allocator of our Rust code (see the module).
pub(crate) struct Heap;

// SAFETY: each call goes unchanged to one of two allocators, the same one
// for every call of the process (`choice` never changes once made).
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { if choice() == MIMALLOC { crate::port_heap::PortHeap.alloc(layout) } else { System.alloc(layout) } }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { if choice() == MIMALLOC { crate::port_heap::PortHeap.alloc_zeroed(layout) } else { System.alloc_zeroed(layout) } }
    }

    #[inline]
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on; `at` came from the same
        // allocator, as the choice does not change.
        unsafe { if choice() == MIMALLOC { crate::port_heap::PortHeap.dealloc(at, layout) } else { System.dealloc(at, layout) } }
    }

    #[inline]
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { if choice() == MIMALLOC { crate::port_heap::PortHeap.realloc(at, layout, size) } else { System.realloc(at, layout, size) } }
    }
}

/// The allocator in use, for the log.
#[allow(dead_code)]
pub(crate) fn name() -> &'static str {
    if choice() == MIMALLOC { "mimalloc" } else { "the system's heap (VICTORY_ALLOCATOR=system)" }
}

/// Release builds: our allocator stands alone. (Diagnostics builds put
/// `copystat`'s counting allocator in front of it.)
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: Heap = Heap;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_go_and_come_back() {
        let layout = Layout::from_size_align(4096, 64).unwrap();
        // SAFETY: a non-zero layout; released with the same layout.
        unsafe {
            let at = Heap.alloc_zeroed(layout);
            assert!(!at.is_null());
            assert_eq!(at as usize % 64, 0);
            assert!(std::slice::from_raw_parts(at, 4096).iter().all(|&b| b == 0));
            let grown = Heap.realloc(at, layout, 1 << 20);
            assert!(!grown.is_null());
            Heap.dealloc(grown, Layout::from_size_align(1 << 20, 64).unwrap());
        }
        assert!(matches!(CHOICE.load(Ordering::Relaxed), MIMALLOC | SYSTEM));
    }
}

