//! Renderer port #1: the title's 32-bit graphics heap as the card's own
//! memory (`VICTORY_PORT_CONSTANTS`, off by default).
//!
//! What the title does (game_scarlett_master.exe, the routine at image
//! +0x1e86440, reached at its start): one `XMemVirtualAlloc` of the five
//! sizes it is given together (kind 0x42000: a reservation of 64 KiB
//! pages, flags 7: graphics memory below 4 GiB, 185 MB at 0x34310000 in
//! every run so far), split into five placeholders (`VirtualFree` with
//! `MEM_PRESERVE_PLACEHOLDER`), each turned into graphics memory of its own
//! protection (`XMemVirtualAlloc`, kind 0x20406000, flags 0x27); then ONE
//! `XMemAllocatePhysicalPages` for all their pages and five
//! `XMemMapPhysicalPages`, in order, each from the next page of that one
//! array. `xmem` makes one section of all the pages, so the whole
//! reservation is one stretch of one section: views that follow one
//! another in memory and in the section alike. The title's 174 MB buffer at
//! 0x34e10000 (where its ring of constants lies, and what the skinning
//! passes write through one view of all of it) is in it; it is never
//! tile-mapped (`CopyPageMappings` maps the GPU heap's pages, not these).
//!
//! What the layer did with it: a host copy in the card's memory, the title's
//! writes found and sent up (17 MB a frame in ~600 pieces), what shaders
//! wrote fetched back and merged, and every constant buffer read out of it
//! (~6,000 fills a frame) either waited for flights or done on the card
//! from the copy.
//!
//! What is done here instead: the stretch is mapped once more, at an
//! address of ours (a view of the same section: the same physical pages),
//! and opened as a host heap there (`OpenExistingHeapFromAddress1`); title
//! buffers and windows of title memory in it are buffers placed in that
//! heap ([`crate::shadow::Shadow`]'s in-place form): the card reads and
//! writes the title's bytes where the title wrote them. Nothing is tracked,
//! sent up, fetched back or compared for it, and no compare or hash pass
//! of ours ever runs over it (they are for copies in the card's memory:
//! one such pass over memory shared with the PC removed the device on
//! another tree). No tile mapping is ever made into this heap (that removes
//! the device).
//!
//! Why our own view: a heap opened from an address holds the pages it was
//! opened on: the title could not unmap, decommit or protect them while it
//! stands. Opened on our view, the title's own views stay free to change.
//! When the title maps other pages at such an address, what is in place
//! there is let go (`crate::inplace::title_memory_freeing`) and the region
//! forgotten; the view of ours stays (shortcut: it is never unmapped, a
//! few hundred MB of address space at most).
//!
//! What it assumes: the CPU steps of ours that read this memory at
//! submission (fills of constant buffers, the title's buffer copies done on
//! the CPU) read what the title's CPU wrote, not what a submission still in
//! the air writes there: in place nothing tells the flights' writes, so
//! nothing waits for them. The title's constants are its CPU's; how many
//! such steps there are is on the frame-rate line ([`log`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows_sys::Win32::System::Memory as mem;

use crate::inplace::{Placed, cover, stretch};

const K64: u64 = 64 << 10;

/// The ported memory lies below this: the title's graphics memory for
/// 32-bit addresses, which only that heap is.
const LOW: u64 = 1 << 32;

/// The most bytes of one region: its pages are locked into the PC's memory
/// while the heap stands.
const MOST: u64 = 512 << 20;

fn env_tri(name: &str) -> Option<bool> {
    match std::env::var(name).ok().as_deref().map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

/// `VICTORY_PORT_PRIVATE`: Wine-only switch (default `0` when unset and
/// `VICTORY_PORT_CONSTANTS` is not `1`; auto-enabled on Wine when
/// `VICTORY_PORT_CONSTANTS=1` unless `VICTORY_PORT_PRIVATE=0`). Backs `<4 GiB`
/// graphics reservations with anonymous `MEM_PRIVATE` memory in `xmem` and
/// opens `OpenExistingHeapFromAddress1` directly on the title's address so
/// Mesa RADV `AMDGPU_GEM_USERPTR` succeeds instead of rejecting Wine `memfd`
/// `MAP_SHARED` views with `-EPERM`.
pub(crate) fn private_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Read once, here: Wine private-memory backing for renderer port #1.
    *ON.get_or_init(|| {
        if !crate::on_wine() {
            return false;
        }
        match env_tri("VICTORY_PORT_PRIVATE") {
            Some(v) => v,
            None => matches!(env_tri("VICTORY_PORT_CONSTANTS"), Some(true)),
        }
    })
}

