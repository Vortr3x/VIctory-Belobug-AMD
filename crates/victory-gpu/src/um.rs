//! Linux Unified Memory (Tier 2) via local-ICD patched Mesa RADV
//! (`VkMemoryAliasInfoRADV`, `sType = 1000999001`).
//!
//! Maps Vulkan BOs directly at title virtual addresses in `[4 MiB, 128 GiB)`
//! and exposes them as D3D12 placed mirrors so GPU reads/writes hit title memory
//! in place — dropping write-watch, `VirtualProtect`, VEH guard faults, and
//! `Shadow::take()` copies to ~0 ms/frame.
//!
//! Switch-gated via `VICTORY_UM=auto|1|0` (default `auto`):
//! - `auto` (default): probes `VkMemoryAliasInfoRADV` once; activates
//!   automatically on patched Mesa RADV and falls back seamlessly to Wave-4 on
//!   stock Mesa / non-AMD / Windows.
//! - `1`: forces probe and logs a warning if the driver lacks UM support (still
//!   falls back cleanly instead of aborting).
//! - `0`: disables UM without loading Vulkan.
//!
//! VRAM split is computed dynamically (`kept = (reached / 2).clamp(3 GiB, 10 GiB)`,
//! overridable via `VICTORY_UM_VRAM_MB`) so 8 GiB RX 6600 cards get ~4 GiB paged
//! UM title VRAM + ~4 GiB host D3D12 textures/RTs with full ReBAR kept ON.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows_sys::Win32::System::Memory as mem;

use crate::inplace::Placed;

mod cpu_reservation;
pub mod lazy;
pub(crate) mod residency;
pub use residency::window_on_card;
pub(crate) use cpu_reservation::{cpu_ask, cpu_pointer};

const K64: usize = 64 << 10;

pub const CELL: usize = 4 << 20;
pub const SPACE: (usize, usize) = (CELL, 1 << 37);

const APPLICATION_INFO: u32 = 0;
const INSTANCE_CREATE_INFO: u32 = 1;
const DEVICE_QUEUE_CREATE_INFO: u32 = 2;
const DEVICE_CREATE_INFO: u32 = 3;
const MEMORY_ALLOCATE_INFO: u32 = 5;
const EXPORT_MEMORY_ALLOCATE_INFO: u32 = 1_000_072_002;
const MEMORY_MAP_INFO: u32 = 1_000_271_000;
const MEMORY_UNMAP_INFO: u32 = 1_000_271_001;
const MEMORY_ALIAS_INFO_RADV: u32 = 1_000_999_001;
const API_1_4: u32 = (1 << 22) | (4 << 12);
const OPAQUE_WIN32: u32 = 2;
const DEVICE_LOCAL: u32 = 1;
const HOST_VISIBLE: u32 = 2;
const HOST_COHERENT: u32 = 4;
const HOST_CACHED: u32 = 8;
const READ_WRITE: u32 = 3;
const ALIAS_SPACE: u32 = 0x8000_0000;
const HIDDEN: u32 = 0x4000_0000;
const REVEAL: u32 = 0x2000_0000;
const NODE_TEST: u32 = 0x1000_0000;
const PAGED: u32 = 0x0800_0000;
const PLACE: u32 = 0x0400_0000;
const ON_CARD: u32 = 0x0200_0000;
const USAGE: u32 = 0x0100_0000;
const STRIDE: usize = 2 << 30;
const CHUNK: usize = 0xf000_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Auto,
    Force,
    Off,
}

const AUTO_SERIES_X_MIN_GTT: u64 = 10 << 30;

/// Returns `true` when `victory run` is running with the Series X console
/// profile (explicit `--console series-x`, or `run` without `--console` since
/// `victory run` defaults to `Console::SeriesX`).
fn is_series_x_run() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let mut is_run = false;
    let mut console_arg: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            break;
        }
        if a == "run" && !is_run {
            is_run = true;
        } else if a == "--console" {
            if let Some(val) = args.get(i + 1) {
                console_arg = Some(val.as_str());
                i += 1;
            }
        } else if let Some(val) = a.strip_prefix("--console=") {
            console_arg = Some(val);
        }
        i += 1;
    }
    match console_arg {
        Some(v) => v.eq_ignore_ascii_case("series-x"),
        None => is_run,
    }
}

/// `VICTORY_UM`: `auto` (default), `1`, or `0`.
fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_UM").ok().as_deref().map(str::trim) {
        Some("0") | Some("off") | Some("false") => Mode::Off,
        Some("1") | Some("on") | Some("true") => Mode::Force,
        _ => Mode::Auto,
    })
}

/// Dynamic VRAM budget for UM title pools given total ReBAR `reached` bytes.
/// Keeps `kept = (reached / 2).clamp(3 GiB, 10 GiB)` for host D3D12 textures/RTs
/// so 8 GiB RX 6600 gets ~4.0 GiB paged UM title VRAM + ~4.0 GiB host textures.
/// `VICTORY_UM_VRAM_MB` overrides the title VRAM budget directly (in MiB; `0`
/// keeps title pools in system RAM).
fn card_title_budget(reached: u64) -> u64 {
    static OVERRIDE_MB: OnceLock<Option<u64>> = OnceLock::new();
    if let Some(mb) = *OVERRIDE_MB.get_or_init(|| {
        std::env::var("VICTORY_UM_VRAM_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
    }) {
        return (mb << 20).min(reached.saturating_sub(1 << 30));
    }
    let kept = (reached / 2).clamp(3 << 30, 10 << 30);
    reached.saturating_sub(kept).max(CARD_FOR_TITLE_AT_LEAST)
}

#[repr(C)]
struct ApplicationInfo {
    kind: u32,
    next: *const c_void,
    name: *const u8,
    version: u32,
    engine: *const u8,
    engine_version: u32,
    api: u32,
}

#[repr(C)]
struct InstanceCreateInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    application: *const ApplicationInfo,
    layers: u32,
    layer_names: *const *const u8,
    extensions: u32,
    extension_names: *const *const u8,
}

#[repr(C)]
struct DeviceProperties {
    api: u32,
    driver: u32,
    vendor: u32,
    device: u32,
    kind: u32,
    name: [u8; 256],
    rest: [u64; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryType {
    flags: u32,
    heap: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryHeap {
    size: u64,
    flags: u32,
}

#[repr(C)]
struct MemoryProperties {
    types: u32,
    kinds: [MemoryType; 32],
    heaps: u32,
    heap: [MemoryHeap; 16],
}

#[repr(C)]
struct QueueCreateInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    family: u32,
    count: u32,
    priorities: *const f32,
}

#[repr(C)]
struct DeviceCreateInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    queues: u32,
    queue_infos: *const QueueCreateInfo,
    layers: u32,
    layer_names: *const *const u8,
    extensions: u32,
    extension_names: *const *const u8,
    features: *const c_void,
}

#[repr(C)]
struct ExportInfo {
    kind: u32,
    next: *const c_void,
    handles: u32,
}

#[repr(C)]
struct AllocateInfo {
    kind: u32,
    next: *const c_void,
    size: u64,
    memory_type: u32,
}

#[repr(C)]
struct AliasInfo {
    kind: u32,
    next: *const c_void,
    address: *mut c_void,
    size: u64,
    protection: u32,
}

#[repr(C)]
struct MapInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    memory: u64,
    offset: u64,
    size: u64,
}

#[repr(C)]
struct UnmapInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    memory: u64,
}

type CreateInstance =
    unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut usize) -> i32;
type DestroyInstance = unsafe extern "system" fn(usize, *const c_void);
type EnumerateDevices = unsafe extern "system" fn(usize, *mut u32, *mut usize) -> i32;
type GetProperties = unsafe extern "system" fn(usize, *mut DeviceProperties);
type GetMemoryProperties = unsafe extern "system" fn(usize, *mut MemoryProperties);
type CreateDevice =
    unsafe extern "system" fn(usize, *const DeviceCreateInfo, *const c_void, *mut usize) -> i32;
