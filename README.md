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
  `PAGEMAP_SCAN` / `userfaultfd` support recommended. Optional local-ICD patched
  Mesa `26.3.1` RADV (`VK_DRIVER_FILES` with `RADV_LAZY_L2_WRITEBACK=1` +
  `VkMemoryAliasInfoRADV`) unlocks zero-copy **Tier-2 Unified Memory**
  (`VICTORY_UM=auto`) automatically while keeping full 8 GiB ReBAR enabled.
- GPU with D3D12/Vulkan, Shader Model 6.6, and mesh shaders.
- CPU with AVX2.
- Wine 11 / Proton Experimental and **Release `-O3` vkd3d-proton master**
  (`136fcd0`+, built with `-march=x86-64-v2 -mbmi -mbmi2 -mlzcnt -mno-avx`;
  stock 3.2.0 shipped with Proton Experimental crashes on six of the title's
  compute pipelines — see [vkd3d-proton](#vkd3d-proton)).
- Optional but strongly recommended: **[proton-writewatch-fast](https://github.com/Vortr3x/proton-writewatch-fast)**
  v3 (`ntdll.so` W1/W2/W3 write-watch + RB-tree `wineserver`, cutting
  `wineserver` CPU 20× and `VirtualProtect` ~4×).
- RAM: 16 GiB or more; VRAM: 8 GiB or more comfortable (4–8 GiB GPUs use
  adaptive texture mip caps, host-RAM texture holes, and `--console series-s`
  Unified Memory automatically; 12+ GiB GPUs unlock full quality and larger
  target/buffer budgets automatically).
- Rust (toolchain pinned in `rust-toolchain.toml`), `cargo-xwin`, and the
  `x86_64-pc-windows-msvc` target.

Reference development setup: Intel i5-9600KF (6C/6T), 15.5 GiB RAM (zram),
AMD RX 6600 (8 GiB ReBAR ON, local-ICD Mesa `26.3.1` RADV), Proton
Experimental 11 + `proton-writewatch-fast` v3, Release `-O3` vkd3d-proton
master (`136fcd0`), `GLIBC_TUNABLES=glibc.pthread.rseq=0`. This is a reference
point, not a requirement.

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

### Launcher Installation

1. **Install Python 3 and PySide6 (Qt6):**
   - **Arch / CachyOS / SteamOS / Manjaro:** `sudo pacman -S python pyside6`
   - **Ubuntu / Debian / Mint / Pop!_OS:** `sudo apt install python3-pyside6.qtcore python3-pyside6.qtgui python3-pyside6.qtwidgets`
     *(or an isolated venv detected automatically by `victory-launcher`: `python3 -m venv .venv-launcher && .venv-launcher/bin/pip install PySide6`)*
   - **Fedora:** `sudo dnf install python3-pyside6`
2. **Optional (recommended) runtime tools (`gamescope`, `mangohud`, `gamemode`):**
   - **Arch:** `sudo pacman -S gamescope mangohud gamemode`
   - **Ubuntu / Debian:** `sudo apt install gamescope mangohud gamemode`
   - **Fedora:** `sudo dnf install gamescope mangohud gamemode`
3. **One-command setup & desktop integration:**
   ```bash
   chmod +x victory-launcher setup.sh env.sh shaders.sh warm.sh run.sh
   ./victory-launcher --check            # verify hardware & detected paths
   ./victory-launcher --install-proton   # or ./setup.sh
   ./victory-launcher --install-desktop  # add desktop menu entry
   ./victory-launcher --install-bin      # optional: symlink ~/.local/bin/victory-launcher
   ```

The easiest way to configure and run **VIctory-Linux** is the bundled Qt6
(`PySide6`) launcher, which also provides a full CLI mode:

```bash
# Open the graphical launcher (RU / EN UI)
./victory-launcher

# Or use CLI shortcuts:
./victory-launcher --install-proton   # Install isolated Proton-VIctory-WriteWatch (with proton-writewatch-fast)
./victory-launcher --install-desktop  # Add VIctory-Linux Launcher to your desktop application menu
./victory-launcher --install-bin      # Symlink ~/.local/bin/victory-launcher so it runs from anywhere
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
  v3 `ntdll.so` + RB-tree `wineserver` (backing up `wineserver.bak`), verifies
  markers, and deploys **Release `-O3` `vkd3d-proton`** (`build-rel-latest`,
  skipping `-O0` debug builds) + `dxgi.dll` into the Wine prefix.
- **Auto-detection:** finds CPU/GPU/VRAM, monitor resolution & refresh rate,
  `ntsync`, `gamescope`/`mangohud`/`gamemode`, local patched Mesa RADV ICD
  (`mesa-victory-radv/radeon_icd.x86_64.json` → `VK_DRIVER_FILES`), `victory.exe`,
  the game dump (`GTAVI` / `GTA 6` → `game_scarlett_master.exe`), and existing
  cache/save folders — no manual `victory.toml` editing required.
- **Profiles, resolution & upscaling:** built-in presets (`8 GiB Balanced` and
  `8 GiB Max FPS` default to `--console series-s` for out-of-the-box Unified
  Memory on 16 GiB RAM; `12+ GiB High` uses `series-x`; `Safe Mode`;
  `Diagnostics`), output resolution, internal render scale, FidelityFX /
  `VICTORY_FSR_4K`, and **Gamescope** FSR/NIS upscaling with sharpness, VRR,
  and FPS limit.
- **Environment & telemetry:** exports `GLIBC_TUNABLES=glibc.pthread.rseq=0`,
  `VICTORY_UM=auto`, and Wave 1–4 defaults (`VICTORY_INDIRECT_REST=0`,
  `VICTORY_AMBIENT_AIR=1.5`, `VICTORY_DUAL_SOURCE=1`, `VICTORY_TWIN_EXACT=1`),
  supports custom `KEY=VALUE` overrides, launch-command preview, and live
  FPS / frame-time / draw-count telemetry.

---

## Shader Precompilation & Game Launch Guide (CLI Scripts)

Alongside `./victory-launcher`, the repository provides five portable bash
scripts (`setup.sh`, `env.sh`, `shaders.sh`, `warm.sh`, `run.sh`) that
auto-detect `Proton-VIctory-WriteWatch` (automatically installing/repairing it
via `./setup.sh` when missing or unpatched; set `AUTO_INSTALL_PROTON=0` to
disable), `WINEPREFIX`, `victory.exe`, your local patched Mesa RADV ICD
(`radeon_icd.x86_64.json`), and your game dump — running from `CACHE_DIR` so
`vkd3d-proton.cache` never pollutes the repository root.

### 0. Install / repair Custom Proton (`./setup.sh`)

```bash
# Automatically invoked by shaders.sh / warm.sh / run.sh if Proton-VIctory-WriteWatch
# is missing or unpatched, or run manually anytime (stock Proton is never modified):
./setup.sh                  # passes through --base-proton, --proton-mode, --ntdll-file
./setup.sh --dry-run        # preview install command without modifying disk
```

### 1. Optional local overrides (`env.local.sh` or `victory.toml`)

If auto-detection doesn't find your paths (or you want custom defaults), create
a gitignored `./env.local.sh` next to `env.sh` (or point `VICTORY_CONFIG` to
your external `victory.toml`):

```bash
# ./env.local.sh (gitignored — never committed)
GAME_EXE="/path/to/GTAVI/game_scarlett_master.exe"
CACHE_DIR="/path/to/victory-data/cache"
DATA_DIR="/path/to/victory-data/data"
# Optional overrides:
# PROTON_DIR="$HOME/.local/share/Steam/compatibilitytools.d/Proton-VIctory-WriteWatch"
# WINEPREFIX="$HOME/.local/share/Steam/steamapps/compatdata/victory_shaders/pfx"
# MESA_ICD="/path/to/mesa-victory-radv/radeon_icd.x86_64.json"   # set 0 for stock Mesa
```

Inspect the exact resolved environment and command without launching:

```bash
./shaders.sh --dry-run
./warm.sh --dry-run
./run.sh --dry-run
```

### 2. Step 1 — Pre-translate all title shaders (`./shaders.sh`)

Translates every console shader in `game_dir` to DXIL ahead of time (`CACHE_DIR/shaders`):

```bash
./shaders.sh                # uses all CPU threads (--jobs $(nproc))
./shaders.sh --jobs 6       # override worker count
```

### 3. Step 2 — Record & warm the host PSO cache (`./warm.sh`)

To eliminate first-run shader/PSO compile hitches, record the pipelines the
game actually binds and pre-compile them into `host-pipelines.bin` and
`vkd3d-proton.cache`:

```bash
# First short play session with pipeline book recording enabled:
PIPELINE_BOOK=1 ./run.sh    # sets VICTORY_PIPELINE_BOOK=1

# Then pre-compile every recorded PSO offline (defaults to nproc*2/3 jobs for 6C/6T safety):
./warm.sh                   # runs `victory.exe warm --used`
# Or warm every known pipeline regardless of previous runs:
./warm.sh --all
```

The D3D12 pipeline library (`CreatePipelineLibrary` initialized with `(null, 0)`)
works under Wine / vkd3d-proton and reloads 2,600+ compiled PSOs directly from
`host-pipelines.bin` alongside `vkd3d-proton.cache`. Do not delete either cache
without a reason.

### 4. Step 3 — Launch the game (`./run.sh`)

```bash
# Auto-selects --console series-s on <=16 GiB RAM / <=9 GiB VRAM (unlocking Tier-2 UM),
# or --console series-x on higher-memory systems:
./run.sh

# Common override examples:
CONSOLE=series-x ./run.sh                        # Force Series X profile
OUTPUT=1920x1080 ./run.sh                        # Override VICTORY_OUTPUT resolution
GAMESCOPE=1 GAMESCOPE_OUT_W=2560 GAMESCOPE_OUT_H=1440 ./run.sh  # Gamescope FSR upscale
MANGOHUD=1 GAMEMODE=1 ./run.sh                   # MangoHud + GameMode
UM=0 ./run.sh                                    # Force Wave-4 path (VICTORY_UM=0)
DIAG=1 ./run.sh                                  # Launch diagnostics build
./run.sh -- -RayTracing                          # Forward extra arguments to the title
```

On the very first run without pre-warmed caches, the layer translates shaders
on demand and builds pipelines, so the picture may take a while to appear and
the world can stay dark for a minute or two while textures stream. That is
expected.

*(Prefer manual invocation? Set `PROTON`, `WINEPREFIX`,
`WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b"`, `GLIBC_TUNABLES=glibc.pthread.rseq=0`,
and `VICTORY_CONFIG='Z:\path\to\victory.toml'`, then run
`"$PROTON/files/bin/wine" ./target/x86_64-pc-windows-msvc/release/victory.exe run --execute --console series-s 'Z:\path\to\game_scarlett_master.exe'`.)*

---

## vkd3d-proton

Stock vkd3d-proton 3.2.0 (Proton Experimental 11) crashes on six of the title's
compute pipelines. They drive GPU culling and indirect draws, so without them
the world is mostly empty: wheels and a few props render, while the rest of the
geometry is never submitted.

Use a newer **Release (`-O3`)** build. Tested with vkd3d-proton master, commit
`136fcd0` (and earlier `71cae09`). Always compile MinGW-w64 builds with
`--buildtype=release` and `-mno-avx` (MinGW GCC `-march=x86-64-v3` emits aligned
`vmovdqa ymm` spills on Windows' 16-byte stack — GCC PR 54412; never install an
unoptimized `-O0` debug build).

Build and install (back up the originals as `*.orig` first):

```bash
git clone --depth 1 --recurse-submodules --shallow-submodules \
  https://github.com/HansKristian-Work/vkd3d-proton.git
cd vkd3d-proton
meson setup --cross-file build-win64.txt --buildtype=release \
  -Dc_args="-march=x86-64-v2 -mbmi -mbmi2 -mlzcnt -mno-avx" \
  -Dcpp_args="-march=x86-64-v2 -mbmi -mbmi2 -mlzcnt -mno-avx" \
  build-rel-latest
ninja -C build-rel-latest
x86_64-w64-mingw32-strip build-rel-latest/libs/d3d12/d3d12.dll \
  build-rel-latest/libs/d3d12core/d3d12core.dll

# Proton's copy (used for new prefixes)
cp build-rel-latest/libs/d3d12/d3d12.dll build-rel-latest/libs/d3d12core/d3d12core.dll \
  "$PROTON/files/lib/wine/vkd3d-proton/x86_64-windows/"

# existing prefix (Wine loads these)
cp build-rel-latest/libs/d3d12/d3d12.dll build-rel-latest/libs/d3d12core/d3d12core.dll \
  "$WINEPREFIX/drive_c/windows/system32/"
```

A run with the new build logs `vkd3d-proton - build: 136fcd0...` and no
`compiler crashed making a pipeline`. Any newer Release master build containing
that compute-shader fix should work as well.

---

## Wine / Proton defaults and VRAM scaling

### Renderer ports & tracking

| Switch | Default on Wine | Notes |
| --- | :---: | --- |
| `VICTORY_PORT_DESCRIPTORS` | `1` | Tracks dirty descriptor chunks directly (cuts descriptor sync from ~100 ms to ~6 ms); `=0` disables |
| `VICTORY_PORT_JOURNAL` | `1` | Skips redundant page comparisons in write-watch refreshes; `=0` disables |
| `VICTORY_PORT_GUARD` | `1` | Concurrent shared-lock guard `VirtualProtect` + `VICTORY_GUARD_HOT=500` + view-memory `GetWriteWatch` filter; `=0` disables |
| `VICTORY_PORT_CONSTANTS` | `0` | Opt-in (`=1`); in-place 32-bit graphics memory misses title writes under Wine → black world |
| `VICTORY_PORT_PRIVATE` | `0` | Opt-in (`=1`); anonymous `MEM_PRIVATE` + `MEM_WRITE_WATCH` userptr `<4 GiB` heap with mandatory 64-byte live GPU readback canary |
| `VICTORY_PORT_CONSTANTS_ORDER` / `VICTORY_ORDER_EPOCHS` / `VICTORY_COPIES_FROM_PLACE` | `1` / `1` / `1` | Orders in-place indirect clamps into epoch passes across shader writes/waits and runs GPU copies from in-place buffers at their list position (PR #1; `=0` restores prior behavior) |
| `VICTORY_UM` | `auto` | Tier-2 Linux Unified Memory (`VkMemoryAliasInfoRADV`): auto-activates when patched Mesa RADV ICD is loaded (`VK_DRIVER_FILES`), seamlessly falls back to Wave 4 on stock Mesa or on `--console series-x` with `<10 GiB` GTT (`=1` forces, `=0` disables) |
| `VICTORY_UM_VRAM_MB` | `auto` | Overrides UM paged title VRAM budget in MiB (default keeps `(reached / 2).clamp(3 GiB, 10 GiB)` for host textures → ~4 GiB title + ~4 GiB host on 8 GiB RX 6600 with ReBAR ON; `VICTORY_PAGES=0` disables page migration, `VICTORY_PORT_HEAP=0` disables high-VA heap) |
| `VICTORY_DUAL_SOURCE` | `1` | Enables dual-source blending (`SRC1_COLOR` / `SRC1_ALPHA`) for crisp glass/UI/lighting; `=0` disables |
| `VICTORY_SAMPLER_ORDER` | `1` | Canonicalizes static/dynamic sampler table order across translated root signatures; `=0` disables |
| `VICTORY_TWIN_EXACT` | `1` | Exact placed raw-buffer twin matching (from `borntofrag34` PR #1; cuts `raw_twins_null` by 98.5%: `241–452 → 5/f`); `=0` disables |
| `VICTORY_INDIRECT_REST` | `0` | Keeps indirect argument buffers un-rested on Wine/RADV (`=1` restores resting) |
| `VICTORY_AMBIENT_NORMALS` / `VICTORY_AMBIENT_CAMERA` / `VICTORY_AMBIENT_SPECULAR` / `VICTORY_AMBIENT_AIR` | `title` / `title` / `1,0` / `1.5` | Wave-4A ambient lighting overhaul (`ambient.rs` + `ambient/title.rs`): fixes hollow eyes, chalky skin, missing interior bounce, and sunset bloom haze |
| `VICTORY_PC_HOLES` / `VICTORY_TEXTURES_IN_PC` / `VICTORY_OVER_CAP_RELAX` | `1` / `1` / `1` | 8 GiB texture stack: frees host-RAM texture holes, places cold textures in PC RAM, relaxes mip caps when VRAM has headroom (`VICTORY_POOL_RECLAIM=1`, `VICTORY_RAW_VIEW_CLAMP=1`, `VICTORY_TEXTURE_DIGEST_AVX2=1`, `VICTORY_PLANE_SAME=1`, `VICTORY_PLANE_PIN=0`) |
| `VICTORY_SEND_AVX2` / `VICTORY_CARD_WINDOWS_DIRECT` / `VICTORY_WC_KEEP_STORES` | `1` / `1` / `1` | Wave-4B shadow copy-prep: AVX2 page diff/take, direct card windows (`CardCpu::Direct`), and WC store retention |
| `VICTORY_FAULT_ASK` / `VICTORY_FAULT_UNLOCKED` / `VICTORY_GUARDS_LEAN` / `VICTORY_WATCH_FAST` / `VICTORY_COMMIT_BACKOFF` | `1` | Wave-4B watch/VEH optimization (`watch/lean.rs`) + commit-headroom backoff (`host.rs`): eliminates guard-fault lock stalls (`43.4 → 0.00 ms`) |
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

Measured on the reference setup (RX 6600 8 GiB ReBAR ON, i5-9600KF 6C/6T,
15.5 GiB RAM, native 1280×720 warm `diag` builds; `release` builds run faster
without diagnostic counters):

| Metric (`diag` build, 3D world) | Baseline (`4ed21e4`, stock stack) | Wave 3A/3B (`fetchguard` + `front_fast` + v3) | Wave 4 + Linux Stack v3 (`ac406fe`, `series-x`) | **Phase-3 Tier-2 UM (`7851216`, `series-s`, `VICTORY_UM=auto`)** |
| --- | :---: | :---: | :---: | :---: |
| `wineserver` CPU | 44.2% | 44.2% | **2.0%** (−95%) | **<1%** |
| `GetWriteWatch` (all threads / frame) | 3.5 ms (186 ms stock Proton) | ~3.0 ms | ~3.6 ms | **0.1–0.2 ms (`0` dirty pg)** |
| `VirtualProtect` (`changing protections`) | 113.0 ms | ~100 ms | **41.2 ms** (−63.5%) | **1.7–2.9 ms (~50× faster!)** |
| Guard faults / fault lock wait | 180/f / 43.4 ms | ~180/f | **0.00/f / 0.00 ms** | **0.00/f / 0.00 ms** |
| `raw_twins_null` (`VICTORY_TWIN_EXACT=1`) | 241–452/f | 241–452/f | **5.0/f (−98.5%)** | **6.8/f (−98.5%)** |
| `Copies prep` per 3D frame | 260–405 MB | 178–255 MB | 306–505 MB (`63–139 ms`) | **4.2 MB/f (62×–96× less data!)** |
| `Lists' steps → Refreshes` / `Relay landing` | 141.2 ms / 71.9 ms | ~130 ms / 70 ms | 103.0 ms / 58.5 ms | **4.5–11.2 ms / 0.00 ms!** |
| GPU busy % (`card's clock`) | 40% | ~45% | 50% (p90 66%) | **59–62%** |
| **Sustained 3D FPS (`diag`)** | 4.1–4.8 heavy / 5.7 med | 6.5 heavy / 11.0 peak (3A) | 5.8–6.3 heavy (`136fcd0`), 6.8 opening | **10.1–10.6 fps (`94.6–99.2 ms/f` @ 1,702 draws)** |
| VRAM / GTT (`vram_max` / `gtt_max`) | 6.48 / 3.89 GiB | ~6.5 / 3.66 GiB | 6.96 / 5.50 GiB | **6.64 / 6.61 GiB** (`1.68 GiB` UM paged on card) |
| Crashes / GPU errors | 0 / 0 | 0 / 0 | **0 / 0** | **0 / 0** |

Menus and loading screens are frame-capped and run smoothly. With Tier-2 Unified
Memory (`VICTORY_UM=auto` on `--console series-s` with local-ICD Mesa RADV),
shadow copies, `VirtualProtect`, guard faults, and relay read-backs drop to
near zero; remaining frame time is mainly GPU execution (~60% busy) plus
`~62–66 ms` of non-UM window guard waits (next optimization target).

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
- **borntofrag34** — PR #1 `VICTORY_TWIN_EXACT` exact placed raw-buffer twin
  matching (−98.5% `raw_twins_null` stalls), `VICTORY_PORT_CONSTANTS_ORDER` /
  `VICTORY_ORDER_EPOCHS` epoch-ordered in-place indirect clamp passes, and
  `VICTORY_COPIES_FROM_PLACE` in-place GPU buffer copies;
- **VIctory-xmem** — Tier-2 Linux Unified Memory (`um.rs`, `um/{lazy,residency,cpu_reservation}.rs`,
  `port_heap.rs`, `xmem/bind.rs`) and Mesa RADV `VkMemoryAliasInfoRADV`
  (`mesa.patch`) architecture;
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch**, and others — see git history.