/// `VICTORY_PORT_CONSTANTS`: off by default (`0` under Wine per AGENTS.md
/// Rule #4 until A/B proven); `1` turns renderer port #1 on (auto-enabling
/// `VICTORY_PORT_PRIVATE` on Wine unless `VICTORY_PORT_PRIVATE=0`); setting
/// `VICTORY_PORT_PRIVATE=1` on Wine also turns renderer port #1 on unless
/// `VICTORY_PORT_CONSTANTS=0`.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Read once, here: the switch of renderer port #1.
    *ON.get_or_init(|| match env_tri("VICTORY_PORT_CONSTANTS") {
        Some(v) => v,
        None => crate::on_wine() && matches!(env_tri("VICTORY_PORT_PRIVATE"), Some(true)),
    })
}

/// A stretch of title memory opened as a heap through a view of ours.
struct Region {
    start: u64,
    end: u64,
    heap: ID3D12Heap,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Region {}

static REGIONS: Mutex<Vec<Region>> = Mutex::new(Vec::new());

/// The lowest start and highest end of every region (both 0: none), for a
/// quick look on the paths that run thousands of times a frame.
static BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Since the start: regions opened, their bytes; title buffers and windows
/// placed; refused because the memory is not one stretch of a section,
/// not committed, refused by the host; regions forgotten because the title
/// mapped other pages there. Then, since the last line: fills read out of
/// ported memory on the CPU, their bytes, buffer copies on the CPU that
/// touch it, their bytes.
static STATS: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];

/// Whether `[at, at + len)` may be ported: in the title's 32-bit graphics
/// memory.
pub(crate) fn wanted(at: u64, len: u64) -> bool {
    on() && at.checked_add(len).is_some_and(|end| end <= LOW && len > 0)
}

/// Title memory `[start, start + len)` in place, if [`wanted`] and the
/// memory is one stretch of a section: a buffer placed in the region's
/// heap. `None` leaves the caller to do what it did before.
pub(crate) fn place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    if !wanted(start, len) {
        return None;
    }
    let host = crate::host::host()?;
    match place_in(&host.device, start, len) {
        Ok(placed) => {
            crate::inplace::counted(window, len);
            let n = STATS[2].fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 32 || n.is_power_of_two() {
                tracing::info!(
                    start = format_args!("{start:#x}"),
                    len,
                    window,
                    "renderer port 1: title memory in place, read and written by the card where the title has it"
                );
            }
            Some(placed)
        }
        Err((at, why)) => {
            let n = STATS[at].fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 8 || n.is_power_of_two() {
                tracing::warn!(start = format_args!("{start:#x}"), len, window, why, "renderer port 1: title memory not in place, a copy as before");
            }
            None
        }
    }
}

/// [`place_for`]'s work: the region holding the pages of `[start, start +
/// len)`, opened if none does, and a buffer placed in it. `Err` with the
/// statistic to count and why.
pub(crate) fn place_in(device: &ID3D12Device, start: u64, len: u64) -> Result<Placed, (usize, String)> {
    let at = start & !(K64 - 1);
    let end = (start + len.max(1)).next_multiple_of(K64);
    let mut regions = REGIONS.lock().unwrap_or_else(|e| e.into_inner());
    let i = match regions.iter().position(|r| r.start <= at && end <= r.end) {
        Some(i) => i,
        None => {
            let region = open_region(device, at, end)?;
            regions.push(region);
            let n = regions.len() - 1;
            let r = &regions[n];
            STATS[0].fetch_add(1, Ordering::Relaxed);
            STATS[1].fetch_add(r.end - r.start, Ordering::Relaxed);
            bounds(&regions);
            n
        }
    };
    let region = &regions[i];
    let buffer = crate::inplace::place(device, &region.heap, at - region.start, end - at).map_err(|e| (6, format!("no buffer placed in the region: {e}")))?;
    // SAFETY: a live buffer.
    let gpu = unsafe { buffer.GetGPUVirtualAddress() } + (start - at);
    Ok(Placed { buffer, heap: region.heap.clone(), gpu, bias: start - at })
}