type DestroyDevice = unsafe extern "system" fn(usize, *const c_void);
type Allocate =
    unsafe extern "system" fn(usize, *const AllocateInfo, *const c_void, *mut u64) -> i32;
type Free = unsafe extern "system" fn(usize, u64, *const c_void);
type Map = unsafe extern "system" fn(usize, u64, u64, u64, u32, *mut *mut c_void) -> i32;
type Map2 = unsafe extern "system" fn(usize, *const MapInfo, *mut *mut c_void) -> i32;
type Unmap2 = unsafe extern "system" fn(usize, *const UnmapInfo) -> i32;

pub(crate) static VRAM_READ: AtomicU64 = AtomicU64::new(0);

static VRAM_LOW: AtomicUsize = AtomicUsize::new(usize::MAX);
static VRAM_HIGH: AtomicUsize = AtomicUsize::new(0);

struct Pool {
    vram: bool,
    paged: bool,
    card: bool,
    memory: u64,
    window: usize,
    bytes: u64,
    views: u64,
    dead: bool,
    places: Vec<(usize, usize)>,
}

struct State {
    pools: Vec<Option<Pool>>,
    views: BTreeMap<usize, (usize, u32, u64)>,
    spans: BTreeMap<usize, usize>,
    cpu_spans: BTreeMap<usize, usize>,
    mirrors: BTreeMap<usize, (ID3D12Heap, ID3D12Resource, u64)>,
    phases: BTreeMap<(usize, u64), ID3D12Resource>,
    refused: bool,
    seq: u64,
    changed: VecDeque<(u64, usize, usize)>,
}

const CHANGES: usize = 1 << 16;

impl State {
    fn touched(&mut self, at: usize, len: usize) {
        self.seq += 1;
        if self.changed.len() == CHANGES {
            self.changed.pop_front();
        }
        self.changed.push_back((self.seq, at, len));
    }
}

struct Um {
    device: usize,
    allocate: Allocate,
    free: Free,
    map: Map,
    map2: Map2,
    unmap2: Unmap2,
    ram: u32,
    vram: Option<(u32, u64)>,
    anchor: u64,
    state: Mutex<State>,
}

// SAFETY: Vulkan device handle and function pointers are process-wide; mutable
// state is synchronized behind `Mutex<State>`.
unsafe impl Send for Um {}
unsafe impl Sync for Um {}

static STATS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static LIVE_VRAM: AtomicU64 = AtomicU64::new(0);

const CARD_FOR_TITLE_AT_LEAST: u64 = 1 << 30;

const PAGES: usize = 1 << 21;
static COVER: [AtomicU64; PAGES / 64] = [const { AtomicU64::new(0) }; PAGES / 64];
static WANTED: AtomicU64 = AtomicU64::new(0);
static MIRRORED: AtomicU64 = AtomicU64::new(0);
static MIRROR_GPU: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static MIRROR_BUFFER: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
static MIRROR_HEAP: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];
static CARD_WORDS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static SHOWN: [AtomicU64; PAGES / 64] = [const { AtomicU64::new(0) }; PAGES / 64];
static CARD: [AtomicU64; PAGES / 64] = [const { AtomicU64::new(0) }; PAGES / 64];
// The alias ABI installs 4 KiB pages, including partial console (64 KiB)
// pages. Counting the enclosing console page would misattribute its RAM
// neighbours to the BAR and would not prove a complete GPU mapping.
const PTE: usize = 4096;
static VRAM_PTES: [AtomicU64; SPACE.1 / (64 * PTE)] =
    [const { AtomicU64::new(0) }; SPACE.1 / (64 * PTE)];

fn pte_words(a: usize, b: usize) -> impl Iterator<Item = (usize, u64)> {
    let (first, end) = (a / PTE, b.div_ceil(PTE));
    (first / 64..end.div_ceil(64)).map(move |i| {
        let lo = first.saturating_sub(i * 64);
        let hi = (end - i * 64).min(64);
        (i, (u64::MAX << lo) & (u64::MAX >> (64 - hi)))
    })
}

fn mark_vram(at: usize, len: usize, set: bool) {
    let (a, b) = (at.max(SPACE.0), at.saturating_add(len).min(SPACE.1));
    if a >= b {
        return;
    }
    if set {
        VRAM_LOW.fetch_min(a, Ordering::Relaxed);
        VRAM_HIGH.fetch_max(b, Ordering::Relaxed);
    }
    for (i, mask) in pte_words(a, b) {
        if mask == u64::MAX {
            VRAM_PTES[i].store(if set { mask } else { 0 }, Ordering::Release);
        } else if set {
            VRAM_PTES[i].fetch_or(mask, Ordering::Release);
        } else {
            VRAM_PTES[i].fetch_and(!mask, Ordering::Release);
        }
    }
}

static REFUSED: AtomicBool = AtomicBool::new(false);

fn pages(at: usize, len: usize) -> std::ops::Range<usize> {
    (at >> 16)..(at.saturating_add(len).saturating_add(K64 - 1) >> 16).min(PAGES)
}

fn mark(map: &[AtomicU64], at: usize, len: usize, on: bool) {
    for page in pages(at, len) {
        let bit = 1u64 << (page % 64);
        if on {
            map[page / 64].fetch_or(bit, Ordering::Release);
        } else {
            map[page / 64].fetch_and(!bit, Ordering::Release);
        }
    }
}

fn marked(map: &[AtomicU64], at: usize, len: usize) -> impl Iterator<Item = bool> + '_ {
    pages(at, len.max(1)).map(|page| map[page / 64].load(Ordering::Acquire) & (1 << (page % 64)) != 0)
}

fn inside(at: usize, len: usize) -> bool {
    at >= SPACE.0 && at.checked_add(len.max(1)).is_some_and(|end| end <= SPACE.1)
}

fn card(pool: &Pool) {
    let alone = pool.vram && !pool.dead && pool.places.len() == 1;
    for &(at, len) in &pool.places {
        mark(&CARD, at, len, alone);
    }
}

fn recover(state: &State, at: usize, len: usize) {
    let first = at >> 16;
    let last = (at.saturating_add(len).saturating_add(K64 - 1) >> 16).min(PAGES);
    for page in first..last {
        let bit = 1u64 << (page % 64);
        if covered(state, page << 16, (page + 1) << 16) {
            COVER[page / 64].fetch_or(bit, Ordering::Release);
        } else {
            COVER[page / 64].fetch_and(!bit, Ordering::Release);
        }
    }
}

fn want(at: usize, len: usize) {
    if at < SPACE.0 || len == 0 {
        return;
    }
    let first = (at - SPACE.0) / STRIDE;
    let last = (at + len - 1 - SPACE.0) / STRIDE;
    for chunk in first..=last.min(63) {
        WANTED.fetch_or(1 << chunk, Ordering::Release);
    }
}

pub(crate) fn covers(at: u64, len: u64) -> bool {
    let end = at.saturating_add(len.max(1));
    if at < SPACE.0 as u64 || end > SPACE.1 as u64 {
        return false;
    }
    let (first, last) = ((at >> 16) as usize, ((end - 1) >> 16) as usize);
    (first..=last).all(|page| COVER[page / 64].load(Ordering::Acquire) & (1 << (page % 64)) != 0)
}

pub(crate) fn gpu_at(at: u64, len: u64) -> Option<u64> {
    if !covers(at, len) {
        return None;
    }
    let chunk = (at as usize - SPACE.0) / STRIDE;
    let base = (SPACE.0 + chunk * STRIDE) as u64;
    if at - base + len > CHUNK as u64 {
        return None;
    }
    match MIRROR_GPU.get(chunk)?.load(Ordering::Acquire) {
        0 => None,
        gpu => {
            lazy::want(at as usize, len as usize);
            residency::heat(at as usize, len as usize);
            Some(gpu + (at - base))
        }
    }
}

#[allow(dead_code)]
pub(crate) fn mirror_at(at: u64, len: u64) -> Option<(ID3D12Resource, u64)> {
    if !covers(at, len) {
        return None;
    }
    let found = mirror_over(at, len)?;
    lazy::want(at as usize, len as usize);
    Some(found)
}

