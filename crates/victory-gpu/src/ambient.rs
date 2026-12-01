//! A stand-in for the indirect light the title traces rays for.
//!
//! With the ray-tracing structure builder off (`crate::pipeline::builder_runs`)
//! the title's rays find nothing. Its program that resolves the diffuse light
//! of its screen probes (`CS_ScreenProbes_TemporalResolve_*`) then leaves the
//! sky's light outdoors, nothing indoors (walls are black where no lamp or
//! sun reaches) and, in blocks of the picture's tiles, what the probes'
//! memory held. Right after that program the light is raised to an estimate
//! and bounded by a multiple of it.
//!
//! That a stand-in can be put there, and in which of the program's images,
//! is beloooo's find (VIctory-Belobug-AMD, 06031237, 4f45ab88, cd9f78ce,
//! GPL-3.0-or-later), which puts a constant there, shaded in creases from the
//! scene's depth. The estimate here is worked out from the frame instead, so
//! it follows the hour, the room and its lamps by itself: the light the
//! visible surfaces send out (the title keeps it for its own screen traces:
//! `CS_CacheScreenSpaceRadiance`, the frame before) is averaged in 64x36
//! cells, and every point gets the mean of the cells weighted by the share of
//! its surroundings they cover, as a directional value (first-order harmonics
//! at 160x90 points, taken between them by depth).
//!
//! What it assumes: what is not on screen sends out what is (with a slow
//! mean of the last seconds, so that turning into a dark corner is not black
//! at once). No occlusion but the creases'.
//!
//! `VICTORY_AMBIENT`:
//! - unset on Wine: `0.8`; `0`/`off`: the title's own output.
//! - a number: that share of the estimate (1: all of it).
//! - `constant:<level>`: the constant, as beloooo's fork has it.
//!
//! `VICTORY_AMBIENT_SHADE=<strength>,<radius in metres>` sets the creases.
//! `VICTORY_AMBIENT_ONCE=1`: one bounce of the title's own light, without the
//! stand-in's light coming back to it ([`once`]).
//! `VICTORY_AMBIENT_MEAN_CLEAN=0`: disable filtering magenta/blue-violet
//! garbage probes in the radiance cells (`keep`).
//!
//! The air of a room is lit by the same probes: without rays they hold the
//! sky's light indoors too, a brown veil at sunset. `VICTORY_AMBIENT_AIR`
//! (default `1.5` on Wine; `0`/`off` disables) bounds what the air scatters
//! by a multiple of the light around.
//!
//! Reflections are traced too, at half the picture's size: rays the
//! title's screen-space march resolves (`CS_ResolveScreenSpace`) take the
//! light seen on screen; the others go to the structures, find nothing, and
//! `CS_RayMiss` gives each the sky's light from the sky's cube maps (10 to 30
//! radiance against 0.01 to 0.1 for an indoor room, glaring sky-blue in eyes
//! and floors). `VICTORY_AMBIENT_SPECULAR` (default `1.0,0.0` on Wine; `0` or
//! `off` disables) puts in, right after `CS_RayMiss`, the same estimate taken
//! along the reflected direction ([`Role::Miss`]); the screen-space resolve
//! that comes next still writes what it found over it.
//!
//! `VICTORY_AMBIENT_CAMERA=title` and `VICTORY_AMBIENT_NORMALS=title`
//! (default `title` on Wine; `0`/`off` disables; `NORMALS=2..=32` uses
//! depth-span smoothing) read the resolve's real camera matrix and octahedral
//! G-buffer normals so shaded curved surfaces (faces, clothing) are smooth
//! rather than faceted triangles.

pub(crate) mod title;

use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

/// Programs of the title the stand-in follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// Resolves the diffuse light.
    Resolve,
    /// Keeps the light visible surfaces send out.
    Radiance,
    /// Adds the lamps' light to what the air scatters (the last program
    /// that writes that volume before it is summed up along the view).
    Air,
    /// Gives the reflection rays that found nothing the sky's light
    /// (`CS_RayMiss`, not `CS_RayMiss_Volumetrics` nor the screen probes').
    Miss,
}

/// The program's part in this, by its name in the container.
pub(crate) fn role(container: &[u8]) -> Option<Role> {
    let has = |name: &[u8]| container.windows(name.len()).any(|w| w == name);
    if has(b"CS_ScreenProbes_TemporalResolve") {
        Some(Role::Resolve)
    } else if has(b"CS_CacheScreenSpaceRadiance") {
        Some(Role::Radiance)
    } else if has(b"CS_AccumulateLocalLightInscatteringVolume") {
        Some(Role::Air)
    } else if is_miss(container) {
        Some(Role::Miss)
    } else {
        None
    }
}

/// `CS_RayMiss_` and the eight hex digits of a variant's hash.
fn is_miss(container: &[u8]) -> bool {
    const NAME: &[u8] = b"CS_RayMiss_";
    container.windows(NAME.len() + 9).any(|w| {
        w.starts_with(NAME)
            && w[NAME.len()..NAME.len() + 8].iter().all(u8::is_ascii_hexdigit)
            && w[NAME.len() + 8] == b'_'
    })
}

/// Where the resolve writes the diffuse light (R9G9B9E5 as 32-bit integers)
/// and reads the scene's depth, and where the other writes the light of
/// visible surfaces: root parameter and place in its table, in dwords.
pub(crate) const LIGHT: (u8, u32) = (1, 176);
pub(crate) const DEPTH: (u8, u32) = (0, 464);
pub(crate) const RADIANCE: (u8, u32) = (1, 16);
/// Where the light the air scatters is.
pub(crate) const AIR: (u8, u32) = (1, 32);
/// Where the miss program writes the reflected light (R11G11B10, half the
/// picture's size) and where it reads the depth it is given (a 32-bit depth
/// of the picture's size).
pub(crate) const MISS_LIGHT: (u8, u32) = (1, 104);
pub(crate) const MISS_DEPTH: (u8, u32) = (0, 1000);
/// The miss program's first root constant: which surfaces its rays are of.
pub(crate) const MISS_OPAQUE: u32 = 0;
pub(crate) const MISS_ALPHA: u32 = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Set {
    Off,
    Estimate(f32),
    Constant(f32),
}

