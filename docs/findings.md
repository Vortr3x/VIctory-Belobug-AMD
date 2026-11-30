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

---

# What was learned on the RX 7900 XTX (2026-11-23 to 2026-11-25)

One PC: i9-12900K (8 fast cores, 8 slow ones, 24 threads), 64 GB, Radeon RX 7900 XTX
24 GB, Windows 11, 1440p, Series X profile. Figures are of diagnostics builds with a
screenshot a second. Scenes are not the same from run to run, so read differences
under about 5 % as nothing. What a switch does is in the comment where it is read.

## Where a frame goes

Median of whole runs, same part of the prologue: 280 ms, then 124, 103, 75, now 46-65.
On the water (first boat mission) 46-53 ms.

The title needs 33 ms. Of a 55 ms frame on the water:

- **The thread that prepares submissions: 48 ms.** It is the wall. Steps of the lists
  18 (refreshes of host copies 10), steps done on the card 7, waiting for descriptor
  records 6, asking the write watch 5, copies in the card's memory 4, the title's bytes
  under shader writes 4.
- **The card: about 41 ms busy**, the next wall.
- **List calls: 36,000 a frame, 230 ms of work** spread over eight threads. In a street
  chase 67,000 calls and 430 ms.
- Descriptor records copied as plain bytes: 400,000 slots looked at, 40,000 mirrored a
  frame, most of them empty.
- Landing what shaders wrote: 16 MB a frame put as dwords, on a thread of its own.

## The one idea behind most of it

On the console the CPU and the graphics processor share memory. Here they do not, so
everything one writes and the other reads must be noticed and moved. Every large cost
is one of four: **noticing** writes of the title (write watch, guards), **noticing**
writes of shaders (hashes on the card, compares on the CPU), **moving** them, and
**waiting** until an order is safe. Gains came from making each of them narrower
(dwords, not pages), wider (threads, AVX2) or later (on the card, behind the frame),
in that order of size:

| What | Frame before | after |
|---|---|---|
| Descriptor records of draws' tables left to the draws | 280 ms | about 124 |
| Our hash passes over card copies, 64 threads a piece | card 79 ms | 66 |
| Preparing on a thread of its own, refreshes and records spread | 103 | 75 |
| List calls written down and translated by eight threads (`VICTORY_THIN`) | 75 | 68 |
| Submissions joined, card steps, textures sent ahead | 68 | about 63 |
| Title bytes under shader writes compared with AVX2 on six threads | 14 ms of it | 4-7 |
| Stores into guarded memory looked at first, fewer guards reset | 69 ms of threads' time | about 6 |

(Each figure is from the run in which it was measured; they overlap and do not add up.)

## Faults found, and what they were

- **Boats sank, the sea plane went under.** The ocean's height and displacement maps are
  textures that compute passes write and the title's physics sample on the CPU. They were
  never brought back to title memory. Fixed by Geckomacabre's read-back as merged in
  fxceless/victory-fork f5c03f3b; on by default here (`VICTORY_TEXTURE_BACK=0`: off).
  With it the boat stays up through a whole run; without it sank in every one.
- **A device loss about every 16 minutes**: a page fault inside a texture made in the same
  tenth of a second. A slot showed it before its upload had run.
  `VICTORY_SHOW_AFTER=1`; none in the sessions since (likely fixed, not proven).
- **A rare lost write** (6 of 200 runs of a stress test): a view was mapped between our
  look at its guards and our lock, and views were opened one after another. None in 603
  runs after.
- **Blocky patches**: indirect dispatches cut at 65,535 groups.
- **Square holes and dashed edges in shadows**: pixel shaders that read their quad's
  neighbours with wave reads; on AMD helper lanes take no part in them.
- **Cube reflections too blurred, wrong materials**: DXIL's `Log` is base 2, and
  normalized buffer codes were one step off.
- **Every ray missed**: the dispatch flag that says counts are threads, not groups.

## Measured and not worth it

- Unordered early pipelines for everything (AMD's compiler crashed).
- Series S profile, smaller textures, a second drawing queue, `ASYNC_SUBMIT` off.
- Mapping pages on sixteen threads: no more pages mapped, frames longer.
- Scalar buffer loads four dwords a call (`VICTORY_SHADER_OPT=127`): no gain on this card.
- Wave sizes, fused multiply-adds, fast reciprocals, raw picked buffers, leaving out
  barriers: nothing to 0.1 ms each. Exact RDNA float rules (`VICTORY_RDNA_FLOAT`): 0.8 ms.
- Running the console's shader code natively on the card: the Windows driver takes no raw
  code, the two generations differ, and a Vulkan host layer ends at the same compiler. What
  is left to gain from shader code was guessed at under 1 ms.
- An on-screen panel of numbers (`VICTORY_PANEL`): it helps finding where a frame goes but
  costs some, so it is off and F3 shows it.

## What is next

1. The preparing thread: split what one submission does over two threads in a row; ask
   for the next submission while this one is sent; view the card's own buffers where fills
   copy them now.
2. The card: small buffers' copies in its own memory (`VICTORY_CARD_BUFFERS_MIN_KB=64`,
   after fxceless c36971b2, wins over `VICTORY_CARD_BUFFERS_MIN_MB`; not measured here
   yet), and the passes that run for nothing
   without rays.
3. Stalls: 270-660 s of a session were full of frames over 200 ms, almost all while new
   pipelines were made. `victory warm`, and a quarter of the workers for the slow ones.
4. Outdoor flicker: suspected to be one bad indirect record that uses up its list's
   budget, so that every later draw of it is empty. The log's frame line counts them;
   `VICTORY_INDIRECT_REST=0` is the experiment.
5. Memory, 40-46 GB private: lists' allocators 9 GB, windows 7, uploads 4
   (`VICTORY_MEMORY_MAP=1` lists it).

## The other repositories, compared

Read up to 2026-11-25: Marvisak/VIctory, fxceless/victory-fork, DexNom/VIctory,
Belobug/VIctory-Belobug-AMD, FQY55kai/ZJOU-VICTORY. What was taken is in the history,
each commit naming its source. In short:

- Marvisak's commits hardly apply any more; nearly all of what they fix is here, often
  another way. Taken: nearest normalized codes, d16 views, shader model flags.
- fxceless: the base. Newest taken: texture read-back, small buffers on the card, hashes
  over a buffer's own bytes.
- DexNom: thread counts of ray dispatches, cube gradients, joined sparse ranges.
- Belobug: pipeline workers for screen passes, the ambient stand-in's idea, pipeline and
  constant buffer bookkeeping (romainhedouin).
- ZJOU: render targets not set again; some shader corrections are being looked at.