pub(crate) fn mirror_over(at: u64, len: u64) -> Option<(ID3D12Resource, u64)> {
    if at < SPACE.0 as u64 || at.saturating_add(len) > SPACE.1 as u64 {
        return None;
    }
    let chunk = (at as usize - SPACE.0) / STRIDE;
    let base = SPACE.0 + chunk * STRIDE;
    let offset = at - base as u64;
    if offset + len > CHUNK.min(SPACE.1 - base) as u64 {
        return None;
    }
    if let Some((_, buffer, _)) = mirrored(chunk) {
        return Some((buffer, offset));
    }
    let um = get()?;
    let mut state = um.state();
    if !state.mirrors.contains_key(&chunk) {
        if state.refused {
            return None;
        }
        mirror(&mut state, chunk)?;
    }
    let (_, buffer, _) = state.mirrors.get(&chunk)?;
    Some((buffer.clone(), offset))
}

#[allow(dead_code)]
pub(crate) fn mirrors() -> Vec<(usize, ID3D12Resource, u64)> {
    let Some(um) = get() else {
        return Vec::new();
    };
    let state = um.state();
    state
        .mirrors
        .iter()
        .map(|(&chunk, (_, buffer, _))| {
            (
                chunk,
                buffer.clone(),
                CHUNK.min(SPACE.1 - SPACE.0 - chunk * STRIDE) as u64,
            )
        })
        .collect()
}

#[allow(dead_code)]
pub(crate) fn mirror_wanted() {
    let missing = WANTED.load(Ordering::Acquire) & !MIRRORED.load(Ordering::Acquire);
    if missing == 0 {
        return;
    }
    let Some(um) = get() else {
        return;
    };
    let mut state = um.state();
    if state.refused {
        return;
    }
    for chunk in 0..64 {
        if missing & (1 << chunk) != 0 && mirror(&mut state, chunk).is_none() {
            return;
        }
    }
}

#[allow(dead_code)]
pub(crate) fn own(bytes: usize, card: bool) -> Option<usize> {
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const REACH: usize = 0xE000_0000;
    get()?;
    let (lowest, highest) = if card {
        (REACH, SPACE.1)
    } else {
        (SPACE.0, REACH)
    };
    let mut requirements = mem::MEM_ADDRESS_REQUIREMENTS {
        LowestStartingAddress: lowest as *mut c_void,
        HighestEndingAddress: (highest - 1) as *mut c_void,
        Alignment: CELL,
    };
    let mut parameter = mem::MEM_EXTENDED_PARAMETER::default();
    parameter.Anonymous1._bitfield = mem::MemExtendedParameterAddressRequirements as u64;
    parameter.Anonymous2.Pointer = (&raw mut requirements).cast();
    let bytes = bytes.next_multiple_of(CELL);
    let at = unsafe {
        mem::VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null_mut(),
            bytes,
            mem::MEM_RESERVE | mem::MEM_COMMIT,
            mem::PAGE_READWRITE,
            &mut parameter,
            1,
        )
    } as usize;
    if at == 0 {
        return None;
    }
    let (id, _) = pool(bytes as u64, card, false)?;
    if !alias(id, 0, bytes, at) {
        pool_gone(id);
        return None;
    }
    span(at, bytes);
    Some(at)
}

fn symbol<T: Copy>(library: *mut c_void, name: &std::ffi::CStr) -> Option<T> {
    assert_eq!(size_of::<T>(), size_of::<usize>());
    let at = unsafe { GetProcAddress(library, name.as_ptr().cast()) }?;
    Some(unsafe { std::mem::transmute_copy(&at) })
}

fn card_memory(memory: &MemoryProperties) -> Option<(u32, u64)> {
    let kinds = &memory.kinds[..memory.types as usize];
    let kind = kinds
        .iter()
        .position(|k| k.flags == DEVICE_LOCAL | HOST_VISIBLE | HOST_COHERENT)?;
    let reached = memory.heap[kinds[kind].heap as usize].size;
    if reached < 4 << 30 {
        tracing::warn!(
            mb = reached >> 20,
            "unified memory: the CPU reaches too little of the card's own memory (resizable BAR off); title memory stays in RAM"
        );
        return None;
    }
    let room = card_title_budget(reached);
    if room == 0 {
        tracing::info!(
            rebar_mb = reached >> 20,
            "unified memory: VICTORY_UM_VRAM_MB=0; title memory stays in RAM"
        );
        return None;
    }
    Some((kind as u32, room))
}

