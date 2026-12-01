# VIctory-Linux

**English** | [Русский](README.ru.md)

A fork of [VIctory](https://github.com/Marvisak/VIctory) — a compatibility layer
that runs Xbox Series X|S titles on a PC from files the user supplies. This fork
targets **Grand Theft Auto VI (Xbox build 1.0.2.1)** on Linux through
**Proton / Wine + vkd3d-proton**, scaling VRAM/RAM limits automatically across
4–12+ GiB GPUs while eliminating Wine-side bottlenecks.

> This repository contains no game files, code or assets. You need your own copy
> of the game. The project is not affiliated with or endorsed by the game's
> developer or publisher. License: GPL-3.0-or-later.

---

## What it is

- Translates console shaders (DXBC/DXIL and console containers) to D3D12.
- Implements console system calls (XMem, DStorage, GameInput, XGameRuntime, …).
- Patches the renderer for PC: output size, upscaler, pipelines, descriptors.
- Ports the renderer instead of emulating it: the layer tracks the title's
  graphics memory and submits work directly to the host GPU.

Further reading:

- [AGENTS.md](AGENTS.md) — Linux/Wine/RADV invariants and engineering guide;
- [docs/findings.md](docs/findings.md) — empirical measurements and dead-end ledger;
- [docs/README-fxceless.md](docs/README-fxceless.md) — upstream description and full switch list;
- [docs/architecture.md](docs/architecture.md) — how the layer is put together;
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — ray tracing notes.

---

## Requirements

- Linux x86_64 with Mesa RADV (or another Vulkan driver); `ntsync` and kernel
  `PAGEMAP_SCAN` / `userfaultfd` support recommended.
- GPU with D3D12/Vulkan, Shader Model 6.6, and mesh shaders.
- CPU with AVX2.
- Wine 11 / Proton Experimental and **vkd3d-proton master** (stock 3.2.0
  shipped with Proton Experimental crashes on six of the title's compute
  pipelines; see [vkd3d-proton](#vkd3d-proton)).
- Optional but strongly recommended: **[proton-writewatch-fast](https://github.com/Vortr3x/proton-writewatch-fast)**
  (`ntdll.so` patch for ~60–80× faster `GetWriteWatch` under Proton).
- RAM: 16 GiB or more; VRAM: 8 GiB or more comfortable (4–8 GiB GPUs use
  adaptive texture mip caps automatically; 12+ GiB GPUs unlock full quality
  and larger target/buffer budgets automatically).
- Rust (toolchain pinned in `rust-toolchain.toml`), `cargo-xwin`, and the
  `x86_64-pc-windows-msvc` target.

Reference development setup: Intel i5-9600KF, 16 GiB RAM, AMD RX 6600 (8 GiB,
Mesa RADV), Proton Experimental 11 + `proton-writewatch-fast`, vkd3d-proton
master (`71cae09`). This is a reference point, not a requirement.

---

## Build

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin          # if not installed yet

# release (for playing; x86-64-v3 enables AVX2/BMI2/FMA codegen)
RUSTFLAGS="-C target-cpu=x86-64-v3" cargo xwin build --release \
  --target x86_64-pc-windows-msvc --locked -p victory

# diag (DRED, drop reasons, detailed logs)
RUSTFLAGS="-C target-cpu=x86-64-v3" cargo xwin build --profile diag --features diagnostics \
  --target x86_64-pc-windows-msvc --locked -p victory
```

Binaries:

```text
target/x86_64-pc-windows-msvc/release/victory.exe
target/x86_64-pc-windows-msvc/diag/victory.exe
```

---

## Configuration

Create `victory.toml` **outside the repository** (next to your game dump, for
example):

```toml
[paths]
# Directory with the game dump (not the exe itself)
game_dir = '/path/to/game/dump'

# Shader and pipeline cache (a fast disk is better)
cache_dir = '/path/to/victory-data/cache'

# Game saves
data_dir = '/path/to/victory-data/data'

test_titles = []
```

Paths inside the Wine prefix are usually written as `Z:\...`; native Linux
paths work where the layer reads them itself. Pass the config path via
`VICTORY_CONFIG`.

---

## Quick start: Linux GUI Launcher

The easiest way to configure and run **VIctory-Linux** is the bundled Qt6
(`PySide6`) launcher, which also provides a full CLI mode:

```bash
# Open the graphical launcher (RU / EN UI)
./victory-launcher

# Or use CLI shortcuts:
./victory-launcher --install-proton   # Install isolated Proton-VIctory-WriteWatch (with proton-writewatch-fast)
./victory-launcher --install-desktop  # Add VIctory-Linux Launcher to your desktop application menu
./victory-launcher --check            # Show detected CPU/GPU/display, Proton status, and paths
./victory-launcher --shaders          # Pre-translate all shaders ahead of time
./victory-launcher --warm             # Warm up the host PSO cache
./victory-launcher --launch           # Launch directly with the active profile
```

What the launcher handles automatically:

- **Isolated Custom Proton (`Proton-VIctory-WriteWatch`):** clones your Steam
  Proton via btrfs/XFS reflink into
  `~/.local/share/Steam/compatibilitytools.d/Proton-VIctory-WriteWatch` (leaving
  stock `Proton - Experimental` untouched), installs/builds the patched
  [`proton-writewatch-fast`](https://github.com/Vortr3x/proton-writewatch-fast)
  `ntdll.so`, verifies its symbols, and deploys `vkd3d-proton` + `dxgi.dll`
  into the Wine prefix.
- **Auto-detection:** finds CPU/GPU/VRAM, monitor resolution & refresh rate,
  `ntsync`, `gamescope`/`mangohud`/`gamemode`, `victory.exe`, the game dump
  (`game_scarlett_master.exe`), and existing cache/save folders — no manual
  `victory.toml` editing required.
- **Profiles, resolution & upscaling:** built-in presets (`8 GiB Balanced`,
  `8 GiB Max FPS`, `12+ GiB High`, `Series S Compat`, `Diagnostics`), console
  profile (`series-x` / `series-s`), output resolution, internal render scale,
  FidelityFX / `VICTORY_FSR_4K`, and **Gamescope** FSR/NIS upscaling with
  sharpness, VRR, and FPS limit.
- **Environment & telemetry:** toggle all Wave 1–3 switches, add custom
  `KEY=VALUE` variables, inspect/copy the exact launch command, and monitor
  live parsed FPS / frame-time / draw-count telemetry.

---

## Manual running

```bash
export PROTON="$HOME/.local/share/Steam/steamapps/common/Proton - Experimental"
export WINEPREFIX="$HOME/.local/share/Steam/steamapps/compatdata/<prefix>/pfx"
export WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b"
export VICTORY_CONFIG='Z:\path\to\victory.toml'

"$PROTON/files/bin/wine" \
  ./target/x86_64-pc-windows-msvc/release/victory.exe \
  run --execute --console series-s \
  'Z:\path\to\game\game_scarlett_master.exe'
```

- `--console series-s` — Series S profile (lighter defaults; under Wine
  `VICTORY_OUTPUT` defaults to `1280x720` at native 1.0 render scale unless
  overridden, e.g. `VICTORY_OUTPUT=1920x1080`).
- `--console series-x` — Series X profile.

On the first run the layer translates shaders on demand and builds pipelines,
so the picture may take a while to appear and the world can stay dark for a
minute or two while textures stream. That is expected.

### Make the first run faster

```bash
# translate every shader ahead of time (reads game_dir from victory.toml)
"$PROTON/files/bin/wine" ./target/x86_64-pc-windows-msvc/release/victory.exe shaders

# build the pipelines earlier runs actually drew with
"$PROTON/files/bin/wine" ./target/x86_64-pc-windows-msvc/release/victory.exe warm --used
```

The D3D12 pipeline library (`CreatePipelineLibrary` initialized with `(null, 0)`)
works under Wine / vkd3d-proton and reloads 2,600+ compiled PSOs directly from
disk alongside `vkd3d-proton.cache`. Do not delete either cache without a reason.

---

## vkd3d-proton

Stock vkd3d-proton 3.2.0 (Proton Experimental 11) crashes on six of the title's
compute pipelines. They drive GPU culling and indirect draws, so without them
the world is mostly empty: wheels and a few props render, while the rest of the
geometry is never submitted.

Use a newer build. Tested with vkd3d-proton master, commit `71cae09`
(2026-11-25), build `71cae091b06571e`.

Build and install (back up the originals as `*.orig` first):

```bash
git clone --depth 1 --recurse-submodules --shallow-submodules \
  https://github.com/HansKristian-Work/vkd3d-proton.git
cd vkd3d-proton
meson setup --cross-file build-win64.txt build
ninja -C build
x86_64-w64-mingw32-strip build/libs/d3d12/d3d12.dll \
  build/libs/d3d12core/d3d12core.dll

# Proton's copy (used for new prefixes)
cp build/libs/d3d12/d3d12.dll build/libs/d3d12core/d3d12core.dll \
  "$PROTON/files/lib/wine/vkd3d-proton/x86_64-windows/"

# existing prefix (Wine loads these)
cp build/libs/d3d12/d3d12.dll build/libs/d3d12core/d3d12core.dll \
  "$WINEPREFIX/drive_c/windows/system32/"
```

A run with the new build logs `vkd3d-proton - build: 71cae09...` and no
`compiler crashed making a pipeline`. Any newer master build containing that
compute-shader fix should work as well.

---

## Wine / Proton defaults and VRAM scaling

### Renderer ports & tracking

| Switch | Default on Wine | Notes |
| --- | :---: | --- |
| `VICTORY_PORT_DESCRIPTORS` | `1` | Tracks dirty descriptor chunks directly (cuts descriptor sync from ~100 ms to ~6 ms); `=0` disables |
| `VICTORY_PORT_JOURNAL` | `1` | Skips redundant page comparisons in write-watch refreshes; `=0` disables |
| `VICTORY_PORT_GUARD` | `1` | Concurrent shared-lock guard `VirtualProtect` + `VICTORY_GUARD_HOT=500` + view-memory `GetWriteWatch` filter; `=0` disables |
| `VICTORY_PORT_CONSTANTS` | `0` | Opt-in (`=1`); in-place 32-bit graphics memory misses title writes under Wine → black world |
| `VICTORY_WC_NO_BACK` | `1` | Keeps write-combined card-buffer GPU writes on the GPU while preserving `pending` safety; `=0` disables |
| `VICTORY_CARD_CPU_HEAP` | `1` | Keeps card-buffer CPU mirrors in plain host heap (`Box<[u8]>`) instead of Vulkan GTT BOs + O(dirty) `DIRTY_CARDED`; `=0` disables |
| `VICTORY_CARD_BATCH` | `1` | Batches card-shadow GPU hash/compare dispatches (~100× fewer passes); `=0` disables |
| `VICTORY_CLAMP_ENHANCED` | `1` | Scoped D3D12 Enhanced Barriers (`COMPUTE_SHADING -> EXECUTE_INDIRECT`) + `VICTORY_BATCH_EXACT/TRUST`, `VICTORY_CLAMP_FENCED`, `VICTORY_MESH_ONE_DIM=1` (fixes black terrain/beaches) |
| `VICTORY_HOLES_ONCE` | `30` | Caches `VirtualQuery` uncommitted holes for 30 frames (plus cross-submission `PERSISTENT_MAPPED` cache); `=0` disables |
| `VICTORY_FILE_CACHE` | `1` | Strips `FILE_FLAG_NO_BUFFERING` on read-only opens so Linux page cache buffers `.rpf` reads; `=0` disables |
| `VICTORY_ALLOCATOR_TRIM` | `1` | Refreshes command allocators every 30 s (`VICTORY_ALLOCATOR_TRIM_S`) to bound driver memory growth; `=0` disables |
| `VICTORY_FETCH_GUARD` | `1` | Synchronizes copy-queue relay fetches against in-flight direct-queue writes to prevent RDNA 2 TDRs; `=0` disables |
| `VICTORY_FRONT_FAST` | `1` | Longest-first, block-claimed parallel CPU front-buffer refresh across helper threads; `=0` disables |
| `VICTORY_GPU_READONLY_SPLIT` | `auto` | Splits console GPU-RO ranges (`0x8404`, etc.) out of `pending`; defaults to `1` only when `VICTORY_SEND_CHANGED=1` (explicit `0`/`1` overrides) |
| `VICTORY_BVH_SIZE_COPY` | `1` | Fast GPU-side BVH post-build size copy without stalling CPU readback; `=0` disables |
| `VICTORY_EARLY_DEPTH` | `1` | Emits hardware Early-Z / Hi-Z (`ForceEarlyDepthStencil`) in translated PS (v3) whenever `DB_SHADER_CONTROL` and outputs allow; `=0` disables |
| `VICTORY_LINK_MESH` | `1` | Hybrid 32 KiB Mesh+PS output channel pruning (`KeptOutputs`) to fit heavy mesh shaders within D3D12 payload limits; `=0` disables |
| `VICTORY_SCALAR_SPLITS` | `1` | Emits per-lane scalar split lowering in v3 translator (with RDNA2 `v_med3`/`v_cube*`/`v_bfm_b32`/`ftz` & bitcode opt pack); `=0` disables |
| `VICTORY_WATER_TILE_SLOTS` | `1` | Translates water tile slot indexing safely for Wave32/RDNA2 GPUs; `=0` disables |
| `VICTORY_NO_WATCHDOG` | `1` | Disables the title's 15 s internal hang watchdog during heavy world-load bursts (`=0` keeps it); `ASSERT_EXIT` (`0x4dcbc9d`) is always patched |
| `VICTORY_LEVELS_ON_DEMAND` | `0` | Opt-in (`=1`); sparse/tiled mip streaming can cause missing surfaces or RADV GPUVM faults |

### Adaptive VRAM & streaming defaults

- **Adaptive per-texture mip cap (`over_cap`):** protects UI, non-BC, and
  small-mip textures (`< 5` mips or non-power-of-two) and scales streamed BC
  textures smoothly by VRAM tier and live usage:
  - `<= 5 GiB` budget (4 GiB tier): 256/128 color, 128/64 BC4/BC5 normal/mask;
  - `<= 9 GiB` budget (6–8 GiB tier): 512/256 color, 256/128 BC4/BC5 normal/mask;
  - `> 9 GiB` budget (12+ GiB tier): 1024 → 512 → 256 (upstream quality).
  - Override with `VICTORY_TEXTURE_MAX=<px>` (`0` disables capping).
- **`VICTORY_CARD_ROOM_FOR_TARGETS_MB`:** defaults to `1280` on Wine with
  `<= 9 GiB` VRAM budget, `2560` on Wine with `> 9 GiB` (`3072` on Windows).
- **`VICTORY_TEXTURE_ROOM_PERCENT=90`** (50–97), **`VICTORY_TEXTURE_STAGE_MS=250`**
  (up to 128 MiB/frame on `<= 16 GiB` RAM, catch-up ×3 on large backlogs;
  override via `VICTORY_TEXTURE_STAGE_MB` / `VICTORY_TEXTURE_CATCHUP=0`).
- **`VICTORY_TEXTURE_HASH_EVERY=32`** under Wine (`8` on Windows).
- **`VICTORY_WINDOW_KB=1024`** and **`VICTORY_WINDOW_TAILS=1`** under Wine to
  avoid RADV GPUVM window churn (`4096` on Windows).
- **`VICTORY_RESIDENCY=1`** under Wine (limits prefetch under RAM/commit
  pressure; `=0` disables).
- **`VICTORY_AMBIENT=0.8`** under Wine (indirect-light stand-in so interiors
  and night scenes are not pitch black; `=0` disables).
- **`VICTORY_PIPELINE_WAIT_MS=500`**, **`VICTORY_SCREEN_WAIT_MS=10000`**,
  **`VICTORY_COMPUTE_WAIT_MS=10000`** (`VICTORY_COMPUTE_LATE_WAIT_MS=400`, protects
  once-only face blend-shape compute shader `61e54e90adccaf6a`),
  **`VICTORY_LIBRARY_STORE_LATER=1`**, pipeline compiler worker stack `64 MiB`.
- **CPU / Memory / Audio polish:** `mimalloc` allocator (`VICTORY_ALLOCATOR=system`
  opt-out), `SCRATCH_CHUNK=1 MiB` with warm pool retention, `VICTORY_BURY_ASIDE=1`,
  `VICTORY_PRELUDE_POOL=1`, `VICTORY_CARD_WINDOW_IDLE_MS=30000`, `STALE_GONE`
  5 s placed-texture cleanup, `VICTORY_DSTORAGE_PRIORITY=-1`, `VICTORY_MAP_SAME=1`,
  AVX2 `merge_piece_avx2` + `stream_copy_avx2`, dual-row `RowRuns` CPU texture
  detiling, placed-view canonicalization (`VICTORY_OWNERLESS_VIEWS`), Intel
  Coffee Lake `clzero` VEH race/COW fixes, and wet DSP audio convolution
  (`dsp_convolve.rs` for phone calls, radios, and reverb).
- **Optional low-VRAM / stability switches:**
  - `VICTORY_TEXTURE_BUDGET_MB=<MiB>` — hard LRU budget for streamed textures;
  - `VICTORY_CARD_SPILL=1` — spills older GPU shadow buffers back to RAM when
    VRAM is tight.

Every default can be overridden with its `VICTORY_*` environment variable.

---

## Performance & Proton `GetWriteWatch` patch

On stock Proton, in-world FPS is CPU-bound in Wine's memory tracking, not on
the GPU:

- Every frame the layer queries dirty title memory with `GetWriteWatch`. In
  stock Wine/Proton, `NtGetWriteWatch` contends on a global `virtual_mutex`,
  walks the process VMA tree, and runs `PAGEMAP_SCAN` in small 256-region
  chunks.
- **On the VIctory side**, this fork skips known view-memory ranges before
  calling `GetWriteWatch` (eliminating ~340–350 refused calls per frame) and
  enables renderer ports #2 and #7 by default on Wine.
- **On the Proton side**, pair this fork with
  **[Vortr3x/proton-writewatch-fast](https://github.com/Vortr3x/proton-writewatch-fast)**
  — a 3-level `ntdll.so` patch (`virtual_rwlock` with recursion-safe read
  nesting, dedicated `ww_ranges` + `ww_rwlock`, lock-decoupled `PAGEMAP_SCAN`
  fast path with `rgns[2048]`).

Measured on the reference setup (RX 6600 8 GiB, i5-9600KF 6C/6T, 16 GiB RAM,
Proton Experimental 11 + `proton-writewatch-fast`, native 1280×720 in 210 s warm
`diag` runs; `release` builds run faster without diagnostic counters):

| Metric | Stock Proton `ntdll.so` | Wave 1 (`foxhound` + `proton-writewatch-fast`) | Wave 2 (`victory-amd` + `Whiplash` + `x86-64-v3`) | Wave 3A/3B (`fetchguard` + `front_fast` + translator v3) |
| --- | :---: | :---: | :---: | :---: |
| `GetWriteWatch` (all threads / frame) | 130.2–186.7 ms | 2.0–2.9 ms | ~3.0 ms (0 refused) | **~3.0 ms** (0 refused) |
| Card hash / compare dispatches | 1,353 / 58 | 14 / 5 | 14 / 5 | **14 / 5** |
| Upload BOs created (210 s) | — | 8,435 (5,460 MB) | 1,864 (2,625 MB) | **1,864** (4.5× fewer than Wave 1) |
| Shared GPU memory (GTT) in use | — | 4,279 MB | 3,660 MB (−619 MB) | **3,660 MB** |
| Live host textures VRAM | — | 3,507 MB | 3,012 MB (−495 MB) | **3,012 MB** (`resting_bytes` accounted) |
| Descriptor views table | — | 20 MB | 10 MB (2× smaller) | **10 MB** |
| `Copies prep` per heavy 3D frame | — | — | ~230–310 MB | **178–255 MB (`39.6–76.9 ms`)** |
| **3D peak / heavy scene (`diag`)** | 3.3–5.1 fps | 7.4 fps peak | 9.4 fps peak (5.80 median) | **11.0 fps peak (`91.3 ms`)** (Wave 3A); **6.5 fps** @ 2,660 draws (Wave 3B v3) |
| Shader translator & GPU VALU suite | v2 | v2 | v2 | **v3 (`Early-Z`, 32 KiB Mesh+PS link, 34/34 RX 6600 VALU tests)** |
| Pipeline library loaded from disk | 0 | 2,669+ | 2,669+ | **2,938 v3 translations (`host-pipelines.bin` 912 KB)** |
| Crashes / GPU errors / refused PSOs | 0 | 0 | 0 | **0 / 0 / 0** |

Menus and loading screens are frame-capped and run smoothly; in-world speed is
now primarily limited by remaining guard `VirtualProtect` calls and CPU shadow
copies.

---

## Known limitations

- **Speed.** Even with `proton-writewatch-fast`, in-world FPS is CPU-limited by
  guard page protection changes and shared-memory copies under Wine.
- **Ray tracing** is off by default. Without it, shadows and interiors can look
  too dark or too bright; `-RayTracing` enables RT at high cost.
- **Stock vkd3d-proton 3.2.0** crashes on six compute pipelines; update to
  vkd3d-proton master (see [vkd3d-proton](#vkd3d-proton)).
- **Textures** stream over the first 1–3 minutes; surfaces may stay dark or
  missing until the initial queue drains.
- Distant objects and foliage can flicker; some UI text can be blurry.

---

## Troubleshooting

**Black screen, but the window is alive**

- Verify `VICTORY_PORT_CONSTANTS` is not `1` (default is `0`).
- Try setting `VICTORY_OUTPUT=1920x1080` or `1280x720` explicitly.
- Check the log for `renderer port 1`, `no host pipeline`, or `device removed`.

**Only wheels and a few props render; the world is mostly empty**

- The title's GPU culling compute pipelines failed to compile. Search the log
  for `compiler crashed making a pipeline` and install vkd3d-proton master
  (see [vkd3d-proton](#vkd3d-proton)).

**Black character faces / thousands of textures stuck waiting on 8 GiB VRAM**

- Make sure `VICTORY_LEVELS_ON_DEMAND` is `0` (default) and
  `VICTORY_TEXTURE_MAX` is not forced to `0`.
- If VRAM still fills up, set `VICTORY_TEXTURE_BUDGET_MB=2048` and/or
  `VICTORY_CARD_SPILL=1`.

**Models or geometry are missing**

- Delete any stale `cache/pipelines/warm-bad.txt`, or run with
  `VICTORY_WARM_BAD=0`.
- Raise `VICTORY_PIPELINE_WAIT_MS` (500 or higher).
- Run `victory warm --used`.

**Everything is a black silhouette; night scenes are too dark**

- Indirect-light fallback is off. On Wine it defaults to `VICTORY_AMBIENT=0.8`
  (`0` turns it off, `1` applies the full estimate).

**Black diamond-shaped icons float in the world**

- Those are interaction markers waiting for their textures to upload. Let the
  queue drain (`textures picked by index`), and optionally use
  `VICTORY_TEXTURE_STORE` to cache seen textures across runs.

**Low RAM / heavy swapping**

- Keep `VICTORY_RESIDENCY=1` (default on Wine).
- Lower `VICTORY_TEXTURE_STAGE_MS` or `VICTORY_TEXTURE_STAGE_MB` if needed.

**Diagnostics**

```bash
VICTORY_D3D12_DRED=light   # device-removed report (diag build)
VICTORY_PANEL=1            # HUD with memory and timings
```

Full list of switches: in the source comments and in
[docs/README-fxceless.md](docs/README-fxceless.md).

---

## License and credits

GPL-3.0-or-later, see [LICENSE](LICENSE). The single asset-policy exception is
documented in [docs/asset-policy.md](docs/asset-policy.md).

This fork builds on the work of:

- **VIctory** by Marvisak and contributors;
- **fxceless/victory-fork** — upstream base of this fork;
- **DexNom/VIctory** — ray tracing, cube gradients, sparse textures;
- **Belobug/VIctory-Belobug-AMD** — ambient light, pipeline workers;
- **camqu9/Victory-Belobug-Micro** — inspiration for adaptive mip capping, LRU
  texture budget, card buffer spill, and watchdog toggle;
- **readmet3xt-lab/foxhound** — vkd3d-proton `CreatePipelineLibrary(null, 0)`
  fix, batched card hashing, `mimalloc`, `BURY_ASIDE`, `PRELUDE_POOL`,
  parallel AVX2 upload packing, `ROOM_REAL`, `WC_NO_BACK`;
- **eikkapine/victory-amd** — indirect-clamp enhanced barriers & batch
  exact/trust/fenced, `SCRATCH_CHUNK=1 MiB`, zero-GTT `CardCpu::Cpu`,
  `DIRTY_CARDED`, `PERSISTENT_MAPPED` + `LevelIndex`, `HOLES_ONCE`,
  `merge_piece_avx2`, `canonical_placed`, `Pipeline::cached_host`,
  `VICTORY_MESH_ONE_DIM`, `VICTORY_FILE_CACHE`, `ASSERT_EXIT`, `dsp_convolve`,
  `VICTORY_FETCH_GUARD`, `pool::pooled()` aliasing guard, ocean `SW_64KB_R_X`
  readback, `VICTORY_LINK_MESH` (`KeptOutputs`), and the RDNA2 VALU/scalar/opt
  translator v3 pack;
- **Whiplash** — `VICTORY_WC_NO_BACK` pending safety (`FIX-05`), Intel
  `clzero` VEH race/COW fixes, `VICTORY_ALLOCATOR_TRIM`, dual-row `RowRuns`
  CPU texture detiling, `VICTORY_DSTORAGE_PRIORITY`, `VICTORY_FRONT_FAST`,
  `VICTORY_GPU_READONLY_SPLIT`, `VICTORY_EARLY_DEPTH` (Hardware Early-Z), and
  agent/findings discipline;
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch**, and others — see git history.