/// Opens the stretch around `[at, end)` (64 KiB aligned) as a heap: on Wine
/// with `VICTORY_PORT_PRIVATE`, directly on privately-backed title memory via
/// `OpenExistingHeapFromAddress1` (skipping `MapViewOfFile`, which Wine backs
/// with `memfd` `MAP_SHARED` that RADV `AMDGPU_GEM_USERPTR` rejects); else
/// through a view of ours of the same section pages. Always verifies live GPU
/// readback with the mandatory 64-byte canary before accepting the heap.
fn open_region(device: &ID3D12Device, at: u64, end: u64) -> Result<Region, (usize, String)> {
    let req_bytes = end - at;
    // On Wine with `VICTORY_PORT_PRIVATE` (or in unit tests probing private
    // memory), open `[at, end)` directly when backed by committed `MEM_PRIVATE`
    // RW pages. We intentionally scope to `[at, end)` rather than expanding
    // into adjacent sub-regions of the 185 MiB 32-bit reservation (such as the
    // descriptor heap at +0x0..+0xb00000) so descriptor-heap page guards /
    // write-watches never trigger amdgpu MMU-notifier invalidations on the
    // 174 MiB buffer's userptr BO.
    let try_private = crate::on_wine() && (private_on() || cfg!(test));
    if try_private && crate::inplace::private_committed_rw(at as usize, req_bytes as usize) {
        if req_bytes > MOST {
            return Err((3, format!("{req_bytes:#x} bytes, over the most of a region")));
        }
        let heap = crate::inplace::open(device, crate::inplace::From::Part(at as usize, req_bytes as usize))
            .map_err(|e| (5, format!("refused by the host (private): {e}")))?;
        if let Err(why) = crate::inplace::verify_host_heap(device, &heap, 0, at as usize, at as usize) {
            tracing::warn!(
                start = format_args!("{at:#x}"),
                bytes = req_bytes,
                why,
                "renderer port 1 (VICTORY_PORT_PRIVATE): 64-byte GPU readback canary FAILED — releasing port heap and falling back to shadowed uploads"
            );
            drop(heap);
            return Err((5, format!("refused by 64-byte GPU canary: {why}")));
        }
        tracing::info!(
            start = format_args!("{at:#x}"),
            bytes = req_bytes,
            "renderer port 1 (VICTORY_PORT_PRIVATE): private title memory opened directly as a host heap and verified by 64-byte GPU readback canary"
        );
        return Ok(Region { start: at, end, heap });
    }

    let Some((first, bytes, section, offset)) = stretch(at as usize, req_bytes as usize) else {
        return Err((3, format!("not one stretch of a section: {:?}", cover(at as usize, req_bytes as usize))));
    };
    // The whole stretch, kept to what may be ported: the next buffer in it
    // finds the region made.
    let (mut first, mut bytes, mut offset) = (first as u64, bytes as u64, offset);
    if first < LOW && first + bytes > LOW {
        bytes = LOW.saturating_sub(first);
    }
    if bytes > MOST {
        // Only what was asked for.
        offset += at - first;
        (first, bytes) = (at, end - at);
    }
    if bytes > MOST {
        return Err((3, format!("{bytes:#x} bytes, over the most of a region")));
    }
    if first > at || first + bytes < end || offset % K64 != 0 {
        return Err((3, format!("the stretch {first:#x}+{bytes:#x} does not hold it")));
    }
    // SAFETY: the section of a view the title has; the runtime keeps its
    // handle open while a view of it is there, and the range is inside it.
    let view = unsafe { mem::MapViewOfFile(section as _, mem::FILE_MAP_WRITE, (offset >> 32) as u32, offset as u32, bytes as usize) }.Value as usize;
    if view == 0 {
        return Err((5, format!("no view of the stretch: {}", std::io::Error::last_os_error())));
    }
    let unmap = || {
        // SAFETY: our own view, nothing opened on it.
        unsafe { mem::UnmapViewOfFile(mem::MEMORY_MAPPED_VIEW_ADDRESS { Value: view as *mut _ }) };
    };
    if !committed(view, bytes as usize) {
        unmap();
        return Err((4, "pages of the stretch are not committed".to_owned()));
    }
    match crate::inplace::open(device, crate::inplace::From::Part(view, bytes as usize)) {
        Ok(heap) => {
            let heap_offset = at - first;
            let write_addr = view + heap_offset as usize;
            if let Err(why) = crate::inplace::verify_host_heap(device, &heap, heap_offset, at as usize, write_addr) {
                tracing::warn!(
                    start = format_args!("{first:#x}"),
                    bytes,
                    view = format_args!("{view:#x}"),
                    why,
                    "renderer port 1: 64-byte GPU readback canary FAILED on section view — releasing port heap and falling back to shadowed uploads"
                );
                drop(heap);
                unmap();
                return Err((5, format!("refused by 64-byte GPU canary: {why}")));
            }
            tracing::info!(
                start = format_args!("{first:#x}"),
                bytes,
                section = format_args!("{section:#x}"),
                offset = format_args!("{offset:#x}"),
                view = format_args!("{view:#x}"),
                "renderer port 1: a stretch of the title's graphics memory opened as a host heap through a view of ours (verified by 64-byte GPU canary)"
            );
            // shortcut: the view stays mapped for good (the heap holds its
            // pages while anything names it).
            Ok(Region { start: first, end: first + bytes, heap })
        }
        Err(e) => {
            unmap();
            Err((5, format!("refused by the host: {e}")))
        }
    }
}