fn load() -> Option<Um> {
    let mode = mode();
    if mode == Mode::Off {
        tracing::info!("unified memory: off (VICTORY_UM=0); using Wave-4 copy/write-watch path");
        return None;
    }
    crate::port_heap::said();
    let library = unsafe { LoadLibraryA(c"vulkan-1.dll".as_ptr().cast()) };
    if library.is_null() {
        if mode == Mode::Force {
            tracing::warn!("unified memory: vulkan-1.dll not found; falling back to Wave-4 path");
        }
        return None;
    }
    let create_instance: CreateInstance = symbol(library, c"vkCreateInstance")?;
    let destroy_instance: Option<DestroyInstance> = symbol(library, c"vkDestroyInstance");
    let enumerate: EnumerateDevices = symbol(library, c"vkEnumeratePhysicalDevices")?;
    let properties: GetProperties = symbol(library, c"vkGetPhysicalDeviceProperties")?;
    let memory_properties: GetMemoryProperties =
        symbol(library, c"vkGetPhysicalDeviceMemoryProperties")?;
    let create_device: CreateDevice = symbol(library, c"vkCreateDevice")?;
    let destroy_device: Option<DestroyDevice> = symbol(library, c"vkDestroyDevice");
    let allocate: Allocate = symbol(library, c"vkAllocateMemory")?;
    let free: Free = symbol(library, c"vkFreeMemory")?;
    let map: Map = symbol(library, c"vkMapMemory")?;
    let map2: Map2 = symbol(library, c"vkMapMemory2")?;
    let unmap2: Unmap2 = symbol(library, c"vkUnmapMemory2")?;

    let application = ApplicationInfo {
        kind: APPLICATION_INFO,
        next: std::ptr::null(),
        name: c"victory".as_ptr().cast(),
        version: 0,
        engine: c"victory".as_ptr().cast(),
        engine_version: 0,
        api: API_1_4,
    };
    let instance_info = InstanceCreateInfo {
        kind: INSTANCE_CREATE_INFO,
        next: std::ptr::null(),
        flags: 0,
        application: &application,
        layers: 0,
        layer_names: std::ptr::null(),
        extensions: 0,
        extension_names: std::ptr::null(),
    };
    let mut instance = 0usize;
    if unsafe { create_instance(&instance_info, std::ptr::null(), &mut instance) } != 0 {
        return None;
    }
    let cleanup_instance = |inst: usize| {
        if let Some(destroy) = destroy_instance {
            unsafe { destroy(inst, std::ptr::null()) };
        }
    };
    let mut count = 8u32;
    let mut devices = [0usize; 8];
    unsafe { enumerate(instance, &mut count, devices.as_mut_ptr()) };
    let mut picked = None;
    for &physical in &devices[..count.min(8) as usize] {
        let mut p: DeviceProperties = unsafe { std::mem::zeroed() };
        unsafe { properties(physical, &mut p) };
        if p.vendor == 0x1002 && p.kind == 2 {
            picked = Some(physical);
            break;
        }
    }
    let Some(physical) = picked else {
        cleanup_instance(instance);
        if mode == Mode::Force {
            tracing::warn!("unified memory: no discrete AMD Vulkan GPU found; falling back to Wave-4 path");
        }
        return None;
    };
    let mut memory: MemoryProperties = unsafe { std::mem::zeroed() };
    unsafe { memory_properties(physical, &mut memory) };
    let kinds = &memory.kinds[..memory.types.min(32) as usize];
    let Some(ram) = kinds
        .iter()
        .position(|k| k.flags == HOST_VISIBLE | HOST_COHERENT | HOST_CACHED)
        .map(|i| i as u32)
    else {
        cleanup_instance(instance);
        return None;
    };
    let gtt_bytes = memory.heap[kinds[ram as usize].heap as usize].size;
    if mode == Mode::Auto && gtt_bytes < AUTO_SERIES_X_MIN_GTT && is_series_x_run() {
        cleanup_instance(instance);
        tracing::info!(
            gtt_mb = gtt_bytes >> 20,
            min_gtt_mb = AUTO_SERIES_X_MIN_GTT >> 20,
            "unified memory: auto-disabled for --console series-x on <10 GiB GTT host \
             (series-x UM pools touch ~7.1 GiB up front and can deadlock vkd3d_queue); \
             use --console series-s (or >=24 GiB RAM / VICTORY_UM=1); falling back to Wave-4 path"
        );
        return None;
    }
    let vram = card_memory(&memory);

    let priority = 1.0f32;
    let queue = QueueCreateInfo {
        kind: DEVICE_QUEUE_CREATE_INFO,
        next: std::ptr::null(),
        flags: 0,
        family: 0,
        count: 1,
        priorities: &priority,
    };
    let extension = c"VK_KHR_external_memory_win32".as_ptr().cast::<u8>();
    let device_info = DeviceCreateInfo {
        kind: DEVICE_CREATE_INFO,
        next: std::ptr::null(),
        flags: 0,
        queues: 1,
        queue_infos: &queue,
        layers: 0,
        layer_names: std::ptr::null(),
        extensions: 1,
        extension_names: &extension,
        features: std::ptr::null(),
    };
    let mut device = 0usize;
    if unsafe { create_device(physical, &device_info, std::ptr::null(), &mut device) } != 0 {
        cleanup_instance(instance);
        return None;
    }
    let teardown = |dev: usize, anchor: u64| {
        if anchor != 0 {
            unsafe { free(dev, anchor, std::ptr::null()) };
        }
        if let Some(destroy) = destroy_device {
            unsafe { destroy(dev, std::ptr::null()) };
        }
        cleanup_instance(instance);
    };
    let mut um = Um {
        device,
        allocate,
        free,
        map,
        map2,
        unmap2,
        ram,
        vram,
        anchor: 0,
        state: Mutex::new(State {
            pools: Vec::new(),
            views: BTreeMap::new(),
            spans: BTreeMap::new(),
            cpu_spans: BTreeMap::new(),
            mirrors: BTreeMap::new(),
            phases: BTreeMap::new(),
            refused: false,
            seq: 0,
            changed: VecDeque::new(),
        }),
    };
    let Some((anchor, window, _)) = um.memory(K64 as u64, false) else {
        teardown(device, 0);
        return None;
    };
    um.anchor = anchor;
    let probe = unsafe {
        mem::VirtualAlloc(
            std::ptr::null(),
            K64,
            mem::MEM_RESERVE | mem::MEM_COMMIT,
            mem::PAGE_READWRITE,
        )
    };
    if probe.is_null() {
        teardown(device, anchor);
        return None;
    }
    let shown = um.show(anchor, 0, K64, probe as usize)
        && unsafe {
            (window as *mut u64).write_volatile(0x756e_6966_6965_6421);
            (probe as *const u64).read_volatile() == 0x756e_6966_6965_6421
        };
    if shown {
        um.hide(probe as usize, K64);
    }
    unsafe { mem::VirtualFree(probe, 0, mem::MEM_RELEASE) };
    if !shown {
        teardown(device, anchor);
        if mode == Mode::Force {
            tracing::warn!(
                "unified memory: driver lacks VkMemoryAliasInfoRADV support; falling back to Wave-4 path"
            );
        } else {
            tracing::info!(
                "unified memory: stock Mesa / driver without VkMemoryAliasInfoRADV; using Wave-4 path"
            );
        }
        return None;
    }
    if !um.declare(SPACE.0, SPACE.1 - SPACE.0) {
        teardown(device, anchor);
        tracing::warn!("unified memory: driver refused SPACE declaration; falling back to Wave-4 path");
        return None;
    }
    if !lazy::probe(&um) || !lazy::probe_card(&um) {
        teardown(device, anchor);
        tracing::warn!(
            "unified memory: driver does not support lazy page mapping; falling back to Wave-4 path"
        );
        return None;
    }
    tracing::info!(
        ram,
        vram = ?vram.map(|(kind, _)| kind),
        card_mb_for_title = vram.map_or(0, |(_, room)| room >> 20),
        "unified memory: active (VkMemoryAliasInfoRADV detected); title graphics memory is the card driver's own"
    );
    Some(um)
}

fn get() -> Option<&'static Um> {
    static UM: OnceLock<Option<Um>> = OnceLock::new();
    UM.get_or_init(load).as_ref()
}

/// Whether Linux Unified Memory (`VkMemoryAliasInfoRADV`) is active in this
/// process. Triggers the one-time driver probe on first call unless
/// `VICTORY_UM=0`.
pub fn enabled() -> bool {
    get().is_some()
}

/// Summary of the active Unified Memory device, for diagnostics and probes.
pub fn status() -> Option<(u32, Option<(u32, u64)>, bool)> {
    let um = get()?;
    Some((um.ram, um.vram, um.paging()))
}

impl Um {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn memory(&self, bytes: u64, combined: bool) -> Option<(u64, usize, bool)> {
        if combined && let Some((memory, window)) = self.card_memory(bytes) {
            return Some((memory, window, true));
        }
        self.memory_of(bytes, self.ram)
            .map(|(memory, window)| (memory, window, false))
    }

    fn paged_memory(&self, bytes: u64, card: bool) -> Option<(usize, bool)> {
        if card
            && self.card_room(bytes)
            && let Some(window) = self.paged(bytes, true)
        {
            LIVE_VRAM.fetch_add(bytes, Ordering::Relaxed);
            return Some((window, true));
        }
        self.paged(bytes, false).map(|window| (window, false))
    }