fn parse(set: &str) -> Set {
    let set = set.trim();
    let number = |t: &str| t.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0);
    match set.strip_prefix("constant:") {
        Some(level) => number(level).map_or(Set::Off, Set::Constant),
        None => number(set).map_or(Set::Off, Set::Estimate),
    }
}

fn set() -> Set {
    static SET: OnceLock<Set> = OnceLock::new();
    *SET.get_or_init(|| {
        // Under Wine the rays find nothing (the builder is off), so the
        // title's night scenes and interiors are black without the stand-in.
        // `0` or `off` still turns it off.
        let asked = std::env::var("VICTORY_AMBIENT").unwrap_or_else(|_| {
            if crate::switch::on_wine_runtime() { "0.8".to_owned() } else { String::new() }
        });
        parse(&asked)
    })
}

/// Whether a stand-in is on (for diffuse light or reflections): set, and the
/// title's rays find nothing.
pub(crate) fn on() -> bool {
    (set() != Set::Off || specular().is_some()) && !crate::pipeline::builder_runs()
}

/// `VICTORY_AMBIENT_SPECULAR=<share>[,<sky>]`: reflections whose rays found
/// nothing take `share` of the estimate along the reflected direction
/// instead of the sky's light; `sky` (0 to 1, 0 if not given) of them stays
/// the title's sky, made no brighter than the estimate. Default `1.0,0.0` on
/// Wine (`0` or `off` disables).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Specular {
    share: f32,
    sky: f32,
}

fn parse_specular(set: &str) -> Option<Specular> {
    let mut parts = set.split(',').map(|t| t.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
    let share = parts.next().flatten().filter(|v| *v > 0.0)?;
    let sky = parts.next().flatten().map_or(0.0, |v| v.clamp(0.0, 1.0));
    Some(Specular { share, sky })
}

fn specular() -> Option<Specular> {
    static SET: OnceLock<Option<Specular>> = OnceLock::new();
    *SET.get_or_init(|| {
        // Under Wine the BVH builder is off so CS_RayMiss injects raw 10-30
        // sky radiance into indoor eyes, glass, and floors; default 1.0,0.0
        // replaces missed reflection rays with the room's directional estimate.
        // `0` or `off` restores the title's sky reflections.
        let asked = std::env::var("VICTORY_AMBIENT_SPECULAR").unwrap_or_else(|_| {
            if crate::switch::on_wine_runtime() { "1.0,0.0".to_owned() } else { String::new() }
        });
        parse_specular(&asked)
    })
}

/// `VICTORY_AMBIENT_ONCE=1`: the estimate is one bounce of the light the
/// title's own lighting put there, not of the stand-in's too (off by default;
/// `=1` enables).
fn once() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_AMBIENT_ONCE").is_some_and(|v| v == "1"))
}

/// `VICTORY_AMBIENT_MEAN_CLEAN`: drop magenta/blue-violet garbage probes when
/// averaging visible-surface radiance cells in `keep` (default ON on Wine;
/// `=0` disables).
fn mean_clean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var_os("VICTORY_AMBIENT_MEAN_CLEAN") {
        Some(v) => v != "0",
        None => crate::switch::on_wine_runtime(),
    })
}

/// `VICTORY_AMBIENT_NORMALS=<texels>` (2 to 32): smooth depth-derived normals
/// across a multi-texel span when not using `VICTORY_AMBIENT_NORMALS=title`.
fn normal_span() -> u32 {
    static SPAN: OnceLock<u32> = OnceLock::new();
    *SPAN.get_or_init(|| parse_span(&std::env::var("VICTORY_AMBIENT_NORMALS").unwrap_or_default()))
}

fn parse_span(value: &str) -> u32 {
    value.trim().parse::<u32>().ok().filter(|&n| n >= 2).map_or(0, |n| n.min(32))
}

/// The most the air scatters, as a multiple of the light around
/// (`VICTORY_AMBIENT_AIR=<multiple>`; default `1.5` on Wine to clear the
/// milky brown sunset haze veil; `0` or `off` disables).
fn air() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        let set = std::env::var("VICTORY_AMBIENT_AIR").unwrap_or_else(|_| {
            if crate::switch::on_wine_runtime() { "1.5".to_owned() } else { String::new() }
        });
        set.trim().parse().ok().filter(|v: &f32| v.is_finite() && *v > 0.0).unwrap_or(0.0)
    })
}

/// How the slow mean of the light around follows the frames
/// (`VICTORY_AMBIENT_SETTLE=<time constant in ms>[,<jump factor>[,<fresh
/// seconds>]]`; unset: 250,3; 0: 0.04 of the way a frame, as before).
#[derive(Clone, Copy)]
struct Settle {
    ms: f32,
    jump: f32,
    fresh: f32,
}

fn settle() -> Option<Settle> {
    static SET: OnceLock<Option<Settle>> = OnceLock::new();
    *SET.get_or_init(|| {
        let set = std::env::var("VICTORY_AMBIENT_SETTLE").unwrap_or_else(|_| "250,3".to_owned());
        let mut parts = set.split(',').map(|p| p.trim().parse::<f32>().ok());
        let ms = parts.next().flatten().filter(|v| v.is_finite() && *v > 0.0)?;
        let jump = parts.next().flatten().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(3.0);
        let fresh = parts.next().flatten().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0);
        tracing::info!(
            ms,
            jump,
            fresh,
            "the stand-in's mean of the light around settles by the clock (VICTORY_AMBIENT_SETTLE)"
        );
        Some(Settle { ms, jump, fresh })
    })
}