/// Whether every page of `[at, at + len)` is committed.
fn committed(at: usize, len: usize) -> bool {
    let mut here = at;
    while here < at + len {
        // SAFETY: plain data filled in by the query.
        let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        if unsafe { mem::VirtualQuery(here as *const _, &mut info, size_of_val(&info)) } == 0 || info.State != mem::MEM_COMMIT {
            return false;
        }
        here = (info.BaseAddress as usize).saturating_add(info.RegionSize);
    }
    true
}

fn bounds(regions: &[Region]) {
    let lo = regions.iter().map(|r| r.start).min().unwrap_or(0);
    let hi = regions.iter().map(|r| r.end).max().unwrap_or(0);
    BOUNDS[0].store(lo, Ordering::Relaxed);
    BOUNDS[1].store(hi, Ordering::Relaxed);
}

/// The title maps other pages at `[at, at + len)`: the regions over it are
/// forgotten (what is placed in them is let go by the caller).
pub(crate) fn forget(at: usize, len: usize) {
    let (at, end) = (at as u64, (at as u64).saturating_add(len as u64));
    if BOUNDS[1].load(Ordering::Relaxed) <= at || BOUNDS[0].load(Ordering::Relaxed) >= end {
        return;
    }
    let mut regions = REGIONS.lock().unwrap_or_else(|e| e.into_inner());
    let before = regions.len();
    regions.retain(|r| r.end <= at || r.start >= end);
    STATS[7].fetch_add((before - regions.len()) as u64, Ordering::Relaxed);
    bounds(&regions);
}

/// Whether `[at, at + len)` touches ported memory (a quick look).
fn touches(at: usize, len: usize) -> bool {
    let hi = BOUNDS[1].load(Ordering::Relaxed);
    hi != 0 && (at as u64) < hi && (at as u64).saturating_add(len as u64) > BOUNDS[0].load(Ordering::Relaxed)
}

/// A fill of upload memory read `len` bytes at `src` on the CPU.
pub(crate) fn filled(src: usize, len: usize) {
    if touches(src, len) {
        STATS[9].fetch_add(1, Ordering::Relaxed);
        STATS[10].fetch_add(len as u64, Ordering::Relaxed);
    }
}

/// A title buffer copy was done on the CPU.
pub(crate) fn copied(dst: usize, src: usize, len: usize) {
    if touches(dst, len) || touches(src, len) {
        STATS[11].fetch_add(1, Ordering::Relaxed);
        STATS[12].fetch_add(len as u64, Ordering::Relaxed);
    }
}