    fn paged(&self, bytes: u64, card: bool) -> Option<usize> {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: std::ptr::null_mut(),
            size: 0,
            protection: PAGED | if card { ON_CARD } else { 0 },
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
            offset: K64 as u64,
            size: bytes,
        };
        let mut out = std::ptr::null_mut();
        let made = unsafe { (self.map2)(self.device, &info, &mut out) };
        if made != 0 || out.is_null() {
            tracing::warn!(
                mb = bytes >> 20,
                card,
                result = made,
                "unified memory: the driver gave no pool of pages"
            );
            return None;
        }
        Some(out as usize)
    }

    fn paged_gone(&self, window: usize) {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: window as *mut c_void,
            size: 0,
            protection: PAGED,
        };
        let info = UnmapInfo {
            kind: MEMORY_UNMAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
        };
        unsafe { (self.unmap2)(self.device, &info) };
    }

    fn place(&self, window: usize, offset: u64, len: usize, card: bool, later: bool) -> bool {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: std::ptr::null_mut(),
            size: window as u64,
            protection: PLACE | if card { ON_CARD } else { 0 } | if later { HIDDEN } else { 0 },
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
            offset,
            size: len as u64,
        };
        let mut out = std::ptr::null_mut();
        unsafe { (self.map2)(self.device, &info, &mut out) == 0 }
    }

    fn usage(&self) -> Option<(u64, u64)> {
        let mut usage = [0u64; 4];
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: usage.as_mut_ptr().cast(),
            size: 0,
            protection: USAGE,
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
            offset: 0,
            size: 0,
        };
        let mut out = std::ptr::null_mut();
        (unsafe { (self.map2)(self.device, &info, &mut out) } == 0).then_some((usage[0], usage[1]))
    }

    fn paging(&self) -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            if std::env::var_os("VICTORY_PAGES").is_some_and(|v| v == "0") {
                tracing::info!("unified memory: VICTORY_PAGES=0, each pool stays where it starts");
                return false;
            }
            let moves = self.pages_move();
            if !moves {
                tracing::warn!(
                    "unified memory: the driver does not move single pages of title memory between RAM and VRAM; each pool stays where it starts"
                );
            }
            moves
        })
    }

    fn pages_move(&self) -> bool {
        let Some(window) = self.paged(K64 as u64, false) else {
            return false;
        };
        const MARK: u64 = 0x7061_6765_6d6f_7665;
        unsafe { (window as *mut u64).write_volatile(MARK) };
        let moved = self.place(window, 0, K64, true, false)
            && unsafe { (window as *const u64).read_volatile() } == MARK
            && self.place(window, 0, K64, false, true)
            && self.place(0, 0, 0, false, false)
            && unsafe { (window as *const u64).read_volatile() } == MARK
            && self.usage().is_some();
        self.paged_gone(window);
        moved
    }

    fn free_pool(&self, pool: &Pool, id: usize) {
        if pool.paged {
            let card =
                residency::closed(id).unwrap_or(if pool.card { pool.bytes } else { 0 });
            LIVE_VRAM.fetch_sub(card, Ordering::Relaxed);
            self.paged_gone(pool.window);
        } else {
            if pool.vram {
                LIVE_VRAM.fetch_sub(pool.bytes, Ordering::Relaxed);
            }
            unsafe { (self.free)(self.device, pool.memory, std::ptr::null()) };
        }
    }

    fn card_room(&self, bytes: u64) -> bool {
        let Some((_, room)) = self.vram else {
            return false;
        };
        if LIVE_VRAM.load(Ordering::Relaxed).saturating_add(bytes) > room {
            static LEFT: AtomicU64 = AtomicU64::new(0);
            let times = LEFT.fetch_add(1, Ordering::Relaxed) + 1;
            if times.is_power_of_two() {
                tracing::info!(
                    mb = bytes >> 20,
                    card_mb_for_title = room >> 20,
                    times,
                    "unified memory: write-combined title memory starts in RAM, the card's room for title memory is taken"
                );
            }
            return false;
        }
        true
    }

    fn card_memory(&self, bytes: u64) -> Option<(u64, usize)> {
        let (kind, room) = self.vram?;
        if LIVE_VRAM.load(Ordering::Relaxed).saturating_add(bytes) > room {
            static LEFT: AtomicU64 = AtomicU64::new(0);
            let times = LEFT.fetch_add(1, Ordering::Relaxed) + 1;
            if times.is_power_of_two() {
                tracing::info!(
                    mb = bytes >> 20,
                    card_mb_for_title = room >> 20,
                    times,
                    "unified memory: write-combined title memory left in RAM, the card's room for title memory is taken"
                );
            }
            return None;
        }
        let got = self.memory_of(bytes, kind)?;
        LIVE_VRAM.fetch_add(bytes, Ordering::Relaxed);
        Some(got)
    }

    fn memory_of(&self, bytes: u64, memory_type: u32) -> Option<(u64, usize)> {
        let export = ExportInfo {
            kind: EXPORT_MEMORY_ALLOCATE_INFO,
            next: std::ptr::null(),
            handles: OPAQUE_WIN32,
        };
        let info = AllocateInfo {
            kind: MEMORY_ALLOCATE_INFO,
            next: (&raw const export).cast(),
            size: bytes,
            memory_type,
        };
        let mut memory = 0u64;
        let allocated =
            unsafe { (self.allocate)(self.device, &info, std::ptr::null(), &mut memory) };
        if allocated != 0 {
            tracing::warn!(
                mb = bytes >> 20,
                memory_type,
                result = allocated,
                "unified memory: the driver gave no memory"
            );
            return None;
        }
        let mut window = std::ptr::null_mut();
        let mapped = unsafe { (self.map)(self.device, memory, 0, u64::MAX, 0, &mut window) };
        if mapped != 0 || window.is_null() {
            tracing::warn!(
                mb = bytes >> 20,
                memory_type,
                result = mapped,
                "unified memory: the driver's memory not mapped"
            );
            unsafe { (self.free)(self.device, memory, std::ptr::null()) };
            return None;
        }
        Some((memory, window as usize))
    }

    fn show(&self, memory: u64, offset: u64, len: usize, at: usize) -> bool {
        self.show_as((memory, 0), offset, len, at, READ_WRITE)
    }

    fn show_card(&self, memory: u64, len: usize, at: usize) -> bool {
        self.show_as((memory, 0), 0, len, at, 0)
    }

    fn reveal(&self, at: usize, len: usize) -> bool {
        self.show_as((self.anchor, 0), 0, len, at, REVEAL)
    }

    fn show_as(
        &self,
        (memory, paged): (u64, usize),
        offset: u64,
        len: usize,
        at: usize,
        protection: u32,
    ) -> bool {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: at as *mut c_void,
            size: paged as u64,
            protection,
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: if paged != 0 { self.anchor } else { memory },
            offset,
            size: len as u64,
        };
        let mut out = std::ptr::null_mut();
        unsafe { (self.map2)(self.device, &info, &mut out) == 0 && out as usize == at }
    }

    #[allow(dead_code)]
    fn tests_nodes(&self) -> bool {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: std::ptr::null_mut(),
            size: 0,
            protection: NODE_TEST,
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
            offset: 0,
            size: 0,
        };
        let mut out = std::ptr::null_mut();
        unsafe { (self.map2)(self.device, &info, &mut out) == 0 }
    }

    fn declare(&self, at: usize, len: usize) -> bool {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: at as *mut c_void,
            size: 0,
            protection: ALIAS_SPACE,
        };
        let info = MapInfo {
            kind: MEMORY_MAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
            offset: 0,
            size: len as u64,
        };
        let mut out = std::ptr::null_mut();
        unsafe { (self.map2)(self.device, &info, &mut out) == 0 }
    }

    fn hide(&self, at: usize, len: usize) -> bool {
        let alias = AliasInfo {
            kind: MEMORY_ALIAS_INFO_RADV,
            next: std::ptr::null(),
            address: at as *mut c_void,
            size: len as u64,
            protection: 0,
        };
        let info = UnmapInfo {
            kind: MEMORY_UNMAP_INFO,
            next: (&raw const alias).cast(),
            flags: 0,
            memory: self.anchor,
        };
        unsafe { (self.unmap2)(self.device, &info) == 0 }
    }
}

#[allow(dead_code)]
pub(crate) fn card_tests_nodes() -> bool {
    get().is_some_and(Um::tests_nodes)
}

#[allow(dead_code)]
pub(crate) fn card_words() -> [u32; 4] {
    std::array::from_fn(|k| CARD_WORDS[k].load(Ordering::Acquire))
}

fn card_reaches(state: &State) {
    let Some(&(_, _, first)) = state.mirrors.get(&0) else {
        return;
    };
    let chunks = (0..)
        .take_while(|&n| {
            state
                .mirrors
                .get(&n)
                .is_some_and(|&(_, _, gpu)| gpu == first + (n * STRIDE) as u64)
        })
        .count();
    if chunks < state.mirrors.len() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                chunks,
                mirrors = state.mirrors.len(),
                "unified memory: a mirror does not follow the others on the card; the card's node test does not reach past them"
            )
        });
    }
    let end = (SPACE.0 + (chunks - 1) * STRIDE + CHUNK).min(SPACE.1);
    CARD_WORDS[0].store((first >> 8) as u32, Ordering::Release);
    CARD_WORDS[1].store((first >> 40) as u32 & 0xff, Ordering::Release);
    CARD_WORDS[2].store((SPACE.0 >> 6) as u32, Ordering::Release);
    CARD_WORDS[3].store(((end - SPACE.0) >> 6) as u32, Ordering::Release);
}

pub fn pool(bytes: u64, combined: bool, paged: bool) -> Option<(u32, usize)> {
    let um = get()?;
    let paged = paged && um.paging();
    let (memory, window, vram) = if paged {
        let (window, card) = um.paged_memory(bytes, combined)?;
        (0, window, card)
    } else {
        um.memory(bytes, combined)?
    };
    let mut state = um.state();
    let id = state
        .pools
        .iter()
        .position(|p| p.is_none())
        .unwrap_or(state.pools.len());
    let pool = Some(Pool {
        memory,
        window,
        paged,
        bytes,
        vram: vram && !paged,
        card: vram && paged,
        views: 0,
        dead: false,
        places: Vec::new(),
    });
    if id == state.pools.len() {
        state.pools.push(pool);
    } else {
        state.pools[id] = pool;
    }
    STATS[if vram { 1 } else { 0 }].fetch_add(bytes, Ordering::Relaxed);
    if paged && residency::takes(id, bytes) {
        residency::opened(id, window, bytes, vram, combined);
    }
    lazy::pool_opened(id, window, bytes);
    tracing::debug!(
        id,
        kb = bytes >> 10,
        vram,
        "unified memory: a pool of title memory in the card driver's own"
    );
    Some((id as u32, window))
}