/// The share of the way the slow mean goes at this frame's keeping
/// ([`Role::Radiance`]; the other passes do not read it).
fn follow(role: Role) -> f32 {
    match settle() {
        Some(settle) if role == Role::Radiance => 1.0 - (-frame_ms(role) / settle.ms).exp(),
        _ => 0.04,
    }
}

/// Milliseconds since the last keeping ([`Role::Radiance`], once a frame);
/// the first, and after a pause of over a second, as a frame of 30.
fn frame_ms(role: Role) -> f32 {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(0);
    static DT: AtomicU32 = AtomicU32::new(0x4204_0000); // 33.0
    if role != Role::Radiance {
        return f32::from_bits(DT.load(Relaxed));
    }
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if ASKED.swap(now, Relaxed) == now {
        return f32::from_bits(DT.load(Relaxed));
    }
    let last = LAST.swap(now, Relaxed);
    let dt = match now.saturating_sub(last) {
        0 => 1.0,
        dt if last == 0 || dt > 1000 => 33.0,
        dt => dt as f32,
    };
    DT.store(dt.to_bits(), Relaxed);
    dt
}

/// Strength and radius of the creases' shade.
fn shade() -> [f32; 2] {
    static SET: OnceLock<[f32; 2]> = OnceLock::new();
    *SET.get_or_init(|| {
        let mut shade = [1.0, 0.6];
        let set = std::env::var("VICTORY_AMBIENT_SHADE").unwrap_or_default();
        for (to, v) in shade.iter_mut().zip(set.split(',')) {
            if let Ok(v) = v.trim().parse() {
                *to = v;
            }
        }
        shade
    })
}

/// Root signature line for base passes (without title camera/normals).
/// Passed verbatim to BOTH `crate::rootstring::make` and the HLSL preprocessor
/// so Wine/vkd3d-proton never reads an embedded DXBC signature blob or the
/// wrong `#ifdef` branch.
const RS_BASE: &str = r#"#define RS "RootConstants(num32BitConstants=16, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), UAV(u3)""#;

/// Root signature line when `VICTORY_AMBIENT_CAMERA=title` is active: appends
/// root param 6 (`CBV(b1)` for the resolve's camera CBV) and root param 7
/// (`UAV(u4)` for the resolve's R8G8_UNORM octahedral normals, keeping `u3`
/// reserved for `stats` / `lightprobe`).
const RS_TITLE: &str = r#"#define RS "RootConstants(num32BitConstants=16, b0), DescriptorTable(SRV(t0)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), UAV(u3), DescriptorTable(CBV(b1)), DescriptorTable(UAV(u4))""#;

