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
