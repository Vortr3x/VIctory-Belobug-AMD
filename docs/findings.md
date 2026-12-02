# Empirical Findings & Dead-End Ledger (Linux / Wine / Proton / RADV)

A living record of optimizations, crashes, and dead ends verified directly on Linux (Proton Experimental / Wine 11 + vkd3d-proton + Mesa RADV, AMD RX 6600 8 GiB, Intel i5-9600KF 6C/6T, 15.5 GiB RAM). Recorded here so future sessions never repeat failed experiments.

## Verified Dead Ends & Traps (Do NOT Re-Introduce)

### 1. Naive `watch::guard_ahead()` without full span uncommitted/view validation
- **What happened:** Porting a simplified `guard_ahead()` that only filtered by the first block (`PROTECTED.any(first, first + 1)`) without running `uncommitted_end` and `is_view` across the merged `(first, last)` span over-guarded 3,938 blocks (`318.9 ms` in `VirtualProtect`) and caused a crash (`+0x7b619c read 0x0`) during loading.
- **Resolution:** Reverted cleanly. Any future speculative guarding MUST validate every block in the span against uncommitted holes and non-view title allocations.

### 2. `VICTORY_PORT_CONSTANTS=1` on Wine / vkd3d-proton
- **What happened:** Enabling `VICTORY_PORT_CONSTANTS=1` under Wine/vkd3d-proton renders a black 3D world.
- **Resolution:** Keep off by default on Wine.

### 3. `RWByteAddressBuffer::Load` / `Load4` and embedded DXBC root signatures under Wine
- **What happened:** Wine's `d3dcompiler_47` and `vkd3d-proton` fail on `RWByteAddressBuffer::Load`/`Load4` in internal compute shaders and reject `CreateRootSignature(0, &dxbc_blob)` with `E_FAIL`.
- **Resolution:** Always use `RWStructuredBuffer<uint>` / `RWStructuredBuffer<uint4>` and `crate::rootstring::make(&device, SOURCE)`.

### 4. Early-returning in `Shadow::gpu_writes()` under `VICTORY_WC_NO_BACK=1`
- **What happened:** Returning before `list.defer_gpu_write()` skipped `pending` tracking and `constant_producers` registration, allowing subsequent CPU `update_as()` / `copy_stale()` refreshes to clobber in-flight GPU-written slices.
- **Resolution:** Always call `list.defer_gpu_write()` and maintain `pending`; gate only the final GPU→CPU readback (`wc_no_readback()`).

### 5. RAGE 15-second internal watchdog during heavy first-world-frame load on Wine
- **What happened:** Initial 3D-world streaming burst (especially in `diag` builds) can exceed 15 s on 6c/6t + 8 GiB VRAM, triggering the title's watchdog (`+0x2215aa0` → `+0x23cf683` intentional `write 0x0`) even while frames are actively progressing.
- **Resolution:** Default `VICTORY_NO_WATCHDOG=1` under Wine (`VICTORY_NO_WATCHDOG=0` disables).

### 6. Busy-spinning locks (`*_SPIN > 0`) on 6-core non-SMT CPUs
- **What happened:** Spin-waiting across worker/recording/guard threads starves frame-critical threads on `<= 8`-thread CPUs (confirmed independently in Whiplash and victory-amd).
- **Resolution:** Keep spinning off on `<= 8` threads and run background DirectStorage/pipeline threads below normal priority (`VICTORY_DSTORAGE_PRIORITY=-1`, `VICTORY_PIPELINE_LOWEST=1`).

### 7. `CreatePipelineLibrary(&[], 0)` on vkd3d-proton
- **What happened:** Passing a non-null empty Rust slice (`[].as_ptr(), 0`) returns `E_INVALIDARG` on vkd3d-proton, disabling on-disk PSO caching completely.
- **Resolution:** Pass `(std::ptr::null(), 0)` when initializing an empty library; verified loading 2,675+ pipelines from disk across runs.

### 8. Wiping scratch/upload pools to 0 on every moderate host-pressure sweep
- **What happened:** On 16 GiB RAM hosts where free RAM sits near the pressure watermark, freeing every idle scratch chunk every second triggers ~330/s `vkAllocateMemory` / `CreateCommittedResource` storms on RADV.
- **Resolution:** Retain a warm floor (`WARM_SPARE = 32 MiB`) under normal host pressure, wiping to 0 only when allocations actually fail (`upload_refused()`).