const SOURCE: &str = r#"
#define CX 64
#define CY 36
#define CELLS (CX * CY)
#define PX 160
#define PY 90
#define SHARES (2 * CELLS + 1)
#define CAMERA_SLOT (SHARES + 25 * CELLS)
cbuffer Set : register(b0) {
    float level; float constant; float strength; float radius;
    float near; float tan_y; uint width; uint height;
    float follow; float most; float air; uint probe;
    float jump; float fresh; float dt; float once;
};
Texture2D<float> depth : register(t0);
// Cells: 0..CELLS radiance; CELLS slow mean (rgb, age); CELLS+1..2*CELLS+1
// cell view positions; SHARES..SHARES+25*CELLS one-bounce title-light shares;
// CAMERA_SLOT..CAMERA_SLOT+5 validated camera near/tan_y/rotation/counts.
RWStructuredBuffer<float4> cells : register(u1);
// Three a point: red, green and blue, each a mean and a direction.
RWStructuredBuffer<float4> points : register(u2);
// For the light probe (`crate::lightprobe`): atomic sums only (no Load/Load4).
RWByteAddressBuffer stats : register(u3);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Compiler-portable NaN/Inf/negative checks (no isnan/isinf builtins needed
// under Wine d3dcompiler_47).
bool bad3(float3 v) {
    return !(v.x >= 0.0 && v.x < 1e20 && v.y >= 0.0 && v.y < 1e20 && v.z >= 0.0 && v.z < 1e20);
}
bool bad_vec(float3 v) {
    return !(v.x == v.x && v.y == v.y && v.z == v.z);
}

#ifdef TITLE_CAMERA
float2 guessed() { return float2(near, tan_y); }
static float camera_near = 0.1;
static float camera_tan_y = 0.45;
void take_camera() {
    float4 c = cells[CAMERA_SLOT];
    float2 g = guessed();
    camera_near = c.z == 1.0 ? c.x : g.x;
    camera_tan_y = c.z == 1.0 ? c.y : g.y;
}
#define near camera_near
#define tan_y camera_tan_y
#endif

#ifdef TITLE_NORMALS
RWTexture2D<float2> title_normals : register(u4);
#define TITLE_NORMAL_CONE 0.258819
float3 octahedral(float2 e) {
    float2 f = e * 2.0 - 1.0;
    float3 n = float3(f, 1.0 - abs(f.x) - abs(f.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(n.yx)) * float2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return normalize(n);
}
float3 titled(int2 p, float3 c, float3 fallback, bool step) {
    if (cells[CAMERA_SLOT].z != 1.0 || step || c.z >= 999.0) return fallback;
    float2 e = title_normals[uint2(p)];
    if (!(e.x == e.x && e.y == e.y) || (e.x == 0.0 && e.y == 0.0)) return fallback;
    float3 w = octahedral(e);
    float3 n = float3(
        dot(cells[CAMERA_SLOT + 1].xyz, w),
        dot(cells[CAMERA_SLOT + 2].xyz, w),
        dot(cells[CAMERA_SLOT + 3].xyz, w)
    );
    n = normalize(n);
    if (dot(n, c) > 0.0) n = -n;
    return bad_vec(n) || dot(n, fallback) < TITLE_NORMAL_CONE ? fallback : n;
}
#endif

// Uninitialized/corrupted probe memory produces saturated magenta or blue-violet
// blotches; sky light keeps green > 0.4*blue and sunsets keep blue low.
bool garbage(float3 c) {
    if (c.g < 0.5 * min(c.r, c.b) && max(c.r, c.b) > 0.02) return true;
    return c.b > 2.5 * c.g && c.b > c.r && c.b > 0.02;
}

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

// Surface normal towards the eye from depth, optionally multi-span smoothed or
// taken from the title's octahedral G-buffer normals (`TITLE_NORMALS`).
float3 facing(int2 p, float2 size, float3 c) {
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
#if NORMAL_SPAN > 1
    float texel = 2.0 * tan_y * c.z / size.y;
    float3 sum = n;
    [loop] for (int s = 2; s <= NORMAL_SPAN; s *= 2) {
        float3 l2 = seen(p + int2(-s, 0), size), r2 = seen(p + int2(s, 0), size);
        float3 u2 = seen(p + int2(0, -s), size), d2 = seen(p + int2(0, s), size);
        float limit = 8.0 * s * texel;
        if (abs(l2.z - c.z) > limit || abs(r2.z - c.z) > limit || abs(u2.z - c.z) > limit || abs(d2.z - c.z) > limit) break;
        float3 m = normalize(cross(d2 - u2, r2 - l2) + float3(0, 0, -1e-9));
        if (dot(m, c) > 0.0) m = -m;
        sum += m;
    }
    n = normalize(sum);
#endif
#ifdef TITLE_NORMALS
    float edge = 16.0 * tan_y * c.z / size.y;
    n = titled(p, c, n, max(max(abs(l.z - c.z), abs(r.z - c.z)), max(abs(u.z - c.z), abs(d.z - c.z))) > edge);
#endif
    return n;
}

#ifdef KEEP
RWTexture2D<float3> radiance : register(u0);
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void keep(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    radiance.GetDimensions(w, h);
    float3 sum = 0;
    for (uint y = 0; y < 5; y++) for (uint x = 0; x < 5; x++) {
        uint2 p = uint2((float2(at.xy) + (float2(x, y) + 0.5) / 5.0) * float2(w, h) / float2(CX, CY));
        float3 c = max(radiance[p], 0.0);
        c = bad3(c) ? 0.0 : c;
#ifdef MEAN_CLEAN
        if (garbage(c)) c = 0.0;
#endif
        // Lamps and glints count, but not for everything.
        c /= max(1.0, dot(c, LUMA) / 20.0);
        // Not the stand-in's own light, reflected (`once`).
        float4 share = cells[SHARES + (at.y * CX + at.x) * 25 + y * 5 + x];
        sum += once > 0.0 && share.y > 0.0 ? c * saturate(share.x) : c;
    }
    cells[at.y * CX + at.x] = float4(sum / 25.0, 1.0);
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void mean() {
    float3 sum = 0;
    for (uint i = 0; i < CELLS; i++) sum += cells[i].rgb;
    float4 was = cells[CELLS];
    float3 now = sum / CELLS;
    float a = max(dot(now, LUMA), 1e-5), b = max(dot(was.rgb, LUMA), 1e-5);
    bool jumped = jump > 0.0 && max(a / b, b / a) > jump;
    float age = was.a > 0.0 && !jumped ? was.a + dt : 0.001;
    cells[CELLS] = float4(was.a > 0.0 ? lerp(was.rgb, now, jumped ? 1.0 : follow) : now, age);
}
#endif

#ifdef CAMERA_CHECK
cbuffer Camera : register(b1) { float4 camera_rows[CAMERA_ROWS]; };
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void camera() {
    float3 r0 = camera_rows[CAMERA_ROTATION].xyz;
    float3 r1 = camera_rows[CAMERA_ROTATION + 1].xyz;
    float3 r2 = camera_rows[CAMERA_ROTATION + 2].xyz;
    float4 p1 = camera_rows[CAMERA_PROJECTION + 1];
    float4 p2 = camera_rows[CAMERA_PROJECTION + 2];
    float4 p3 = camera_rows[CAMERA_PROJECTION + 3];
    float t = 1.0 / p1.y;
    float n = p3.z / (1.0 + abs(p2.z));
    bool unit = abs(length(r0) - 1.0) <= 1e-2 && abs(length(r1) - 1.0) <= 1e-2 && abs(length(r2) - 1.0) <= 1e-2;
    bool square = abs(dot(r0, r1)) <= 1e-2 && abs(dot(r0, r2)) <= 1e-2 && abs(dot(r1, r2)) <= 1e-2;
    bool proper = dot(r0, cross(r1, r2)) > 0.0;
    bool lens = abs(p2.w + 1.0) <= 1e-3 && t >= 0.05 && t <= 2.0 && n >= 1e-3 && n <= 10.0;
    bool taken = unit && square && proper && lens;
    cells[CAMERA_SLOT] = taken ? float4(n, t, 1.0, 0.0) : float4(guessed(), 0.0, 0.0);
    cells[CAMERA_SLOT + 1] = float4(r0.x, r1.x, r2.x, 0.0);
    cells[CAMERA_SLOT + 2] = float4(r0.y, r1.y, r2.y, 0.0);
    cells[CAMERA_SLOT + 3] = float4(-r0.z, -r1.z, -r2.z, 0.0);
    cells[CAMERA_SLOT + 4] += taken ? float4(1.0, 0.0, 0.0, 0.0) : float4(0.0, 1.0, 0.0, 0.0);
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void camera_guess() {
    cells[CAMERA_SLOT] = float4(guessed(), 0.0, 0.0);
    cells[CAMERA_SLOT + 4] += float4(0.0, 1.0, 0.0, 0.0);
}
#endif

#ifdef PLACE
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void place(uint3 at : SV_DispatchThreadID) {
#ifdef TITLE_CAMERA
    take_camera();
#endif
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(CX, CY)), size);
    cells[CELLS + 1 + at.y * CX + at.x] = float4(p, p.z * p.z);
}
#endif

#ifdef GATHER
[RootSignature(RS)]
[numthreads(8, 2, 1)]
void gather(uint3 at : SV_DispatchThreadID) {
#ifdef TITLE_CAMERA
    take_camera();
#endif
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0;
    float3 toward = 0, light = 0, red = 0, green = 0, blue = 0;
    for (uint i = 0; i < CELLS; i++) {
        float4 c = cells[CELLS + 1 + i];
        float3 L = cells[i].rgb;
        float3 d = c.xyz - p;
        float dd = dot(d, d);
        float w = c.w / (dd + r2);
        float3 dir = d / sqrt(dd + 0.25 * r2);
        whole += w;
        toward += w * dir;
        light += w * L;
        red += w * L.r * dir;
        green += w * L.g * dir;
        blue += w * L.b * dir;
    }
    whole = max(whole, 1e-6);
    light /= whole;
    toward /= whole;
    uint at0 = (at.y * PX + at.x) * 3;
    points[at0] = float4(red / whole - light.r * toward, light.r);
    points[at0 + 1] = float4(green / whole - light.g * toward, light.g);
    points[at0 + 2] = float4(blue / whole - light.b * toward, light.b);
}
#endif

#ifdef AIR
RWTexture3D<float3> scattered : register(u0);
// No more than a multiple of the light around: of the room as the last
// seconds showed it, and of the surface seen in this direction (towards a
// window the air outside may be as bright as the sky is).
[RootSignature(RS)]
[numthreads(8, 8, 2)]
void clear_air(uint3 at : SV_DispatchThreadID) {
    uint w, h, d;
    scattered.GetDimensions(w, h, d);
    if (at.x >= w || at.y >= h || at.z >= d) return;
    uint2 q = min(uint2((float2(at.xy) + 0.5) / float2(w, h) * float2(PX, PY)), uint2(PX - 1, PY - 1));
    uint at0 = (q.y * PX + q.x) * 3;
    float3 seen_there = float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
    float far = float(at.z) / float(d);
    float cap = air * lerp(dot(cells[CELLS].rgb, LUMA), dot(seen_there, LUMA), far);
    float3 c = scattered[at];
    float has = dot(c, LUMA);
    if (has > cap) scattered[at] = c * (cap / has);
}
#endif

#ifdef REFLECT
RWTexture2D<float3> reflected : register(u0);
// Each texel of the reflections' image (half the picture's size): the light
// the points around send along the reflected direction, as `raise` takes it
// along the normal; `level` is the share, `constant` the share of the
// title's sky kept, made no brighter than that.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void reflect_light(uint3 at : SV_DispatchThreadID) {
#ifdef TITLE_CAMERA
    take_camera();
#endif
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(w, h));
    float3 c = seen(p, size);
    // Nothing is reflected by the sky.
    if (c.z >= 999.0) return;
    float3 n = facing(p, size, c);
    float3 v = normalize(c);
    float3 ray = v - 2.0 * dot(v, n) * n;
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float wgt = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += wgt * points[at0];
        sg += wgt * points[at0 + 1];
        sb += wgt * points[at0 + 2];
        sum += wgt;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    float3 found = all + 2.0 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / sum;
    found = clamp(found, 0.1 * all, 3.0 * all);
    found = lerp(found, cells[CELLS].rgb, 0.2) * level;
    found = bad3(found) ? 0.0 : found;
    float3 was = reflected[at.xy];
    was = bad3(was) ? 0.0 : was;
    float has = dot(was, LUMA);
    was *= min(1.0, dot(found, LUMA) / max(has, 1e-6));
    reflected[at.xy] = lerp(found, was, constant);
}
#endif

