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

- [docs/findings.md](docs/findings.md) — measurements and design decisions;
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

# release (for playing)
cargo xwin build --release --target x86_64-pc-windows-msvc --locked -p victory

# diag (DRED, drop reasons, detailed logs)
cargo xwin build --profile diag --features diagnostics \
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

## Running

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

Under Wine the D3D12 pipeline library is not kept (`CreatePipelineLibrary`
fails), so between runs only vkd3d-proton's own cache (`vkd3d-proton.cache` in
the working directory) holds compiled pipelines. Do not delete it without a
reason.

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
| `VICTORY_PORT_CONSTANTS` | `0` | Opt-in (`=1`); in-place 32-bit graphics memory misses title writes under Wine → black world |
| `VICTORY_PORT_GUARD` | `0` | Opt-in (`=1`); concurrent guard `VirtualProtect` (view-memory `GetWriteWatch` calls are already skipped on Wine even with `=0`) |
| `VICTORY_SYNC_FINE` | `0` | Opt-in (`=1`) |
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
  pipeline compiler worker stack `64 MiB`.
- **Optional low-VRAM / stability switches:**
  - `VICTORY_TEXTURE_BUDGET_MB=<MiB>` — hard LRU budget for streamed textures;
  - `VICTORY_CARD_SPILL=1` — spills older GPU shadow buffers back to RAM when
    VRAM is tight;
  - `VICTORY_NO_WATCHDOG=1` — disables the title's internal watchdog timer.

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

Measured on the reference setup (RX 6600, i5-9600KF, Proton Experimental 11,
native 1280×720 in the 3D world):

| Metric | Stock Proton `ntdll.so` | VIctory view filter + `proton-writewatch-fast` |
| --- | :---: | :---: |
| `GetWriteWatch` (all threads / frame) | 130.2–186.7 ms | **2.0–2.8 ms** (~60–80×) |
| Refused `GetWriteWatch` calls (view memory) | 341–352 / frame | **0 / frame** |
| `GetWriteWatch` (submitting thread) | 28.3–55.8 ms | **3.6–3.7 ms** |
| Descriptor sync (Port 2) | 11.5–20.1 ms | **~6.3 ms** |
| Frame prep (`preparing per frame`) | 186–287 ms | **111–126 ms** |
| **In-world FPS (native 720p)** | 3.3–5.1 fps | **7.0–7.8 fps** |
| GPU / VRAM errors | 0 | **0** (`~5.2 / 6.5 GiB` VRAM) |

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
- **Pipelines** are not cached through D3D12 `CreatePipelineLibrary` under Wine
  (only `vkd3d-proton.cache` persists across runs).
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
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch**, and others — see git history.