pub fn pool_to_card(id: u32) -> Option<usize> {
    let um = get()?;
    let mut state = um.state();
    let pool = state.pools.get_mut(id as usize)?.as_mut()?;
    if pool.vram || pool.dead || pool.views != 0 {
        return None;
    }
    let bytes = pool.bytes;
    if pool.paged {
        residency::combined(id as usize);
        if pool.card || !um.card_room(bytes) {
            return None;
        }
        drop(state);
        let window = um.paged(bytes, true)?;
        let mut state = um.state();
        let Some(pool) = state
            .pools
            .get_mut(id as usize)
            .and_then(Option::as_mut)
            .filter(|pool| pool.paged && !pool.card && !pool.dead && pool.views == 0)
        else {
            drop(state);
            um.paged_gone(window);
            return None;
        };
        let old = std::mem::replace(&mut pool.window, window);
        pool.card = true;
        drop(state);
        STATS[0].fetch_sub(bytes, Ordering::Relaxed);
        STATS[1].fetch_add(bytes, Ordering::Relaxed);
        let closed = lazy::pool_closing(id as usize);
        let tracked = residency::closed(id as usize).is_some();
        um.paged_gone(old);
        drop(closed);
        LIVE_VRAM.fetch_add(bytes, Ordering::Relaxed);
        if tracked {
            residency::opened(id as usize, window, bytes, true, true);
        }
        lazy::pool_opened(id as usize, window, bytes);
        tracing::info!(
            id,
            mb = bytes >> 20,
            "unified memory: a pool of physical pages starts on the card, the title maps it write-combined"
        );
        return Some(window);
    }
    let (memory, window) = um.card_memory(bytes)?;
    let old = std::mem::replace(&mut pool.memory, memory);
    pool.vram = true;
    drop(state);
    STATS[0].fetch_sub(bytes, Ordering::Relaxed);
    STATS[1].fetch_add(bytes, Ordering::Relaxed);
    let closed = lazy::pool_closing(id as usize);
    unsafe { (um.free)(um.device, old, std::ptr::null()) };
    drop(closed);
    lazy::pool_opened(id as usize, window, bytes);
    tracing::info!(
        id,
        mb = bytes >> 20,
        "unified memory: a pool of physical pages moved to the card before its first use, the title maps it write-combined"
    );
    Some(window)
}

pub fn pool_gone(id: u32) {
    let Some(um) = get() else {
        return;
    };
    let mut state = um.state();
    let Some(Some(pool)) = state.pools.get_mut(id as usize) else {
        return;
    };
    pool.dead = true;
    card(pool);
    if pool.views == 0 {
        let gone = state.pools[id as usize].take();
        drop(state);
        let _closed = lazy::pool_closing(id as usize);
        if let Some(pool) = gone {
            um.free_pool(&pool, id as usize);
        }
    }
}

pub fn alias(id: u32, offset: u64, len: usize, at: usize) -> bool {
    let shown = map(id, offset, len, at, READ_WRITE);
    if shown {
        crate::memory::whole(at, len);
    }
    shown
}

fn map(id: u32, offset: u64, len: usize, at: usize, protection: u32) -> bool {
    let Some(um) = get() else {
        return false;
    };
    let mut state = um.state();
    let Some(Some(pool)) = state.pools.get(id as usize) else {
        return false;
    };
    if offset + len as u64 > pool.bytes {
        return false;
    }
    let from = (pool.memory, if pool.paged { pool.window } else { 0 });
    let vram = pool.vram;
    let paged = pool.paged;
    forget(um, &mut state, at, len);
    state.touched(at, len);
    let shown = um.show_as(from, offset, len, at, protection);
    if !shown {
        return false;
    }
    if vram {
        VRAM_LOW.fetch_min(at, Ordering::Relaxed);
        VRAM_HIGH.fetch_max(at + len, Ordering::Relaxed);
        mark_vram(at, len, true);
    }
    if paged {
        residency::shown(id as usize, offset, len, at);
    }
    want_visible(&state, at, len);
    let first = state.views.is_empty();
    state.views.insert(at, (len, id, offset));
    if first {
        let spans: Vec<(usize, usize)> = state.spans.iter().map(|(&at, &len)| (at, len)).collect();
        for (at, len) in spans {
            recover(&state, at, len);
        }
    }
    mark(&SHOWN, at, len, true);
    if let Some(Some(pool)) = state.pools.get_mut(id as usize) {
        pool.views += 1;
        if pool.vram {
            pool.places.push((at, len));
            card(pool);
        }
    }
    STATS[2].fetch_add(1, Ordering::Relaxed);
    true
}

fn forget(um: &Um, state: &mut State, at: usize, len: usize) {
    let end = at + len;
    let first = state
        .views
        .range(..=at)
        .next_back()
        .filter(|(base, view)| *base + view.0 > at)
        .map(|(base, _)| *base);
    let hit: Vec<usize> = first
        .into_iter()
        .chain(state.views.range(at + 1..end).map(|(base, _)| *base))
        .collect();
    for base in hit {
        let Some((bytes, id, offset)) = state.views.remove(&base) else {
            continue;
        };
        let mut pieces = 0;
        let mut left: [Option<(usize, usize)>; 2] = [None; 2];
        if base < at {
            state.views.insert(base, (at - base, id, offset));
            left[0] = Some((base, at - base));
            pieces += 1;
        }
        if base + bytes > end {
            state
                .views
                .insert(end, (base + bytes - end, id, offset + (end - base) as u64));
            left[1] = Some((end, base + bytes - end));
            pieces += 1;
        }
        let (from, to) = (base.max(at), (base + bytes).min(end));
        mark(&SHOWN, from, to - from, false);
        let Some(Some(pool)) = state.pools.get_mut(id as usize) else {
            continue;
        };
        if pool.paged {
            residency::hidden(id as usize, offset + (from - base) as u64, to - from, from);
        }
        if pool.vram {
            mark(&CARD, from, to - from, false);
            mark_vram(from, to - from, false);
            pool.places.retain(|&(place, _)| place != base);
            pool.places.extend(left.into_iter().flatten());
            card(pool);
        }
        pool.views = pool.views + pieces - 1;
        if pool.dead && pool.views == 0 {
            let gone = state.pools[id as usize].take();
            let _closed = lazy::pool_closing(id as usize);
            if let Some(pool) = gone {
                um.free_pool(&pool, id as usize);
            }
        }
    }
}

pub fn unalias(at: usize, len: usize) -> bool {
    let Some(um) = get() else {
        return false;
    };
    let mut state = um.state();
    state.touched(at, len);
    let done = um.hide(at, len);
    forget(um, &mut state, at, len);
    STATS[3].fetch_add(1, Ordering::Relaxed);
    done
}

fn want_visible(state: &State, at: usize, len: usize) {
    if state.cpu_spans.is_empty() {
        want(at, len);
        return;
    }
    let end = at.saturating_add(len);
    let mut p = at;
    if let Some((&base, &bytes)) = state.cpu_spans.range(..=at).next_back() {
        p = p.max(base.saturating_add(bytes).min(end));
    }
    if p >= end {
        return;
    }
    for (&base, &bytes) in state.cpu_spans.range(p..end) {
        if base > p {
            want(p, base - p);
        }
        p = p.max(base.saturating_add(bytes));
    }
    if p < end {
        want(p, end - p);
    }
}

pub fn span(at: usize, len: usize) {
    let Some(um) = get() else {
        return;
    };
    let mut state = um.state();
    state.spans.insert(at, len);
    recover(&state, at, len);
    drop(state);
    tracing::debug!(
        at = format_args!("{at:#x}"),
        kb = len >> 10,
        "unified memory: a stretch of title addresses"
    );
}