/// For the frame-rate line: what is in place, and what of ours read or
/// wrote it on the CPU per frame.
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let s: Vec<u64> = STATS.iter().map(|s| s.load(Ordering::Relaxed)).collect();
    let per: Vec<f64> = STATS[9..].iter().map(|s| s.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        "renderer port 1 (VICTORY_PORT_CONSTANTS=1, VICTORY_PORT_PRIVATE={}): {} regions of the title's graphics memory in place ({} MB), {} title buffers and windows placed in them \
         (no host copy, nothing sent up or fetched back for them); per frame on the CPU: {:.0} fills read out of them ({:.1} KB), {:.1} buffer copies \
         touching them ({:.1} KB); since the start refused: {} not one stretch of a section, {} not committed, {} by the host, {} no buffer; {} regions \
         forgotten (other pages mapped there)",
        u8::from(private_on()),
        s[0],
        s[1] >> 20,
        s[2],
        per[0],
        per[1] / 1024.0,
        per[2],
        per[3] / 1024.0,
        s[3],
        s[4],
        s[5],
        s[6],
        s[7],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the title's 32-bit memory is asked for.
    #[test]
    fn only_memory_below_4_gib_is_wanted_with_the_switch() {
        // The switch is read once from the environment; tests do not set
        // it, so nothing is wanted.
        if !on() {
            assert!(!wanted(0x3431_0000, 0x1000));
        }
        let low = |at: u64, len: u64| at.checked_add(len).is_some_and(|end| end <= LOW && len > 0);
        assert!(low(0x34e1_0000, 0xae0_0000));
        assert!(!low(0xffff_0000, 0x2_0000));
        assert!(!low(0xe_1c80_0000, 0x1000));
        assert!(!low(u64::MAX, 2));
    }

    /// A stretch of a reserved section, mapped as `xmem` maps physical
    /// pages (views of consecutive pages in turn, committed), is opened
    /// through a view of ours: the card reads the bytes the title's views
    /// show, at the buffer's offset, and its writes show in them; a second
    /// buffer in the stretch is placed in the same region.
    #[test]
    fn warp_a_stretch_of_a_reserved_section_is_used_in_place_through_a_view_of_ours() {
        let _turn = crate::indirect::tests::warp_turn();
        let Some(device) = crate::inplace::tests::warp() else { return };
        if windows::core::Interface::cast::<ID3D12Device13>(&device).is_err() {
            return;
        }
        const K: usize = 64 << 10;
        // SAFETY (the whole test): the section, placeholder and views made
        // here.
        unsafe {
            let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
            let section = mem::CreateFileMappingW(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE,
                std::ptr::null(),
                mem::PAGE_READWRITE | mem::SEC_RESERVE,
                0,
                8 * K as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let hole = mem::VirtualAlloc2(process, std::ptr::null(), 8 * K, mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER, mem::PAGE_NOACCESS, std::ptr::null_mut(), 0)
                .cast::<u8>();
            assert!(!hole.is_null());
            // Two views, pages 0..3 and 3..8 of the section, in turn.
            mem::VirtualFree(hole.cast(), 3 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER);
            let mut views = Vec::new();
            for (page, n) in [(0usize, 3usize), (3, 5)] {
                let view = mem::MapViewOfFile3(section, process, hole.add(page * K).cast(), (page * K) as u64, n * K, mem::MEM_REPLACE_PLACEHOLDER, mem::PAGE_READWRITE, std::ptr::null_mut(), 0);
                assert!(!view.Value.is_null(), "{}", std::io::Error::last_os_error());
                assert!(!mem::VirtualAlloc(view.Value, n * K, mem::MEM_COMMIT, mem::PAGE_READWRITE).is_null());
                crate::inplace::title_memory_view(view.Value as usize, n * K, section as usize, (page * K) as u64);
                views.push(view);
            }
            let base = hole as u64;
            let (start, len) = (base + K as u64 + 0x40, 5 * K as u64);
            let placed = place_in(&device, start, len).unwrap_or_else(|e| panic!("not placed: {e:?}"));
            assert_eq!(placed.bias, 0x40);
            let mut rig = crate::inplace::Rig::new(&device).unwrap();
            for (i, b) in std::slice::from_raw_parts_mut(start as *mut u8, len as usize).iter_mut().enumerate() {
                *b = (i * 7 + 3) as u8;
            }
            let got = rig.fetch(&placed.buffer, placed.bias, len as usize).unwrap();
            assert!(got == std::slice::from_raw_parts(start as *const u8, len as usize), "the card reads the title's bytes, across both views");
            rig.store(&placed.buffer, placed.bias + 3 * K as u64, &[0x5a; 256]).unwrap();
            assert!(std::slice::from_raw_parts((start + 3 * K as u64) as *const u8, 256).iter().all(|&b| b == 0x5a), "the card's write shows in the title's view");
            // Another buffer in the same stretch: the same region.
            let regions = REGIONS.lock().unwrap().len();
            let second = place_in(&device, base + 6 * K as u64, 100).unwrap_or_else(|e| panic!("not placed: {e:?}"));
            assert_eq!(REGIONS.lock().unwrap().len(), regions, "one region for the stretch");
            assert_eq!(second.bias, 0);
            // The title's views may change under the heap.
            drop((placed, second));
            forget(base as usize, 8 * K);
            for view in views {
                assert!(mem::UnmapViewOfFile2(process, view, mem::MEM_PRESERVE_PLACEHOLDER) != 0, "the title's own view can be unmapped");
            }
            crate::inplace::views_gone(base as usize, 8 * K);
            mem::VirtualFree(hole.cast(), 0, mem::MEM_RELEASE);
            mem::VirtualFree(hole.add(3 * K).cast(), 0, mem::MEM_RELEASE);
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }

    /// Opens the live hardware D3D12 device (RX 6600 / RADV under Wine, or
    /// default GPU on Windows) for real GPU readback canary verification.
    fn hardware_device() -> Option<ID3D12Device> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain device creation on the default adapter.
        unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).ok()? };
        device
    }

    /// Live Wine + RX 6600 GPU canary test:
    /// 1. Reserves a 32-bit placeholder and splits it into multiple adjacent
    ///    pieces (exactly as GTA VI splits its 185 MiB `<4 GiB` heap), replaces
    ///    them with `VirtualAlloc2(..., MEM_RESERVE|MEM_COMMIT|MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE)`,
    ///    opens ONE host heap spanning all pieces via `OpenExistingHeapFromAddress1`,
    ///    verifies the mandatory 64-byte GPU `CopyBufferRegion` canary passes,
    ///    verifies live CPU writes are read back byte-exact by the GPU across
    ///    all pieces, verifies GPU writes land in CPU memory, and verifies a
    ///    `VICTORY_PORT_CBV` raw `R32_TYPELESS` SRV creates cleanly on it.
    /// 2. Also tests `VirtualFree(MEM_RELEASE)` + `VirtualAlloc(..., MEM_WRITE_WATCH)`
    ///    replacement so `GetWriteWatch` AND `OpenExistingHeapFromAddress1` both
    ///    work on the same `<4 GiB` split reservation.
    /// 3. Negative proof on Wine: backs a stretch with `CreateFileMappingW(SEC_COMMIT)`
    ///    (`memfd` `MAP_SHARED`) + `MapViewOfFile3` and proves our 64-byte GPU
    ///    canary catches RADV's disconnected zero-buffer fallback and returns
    ///    `Err` cleanly instead of rendering a black world.
    #[test]
    fn wine_live_gpu_private_port_canary_and_memfd_fallback() {
        if !crate::on_wine() {
            return;
        }
        let _turn = crate::indirect::tests::warp_turn();
        let device = hardware_device().expect("live D3D12 device under Wine");
        assert!(windows::core::Interface::cast::<ID3D12Device13>(&device).is_ok(), "vkd3d-proton exposes ID3D12Device13");
        const K: usize = 64 << 10;
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        // SAFETY: all allocations, views, and D3D12 descriptors below are owned
        // and released inside this test.
        unsafe {
            let process = windows_sys::Win32::System::Threading::GetCurrentProcess();
            let mut req = mem::MEM_ADDRESS_REQUIREMENTS {
                LowestStartingAddress: std::ptr::null_mut(),
                HighestEndingAddress: (u32::MAX as usize) as *mut std::ffi::c_void,
                Alignment: 0,
            };
            let mut ext = mem::MEM_EXTENDED_PARAMETER::default();
            ext.Anonymous1._bitfield = mem::MemExtendedParameterAddressRequirements as u64;
            ext.Anonymous2.Pointer = (&raw mut req).cast();

            // --- Case 1: VirtualAlloc2(MEM_REPLACE_PLACEHOLDER) across 3 split <4 GiB pieces ---
            let hole = mem::VirtualAlloc2(
                process,
                std::ptr::null(),
                8 * K,
                mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER,
                mem::PAGE_NOACCESS,
                &mut ext,
                1,
            )
            .cast::<u8>();
            assert!(!hole.is_null(), "32-bit placeholder alloc failed: {}", std::io::Error::last_os_error());
            assert!((hole as u64) + (8 * K) as u64 <= LOW, "must lie below 4 GiB: {hole:p}");

            // Split into 3 placeholders: [0..2K), [2K..5K), [5K..8K).
            assert_ne!(mem::VirtualFree(hole.cast(), 2 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER), 0);
            assert_ne!(mem::VirtualFree(hole.add(2 * K).cast(), 3 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER), 0);
            // Replace out of order (matching GTA VI).
            for (off, pages) in [(5 * K, 3), (0, 2), (2 * K, 3)] {
                let p = mem::VirtualAlloc2(
                    process,
                    hole.add(off).cast(),
                    pages * K,
                    mem::MEM_RESERVE | mem::MEM_COMMIT | mem::MEM_REPLACE_PLACEHOLDER,
                    mem::PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                );
                assert_eq!(p, hole.add(off).cast(), "MEM_REPLACE_PLACEHOLDER failed at +{off:#x}: {}", std::io::Error::last_os_error());
                crate::inplace::title_memory_view(p as usize, pages * K, crate::inplace::PRIVATE_SECTION, 0);
            }
            assert!(crate::inplace::private_committed_rw(hole as usize, 8 * K));

            // Place spanning pieces 1, 2, 3 (from +K+0x40 through +7K+0x40), starting while all zero
            // so the active 64-byte write-verify-restore canary runs!
            let base = hole as u64;
            let (start, len) = (base + K as u64 + 0x40, 6 * K as u64);
            let placed = place_in(&device, start, len).unwrap_or_else(|e| panic!("private place_in failed: {e:?}"));
            assert_eq!(placed.bias, 0x40);
            // Canary must have restored the zeroed head back to zeros!
            assert!(
                std::slice::from_raw_parts((base + K as u64) as *const u8, 64).iter().all(|&b| b == 0),
                "canary must restore original zero bytes"
            );

            // Prove GPU reads live CPU writes across all 3 split pieces.
            let mut rig = crate::inplace::Rig::new(&device).unwrap();
            let cpu_slice = std::slice::from_raw_parts_mut(start as *mut u8, len as usize);
            for (i, b) in cpu_slice.iter_mut().enumerate() {
                *b = (i.wrapping_mul(13).wrapping_add(0x29)) as u8;
            }
            let got = rig.fetch(&placed.buffer, placed.bias, len as usize).unwrap();
            assert_eq!(got, cpu_slice, "GPU must read exact live CPU writes across all 3 split private pieces");

            // Prove GPU writes land in live CPU memory across a piece boundary.
            let stamp = [0x5au8; 256];
            rig.store(&placed.buffer, placed.bias + 4 * K as u64, &stamp).unwrap();
            assert_eq!(
                std::slice::from_raw_parts((start + 4 * K as u64) as *const u8, 256),
                &stamp,
                "GPU CopyBufferRegion write must appear at title VA"
            );

            // Verify VICTORY_PORT_CBV compatibility: create an R32_TYPELESS RAW SRV at a 16-byte offset.
            let desc_heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                    NodeMask: 0,
                })
                .unwrap();
            let raw_srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: placed.bias / 4,
                        NumElements: 64,
                        StructureByteStride: 0,
                        Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                    },
                },
            };
            assert!(crate::port_cbv::raw_ok(placed.bias));
            device.CreateShaderResourceView(&placed.buffer, Some(&raw_srv), desc_heap.GetCPUDescriptorHandleForHeapStart());
            eprintln!("PASS case 1 (MEM_REPLACE_PLACEHOLDER 3 pieces <4 GiB @ {base:#x}): GPU read/write + canary + PORT_CBV raw SRV exact!");

            drop(placed);
            forget(base as usize, 8 * K);
            crate::inplace::views_gone(base as usize, 8 * K);
            for (off, pages) in [(0, 2), (2 * K, 3), (5 * K, 3)] {
                assert_ne!(mem::VirtualFree(hole.add(off).cast(), pages * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER), 0);
            }
            // Coalesce and release placeholder.
            assert_ne!(mem::VirtualFree(hole.cast(), 8 * K, mem::MEM_RELEASE | 1 /* MEM_COALESCE_PLACEHOLDERS */), 0);
            assert_ne!(mem::VirtualFree(hole.cast(), 0, mem::MEM_RELEASE), 0);

            // --- Case 2: VirtualFree(MEM_RELEASE) + VirtualAlloc(MEM_WRITE_WATCH) across 3 split <4 GiB pieces ---
            let hole2 = mem::VirtualAlloc2(
                process,
                std::ptr::null(),
                8 * K,
                mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER,
                mem::PAGE_NOACCESS,
                &mut ext,
                1,
            )
            .cast::<u8>();
            assert!(!hole2.is_null());
            assert_ne!(mem::VirtualFree(hole2.cast(), 2 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER), 0);
            assert_ne!(mem::VirtualFree(hole2.add(2 * K).cast(), 3 * K, mem::MEM_RELEASE | mem::MEM_PRESERVE_PLACEHOLDER), 0);
            for (off, pages) in [(5 * K, 3), (0, 2), (2 * K, 3)] {
                assert_ne!(mem::VirtualFree(hole2.add(off).cast(), 0, mem::MEM_RELEASE), 0);
                let p = mem::VirtualAlloc(
                    hole2.add(off).cast(),
                    pages * K,
                    mem::MEM_RESERVE | mem::MEM_COMMIT | MEM_WRITE_WATCH,
                    mem::PAGE_READWRITE,
                );
                assert_eq!(p, hole2.add(off).cast(), "VirtualAlloc(MEM_WRITE_WATCH) failed at +{off:#x}: {}", std::io::Error::last_os_error());
            }
            // Verify GetWriteWatch AND real `crate::watch::track` work on piece 0 (descriptor heap!).
            mem::ResetWriteWatch(hole2.cast(), 2 * K);
            hole2.write_volatile(0x42);
            let (mut ww_addrs, mut ww_count, mut ww_gran) = ([std::ptr::null_mut::<std::ffi::c_void>(); 16], 16usize, 0u32);
            let ww_res = mem::GetWriteWatch(0, hole2.cast(), 2 * K, ww_addrs.as_mut_ptr(), &mut ww_count, &mut ww_gran);
            assert_eq!(ww_res, 0, "GetWriteWatch must succeed on VirtualAlloc(MEM_WRITE_WATCH) piece");
            assert!(ww_count >= 1, "GetWriteWatch must report our write (count={ww_count})");
            assert!(
                crate::watch::track(hole2 as usize, 2 * K, true).is_some(),
                "watch::track must return Some on VirtualAlloc(MEM_WRITE_WATCH) piece (required by descriptor.rs!)"
            );

            // Verify OpenExistingHeapFromAddress1 + GPU canary + live read/write across pieces 1 & 2 (spanning boundary)!
            let ww_start = hole2 as u64 + 2 * K as u64;
            let ww_len = 6 * K as u64;
            let placed2 = place_in(&device, ww_start, ww_len).unwrap_or_else(|e| panic!("MEM_WRITE_WATCH place_in failed: {e:?}"));
            eprintln!("Case 2 (MEM_WRITE_WATCH 3 pieces <4 GiB @ {ww_start:#x}): place_in = Ok({:#x})", placed2.gpu);
            // GPU write into a NEVER-CPU-TOUCHED page (tests UFFD_WP + AMDGPU_GEM_USERPTR write fault!).
            let untouched_stamp = [0x9du8; 256];
            rig.store(&placed2.buffer, 5 * K as u64, &untouched_stamp).unwrap();
            assert_eq!(
                std::slice::from_raw_parts((ww_start + 5 * K as u64) as *const u8, 256),
                &untouched_stamp,
                "GPU CopyBufferRegion write into untouched MEM_WRITE_WATCH page must land in CPU memory"
            );
            // CPU write across pieces 1 & 2 -> GPU readback exact.
            let slice2 = std::slice::from_raw_parts_mut(ww_start as *mut u8, 4 * K);
            for (i, b) in slice2.iter_mut().enumerate() {
                *b = (i.wrapping_mul(17).wrapping_add(0x33)) as u8;
            }
            let got2 = rig.fetch(&placed2.buffer, 0, 4 * K).unwrap();
            assert_eq!(got2, slice2, "GPU must read exact bytes from MEM_WRITE_WATCH private heap");
            eprintln!("PASS case 2 (MEM_WRITE_WATCH + watch::track + untouched GPU write + CPU->GPU read): exact!");
            drop(placed2);
            forget(ww_start as usize, ww_len as usize);
            // Verify promoting/unmapping back to placeholder + MapViewOfFile3 works cleanly!
            let promo_sec = mem::CreateFileMappingW(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE,
                std::ptr::null(),
                mem::PAGE_READWRITE | mem::SEC_COMMIT,
                0,
                (3 * K) as u32,
                std::ptr::null(),
            );
            assert!(!promo_sec.is_null());
            assert_ne!(mem::VirtualFree(hole2.add(2 * K).cast(), 0, mem::MEM_RELEASE), 0);
            let ph = mem::VirtualAlloc2(
                process,
                hole2.add(2 * K).cast(),
                3 * K,
                mem::MEM_RESERVE | mem::MEM_RESERVE_PLACEHOLDER,
                mem::PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            );
            assert_eq!(ph, hole2.add(2 * K).cast(), "re-creating placeholder after MEM_RELEASE failed: {}", std::io::Error::last_os_error());
            let mv = mem::MapViewOfFile3(promo_sec, process, ph, 0, 3 * K, mem::MEM_REPLACE_PLACEHOLDER, mem::PAGE_READWRITE, std::ptr::null_mut(), 0);
            assert_eq!(mv.Value, ph, "MapViewOfFile3 after placeholder restore failed: {}", std::io::Error::last_os_error());
            assert_ne!(mem::UnmapViewOfFile2(process, mv, mem::MEM_PRESERVE_PLACEHOLDER), 0);
            windows_sys::Win32::Foundation::CloseHandle(promo_sec);
            for off in [0, 2 * K, 5 * K] {
                assert_ne!(mem::VirtualFree(hole2.add(off).cast(), 0, mem::MEM_RELEASE), 0);
            }

            // --- Case 3: Negative canary proof on Wine memfd MAP_SHARED ---
            let section = mem::CreateFileMappingW(
                windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE,
                std::ptr::null(),
                mem::PAGE_READWRITE | mem::SEC_COMMIT,
                0,
                (4 * K) as u32,
                std::ptr::null(),
            );
            assert!(!section.is_null());
            let view = mem::MapViewOfFile(section, mem::FILE_MAP_WRITE, 0, 0, 4 * K);
            assert!(!view.Value.is_null());
            crate::inplace::title_memory_view(view.Value as usize, 4 * K, section as usize, 0);
            let res = place_in(&device, view.Value as u64, (4 * K) as u64);
            eprintln!("Case 3 (Wine memfd MAP_SHARED negative canary): {:?}", res.as_ref().err());
            assert!(
                res.is_err(),
                "64-byte GPU canary MUST reject Wine memfd MAP_SHARED disconnected fallback (preventing black world)"
            );
            crate::inplace::views_gone(view.Value as usize, 4 * K);
            mem::UnmapViewOfFile(view);
            windows_sys::Win32::Foundation::CloseHandle(section);
        }
    }
}