#ifdef RAISE
RWTexture2D<uint> light : register(u0);
float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
#ifdef TITLE_CAMERA
    take_camera();
#endif
    float2 size = float2(width, height);
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    float3 n = facing(p, size, c);
    // How open it is (as in beloooo's cd9f78ce).
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963 + noise * 6.2831853;
            float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
            float3 v = seen(p + int2(round(o)), size) - c;
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    float3 found;
    if (constant > 0.0) {
        found = float3(1.0, 0.98, 0.94) * constant * open;
        light[p] = pack(found);
        return;
    }
    // Between the four points around, those at its own depth first; which
    // four is dithered a little.
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += w * points[at0];
        sg += w * points[at0 + 1];
        sb += w * points[at0 + 2];
        sum += w;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    found = all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
    found = clamp(found, 0.2 * all, 2.5 * all);
    found = lerp(found, cells[CELLS].rgb, 0.2) * level * open;
    if (bad3(found)) found = 0.0;
    float3 was = unpack(light[p]);
    if (bad3(was)) was = 0.0;
    // Drop magenta and secondary blue-violet garbage left by uninitialized probes.
    if (garbage(was)) was = 0.0;
    float left = dot(was, LUMA);
    // What the program left counts as far as it can be true: the sky's light
    // outdoors, not the blocks of other memory.
    float bound = fresh > 0.0 ? lerp(1.0, most, saturate(cells[CELLS].a / fresh)) : most;
    float top = max(dot(found, LUMA) * bound, 1e-6);
    float has = dot(was, LUMA);
    was *= min(1.0, top / max(has, 1e-6));
    float3 written = max(was, found);
    if (bad3(written)) written = 0.0;
    light[p] = pack(written);
    if (once > 0.0) {
        // At the places the next keep reads, the share of the light that is
        // the title's own.
        float2 gc = (float2(p) + 0.5) / size * float2(CX, CY);
        uint2 cell = min(uint2(gc), uint2(CX - 1, CY - 1));
        uint2 k = min(uint2((gc - float2(cell)) * 5.0), uint2(4, 4));
        uint2 q = uint2((float2(cell) + (float2(k) + 0.5) / 5.0) * size / float2(CX, CY));
        if (q.x == uint(p.x) && q.y == uint(p.y)) {
            float share = dot(was, LUMA) / max(dot(written, LUMA), 1e-6);
            cells[SHARES + (cell.y * CX + cell.x) * 25 + k.y * 5 + k.x] = float4(share, 1.0, 0.0, 0.0);
        }
    }
    if (probe != 0 && (at.x & 15) == 0 && (at.y & 15) == 0) {
#ifdef STATS
        uint ignored;
        stats.InterlockedAdd(0, 1, ignored);
        stats.InterlockedAdd(4, uint(min(left, 1000.0) * 256.0), ignored);
        stats.InterlockedAdd(8, uint(min(dot(found, LUMA), 1000.0) * 256.0), ignored);
        stats.InterlockedAdd(12, uint(min(dot(written, LUMA), 1000.0) * 256.0), ignored);
#endif
    }
}
#endif
"#;