pub fn span_gone(at: usize) {
    let Some(um) = get() else {
        return;
    };
    let mut state = um.state();
    let mut gone = 0;
    if let Some(len) = state.cpu_spans.remove(&at) {
        cpu_reservation::registered(at, len);
        gone = len;
    }
    if let Some(len) = state.spans.remove(&at) {
        recover(&state, at, len);
        gone = gone.max(len);
    }
    drop(state);
    lazy::released(at, gone);
    crate::memory::let_go(at, gone);
}

pub(crate) fn holds(at: usize, len: usize) -> bool {
    inside(at, len) && marked(&SHOWN, at, len).all(|shown| shown)
}

pub(crate) fn resident(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len);
    len != 0
        && at >= VRAM_LOW.load(Ordering::Relaxed)
        && end <= VRAM_HIGH.load(Ordering::Relaxed)
        && inside(at, len)
        && pte_words(at, end).all(|(i, mask)| VRAM_PTES[i].load(Ordering::Acquire) & mask == mask)
}

/// Unlike `dedicated_vram`, includes pages shared through another title alias.
/// A span crossing pools can still be used directly when its whole GPU mirror exists.
pub(crate) fn touches_card(at: usize, len: usize) -> bool {
    let a = at.max(VRAM_LOW.load(Ordering::Relaxed)).max(SPACE.0);
    let b = at
        .saturating_add(len)
        .min(VRAM_HIGH.load(Ordering::Relaxed))
        .min(SPACE.1);
    a < b && pte_words(a, b).any(|(i, mask)| VRAM_PTES[i].load(Ordering::Acquire) & mask != 0)
}

#[allow(dead_code)]
#[cfg(feature = "diagnostics")]
pub(crate) fn card_pages(at: usize, len: usize) -> usize {
    if len == 0 || !inside(at, len) {
        return 0;
    }
    marked(&CARD, at, len).filter(|&card| card).count()
}

#[allow(dead_code)]
pub(crate) fn dedicated_vram(at: usize, len: usize) -> bool {
    let Some(end) = at.checked_add(len) else {
        return false;
    };
    if at < VRAM_LOW.load(Ordering::Relaxed) || end > VRAM_HIGH.load(Ordering::Relaxed) || len == 0
    {
        return false;
    }
    inside(at, len) && marked(&CARD, at, len).all(|card| card)
}

pub(crate) fn blind(start: usize, end: usize) -> bool {
    let (start, end) = (start.max(SPACE.0), end.min(SPACE.1));
    start < end && marked(&SHOWN, start, end - start).any(|shown| shown)
}

fn covered(state: &State, start: usize, end: usize) -> bool {
    if start < SPACE.0 || end > SPACE.1 || state.views.is_empty() {
        return false;
    }
    let mut at = start;
    while at < end {
        match state.spans.range(..=at).next_back() {
            Some((&base, &len)) if at < base + len => at = base + len,
            _ => return false,
        }
    }
    true
}

pub(crate) fn reach(at: u64) -> u64 {
    let Some(um) = get() else {
        return 0;
    };
    let state = um.state();
    if state.mirrors.is_empty() {
        return 0;
    }
    let mut end = at as usize;
    while let Some((&base, &len)) = state.spans.range(..=end).next_back() {
        if end >= base + len {
            break;
        }
        end = base + len;
    }
    if end as u64 > at { end as u64 } else { 0 }
}

pub fn refuse() {
    let Some(um) = get() else {
        return;
    };
    let mut state = um.state();
    REFUSED.store(true, Ordering::Release);
    if !state.refused {
        state.refused = true;
        tracing::warn!(
            "unified memory: title memory the driver could not back; what is asked for from here on is shown to the card as zeros"
        );
    }
}

pub(crate) fn piece_end(start: u64) -> u64 {
    let base = SPACE.0 + (start as usize).saturating_sub(SPACE.0) / STRIDE * STRIDE;
    (base + CHUNK).min(SPACE.1) as u64
}

fn mirror(state: &mut State, chunk: usize) -> Option<()> {
    let first = state.mirrors.last_key_value().map_or(0, |(&n, _)| n + 1);
    for n in first..=chunk {
        mirror_piece(state, n)?;
    }
    state.mirrors.contains_key(&chunk).then_some(())
}

fn mirror_piece(state: &mut State, chunk: usize) -> Option<()> {
    use windows::core::Interface;
    if state.mirrors.contains_key(&chunk) {
        return Some(());
    }
    let base = SPACE.0 + chunk * STRIDE;
    let bytes = CHUNK.min(SPACE.1 - base);
    let host = crate::host::host()?;
    let opened = crate::inplace::open(&host.device, crate::inplace::From::Part(base, bytes))
        .and_then(|heap| {
            crate::inplace::place(&host.device, &heap, 0, bytes as u64).map(|buffer| (heap, buffer))
        });
    match opened {
        Ok((heap, buffer)) => {
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            crate::host::name(&buffer, || {
                format!("title memory unified {base:#x}+{bytes:#x}")
            });
            tracing::info!(
                base = format_args!("{base:#x}"),
                mb = bytes >> 20,
                gpu = format_args!("{gpu:#x}"),
                "unified memory: the card reads and writes title memory where the title has it"
            );
            STATS[4].fetch_add(1, Ordering::Relaxed);
            if let Some(shown) = MIRROR_GPU.get(chunk) {
                MIRROR_HEAP[chunk].store(heap.as_raw() as usize, Ordering::Release);
                MIRROR_BUFFER[chunk].store(buffer.as_raw() as usize, Ordering::Release);
                shown.store(gpu, Ordering::Release);
                MIRRORED.fetch_or(1 << chunk, Ordering::Release);
            }
            state.mirrors.insert(chunk, (heap, buffer, gpu));
            card_reaches(state);
            Some(())
        }
        Err(error) => {
            tracing::warn!(%error, base = format_args!("{base:#x}"), "unified memory: the title's addresses not opened on the card; it is shown zeros there");
            STATS[5].fetch_add(1, Ordering::Relaxed);
            state.refused = true;
            REFUSED.store(true, Ordering::Release);
            None
        }
    }
}

pub(crate) fn phase_buffer(heap: &ID3D12Heap, steps: u64) -> Option<ID3D12Resource> {
    use windows::core::Interface;
    let um = get()?;
    let mut state = um.state();
    let key = (heap.as_raw() as usize, steps);
    if let Some(buffer) = state.phases.get(&key) {
        return Some(buffer.clone());
    }
    let bytes = unsafe { heap.GetDesc() }.SizeInBytes;
    let offset = steps * K64 as u64;
    if offset >= bytes {
        return None;
    }
    let host = crate::host::host()?;
    match crate::inplace::place(&host.device, heap, offset, bytes - offset) {
        Ok(buffer) => {
            crate::host::name(&buffer, || {
                format!("title memory unified, {steps} steps in")
            });
            state.phases.insert(key, buffer.clone());
            Some(buffer)
        }
        Err(error) => {
            tracing::warn!(%error, steps, "unified memory: no buffer further into the title's addresses on the card; the view is refused");
            None
        }
    }
}

pub(crate) fn placeable(start: u64, len: u64) -> bool {
    !cpu_ask(start, len, "placed copy range")
        && !REFUSED.load(Ordering::Acquire)
        && covers(start, len)
}

fn mirrored(chunk: usize) -> Option<(ID3D12Heap, ID3D12Resource, u64)> {
    use windows::core::Interface;
    let gpu = MIRROR_GPU.get(chunk)?.load(Ordering::Acquire);
    let heap = MIRROR_HEAP[chunk].load(Ordering::Acquire) as *mut c_void;
    let buffer = MIRROR_BUFFER[chunk].load(Ordering::Acquire) as *mut c_void;
    if gpu == 0 || heap.is_null() || buffer.is_null() {
        return None;
    }
    let heap = unsafe { ID3D12Heap::from_raw_borrowed(&heap) }?.clone();
    let buffer = unsafe { ID3D12Resource::from_raw_borrowed(&buffer) }?.clone();
    Some((heap, buffer, gpu))
}

