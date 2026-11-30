# VIctory on Linux / Wine / Proton

**English** | [Русский](README.ru.md)

A fork of [VIctory](https://github.com/Marvisak/VIctory) — a compatibility layer
that runs Xbox Series X|S titles on a PC from files the user supplies. This fork
targets **Grand Theft Auto VI (Xbox build 1.0.2.1)** on Linux through
**Proton / Wine + vkd3d-proton**, and tries to keep VRAM/RAM use in check.

> This repository contains no game files, code or assets. You need your own copy
> of the game. The project is not affiliated with or endorsed by the game's
> developer or publisher. License: GPL-3.0-or-later.

---

## What it is

- Translates the console's shaders (DXBC/DXIL plus console containers) to D3D12.
- Implements the console system calls (XMem, DStorage, GameInput, XGameRuntime,
  …).
- Patches the renderer for the PC: output size, upscaler, pipelines,
  descriptors.
- Ports the renderer instead of emulating it: the layer tracks the title's
  graphics memory and hands the work to the card.

Further reading:

- [docs/findings.md](docs/findings.md) — measurements and design decisions;
- [docs/README-fxceless.md](docs/README-fxceless.md) — the upstream description;
- [docs/architecture.md](docs/architecture.md) — how the layer is put together;
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — ray tracing.

---

## Requirements

- Linux x86_64, `ntsync` in the kernel if available, Mesa RADV (or a
  proprietary Vulkan driver).
- A GPU with D3D12/Vulkan, Shader Model 6.6 and mesh shaders.
- A CPU with AVX2.
- Wine 11 / Proton Experimental and **vkd3d-proton master** (the 3.2.0 shipped
  with Proton Experimental crashes on six of the title's compute pipelines; see
  [vkd3d-proton](#vkd3d-proton)).
- RAM: 16 GiB or more is comfortable; 8 GiB of VRAM or more.
- Rust (the toolchain is pinned in `rust-toolchain.toml`), `cargo-xwin`, and the
  MSVC target.

A configuration that has been used during development: AMD RX 6600 (RADV),
Proton Experimental 11, vkd3d-proton 3.2, 16 GiB of RAM. It is a reference
point, not a requirement.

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

```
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
paths work where the layer reads them itself. The config path is passed through
`VICTORY_CONFIG`.

---

## Running

```bash
export WINEPREFIX="$HOME/.local/share/Steam/steamapps/compatdata/<prefix>/pfx"
export WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=n,b"
export VICTORY_CONFIG='Z:\path\to\victory.toml'

"$PROTON/files/bin/wine" \
  ./target/x86_64-pc-windows-msvc/release/victory.exe \
  run --execute --console series-s \
  'Z:\path\to\game\game_scarlett_master.exe'
```

- `--console series-s` — Series S profile (1080p, softer image).
- `--console series-x` — Series X profile.

On the first run the layer translates shaders on demand and builds pipelines, so
the picture may take a while to appear and the world can stay dark for a minute
or two while textures stream. That is expected.

### Make the first run faster

```bash
# translate every shader ahead of time (reads game_dir from victory.toml)
wine ./target/x86_64-pc-windows-msvc/release/victory.exe shaders

# build the pipelines earlier runs actually drew with
wine ./target/x86_64-pc-windows-msvc/release/victory.exe warm --used
```

Under Wine the D3D12 pipeline library is not kept (`CreatePipelineLibrary` fails),
so between runs only vkd3d-proton's own cache (`vkd3d-proton.cache` in the
working directory) holds the pipelines. Do not delete it without a reason.

---

## vkd3d-proton

Stock vkd3d-proton 3.2.0 (Proton Experimental 11) crashes on six of the title's
compute pipelines. They drive GPU culling and indirect draws, so without them the
world is mostly empty: wheels and a few props render, everything else is never
submitted.

Use a newer build. Tested with vkd3d-proton master, commit `71cae09`
(2026-11-25), application version 3.2.0, build `71cae091b06571e`.

Build and install (keep the originals as `*.orig` first):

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

# the existing prefix (Wine loads these)
cp build/libs/d3d12/d3d12.dll build/libs/d3d12core/d3d12core.dll \
  "$WINEPREFIX/drive_c/windows/system32/"
```

A run with the new build logs `vkd3d-proton - build: 71cae09...` and no
`compiler crashed making a pipeline`. Builds newer than 3.2.0 should work too;
the point is to get the fix for those compute shaders.

---

## Defaults changed for correct rendering

These experiments used to be on by default under Wine and broke the picture;
they are now opt-in (`=1`):

| Switch | Default | Why |
|---|---|---|
| `VICTORY_PORT_CONSTANTS` | `0` | in-place 32-bit graphics memory does not see the title's writes under Wine → black world |
| `VICTORY_PORT_DESCRIPTORS` | `0` | still being tested |
| `VICTORY_PORT_GUARD` / `PORT_JOURNAL` | `0` | still being tested |
| `VICTORY_SYNC_FINE` | `0` | still being tested |

Texture and pipeline streaming use the Windows values:

- `VICTORY_TEXTURE_STAGE_MS=250` (Wine had 4);
- up to 128 MiB of textures staged per pass (Wine had 32 MiB), catch-up ×3;
- `VICTORY_TEXTURE_ROOM_PERCENT=90` (Wine had 52);
- `VICTORY_CARD_ROOM_FOR_TARGETS_MB=3072` (Wine had 1536);
- `VICTORY_PIPELINE_WAIT_MS=500` (Wine had 50);
- `VICTORY_SCREEN_WAIT_MS=10000` (Wine had 250);
- pipeline compiler worker stack: 64 MiB (was 16 MiB);
- `VICTORY_AMBIENT=0.8` under Wine: the stand-in for the indirect light the
  title's rays would find. Without it night scenes and interiors stay black;
  `0` turns it off.

Each of them can still be overridden with the matching `VICTORY_*` variable.

---

## Performance on stock Proton

Do not expect a normal frame rate on stock Proton. The bottleneck is Wine, not
the GPU:

- The layer has to find out which parts of the title's memory changed every
  frame. On Windows it uses `GetWriteWatch`; under Wine that call walks the
  **whole VMA list** — O(VMAs). With tens of thousands of mappings one call costs
  around 0.1 ms, and the layer makes many calls per frame, so memory tracking
  alone costs tens of milliseconds of CPU time per frame.
- The layer also copies and compares memory that the title and the card share.
  That is the second large CPU cost.
- Stock Proton does not keep the D3D12 pipeline library under Wine, so
  pipelines are rebuilt on every run.
- vkd3d-proton's DXBC/DXIL compiler is single-threaded per pipeline; building
  thousands of pipelines takes minutes on the first run.

The fork carries Wine-side experiments that reduce the write-watch cost
(registering write watches, coalescing regions, a reader/writer lock in
`ntdll`), but they are not part of stock Proton. Without them the world runs at
single-digit FPS even on a fast GPU; the card is idle most of the time and the
CPU is busy in memory tracking. If you need more FPS, the work is in Wine
(`GetWriteWatch`, `NtGetWriteWatch`, write-watch registration), not in the
renderer.

Menus and loading screens are frame-capped and usually fine; the in-world frame
rate is limited by the above.

---

## Known limitations

- **Speed.** In-world FPS is limited by memory tracking and copies under Wine
  (see above). The GPU often waits with nothing queued.
- **Ray tracing** is off by default. Without it, shadows and interiors can be
  too dark or too bright; `-RayTracing` enables RT at a large cost.
- **Stock vkd3d-proton 3.2.0** crashes on six compute pipelines; the layer
  catches the crash and leaves them out, which leaves the world mostly empty.
  Update vkd3d-proton (see [vkd3d-proton](#vkd3d-proton)); with master they
  compile.
- **Textures** keep streaming for the first minutes; surfaces can be black or
  empty until then.
- **Pipelines** are not cached through the D3D12 pipeline library under Wine.
- Distant objects and foliage can flicker; some UI text is blurry.

---

## Troubleshooting

**Black screen, but the window is alive**

- Make sure `VICTORY_PORT_CONSTANTS` is not `1` (it is `0` by default).
- Try `VICTORY_OUTPUT=1920x1080`.
- Look for `renderer port 1`, `no host pipeline`, `device removed` in the log.

**Only wheels and a few props render; the world is mostly empty**

- The title's GPU culling compute pipelines are missing. Look for
  `compiler crashed making a pipeline` in the log and update vkd3d-proton
  (see [vkd3d-proton](#vkd3d-proton)).

**Models or geometry are missing**

- Do not keep a stale `cache/pipelines/warm-bad.txt`: delete it, or run with
  `VICTORY_WARM_BAD=0`. Entries without a fingerprint apply to every run.
- Raise `VICTORY_PIPELINE_WAIT_MS` (500 or more).
- Run `victory warm --used`.

**Everything is a black silhouette; night scenes are too dark**

- The indirect-light stand-in is off. It is on by default under Wine
  (`VICTORY_AMBIENT=0.8`); `0` turns it off, `1` uses all of the estimate.

**Black diamond-shaped icons float in the world**

- They are the game's interaction markers. While their texture has not been
  uploaded yet they show the neutral (black) texture. Let the texture queue
  drain (`textures picked by index`), and use `VICTORY_TEXTURE_STORE` on later
  runs to keep the textures that were already seen.

**The world stays dark for a long time after loading**

- Tens of thousands of texture slots are streaming. Give it 2–3 minutes and
  check `textures picked by index: ... uploaded ... waiting` in the log.

**Little RAM / heavy swapping**

- `VICTORY_RESIDENCY=1` (the default under Wine) limits prefetch.
- Lower `VICTORY_TEXTURE_STAGE_MS` and `VICTORY_TEXTURE_ROOM_PERCENT` if needed.

**Diagnostics**

```bash
VICTORY_D3D12_DRED=light   # device-removed report (diag build)
VICTORY_PANEL=1            # HUD with memory and timings
```

The full list of switches is in the comments where they are read, and in
[docs/README-fxceless.md](docs/README-fxceless.md).

---

## License and credits

GPL-3.0-or-later, see [LICENSE](LICENSE). The one exception is described in
[docs/asset-policy.md](docs/asset-policy.md).

This tree stands on the work of:

- **VIctory** by Marvisak and its contributors;
- **fxceless/victory-fork** — the base of this fork;
- **DexNom/VIctory** — ray tracing, cube gradients, sparse textures;
- **Belobug/VIctory-Belobug-AMD** — ambient light, pipeline workers;
- **FQY55kai/ZJOU-VICTORY**, **myokex/victory-amd**, **Geckomacabre**,
  **cxy0072019-sketch** and others — see the commit history.

Changes in this fork were made with Claude Code and OpenCode.