### 9. Enabling `VICTORY_GPU_READONLY_SPLIT=1` without `VICTORY_SEND_CHANGED=1`
- **What happened:** Tracking the 27 MiB GPU-read-only constant/descriptor ring (`0x8404` etc.) outside `pending` slashed `card_steps` fills 18.5× (`745 → 40`) and `under flights` 2× (`8.9 → 4.5 ms`), **but** when `VICTORY_SEND_CHANGED=0` (default on Wine), `Shadow::take()` → `self.copy()` fell back to copying and uploading +50–80 MB/frame of full 64 KiB pages (+25–40 ms/frame net regression).
- **Resolution:** Default `VICTORY_GPU_READONLY_SPLIT` to enabled **only** when `VICTORY_SEND_CHANGED=1` (or explicitly forced with `VICTORY_GPU_READONLY_SPLIT=1`).

### 10. MinGW-w64 `-march=x86-64-v3` AVX `vmovdqa ymm` stack alignment crash in `d3d12core.dll` (GCC PR 54412)
- **What happened:** Compiling `vkd3d-proton` with MinGW GCC `-march=x86-64-v3` (enabling AVX) emits aligned 32-byte `vmovdqa ymm` spills on Windows x64 ABI's 16-byte-aligned stack, causing immediate `STATUS_ACCESS_VIOLATION` inside `d3d12core.dll` under Wine/Proton.
- **Resolution:** Always compile MinGW-w64 `vkd3d-proton` Release builds with `-march=x86-64-v2 -mbmi -mbmi2 -mlzcnt -mno-avx` (never `-march=x86-64-v3` / AVX).

### 11. Unoptimized `-O0` debug `vkd3d-proton` build (`150.9 MB` `d3d12core.dll`)
- **What happened:** Meson's default `buildtype=debug` (`-O0`) produces a `150.9 MB` unoptimized `d3d12core.dll` that severely inflates relay read-back latency (`40.1 ms`) and CPU command submission overhead compared to Release `-O3` (`6.7 MB` `d3d12core.dll`, cutting relay read-backs 3.7× to `10.8 ms`).
- **Resolution:** Always configure `vkd3d-proton` with `--buildtype=release` (`-O3`, e.g. `build-rel-latest`) and have `launcher/proton_installer.py` reject `-O0` debug meson build directories automatically.

### 12. `--console series-x` `7,131 MiB` Unified Memory (`um.rs`) GTT exhaustion hang on 15.5 GiB RAM
- **What happened:** `um::lazy` touches each UM pool whole up front (`710 + 185 + 6,236 = 7,131 MiB` under `--console series-x`), pinning RX 6600's `7,958 MiB` GTT ceiling (`50%` of `15.5 GiB` RAM → `gtt=7,639/7,958 MiB`) and deadlocking `vkd3d_queue` at `98.9%` kernel `sys` time on Frame 1 (`0` frames presented).
- **Resolution:** Added an automatic safety guard in `um.rs`: under `VICTORY_UM=auto`, when `Heap[0]` GTT `< 10 GiB` and running `--console series-x`, UM cleanly disables itself and falls back to Wave 4; `--console series-s` (total UM pools `4,679 MiB` → `gtt_max=6,608/7,958 MiB`) and `>= 24 GiB` RAM `series-x` systems activate UM automatically (explicit `VICTORY_UM=1` overrides). Defaulted 8 GiB launcher presets to `series-s`.

### 13. `VICTORY_PORT_PRIVATE=1` capture TDR without `ORDER_EPOCHS` / `COPIES_FROM_PLACE`
- **What happened:** Under live RX 6600 testing, `VICTORY_PORT_PRIVATE=1` passed the 64-byte GPU readback canary on `0x48bc0000` (`174 MiB`, `86×` less `send_own` traffic, `30×` fewer `card_steps`, `72.5%` GPU busy, `8.5 fps` opening peak, 120 s clean bench with 0 errors), **but** under `VICTORY_CAPTURE=1` extra synchronous readbacks it triggered `0x887A0005` (`DXGI_ERROR_DEVICE_REMOVED`) at `t=92.5s` (and `PORT_PRIVATE=1 + SEND_CHANGED=1` exited early at frame 256) due to missing PR #1 `ORDER_EPOCHS` / `COPIES_FROM_PLACE` cross-submission ordering barriers.
- **Resolution:** Keep `VICTORY_PORT_PRIVATE=0` by default on Wine (opt-in `=1`) until cross-submission ordering barriers land (or use Tier-2 Unified Memory `VICTORY_UM=auto` on `--console series-s`, which eliminates `0x48bc0000` shadow copies without those barriers).