pub(crate) fn place_for(start: u64, len: u64, window: bool) -> Option<Placed> {
    if cpu_ask(start, len, "placed buffer") {
        return None;
    }
    if !REFUSED.load(Ordering::Acquire) && covers(start, len) {
        let chunk = (start as usize - SPACE.0) / STRIDE;
        let base = SPACE.0 + chunk * STRIDE;
        if start + len.max(1) <= (base + CHUNK.min(SPACE.1 - base)) as u64
            && let Some((heap, buffer, gpu)) = mirrored(chunk)
        {
            let bias = start - base as u64;
            crate::inplace::counted(window, len);
            STATS[6].fetch_add(1, Ordering::Relaxed);
            return Some(Placed {
                buffer,
                heap,
                gpu: gpu + bias,
                bias,
            });
        }
    }
    let um = get()?;
    let mut state = um.state();
    if state.refused {
        return None;
    }
    if !covered(&state, start as usize, (start + len.max(1)) as usize) {
        if len >= K64 as u64 {
            let n = STATS[7].fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 32 || n.is_power_of_two() {
                let mut info: mem::MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
                unsafe { mem::VirtualQuery(start as *const c_void, &mut info, size_of_val(&info)) };
                tracing::info!(
                    start = format_args!("{start:#x}"),
                    len,
                    window,
                    allocation = format_args!("{:p}", info.AllocationBase),
                    region = format_args!("{:p}+{:#x}", info.BaseAddress, info.RegionSize),
                    kind = format_args!(
                        "{:#x}/{:#x}/{:#x}",
                        info.State, info.Type, info.AllocationProtect
                    ),
                    "unified memory: title memory outside the unified stretches"
                );
            }
        }
        return None;
    }
    let chunk = (start as usize - SPACE.0) / STRIDE;
    let base = SPACE.0 + chunk * STRIDE;
    let bytes = CHUNK.min(SPACE.1 - base);
    if start + len.max(1) > (base + bytes) as u64 {
        let n = STATS[7].fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 32 || n.is_power_of_two() {
            tracing::info!(
                start = format_args!("{start:#x}"),
                len,
                window,
                "unified memory: a range longer than the card takes in one piece"
            );
        }
        return None;
    }
    mirror(&mut state, chunk)?;
    let (heap, buffer, gpu) = state.mirrors.get(&chunk)?;
    let bias = start - base as u64;
    crate::inplace::counted(window, len);
    STATS[6].fetch_add(1, Ordering::Relaxed);
    Some(Placed {
        buffer: buffer.clone(),
        heap: heap.clone(),
        gpu: gpu + bias,
        bias,
    })
}

#[allow(dead_code)]
pub(crate) fn heat(at: u64, len: u64) {
    residency::heat(at as usize, len as usize);
}

pub(crate) fn heat_from(at: usize, len: usize) {
    residency::heat(at, len.min(2 << 20));
}

#[allow(dead_code)]
pub(crate) fn panel_counts() -> (u64, u64, u64, u64) {
    (
        STATS[0].load(Ordering::Relaxed),
        STATS[1].load(Ordering::Relaxed),
        STATS[6].load(Ordering::Relaxed),
        STATS[7].load(Ordering::Relaxed),
    )
}

pub(crate) fn line() -> Option<String> {
    get()?;
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now < last + 10_000
        || LAST
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return None;
    }
    cpu_reservation::report();
    let s: Vec<u64> = STATS.iter().map(|s| s.load(Ordering::Relaxed)).collect();
    let (pools, views) = {
        let state = get()?.state();
        (state.pools.iter().flatten().count(), state.views.len())
    };
    if let Some(line) = lazy::line() {
        tracing::info!("{line}");
    }
    if let Some(line) = residency::line() {
        tracing::info!("{line}");
    }
    Some(format!(
        "unified memory: {} MB in RAM, {} MB in VRAM in {pools} pools shown at {views} places; {} maps, {} unmaps; on the card {} ({} refused); {} title buffers and windows in place, {} of 64 KiB or more left to copies; {} MiB streamed from VRAM",
        s[0] >> 20,
        s[1] >> 20,
        s[2],
        s[3],
        s[4],
        s[5],
        s[6],
        s[7],
        VRAM_READ.load(Ordering::Relaxed) >> 20,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_vram_split_for_8gb_16gb_24gb() {
        // RX 6600 8 GiB (8176 MiB ReBAR): ~4088 MiB kept, ~4088 MiB for title UM
        let rx6600 = 8176u64 << 20;
        let rx6600_title = rx6600.saturating_sub((rx6600 / 2).clamp(3 << 30, 10 << 30)).max(CARD_FOR_TITLE_AT_LEAST);
        assert_eq!(rx6600_title >> 20, 4088);
        // 16 GiB GPU: 8 GiB kept, 8 GiB title UM
        let g16 = 16u64 << 30;
        let g16_title = g16.saturating_sub((g16 / 2).clamp(3 << 30, 10 << 30)).max(CARD_FOR_TITLE_AT_LEAST);
        assert_eq!(g16_title >> 30, 8);
        // 24 GiB GPU: 10 GiB kept (clamped), 14 GiB title UM
        let g24 = 24u64 << 30;
        let g24_title = g24.saturating_sub((g24 / 2).clamp(3 << 30, 10 << 30)).max(CARD_FOR_TITLE_AT_LEAST);
        assert_eq!(g24_title >> 30, 14);
        // 4 GiB GPU: 3 GiB kept (clamped), 1 GiB minimum title UM
        let g4 = 4u64 << 30;
        let g4_title = g4.saturating_sub((g4 / 2).clamp(3 << 30, 10 << 30)).max(CARD_FOR_TITLE_AT_LEAST);
        assert_eq!(g4_title >> 30, 1);
    }

    #[test]
    fn live_um_probe_respects_driver_and_mode() {
        let env_mode = std::env::var("VICTORY_UM").unwrap_or_else(|_| "auto".into());
        let active = enabled();
        let st = status();
        eprintln!(
            "[UM_PROBE] VICTORY_UM={env_mode} enabled={active} status={st:?}"
        );
        if env_mode == "0" {
            assert!(!active, "VICTORY_UM=0 must keep UM disabled");
            assert!(st.is_none());
            return;
        }
        if active {
            let (ram, vram, paging) = st.expect("status present when enabled");
            eprintln!(
                "[UM_PROBE] active: ram_type={ram} vram={vram:?} paging={paging} card_mb_for_title={}",
                vram.map_or(0, |(_, b)| b >> 20)
            );
            assert!(paging, "patched Mesa RADV must support single-page VRAM<->GTT migration");
            // Exercise pool + alias + read/write + unalias + pool_gone round-trip
            let (id, window) = pool(K64 as u64, false, true).expect("paged UM pool");
            assert_ne!(window, 0);
            let va = unsafe {
                mem::VirtualAlloc(
                    std::ptr::null(),
                    K64,
                    mem::MEM_RESERVE | mem::MEM_COMMIT,
                    mem::PAGE_READWRITE,
                )
            } as usize;
            assert_ne!(va, 0);
            if va >= SPACE.0 && va + K64 <= SPACE.1 {
                assert!(alias(id, 0, K64, va));
                unsafe {
                    (window as *mut u64).write_volatile(0xCAFE_BABE_1234_5678);
                    assert_eq!((va as *const u64).read_volatile(), 0xCAFE_BABE_1234_5678);
                }
                assert!(unalias(va, K64));
            }
            unsafe { mem::VirtualFree(va as *mut c_void, 0, mem::MEM_RELEASE) };
            pool_gone(id);
        } else {
            // Stock Mesa fallback: every query must short-circuit cleanly
            assert!(!covers(SPACE.0 as u64, K64 as u64));
            assert!(gpu_at(SPACE.0 as u64, K64 as u64).is_none());
            assert!(place_for(SPACE.0 as u64, K64 as u64, true).is_none());
            assert!(!lazy::touches(SPACE.0, K64));
            assert!(!lazy::pending(SPACE.0));
        }
    }
}