/// Bytes of the cells' buffer (radiance, slow mean, positions, one-bounce
/// shares, and title camera slots) and of the points' buffer.
const CELLS: u64 = 64 * 36;
const CELL_BYTES: u64 = (2 * CELLS + 1 + 25 * CELLS + title::CAMERA_SLOTS) * 16;
const POINT_BYTES: u64 = 160 * 90 * 48;
/// Where the slow mean is among the cells (float4s), for `crate::lightprobe`.
pub(crate) const CELLS_AT: u32 = CELLS as u32;

struct Pass {
    root: ID3D12RootSignature,
    keep: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    place: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    raise: ID3D12PipelineState,
    air: ID3D12PipelineState,
    reflect: ID3D12PipelineState,
    camera: Option<(ID3D12PipelineState, ID3D12PipelineState)>,
    raise_titled: Option<ID3D12PipelineState>,
    cells: ID3D12Resource,
    points: ID3D12Resource,
    stats: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn make_with(
    device: &ID3D12Device,
    buffer: impl Fn(u64) -> Option<ID3D12Resource>,
    span: u32,
    clean: bool,
    wanted_title: title::Title,
) -> windows::core::Result<Pass> {
    let rs_line = if wanted_title.camera { RS_TITLE } else { RS_BASE };
    // Never pass a DXBC blob to CreateRootSignature: under Wine/vkd3d-proton
    // embedded blob signatures fail with E_FAIL; always parse the active RS
    // string via `crate::rootstring::make`.
    let root = crate::rootstring::make(device, rs_line)?;
    let taken = title::defines(wanted_title);
    let span_def = if span > 1 { format!("#define NORMAL_SPAN {span}\n") } else { String::new() };
    let clean_def = if clean { "#define MEAN_CLEAN\n" } else { "" };
    let pipeline = |part: &str, extra: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let full = format!("{rs_line}\n#define {part}\n{span_def}{taken}{extra}{SOURCE}");
        let code = crate::host::compile(&full, entry, s!("cs_5_1"))?;
        // SAFETY: plain compute PSO creation against `root`.
        unsafe {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let keep = pipeline("KEEP", clean_def, s!("keep"))?;
    let mean = pipeline("KEEP", "", s!("mean"))?;
    let place = pipeline("PLACE", "", s!("place"))?;
    let gather = pipeline("GATHER", "", s!("gather"))?;
    let raise = pipeline("RAISE", "", s!("raise"))?;
    let air = pipeline("AIR", "", s!("clear_air"))?;
    let reflect = pipeline("REFLECT", "", s!("reflect_light"))?;
    let camera = if wanted_title.camera {
        Some((
            pipeline("CAMERA_CHECK", "", s!("camera"))?,
            pipeline("CAMERA_CHECK", "", s!("camera_guess"))?,
        ))
    } else {
        None
    };
    let raise_titled = if wanted_title.camera && wanted_title.normals {
        if title::loads_r8g8(device) {
            pipeline("RAISE", title::NORMALS_DEFINE, s!("raise"))
                .inspect_err(|e| tracing::warn!(error = %e, "no raise with the title's normals: using depth normals"))
                .ok()
        } else {
            tracing::warn!(
                "the card does not support R8G8_UNORM UAV typed load: no raise with the title's normals \
                 (VICTORY_AMBIENT_NORMALS=title), using depth normals"
            );
            None
        }
    } else {
        None
    };
    let made = |bytes| buffer(bytes).ok_or_else(windows::core::Error::empty);
    Ok(Pass {
        root,
        keep,
        mean,
        place,
        gather,
        raise,
        air,
        reflect,
        camera,
        raise_titled,
        cells: made(CELL_BYTES)?,
        points: made(POINT_BYTES)?,
        stats: made(256)?,
    })
}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let host = host()?;
        let wanted = title::wanted();
        let span = if wanted.normals { 0 } else { normal_span() };
        make_with(&host.device, |bytes| host.uav_buffer(bytes), span, mean_clean(), wanted)
            .inspect_err(|e| tracing::warn!(error = %e, "no stand-in for the indirect light"))
            .ok()
    })
    .as_ref()
}