## Major Verified Wins (Linux / Wine / Proton / RX 6600 8 GiB)
- **Proton `ntdll.so` 3-level `NtGetWriteWatch` patch ([`proton-writewatch-fast`](https://github.com/Vortr3x/proton-writewatch-fast)):** Eliminates O(35,000 VMAs) process-wide linear scan & global mutex contention in Wine `GetWriteWatch`.
- **Wave 1 (`274f13c`, ported from `foxhound`):** `CreatePipelineLibrary` Wine fix (2,675 PSOs loaded), `CARD_BATCH` (`1,353 → 13–14` hash dispatches), `mimalloc`, `BURY_ASIDE`, `PRELUDE_POOL`, `pack_copy_tasks` + AVX2 `stream_copy_avx2`, `ROOM_REAL`, `WC_NO_BACK` → entry frame `1,482 ms (0.7 fps) → 302.6 ms (3.3 fps)` and sustained heavy 3D cutscene `250–282 ms (3.5–4.0 fps) → 134.9–136.9 ms (7.3–7.4 fps)`.
- **Wave 2 (ported from `victory-amd` + `Whiplash`, verified in `diag_wave2.log`, 210s warm-cache run, `-C target-cpu=x86-64-v3`):**
  - Bugfixes: `VICTORY_WC_NO_BACK` pending/constant-producer safety (`FIX-05`), Intel Coffee Lake `clzero` concurrent-patch & COW/write-watch fixes, `ASSERT_EXIT` (`0x4dcbc9d` `int3` → `nop`), `VICTORY_MESH_ONE_DIM=1` (fixes black beaches/terrain), DSP convolution wet audio (`dsp_convolve.rs`).
  - Performance & memory: indirect-clamp barrier collapse (`VICTORY_BATCH_EXACT/TRUST`, `VICTORY_CLAMP_FENCED`, `VICTORY_CLAMP_ENHANCED=1` confirmed `on=true` on vkd3d-proton + RADV 26.3.1), `SCRATCH_CHUNK=1 MiB`, warm scratch pool retention, `VICTORY_ALLOCATOR_TRIM` (30 s), per-flight `texback` dedup (`read_backs_of`), `PERSISTENT_MAPPED` + O(N log N) `LevelIndex`, `VICTORY_HOLES_ONCE=30`, zero-GTT card CPU mirrors (`CardCpu::Cpu` / `VICTORY_CARD_CPU_HEAP=1`), O(dirty) `DIRTY_CARDED`, `merge_piece_avx2`, O(N log N) `snapshot_parts`, `VICTORY_CARD_WINDOW_IDLE_MS=30000`, `STALE_GONE`, `take_best_fit`, `VICTORY_FILE_CACHE=1`, `VICTORY_MAP_SAME=1`, `VICTORY_COMPUTE_WAIT_MS` + `VICTORY_COMPUTE_LATE_WAIT_MS`, `VICTORY_LIBRARY_STORE_LATER`, dual-row `RowRuns` CPU texture detiling, `Pipeline::cached_host`, `canonical_placed` + `VICTORY_OWNERLESS_VIEWS`, lock-free `behind::Lane::wake()`, `draw.rs` root-binding cache, `VICTORY_DSTORAGE_PRIORITY=-1`.
  - **Measured vs Wave 1 (`diag` builds, identical 210s window, 0 crashes, 0 GPU errors):**
    - Mean 3D FPS (`draws >= 50`): `4.39 → 5.60 fps` (**+28%**); median 3D FPS: `4.40 → 5.80 fps` (**+32%**); peak 3D FPS: `7.4 → 9.4 fps` (**+27%**); opening 3D scene (`700–980` draws): median `3.6 → 8.7 fps` (**2.4× faster**).
    - Upload BOs created: `8,435 (5,460 MB) → 1,864 (2,625 MB)` (**4.5× fewer Vulkan BOs**).
    - Shared GTT in use: `4,279 → 3,660 MB` (**-619 MB**); live host textures VRAM: `3,507 → 3,012 MB` (**-495 MB**); descriptor views table: `20 → 10 MB`.
- **Wave 3A (`d31397b`, runtime-only, ported from `victory-amd` + `Whiplash`):**
  - `VICTORY_FETCH_GUARD=1` (`host/fetchguard.rs` — cross-queue copy/direct relay fence preventing RDNA 2 TDRs when `VICTORY_RELAY_COPY=1`; caught ~1.7–2.0 live races/frame), `pool::pooled()` aliasing barrier guard + `resting_bytes` subtracted from `texture_room()`, `VICTORY_FRONT_FAST=1` (`host/fast.rs` — longest-first block-claimed parallel front refresh), `VICTORY_GPU_READONLY_SPLIT` (`gpu_ro.rs`, auto-enabled only with `VICTORY_SEND_CHANGED=1`), zero-alloc VEH `open_faulted()`, hoisted `Instant::now()` in `Guards::opened()`, `AddressHash` in `draw.rs`, ocean height-map `SW_64KB_R_X` readback tiling (`RenderPipeConfig`), `VICTORY_BVH_SIZE_COPY=1`.
  - **Measured (`diag_wave3a_ro0.log`, RX 6600 8 GiB, 0 crashes, 0 GPU errors):** `Copies prep` dropped to `178–255 MB` (`39.6–76.9 ms`); **peak 3D FPS reached `11.0 fps` (`91.3 ms/frame`)** (+17% over Wave 2's `9.4 fps`).
- **Wave 3B (`29cfa45`, shader translator v3, ported from `victory-amd` + `Whiplash`):**
  - `TRANSLATOR_VERSION = 3`, `VICTORY_EARLY_DEPTH=1` (Hardware Early-Z / Hi-Z `ForceEarlyDepthStencil` with full `DB_SHADER_CONTROL` / `SV_Coverage` / `SV_Depth*` / `SV_StencilRef` guard), `VICTORY_LINK_MESH=1` (hybrid 32 KiB Mesh+PS output channel pruning via `KeptOutputs`, inspecting already-translated `ps_dxil` directly — verified live on `mesh=72da0ba1efaec1e0 pixel=52f3df4aa5649b6a bytes=28672`), RDNA2 VALU/scalar/bitcode opt pack (`ftz`, `v_med3`, `v_cube*`, `v_mul_legacy_f32`, `s_min`/`s_max`, `v_readlane`/`v_writelane`, `v_bfm_b32`, `VICTORY_SCALAR_SPLITS`, `VICTORY_WATER_TILE_SLOTS`, 10 LLVM bitcode optimization passes), and `every_translator_switch_is_keyed` cache-key guardrail in `shader_cache.rs`.
  - **Verified:** `219/219` `victory-shader` tests, `4/4` `shader_cache` tests, **`34/34` live RX 6600 + Mesa RADV + vkd3d-proton `emit::valu_tests`** (bit-exact GPU execution), and 210s warm-cache `diag_wave3b_final.log` (`0` crashes, `0` GPU errors, `0` refused pipelines, `host-pipelines.bin` 912 KB / 2,938 v3 translations, heavy 2,660-draw city at `6.5 fps` / `153.9 ms`, median `5.75 fps` / `173.2 ms`, peak `7.8 fps` / `128.7 ms` while draining final background v3 PSO compiles).
- **Linux Stack v3 (`proton-writewatch-fast` v3 RB-tree `wineserver` + W1/W2/W3 `ntdll.so`, ABI-safe Release `-O3` `vkd3d-proton 136fcd0`, local-ICD Mesa `26.3.1` RADV with `RADV_LAZY_L2_WRITEBACK=1` + `VkMemoryAliasInfoRADV`, `GLIBC_TUNABLES=glibc.pthread.rseq=0`):**
  - **Measured on identical `HEAD 4ed21e4` (`series-x`, 1280×720 `diag`, 0 crashes / 0 errors):** `wineserver` CPU `44.2% → 2.2%` (**−95%**, `61×` user-time drop), `VirtualProtect` per-block latency **3.8× faster** (`113.0 → 57.4 ms`), guard fault wait **2.0× faster** (`43.4 → 22.2 ms`), relay read-backs **3.7× faster** (`40.1 → 10.8 ms`), Heavy City FPS `4.1–4.8 → 5.8–6.3 fps` (**+31% to +42% FPS at +42% more draws**).
- **Wave 4A / 4B / 4C (`4527fe5`, `35ac3cb`, `ac406fe`):**
  - **4A (Visuals, 8 GiB textures, descriptors):** `ambient.rs` + `ambient/title.rs` (`VICTORY_AMBIENT_NORMALS=title`, `VICTORY_AMBIENT_CAMERA=title`, `VICTORY_AMBIENT_SPECULAR`, `VICTORY_AMBIENT_AIR=1.5`), `VICTORY_DUAL_SOURCE=1`, `VICTORY_SAMPLER_ORDER=1`, `VICTORY_TWIN_EXACT=1` (from `borntofrag34` PR #1: `raw_twins_null` `241–452/f → 5.0/f`, **−98.5%**!), `VICTORY_PC_HOLES=1`, `VICTORY_TEXTURES_IN_PC=1`, `VICTORY_OVER_CAP_RELAX=1`, `VICTORY_POOL_RECLAIM=1`, `VICTORY_RAW_VIEW_CLAMP=1`, `VICTORY_TEXTURE_DIGEST_AVX2=1`, `VICTORY_PLANE_SAME=1`, `VICTORY_INDIRECT_REST=0`.
  - **4B (Watch / shadow / copy-prep / commit backoff):** `VICTORY_SEND_AVX2`, `VICTORY_CARD_WINDOWS_DIRECT`, `VICTORY_WC_KEEP_STORES`, `VICTORY_FAULT_ASK`, `VICTORY_FAULT_UNLOCKED`, `VICTORY_GUARDS_LEAN` (`watch/lean.rs`), `VICTORY_WATCH_FAST`, `VICTORY_COMMIT_BACKOFF` → guard faults & fault lock wait dropped to **`0.00/f` / `0.00 ms`**, `VirtualProtect` dropped to `41.2 ms` (`−63.5%` vs baseline).
  - **4C (Opt-in `<4 GiB` private userptr):** `VICTORY_PORT_PRIVATE=1` + mandatory 64-byte live GPU readback canary (`verify_host_heap()`); kept default `0` (see Dead End #13).
  - **Visual verification (170 s capture, 0 errors):** Pitch-black eyes & chalky skin fixed (crisp sclera, irises, eye glint, warm subsurface skin), missing diner walls & blinding bloom fixed, missing prison cell interior & milky sunset veil cleared (full cinderblock walls + frosted wire-mesh glass refracting sunset).
- **Phase-3 Tier-2 Linux Unified Memory (`um.rs` + `port_heap.rs` + `xmem/bind.rs`, ported from `VIctory-xmem` with dynamic 8 GiB RX 6600 `kept = (reached / 2).clamp(3 GiB, 10 GiB)` split, full 8 GiB ReBAR ON, `512/256 MiB` residency headroom, `VICTORY_UM=auto` + `<10 GiB` GTT `series-x` safety guard):**
  - **Measured live on RX 6600 8 GiB (`--console series-s`, 1280×720 `diag`, 137 s, 0 crashes / 0 errors):**
    - Sustained 3D FPS (`1,671–1,702` draws): **`10.1–10.6 fps` (`94.6–99.2 ms/f`)** (**~2.0×–2.4×** baseline `diag`; `~13–15+ fps` expected in `--release`).
    - `Copies prep`: **`4.2 MB/f`** (down from `260.6–405.4 MB/f` = **62×–96× less data**); `send_own`: **`0.0 MB / 0.00 ms`**; `VirtualProtect`: **`1.7–2.9 ms`** (**~50× faster** than baseline `113.0 ms`); `Lists' steps → Refreshes`: **`4.5–11.2 ms`** (`99.99%` no-op); `Guard faults` & `Relay landing`: **`0.00 ms`**; `GPU busy`: **`59–62%`**; `vram_max=6,637 MiB`, `gtt_max=6,608 / 7,958 MiB` (`1,683 MB` UM paged on card).
  - **Next post-Wave-4 target (path to 20+ FPS):** Remaining `62–66 ms/f` in `copies and fills` (`54–85 ms` guard wait on the few remaining non-UM windows) + lazy on-demand UM pool commitment (removing the up-front `7,131 MiB` pool touch so `series-x` fits under `7,958 MiB` GTT too).