/// The probe's sums and the cells (with the slow mean), once the passes are
/// made and the stand-in is on.
pub(crate) fn probe_buffers() -> Option<(ID3D12Resource, ID3D12Resource)> {
    if !on() {
        return None;
    }
    pass().map(|p| (p.stats.clone(), p.cells.clone()))
}

fn uav_barrier(list: &ID3D12GraphicsCommandList) {
    let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
    // SAFETY: an open list; the barrier names no resource.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// Whether the light of a frame has been kept: the estimate has something
/// to begin with.
static KEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the passes read and write, as views in the heap the list has set.
pub(crate) struct Views {
    /// The image the title's program just wrote.
    pub(crate) image: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// The scene's depth, for [`Role::Resolve`] and [`Role::Miss`].
    pub(crate) depth: D3D12_GPU_DESCRIPTOR_HANDLE,
    /// The size of the image, and how many slices it has.
    pub(crate) size: [u32; 2],
    pub(crate) slices: u32,
    /// The size of the depth (matches `size` except for [`Role::Miss`]).
    pub(crate) depth_size: [u32; 2],
    /// Optional title camera CBV and octahedral normal UAV for [`Role::Resolve`].
    pub(crate) title: title::TitleViews,
}

/// For the line every ten seconds: what the stand-in for reflections did.
struct Said {
    ran: AtomicU64,
    frames: AtomicU64,
    water: AtomicU64,
    not_ready: AtomicU64,
    last_frame: AtomicU64,
    layers: AtomicU64,
}

static SAID_MISS: Said = Said {
    ran: AtomicU64::new(0),
    frames: AtomicU64::new(0),
    water: AtomicU64::new(0),
    not_ready: AtomicU64::new(0),
    last_frame: AtomicU64::new(u64::MAX),
    layers: AtomicU64::new(0),
};

/// What came of a dispatch of the miss program, counted for the ten-second line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum MissNote {
    Ran(u32),
    Water,
    NotReady,
}

/// Counts what came of a dispatch of the miss program; every ten seconds an
/// info line summarizes it.
pub(crate) fn note_miss(note: MissNote) {
    use AtomicOrdering::Relaxed;
    if specular().is_none() {
        return;
    }
    let s = &SAID_MISS;
    match note {
        MissNote::Ran(layer) => {
            s.ran.fetch_add(1, Relaxed);
            s.layers.fetch_or(1 << layer.min(3), Relaxed);
            let frame = crate::frame::current();
            if s.last_frame.swap(frame, Relaxed) != frame {
                s.frames.fetch_add(1, Relaxed);
            }
        }
        MissNote::Water => {
            s.water.fetch_add(1, Relaxed);
        }
        MissNote::NotReady => {
            s.not_ready.fetch_add(1, Relaxed);
        }
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let Some(since) = *last else {
        *last = Some(now);
        return;
    };
    if now.duration_since(since).as_secs_f32() < 10.0 {
        return;
    }
    *last = Some(now);
    let layers = s.layers.swap(0, Relaxed);
    let named: Vec<&str> = [(1, "opaque"), (2, "alpha"), (4, "water"), (8, "other")]
        .iter()
        .filter(|(bit, _)| layers & bit != 0)
        .map(|(_, name)| *name)
        .collect();
    let Specular { share, sky } = specular().unwrap_or(Specular { share: 0.0, sky: 0.0 });
    tracing::info!(
        "a stand-in for reflections (VICTORY_AMBIENT_SPECULAR={share},{sky}) in the last {:.0} s: \
         {} frames, {} dispatches of CS_RayMiss followed (surfaces: {}); {} of water/unhandled layers \
         and {} before a frame's light was kept left as the title had them",
        now.duration_since(since).as_secs_f32(),
        s.frames.swap(0, Relaxed),
        s.ran.swap(0, Relaxed),
        if named.is_empty() { "none".to_owned() } else { named.join(", ") },
        s.water.swap(0, Relaxed),
        s.not_ready.swap(0, Relaxed),
    );
}

/// After the title's program of that role, in `list` with the program's view
/// heap set. Replaces the list's compute root signature and pipeline; false
/// if it recorded nothing.
pub(crate) fn after(list: &HostList, role: Role, views: &Views) -> bool {
    use std::sync::atomic::Ordering;
    let Some(pass) = pass() else {
        return false;
    };
    let (level, constant) = match (role, set(), specular()) {
        (Role::Miss, _, Some(s)) => (s.share, s.sky),
        (Role::Miss, _, None) => return false,
        (Role::Radiance, Set::Off, Some(_)) => (0.0, 0.0),
        (_, Set::Off, _) => return false,
        (_, Set::Estimate(level), _) => (level, 0.0f32),
        (_, Set::Constant(level), _) => (0.0, level),
    };
    let estimate = role == Role::Miss || constant == 0.0;
    if role != Role::Radiance && estimate && !KEPT.load(Ordering::Relaxed) {
        if role == Role::Miss {
            note_miss(MissNote::NotReady);
        }
        return false;
    }
    if role == Role::Air && (constant > 0.0 || air() == 0.0) {
        return false;
    }
    static SAID: Mutex<u32> = Mutex::new(0);
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if *said < 5 {
            *said += 1;
            tracing::info!(?role, size = ?views.size, depth_size = ?views.depth_size, level, constant, "a stand-in for the indirect light");
        }
    }
    list.keep(&pass.cells);
    list.keep(&pass.points);
    list.keep(&pass.stats);
    let [strength, radius] = shade();
    let floats = [level, constant, strength, radius, 0.1, 0.45];
    let mut words = [0u32; 16];
    for (to, v) in words.iter_mut().zip(floats) {
        *to = v.to_bits();
    }
    words[6] = views.depth_size[0];
    words[7] = views.depth_size[1];
    words[8] = follow(role).to_bits();
    words[9] = 4.0f32.to_bits();
    words[10] = air().to_bits();
    words[11] = u32::from(crate::lightprobe::on());
    words[12] = settle().map_or(0.0, |s| s.jump).to_bits();
    words[13] = settle().map_or(0.0, |s| s.fresh).to_bits();
    words[14] = (frame_ms(role) / 1000.0).to_bits();
    words[15] = if once() { 1.0f32 } else { 0.0 }.to_bits();
    let l = &list.list;
    // SAFETY: an open list with the heap of the views set; the title's
    // program has just used these views, so their textures are in the states
    // these views need; buffers are kept alive by `list`.
    unsafe {
        uav_barrier(l);
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, 16, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, views.depth);
        l.SetComputeRootDescriptorTable(2, views.image);
        l.SetComputeRootUnorderedAccessView(3, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(4, pass.points.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(5, pass.stats.GetGPUVirtualAddress());
        let run = |pso: &ID3D12PipelineState, x, y, z| {
            l.SetPipelineState(pso);
            l.Dispatch(x, y, z);
            uav_barrier(l);
        };
        match role {
            Role::Radiance => {
                run(&pass.keep, 8, 9, 1);
                run(&pass.mean, 1, 1, 1);
                KEPT.store(true, Ordering::Relaxed);
            }
            Role::Air => run(&pass.air, views.size[0].div_ceil(8), views.size[1].div_ceil(8), views.slices.div_ceil(2)),
            Role::Resolve => {
                if let Some((cam_pso, guess_pso)) = &pass.camera {
                    if let Some(cbv) = views.title.camera {
                        l.SetComputeRootDescriptorTable(6, cbv);
                        run(cam_pso, 1, 1, 1);
                    } else {
                        run(guess_pso, 1, 1, 1);
                    }
                }
                if constant == 0.0 {
                    run(&pass.place, 8, 9, 1);
                    run(&pass.gather, 20, 45, 1);
                }
                if let (Some(titled), Some(normals)) = (&pass.raise_titled, views.title.normals) {
                    l.SetComputeRootDescriptorTable(7, normals);
                    run(titled, views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1);
                } else {
                    run(&pass.raise, views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1);
                }
                if pass.camera.is_some() {
                    title::note(list, &pass.cells);
                }
            }
            Role::Miss => {
                // Recompute points from this frame's depth: CS_RayMiss runs
                // before the diffuse screen-probe resolve in a frame.
                run(&pass.place, 8, 9, 1);
                run(&pass.gather, 20, 45, 1);
                run(&pass.reflect, views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert_eq!(parse(""), Set::Off);
        assert_eq!(parse("off"), Set::Off);
        assert_eq!(parse("0"), Set::Off);
        assert_eq!(parse("0.8"), Set::Estimate(0.8));
        assert_eq!(parse("constant:0.3"), Set::Constant(0.3));
        assert_eq!(parse("constant:nan"), Set::Off);
    }

    #[test]
    fn specular_settings() {
        assert_eq!(parse_specular(""), None);
        assert_eq!(parse_specular("0"), None);
        assert_eq!(parse_specular("off"), None);
        assert_eq!(parse_specular("1"), Some(Specular { share: 1.0, sky: 0.0 }));
        assert_eq!(parse_specular("0.6, 0.25"), Some(Specular { share: 0.6, sky: 0.25 }));
        assert_eq!(parse_specular("0.6,7"), Some(Specular { share: 0.6, sky: 1.0 }));
        assert_eq!(parse_specular("0.6,x"), Some(Specular { share: 0.6, sky: 0.0 }));
    }

    #[test]
    fn normal_span_parsing() {
        assert_eq!(parse_span(""), 0);
        assert_eq!(parse_span("0"), 0);
        assert_eq!(parse_span("1"), 0);
        assert_eq!(parse_span("title"), 0);
        assert_eq!(parse_span("4"), 4);
        assert_eq!(parse_span("64"), 32);
    }

    #[test]
    fn roles_by_name() {
        assert_eq!(role(b"..CS_ScreenProbes_TemporalResolve_a911b49c_Wrapped.."), Some(Role::Resolve));
        assert_eq!(role(b"..CS_CacheScreenSpaceRadiance_eed2fc35.."), Some(Role::Radiance));
        assert_eq!(role(b"CS_AccumulateLocalLightInscatteringVolume_7e2f5eef"), Some(Role::Air));
        assert_eq!(role(b"..CS_RayMiss_de6b91a6_Wrapped.."), Some(Role::Miss));
        assert_eq!(role(b"CS_RayMiss_Volumetrics_12345678_Wrapped"), None);
        assert_eq!(role(b"CS_TemporalResolve"), None);
    }

    /// Base passes (including REFLECT and MEAN_CLEAN) compile with Wine/system
    /// d3dcompiler_47 and build PSOs against `rootstring::make`.
    #[test]
    fn the_passes_build() {
        let Some(host) = host() else {
            return;
        };
        make_with(&host.device, |bytes| host.uav_buffer(bytes), 0, true, title::Title::default())
            .expect("base ambient passes");
    }

    /// Title camera + octahedral normals passes (and depth-span normals) also
    /// compile and build PSOs cleanly on Wine/vkd3d-proton.
    #[test]
    fn the_title_passes_build() {
        let Some(host) = host() else {
            return;
        };
        let p = make_with(
            &host.device,
            |bytes| host.uav_buffer(bytes),
            0,
            true,
            title::Title { camera: true, normals: true },
        )
        .expect("title camera + normals ambient passes");
        assert!(p.camera.is_some());
        if title::loads_r8g8(&host.device) {
            assert!(p.raise_titled.is_some());
        }
        make_with(&host.device, |bytes| host.uav_buffer(bytes), 4, false, title::Title::default())
            .expect("span-smoothed ambient passes");
    }
}
