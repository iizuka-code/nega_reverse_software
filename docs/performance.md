# SilverTurn — Performance

## 1. Target Metrics

| Operation | Target | Conditions |
|---|---|---|
| TIFF 16-bit read (200MB) | < 2 s | Cold cache |
| Full pipeline (8256×5504, single) | < 5 s | 8 cores |
| TIFF 16-bit write (200MB) | < 3 s | SSD |
| Batch 1000 images | < 90 min | 8 cores, 32GB RAM |
| CLI startup | < 1 s | — |
| GUI startup | < 2 s | — |
| Thumbnail generation (per image) | < 200 ms | Proxy replay + warm cache |
| Preview update (slider change) | < 100 ms | Warm proxy cache |
| Proxy decode reuse | cache hit after first load | Same source + preview spec |
| Tile rerender (same mip) | tile-cache hit after first request | Same source + recipe + preview spec |
| Full export replay | < 500 ms | Synthetic 2400×1600 benchmark fixture, release bench |

## 2. Benchmark Methodology

### Framework
- **Criterion** (0.5) for repeatable microbenchmarks
- Automatic statistical analysis (confidence intervals, outlier detection)
- HTML reports in `target/criterion/`

### Synthetic Test Sizes
| Name | Resolution | Pixels | f32 Buffer Size |
|---|---|---|---|
| small | 2000×1500 | 3M | ~36 MB |
| medium | 4000×3000 | 12M | ~144 MB |
| large | 8000×6000 | 48M | ~576 MB |

### Running Benchmarks
```bash
cargo bench --workspace
cargo bench --bench pipeline_bench
cargo bench --bench tiff_io_bench
cargo bench --bench render_bench
```

### Film Noise Reduction Microbenchmark
```powershell
cargo bench -p silverturn-core --bench render_bench film_noise_reduction_chroma_light_960x640 -- --sample-size 10
```

Latest local result on 2026-05-15 after GPU Phase 1 scaffolding:

- `film_noise_reduction_chroma_light_960x640`: 21.492-21.885 ms

This isolates the shared `reduce_film_noise()` stage on a 960x640 linear RGB buffer, before final
render tone/saturation. It gives a baseline for future CPU/GPU changes without changing the density
inversion math.

### GPU Phase 1 Timing Fields

`diagnose-inversion` now writes a `performance` object to `diagnostics.json` with the fields needed
for the D3D12/Metal migration:

- `load_ms`
- `decode_ms`
- `normalize_ms`
- `base_estimation_ms`
- `density_log_ms`
- `percentile_ms`
- `density_mapping_ms`
- `noise_reduction_ms`
- `render_ms`
- `srgb_encode_ms`
- `upload_ms`
- `download_or_copy_ms`
- `encode_output_ms`
- `total_ms`

Phase 1 records CPU-reference timings. `upload_ms` and `download_or_copy_ms` stay zero until native
GPU backends are implemented.

### Reference Hardware
- **Primary**: Apple M-series (aarch64), 16–32GB RAM
- **Secondary**: Intel/AMD x86_64, 32GB RAM, NVMe SSD
- Record hardware specs alongside results

## 3. Parallelism Architecture

### Tile-Based Row Parallelism
- Image is divided into horizontal strips of 256 rows
- Each strip processed independently via `rayon::par_chunks_mut()`
- Strip size chosen to fit L2 cache (~256KB–1MB)
- Pixel access is sequential within a strip (cache-friendly)

### Batch-Level Parallelism
- `rayon::ThreadPool` with `num_threads = --jobs N` (default: num_cpus / 2)
- Each image's internal tile parallelism uses remaining threads
- Memory budget prevents OOM: `max_concurrent = max_memory_gb / est_image_gb`

### Backend Import / Proxy Pipeline
- metadata cache keeps `SourceAsset` inspection cheap
- proxy cache keeps preview rerenders off the full source path
- watched-folder folder jobs raise the in-memory proxy cache window to the loaded set size and warm every loaded image through the backend prefetch path
- UI proxy resolution can be selected as Auto / 540p / 720p / 1080p / 1440p; Auto currently uses thread count and loaded-set size as a conservative memory heuristic
- render DAG stage cache invalidates from recipe / roll-profile boundaries
- display tile cache keeps preview recomposition bounded
- MIP cache keeps zoomed preview requests from rebuilding the display path every time
- export replay reopens the original source and bypasses proxy cache

## 4. Memory Strategy

### Per-Image Memory Usage
```
16-bit TIFF (8256×5504 RGB):
  Raw u16 buffer:  8256 × 5504 × 3 × 2 bytes = ~274 MB
  f32 buffer:      8256 × 5504 × 3 × 4 bytes = ~548 MB
  Total per image: ~822 MB (input + working)
  With in-place:   ~548 MB (f32 only, decode directly)
```

### Optimization Strategies
1. **Direct decode to f32**: Skip intermediate u16 buffer where possible
2. **Strip-based decode**: For strip-encoded TIFFs, decode and process strip-by-strip
3. **Memory pool**: Pre-allocate buffers, reuse across batch images
4. **Downsampled proxy**: editing replay runs on proxy images first
5. **Bounded proxy cache**: watched-folder proxy warmup is capped to the loaded set size rather than becoming an unbounded global cache
6. **Bounded tile cache**: preview display tiles capped by byte budget
7. **Stage-level reuse**: geometry changes should not rebuild upstream color stages

### Memory Budget
```rust
MemoryBudget { max_bytes: 8 * 1024^3 } // default 8 GB
// At ~548 MB per image: max 14 concurrent full-res images
// At 8 concurrent (--jobs 8): ~4.4 GB for image data
```

## 5. Optimization Log

Record format (append entries as optimizations are made):

```
### YYYY-MM-DD: [Description]
- **Before**: pipeline 8000×6000 = X.XX s
- **After**: pipeline 8000×6000 = Y.YY s
- **Speedup**: Z.Zx
- **Technique**: [description]
- **Files changed**: [list]
```

### 2026-05-29: CUDA Slice 4 render parity and mapped-linear separation
- **Before**: CUDA region-density production could run cached/device-resident kernels, but the render stage did not honor the full positive-render parameter set and the full-density self-test compared CUDA `p_gamut_mapped` against the wrong CPU stage.
- **After**: CUDA `render_srgb` uses tone curve, gamut mode, render contrast, render saturation, and epsilon. The cached CUDA full-density chain now returns distinct `P_gamut_mapped` and `final_srgb` outputs and verifies them against matching CPU references.
- **Speedup**: no user-facing benchmark was run for this slice; this is a correctness and observability slice. Release `--cuda-full-density-pipeline-test` on NVIDIA GeForce RTX 3070 Laptop GPU reports `real_cuda_gpu_ms=Some(0.062464)`, `intermediate_readback_count=0`, `kernel_count=4`, `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, release `silverturn-raw-remake-cuda-slice4.exe --cuda-self-test`, and release `silverturn-raw-remake-cuda-slice4.exe --cuda-full-density-pipeline-test` pass.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-core/src/gpu.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-29: CUDA Slice 5 stress test
- **Before**: D3D12 had a stress/self-test path with VRAM accounting, but CUDA only had small correctness self-tests. It was hard to prove that the RTX CUDA device could take a larger device-memory workload outside production preview/export.
- **After**: `--cuda-stress-test` allocates bounded CUDA input/output buffers, runs repeated identity dispatches on the selected CUDA adapter, reports real CUDA event time, validates sentinels, and prints CUDA free/total memory before allocation, after allocation, after dispatch, and after freeing.
- **Speedup**: not a production speedup slice. Local release verification on RTX 3070 Laptop GPU with `--seconds 2 --width 2048 --height 2048 --repeat 16` allocated `536870912` device bytes, showed `delta_used=536870912`, and reported `real_cuda_gpu_ms=20.164320`.
- **Verification**: `cargo check --workspace`, `cargo test --workspace`, release `silverturn-raw-remake-cuda-slice5.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16`, and release `silverturn-raw-remake-cuda-slice5.exe --cuda-full-density-pipeline-test` pass.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/lib.rs`, `crates/silverturn-cli/src/args.rs`, `crates/silverturn-cli/src/main.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-29: CUDA Slice 6 denoise radius 5 parity
- **Before**: D3D12 and CPU supported denoise radius up to 5, but CUDA silently clamped to 3 internally and production guarded radius 5 as unsupported. This could make CUDA fall back for quality settings that were valid on CPU/D3D12.
- **After**: CUDA `noise_reduction` PTX, smoke wrappers, cached production launch helpers, and CPU/GPU comparison reference all use radius `0..=5`. CUDA self-tests now exercise radius 5.
- **Speedup**: no direct speedup; this reduces avoidable CUDA fallback. Release `--cuda-full-density-pipeline-test` with radius 5 reports `real_cuda_gpu_ms=Some(0.050176)`, `intermediate_readback_count=0`, `kernel_count=4`, `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, release `silverturn-raw-remake-cuda-slice6.exe --cuda-self-test`, and release `silverturn-raw-remake-cuda-slice6.exe --cuda-full-density-pipeline-test` pass.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-core/src/gpu.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-29: CUDA Slice 7 CUDA identity pinning and stress cleanup
- **Before**: CUDA devices were listed, but production selection could still rely on a mixed global GPU index or name fallback. The CUDA stress test also kept CUDA events alive until after the CUDA context was destroyed, which could trigger a driver-side unhandled Win32 exception after stress-test completion.
- **After**: `GpuSelectionConfig` can carry a selected CUDA identity. CUDA candidates expose ordinal, UUID, Windows LUID, node mask, and total memory. CUDA device selection resolves UUID/LUID before ordinal/name fallback, UI GPU diagnostics show selected/actual CUDA identity and CUDA memory/timing fields, and the stress test destroys events before context teardown.
- **Speedup**: no direct production speedup; this is a selection, observability, and stability slice. Release `--cuda-full-density-pipeline-test` on RTX 3070 Laptop GPU reports `real_cuda_gpu_ms=Some(0.04096)`, `intermediate_readback_count=0`, `kernel_count=4`, `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`. Release `--cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16` allocates `536870912` device bytes, reports `delta_used=Some(536870912)`, and completes without the previous unhandled exception.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, RAW release build, release `silverturn-raw-remake-cuda-slice7.exe --list-gpus`, release `silverturn-raw-remake-cuda-slice7.exe --cuda-full-density-pipeline-test`, and release `silverturn-raw-remake-cuda-slice7.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16` pass.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-app/src/inversion_diagnostics.rs`, `crates/silverturn-cli/src/diagnostics.rs`, `crates/silverturn-cli/src/main.rs`, `crates/silverturn-ui/src/app/methods.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-29: CUDA Slice 8 persisted CUDA backend selection
- **Before**: CUDA identity existed at runtime, but UI persistence did not save the selected backend or CUDA UUID/LUID identity. A restart could therefore return to the default D3D12 path or re-resolve CUDA by broad ranking instead of the previously selected adapter.
- **After**: `ui_state.toml` persists `gpu_backend` plus CUDA name, ordinal, UUID, Windows LUID, node mask, and total memory. Startup restores CUDA only after re-resolving the saved identity against the current device list, and falls back to preferred D3D12 if that CUDA adapter is unavailable.
- **Speedup**: no direct speedup; this avoids accidental backend drift across restarts. Release `--cuda-full-density-pipeline-test` reports `real_cuda_gpu_ms=Some(0.026624)`, `intermediate_readback_count=0`, `kernel_count=4`, `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`. Release stress verification reports `allocated_device_bytes=536870912` and `delta_used=Some(536870912)`.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, RAW release build, release `silverturn-raw-remake-cuda-slice8.exe --list-gpus`, release `silverturn-raw-remake-cuda-slice8.exe --cuda-full-density-pipeline-test`, and release `silverturn-raw-remake-cuda-slice8.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16` pass.
- **Files changed**: `crates/silverturn-ui/src/util/persist.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/methods.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-29: CUDA Slice 9/10 UI pin state and real preview/export proof
- **Before**: the app could run CUDA self-tests and cached CUDA full-density tests, but the normal UI status did not clearly distinguish explicit CUDA pinning from automatic D3D12 startup selection. Processed preview/export also did not always surface whether the actual image work used CUDA production, D3D12 production, or CPU fallback.
- **After**: UI persistence records `gpu_backend_user_pinned`. Startup restores CUDA only when explicitly pinned. Preferences > GPU now explains pinned-vs-auto state and labels CUDA-unwired paths. Processed preview status and export progress parse production warnings case-insensitively and show CUDA production, D3D12 production, or GPU fallback. Preview/export workers also emit `silverturn::pipeline` log events with `gpu_detail` / `gpu_status`.
- **Speedup**: no direct speedup; this is an observability and control slice. It makes the next performance slices measurable against real preview/export work instead of isolated self-tests.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, and targeted `cargo test -p silverturn-core -p silverturn-app -p silverturn-ui` pass before release build. New tests cover CUDA pin migration, pinned CUDA identity selection, export GPU-status parsing, and preview GPU-detail parsing.
- **Files changed**: `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-ui/src/util/persist.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/ui/preferences.rs`, `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-01: Full-frame preview stitching shortcut
- **Before**: `render_preview_warm_proxy` = 96.176-99.599 ms; `render_preview_hot_proxy_recipe_change` = 50.041-51.772 ms
- **After**: `render_preview_warm_proxy` = 85.811-89.545 ms; `render_preview_hot_proxy_recipe_change` = 22.575-26.118 ms
- **Speedup**: warm proxy ~1.12x; hot recipe change ~2.12x
- **Technique**: `PreviewTileRequest::full_frame()` now returns the cached display MIP directly instead of splitting and stitching every tile back into an identical full-frame image. Explicit visible-tile requests still use the tile cache path.
- **Files changed**: `crates/silverturn-core/src/render/engine.rs`

### 2026-05-22: D3D12 production tail cleanup
- **Before**: production D3D12 preview/export ran CPU `convert_region_negative()`, then recomputed `S/T/D`, then dispatched the full D3D12 normalize/base/log + density/noise/render chain and read back `D`.
- **After**: production D3D12 preview/export prepares base/transmittance/density once on CPU, pins the preferred D3D12 adapter by index/name in app/UI defaults, and dispatches only the D3D12 density/noise/render tail.
- **Speedup**: `render_preview_warm_proxy` improved from Criterion baseline by 6.29-8.61%; `export_replay_full_resolution` improved by 7.20-11.24%. `render_preview_hot_proxy_recipe_change` measured 1.803-1.882 ms with no statistically significant change. The unrelated `film_noise_reduction_chroma_light_960x640` microbenchmark measured 23.338-24.138 ms and should be rerun before treating its +6.87-11.53% change as a code regression.
- **Technique**: split reusable region-negative preparation from the public conversion wrapper; reuse the prepared density in `invert_color_negative_density_impl()` and avoid the full D3D12 normalize/base/log production path.
- **Files changed**: `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/methods.rs`

### 2026-05-22: D3D12 production readback trim
- **Before**: production D3D12 preview/export read back `P_linear`, `P_denoised`, `P_gamut_mapped`, and `final_srgb` from the GPU tail even though render/export consumes `P_gamut_mapped`.
- **After**: production D3D12 preview/export reads back only `P_gamut_mapped` and `final_srgb`; full intermediate readback remains in CPU/GPU comparison diagnostics.
- **Speedup**: local Criterion run while two GUI export processes were active showed noisy regressions (`render_preview_warm_proxy` 103.38-113.83 ms, `export_replay_full_resolution` 327.93-341.05 ms), so those numbers are not a valid before/after for this GPU readback change. Re-run after exports are stopped.
- **Technique**: add a production D3D12 readback mode and reuse the already prepared CPU `P_unclamped` / clamped positive image instead of remapping density a second time.
- **Files changed**: `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/color/neutral_negative.rs`

### 2026-05-22: D3D12 production context cache
- **Before**: every production D3D12 preview/export invocation recreated the D3D12 device, root signature, compiled shaders, pipeline states, command queue, command allocator/list, fence, and GPU/readback buffers.
- **After**: production D3D12 preview/export reuses a thread-local context and grow-only buffers for repeated invocations on the same worker thread. Diagnostics still use fresh full-readback paths.
- **Speedup**: not measured in isolation; this targets repeated export overhead and should be benchmarked with no concurrent GUI export process running.
- **Technique**: add `ProductionDensityPipelineCache` around the production density/noise/render tail and reset command allocator/list between dispatches.
- **Files changed**: `crates/silverturn-core/src/gpu/d3d12_smoke.rs`

### 2026-05-22: D3D12 production full-pipeline dispatch
- **Before**: production preview/export used the cached D3D12 tail only after CPU had produced the density image used for final output.
- **After**: production preview/export can feed the original linear RGB input through D3D12 normalize/base/log, density mapping, noise reduction, and render in one cached command-list path. CPU still computes base/range diagnostics and output encoding.
- **Speedup**: existing CPU export replay bench remains statistically unchanged: `export_replay_full_resolution` = 320.65-347.97 ms, change -4.53% to +4.98%, p=0.96. This does not isolate the GPU production hook because the benchmark uses the CPU reference render path.
- **Technique**: extend the production D3D12 cache with the normalize shader and reusable density UAV, then read back only `P_gamut_mapped` and `final_srgb`.
- **Files changed**: `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/color/neutral_negative.rs`

### 2026-05-23: D3D12 cached display/output sRGB transform
- **Before**: preview display MIPs and Display sRGB export output used a CPU per-channel `linear_to_srgb()` loop after the GPU density/render segment.
- **After**: when D3D12 GPU processing is enabled, preview display MIPs and Display sRGB export output run a cached D3D12 `linear -> sRGB` display shader. CPU fallback remains the reference path, and preview MIP/tile composition, UI texture upload, and file encoding still run on CPU.
- **Speedup**: `export_replay_full_resolution` measured 280.68-285.40 ms in the local release Criterion run, with Criterion reporting an 11.67-18.71% improvement against its previous baseline. This benchmark exercises the CPU-reference export path and does not isolate the new D3D12 display transform; GPU-on timing should be measured with a real RAW export workload.
- **Technique**: add a pure display sRGB HLSL kernel to the cached production D3D12 context and route render-engine display/output transforms through it when GPU processing is active.
- **Files changed**: `crates/silverturn-core/src/gpu/d3d12_display_srgb.hlsl`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-ui/src/ui/preferences.rs`

### 2026-05-23: D3D12 Bayer RAW preview proxy and parallel downsample
- **Before**: normal Bayer RAW preview proxy generation used LibRaw cooked RGB demosaic, then downsampled on one CPU thread before the GPU render stages could start.
- **After**: normal Bayer RAW preview proxy generation unpacks the mosaic and builds a 0.5x RGB sensor proxy directly. With D3D12 enabled, the selected GPU runs the Bayer proxy shader; CPU fallback uses the same sensor-proxy math. Generic integer downsample now uses rayon row parallelism.
- **Speedup**: final Criterion run after the D3D12 state fix measured `render_preview_warm_proxy` 75.839-77.891 ms, `render_preview_hot_proxy_recipe_change` 1.4928-1.5679 ms, `export_replay_full_resolution` 267.84-270.23 ms, and `film_noise_reduction_chroma_light_960x640` 20.987-21.217 ms. The earlier same-slice run reported stored-baseline improvements of 26.80-39.82%, 38.95-54.92%, and 2.68-4.79% for warm preview, hot recipe change, and export replay respectively. These synthetic benches do not include LibRaw; the expected real RAW preview gain is larger on Bayer files because the cooked RGB demosaic proxy path is skipped.
- **Verification**: release RAW CLI `silverturn-raw-20260523-proxygpu.exe --gpu-self-test` passes on `NVIDIA GeForce RTX 3070 Laptop GPU` with mean/max/p99 absolute error `0.00000002 / 0.00000018 / 0.00000012`.
- **Technique**: add a D3D12 Bayer 2x2 sensor-proxy kernel, route RAW proxy decode through `decode_proxy_with_gpu`, tag image decoder mode per buffer so sensor proxies receive capture WB/camera transform while cooked RGB fallbacks still skip it, clear proxy cache when GPU mode changes, and parallelize downsample rows.
- **Files changed**: `crates/silverturn-core/src/gpu/d3d12_bayer_proxy.hlsl`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/image/buffer.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-io/src/raw.rs`, `crates/silverturn-io/src/loader.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-ui/src/ui/preferences.rs`

### 2026-05-23: Rec.2020 display correction and first-preview priority
- **Before**: Linear Rec.2020 working buffers could be sRGB-encoded without first converting primaries to linear sRGB. This made CPU/GPU display output mathematically inconsistent with the declared working space and could show color-negative previews with a magenta/purple cast. Folder/single-image load also queued thumbnail proxy warmup before the main preview request.
- **After**: CPU display fallback and the cached D3D12 display shader share the same Linear Rec.2020 -> linear sRGB matrix before sRGB encoding. Neutral negative conversion preserves the working color-space tag so the display transform can run. Main preview requests are submitted before thumbnail warmup; warmup starts after the preview result.
- **Speedup**: local Criterion run measured `render_preview_warm_proxy` 69.588-70.086 ms, `render_preview_hot_proxy_recipe_change` 1.5356-1.5774 ms, `export_replay_full_resolution` 248.82-255.32 ms, and `film_noise_reduction_chroma_light_960x640` 22.328-23.096 ms. Criterion reported statistically significant improvements for warm preview and export replay versus the stored baseline, and no significant change for hot recipe edits or the noise microbenchmark.
- **Verification**: `cargo test --workspace`, RAW feature workspace tests on `stable-x86_64-pc-windows-gnu`, `cargo fmt --all -- --check`, and debug `silverturn.exe --gpu-self-test` pass. The D3D12 self-test now includes the Rec.2020 display transform.
- **Technique**: add CPU/GPU Rec.2020 display conversion coverage, preserve neutral-negative color-space metadata, route the input color-space code into the D3D12 display constants, and defer thumbnail prefetch until after the first visible preview.
- **Files changed**: `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-core/src/gpu/d3d12_display_srgb.hlsl`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/tests/render_pipeline.rs`, `crates/silverturn-ui/src/app/methods.rs`

### 2026-05-23: GPU RGBA32F identity and pixel-boundary logging
- **Before**: GPU upload/readback/display boundaries were not documented as one pixel-format contract, and the smoke tests did not fail first on an isolated RGBA channel-order identity check.
- **After**: CPU images are explicitly expanded from RGB32F to GPU RGBA32F with alpha fixed to `1.0`; GPU readback drops only alpha back to CPU RGB32F; display upload logs the actual RGB8 buffer sent to egui. D3D12 and CUDA smoke tests now start with red/green/blue/white/orange identity sentinels.
- **Speedup**: no production speedup is expected because the extra logging is gated by `SILVERTURN_GPU_PIXEL_DEBUG=1` and the identity kernels run only in diagnostics. The unchanged synthetic export replay benchmark measured `export_replay_full_resolution` at 244.92-245.92 ms, with Criterion reporting a 1.37-3.91% improvement against the stored baseline.
- **Verification**: `cargo test --workspace`, RAW feature workspace tests on `stable-x86_64-pc-windows-gnu`, `cargo fmt --all -- --check`, debug `--gpu-identity-self-test`, debug `--gpu-self-test`, debug `--cuda-self-test`, and `cargo bench -p silverturn-core --bench render_bench export_replay_full_resolution -- --sample-size 10 --noplot` pass on the RTX 3070 Laptop GPU system.
- **Technique**: add D3D12/CUDA RGBA32F identity kernels, centralize CPU RGB32F <-> GPU RGBA32F conversion helpers, log CPU/GPU/display layout samples when pixel debug is enabled, and document the no-BGRA current UI display path.
- **Files changed**: `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_identity.hlsl`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-cli/src/args.rs`, `crates/silverturn-cli/src/main.rs`, `crates/silverturn-ui/src/util/image.rs`, `docs/gpu_pipeline.md`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-23: Source preview separation, all-file preload, and FFF body decode
- **Before**: UI load used the processed render path, so opening or selecting an image could run inversion/correction work before the user explicitly requested it. Thumbnail warmup was limited to the current neighborhood. TIFF/3F-like FFF files could fall through to the wrong RAW assumptions, and planar RGB FFF bodies were not reconstructed band-by-band.
- **After**: `OpenSourcePreview` displays decoded source previews only; inversion/GPU processing starts from explicit processed-preview/export commands. Folder preload queues every loaded file for source thumbnail generation. TIFF/3F-like FFF enumerates IFDs, selects the largest supported body image, preserves 16-bit samples, and reconstructs planar RGB strips into interleaved RGB. Non-TIFF-like FFF falls back to the logged LibRaw camera RAW path.
- **Speedup**: synthetic Criterion `render_preview_warm_proxy` measured 69.770-71.587 ms with no statistically significant change. `export_replay_full_resolution` measured 248.07-253.97 ms, a small 1.06-3.55% regression against the stored baseline; this benchmark does not cover the UI load win from avoiding automatic processing or all-file source thumbnail reuse.
- **Verification**: `cargo test --workspace`, RAW feature workspace tests on `stable-x86_64-pc-windows-gnu`, `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo bench -p silverturn-core --bench render_bench render_preview_warm_proxy -- --sample-size 10 --noplot`, and `cargo bench -p silverturn-core --bench render_bench export_replay_full_resolution -- --sample-size 10 --noplot` pass.
- **Technique**: split source/processed preview commands and UI textures, default load sessions to source view, disable auto-refresh by default, change folder warmup to all loaded files, add FFF TIFF/3F logging and planar RGB handling, and add regression tests for source identity, no processing during source preview, FFF body selection/bit depth, and full prefetch coverage.
- **Files changed**: `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-app/tests/backend_flow.rs`, `crates/silverturn-io/src/raw.rs`, `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/types.rs`, `crates/silverturn-ui/src/ui/inspector.rs`, `crates/silverturn-ui/src/util/files.rs`, `docs/raw_render_pipeline.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-23: Processed-set refresh and selectable export resolution
- **Before**: after source/processed separation, processing one image did not automatically refresh the rest of the loaded set. Export resolution was implicit, so FFF paths that decoded through a preview-sized body could write around 1295x971 even when the LibRaw source was much larger.
- **After**: once a user explicitly renders/inverts an image, the UI marks the loaded session as processed, runs `PrefetchProcessed` over the loaded set sequentially, and auto-renders the current image again when inversion/edit settings change before refreshing the set. Export requests carry `ExportResolution` through UI, CLI, backend, and sidecar metadata: `Low`, `Medium`, `High`, or `Original`. FFF export now tries LibRaw full decode for non-low output before falling back to the TIFF/3F body path.
- **Speedup**: this slice primarily changes scheduling and output size. Local Criterion with 10 samples measured `render_preview_warm_proxy` 69.791-80.724 ms, `render_preview_hot_proxy_recipe_change` 1.5079-1.5741 ms, `export_replay_full_resolution` 245.14-246.18 ms, and `film_noise_reduction_chroma_light_960x640` 21.951-22.446 ms. Criterion reported no significant preview/noise change and export replay change within the noise threshold.
- **Verification**: `cargo check --workspace`, `cargo test --workspace`, RAW release build on `stable-x86_64-pc-windows-gnu`, release `silverturn-raw-20260523-batchres.exe --gpu-identity-self-test`, `--gpu-self-test`, `--cuda-self-test`, and `cargo bench -p silverturn-core --bench render_bench -- --sample-size 10 --noplot` pass on the RTX 3070 Laptop GPU system.
- **Technique**: add `ExportResolution`, exact bilinear resize for export outputs, UI/menu persistence for export resolution, CLI `--export-resolution`, processed-thumbnail backend prefetch, processed-session auto-refresh gating, FFF non-low full LibRaw export preference, sidecar metadata resolution logging, and tests for exact resize/export dimensions and processed prefetch coverage.
- **Files changed**: `README.md`, `crates/silverturn-core/src/image/buffer.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/render/types.rs`, `crates/silverturn-io/src/raw.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-app/src/lib.rs`, `crates/silverturn-app/tests/backend_flow.rs`, `crates/silverturn-cli/src/args.rs`, `crates/silverturn-cli/src/main.rs`, `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/types.rs`, `crates/silverturn-ui/src/ui/menu_bar.rs`, `crates/silverturn-ui/src/util/persist.rs`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-23: Smart source proxy reuse and stable preview zoom
- **Before**: source-preview requests used a separate CPU-only proxy decode/cache path, so opening or reselecting images could rebuild RAW proxies even when source revision and proxy settings had not changed. The preview layout used the transient texture size, so thumbnails, low-resolution proxies, and sharper previews could visibly shrink or grow as they arrived. Rapid edit changes could also leave stale processed-thumbnail refresh work running behind the current recipe.
- **After**: source previews share the same `(source_revision, preview_spec, decoder_mode)` proxy cache and D3D12-capable RAW proxy decode path as processed previews. The preview canvas uses a stable logical image size and keeps pan/zoom when thumbnail/proxy/full-quality textures swap in. Zoom now spans 10% through 5000% relative to fit view. Processed refresh work is content-id gated and cancellable between files. Neutral-density CPU fallback loops were parallelized so export is less blocked when the active workflow does not hit the D3D12 region-density production path.
- **Speedup**: Criterion with 10 samples measured `render_preview_warm_proxy` 70.935-71.093 ms, `render_preview_hot_proxy_recipe_change` 1.6350-1.7195 ms, `export_replay_full_resolution` 247.55-250.83 ms, and `film_noise_reduction_chroma_light_960x640` 22.169-22.461 ms. Criterion reported no significant change on these synthetic benches; the expected user-visible gain is fewer redundant RAW proxy decodes and less stale background work, which this synthetic render bench does not isolate.
- **Verification**: `cargo fmt --all`, `cargo check --workspace`, `cargo test --workspace`, RAW feature workspace tests on `stable-x86_64-pc-windows-gnu`, release `silverturn-raw-20260523-smartproxy.exe --gpu-identity-self-test`, `--gpu-self-test`, `--cuda-self-test`, and `cargo bench -p silverturn-core --bench render_bench -- --sample-size 10 --noplot` pass on the RTX 3070 Laptop GPU system.
- **GPU caveat**: this slice makes source proxy generation eligible for the existing D3D12 Bayer proxy path and removes redundant CPU proxy work. The neutral-density crop-and-invert export path still contains CPU-owned base estimation, percentile setup, and encoding, and only gains CPU parallelism here. Sustained high GPU utilization during every export requires a dedicated D3D12 neutral-density export kernel or routing the workflow through the existing region-density D3D12 production path.
- **Technique**: route `source_proxy_image()` through `decode_proxy_with_gpu`, share proxy cache identity across source/processed preview requests, decouple preview layout size from texture size, keep navigation pan/zoom state across image switches, cancel superseded processed refreshes, and parallelize neutral-density per-pixel loops.
- **Files changed**: `README.md`, `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/ui/preview.rs`, `crates/silverturn-ui/src/util/preview_math.rs`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-23: D3D12 neutral-density production and processed cache release
- **Before**: the normal crop-and-invert neutral-density path still executed the full per-pixel density mapping/tone loop on CPU for preview and export. D3D12 was available for Bayer proxy, display sRGB, and the region-density production path, but the default neutral workflow could leave the RTX adapter nearly idle. Processed previews also kept source/proxy/stage caches alive after the processed proxy had already been created.
- **After**: `convert_neutral_negative_with_gpu()` estimates base/range/neutral parameters on a bounded CPU sample, then dispatches a cached D3D12 `d3d12_neutral_density` kernel over the full image for preview/export. The UI/backend now has `ClearRenderCaches`, releases source/proxy/stage/tile/stat caches after processed preview/proxy creation, and clears/rebuilds all caches when proxy resolution changes before reapplying the same processed recipe.
- **Speedup**: D3D12 self-test on the RTX 3070 Laptop GPU passed with `mean_abs_error=0.00000003`, `max_abs_error=0.00000024`, and `elapsed_ms=705`; CUDA diagnostics also passed. The synthetic CPU Criterion suite measured `render_preview_warm_proxy` 78.815-91.219 ms, `render_preview_hot_proxy_recipe_change` 1.9504-2.1288 ms, `export_replay_full_resolution` 272.56-283.13 ms, and `film_noise_reduction_chroma_light_960x640` 25.921-26.749 ms; Criterion flagged regressions against the stored CPU baseline, so real RAW preview/export should be judged with GPU enabled on the production path rather than this CPU-only synthetic suite.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, debug `silverturn --list-gpus`, debug `silverturn --gpu-self-test`, debug `silverturn --cuda-self-test`, `cargo bench -p silverturn-core --bench render_bench -- --sample-size 10 --noplot`, and `cargo build --release --workspace` pass.
- **Technique**: add `d3d12_neutral_density.hlsl`, `run_gpu_neutral_density_production()`, neutral GPU smoke coverage, sampled neutral-parameter setup, cache-release APIs on `RenderEngine`, `ClearRenderCaches` backend routing, processed-preview source texture release, and proxy-resolution cache reset/reprocess behavior.
- **Files changed**: `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu/d3d12_neutral_density.hlsl`, `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/lib.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-ui/src/app/methods.rs`, `docs/gpu_pipeline.md`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-23: Startup GPU memory probe and safe D3D12 selection
- **Before**: the UI enumerated GPUs synchronously before the first frame and ranked adapters mostly by high-performance/NVIDIA heuristics plus total memory. DXGI shared-memory reports could make an integrated GPU appear to have more available memory than the discrete RTX adapter, and source preview display conversion stayed on the CPU fallback.
- **After**: startup shows a timed `silverturn` splash while a background probe reads D3D12/CUDA adapters and DXGI video-memory budget/current usage. Available memory is capped to dedicated VRAM before ranking, then the backend is configured to the D3D12 adapter with the largest usable free dedicated budget. Source preview display conversion now routes through the GPU display path when enabled, without running inversion or edit stages.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, filtered GPU selection tests, and debug `silverturn --list-gpus` pass. On the RTX 3070 Laptop GPU system, `--list-gpus` reports the RTX D3D12 adapter as `memory_mb=8018 | available_mb=7250` and caps the AMD integrated adapters to `memory_mb=496 | available_mb=496`, preventing shared system RAM from winning selection.
- **Safety notes**: RAW files are not blindly pinned as unbounded VRAM allocations. The decoded/proxy pixels are uploaded into the existing bounded D3D12 production buffers when preview/display/inversion/export work runs, with CPU fallback preserved if adapter selection, upload, shader dispatch, or readback fails.
- **Files changed**: `README.md`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/gpu/cuda_driver.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-cli/src/main.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/methods.rs`, `docs/gpu_pipeline.md`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-27: Processed preview memory cache and highlight-white neutral guard
- **Before**: `PrefetchProcessed` produced only processed thumbnails for non-selected images. Navigating back to an already inverted image could request a new processed render instead of restoring the display-sized processed proxy. High-luma, low-chroma rebate/film-edge pixels could retain a small channel imbalance after neutral-density tone mapping and appear pink in otherwise white outside-film areas.
- **After**: `PrefetchProcessed` emits display-sized processed previews as well as thumbnails. The UI keeps a per-path in-memory processed-preview cache containing the working image, texture, and render summary, restores it immediately during navigation, and skips already cached paths when refreshing the processed loaded set. Recipe, crop, proxy-resolution, GPU-backend, and inversion-setting changes clear the processed cache and rebuild it with the current explicit processed settings. CPU and D3D12 neutral-density paths now share a conservative highlight-white neutralization guard that only affects high-luminance, low-chroma output pixels.
- **Speedup**: no Criterion benchmark isolates this UI navigation cache. Expected improvement is removal of repeated processed preview renders when moving away from and back to already processed photos, plus less duplicate texture upload for processed prefetch thumbnails. A same-session synthetic Criterion run after long build/test activity measured `render_preview_warm_proxy` 115.52-137.15 ms, `render_preview_hot_proxy_recipe_change` 3.8452-4.2224 ms, `export_replay_full_resolution` 348.87-377.14 ms, and `film_noise_reduction_chroma_light_960x640` 28.927-32.131 ms; because even the unrelated noise microbenchmark regressed, treat this run as a noisy system-load/thermal datapoint rather than an isolated UI-cache regression.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, debug `cargo build --bin silverturn --bin silverturn-ui`, and debug `silverturn.exe --gpu-self-test` pass. The GPU self-test ran on `NVIDIA GeForce RTX 3070 Laptop GPU` with `passed=true`.
- **Files changed**: `crates/silverturn-core/src/color/neutral_negative.rs`, `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_neutral_density.hlsl`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-app/tests/backend_flow.rs`, `crates/silverturn-ui/src/app/state.rs`, `crates/silverturn-ui/src/app/methods.rs`, `docs/raw_render_pipeline.md`, `docs/performance.md`

### 2026-05-27: D3D12 production adapter proof and GPU require diagnostics
- **Before**: D3D12 production code selected a high-performance adapter, but the user-facing trace did not always prove that the created `ID3D12Device` was on the same physical GPU. Fallback could also make a render look successful while hiding why GPU execution was not used.
- **After**: every production D3D12 trace carries the requested backend, processing/export/display backends, GPU mode and use flags, pinned D3D12 identity, selected adapter identity, actual device adapter identity from `ID3D12Device::GetAdapterLuid()`, GPU timestamp, upload/default/readback bytes, CPU timing, video-memory budget/current usage before-after, and fallback reason. UI `環境設定 > GPU` highlights selected/actual mismatches or non-NVIDIA actual adapters. D3D12 display/output sRGB now keys off `use_gpu_display` and `display_backend`, so source-preview display transforms can use the selected D3D12 adapter without enabling inversion.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, `cargo test --workspace`, and the same workspace test run with `SILVERTURN_GPU_TRACE=1` and `SILVERTURN_GPU_REQUIRE=1` pass. Release `--list-gpus` reports `NVIDIA GeForce RTX 3070 Laptop GPU` as D3D12 with `memory_mb=8018`, `available_mb=7250`, `vendor_id=0x10DE`, `device_id=0x249D`, and `dedicated_vram_bytes=8407482368`. Release `--gpu-self-test` dispatches on selected/actual RTX 3070 with matching LUID `00000000:000184FD`, `fallback=false`, and D3D12 GPU timestamps. Release `--gpu-stress-test --backend d3d12 --adapter-name NVIDIA --seconds 15 --width 8192 --height 8192 --repeat 1000` reports selected/actual RTX 3070, matching LUID, `fallback=false`, `gpu_timestamp_ms=5034.836992`, and local VRAM current usage increasing from `0` to `281755648` bytes.
- **Files changed**: `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-core/src/gpu/d3d12_smoke.rs`, `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/lib.rs`, `crates/silverturn-app/src/backend.rs`, `crates/silverturn-app/tests/backend_flow.rs`, `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/ui/preferences.rs`, `docs/gpu_pipeline.md`, `docs/gpu_processing_current_structure_20260523.md`, `docs/performance.md`

### 2026-05-27: Lifecycle state machine and explicit batch operations
- **Before**: source load, processed preview refresh, edit changes, export, and close handling were
  controlled by several booleans. This allowed confusing scheduling paths, including edits that
  could refresh more than the selected image and close requests that did not explicitly drain
  backend resources.
- **After**: the UI is gated by `AppLifecycleState`. Startup, import, all-source proxy build,
  explicit loaded-set inversion, current-image editing, explicit apply-all, export, and shutdown
  are separate states with action guards. Inversion is queued for the loaded set only after the
  inversion button. Slider edits rerender only the current image; Apply Current Edit to All is the
  only path that copies edits and rebuilds all processed previews. Shutdown cancels queues, clears
  render caches, joins workers, and then closes the window.
- **Speedup**: this slice is primarily stability and redundant-work prevention. No Criterion
  benchmark isolates the UI state-machine change. Expected user-visible improvement is fewer
  accidental re-renders and immediate restoration of cached processed previews during navigation.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, and
  `cargo test --workspace` pass. Added regression coverage for startup action gates, processing and
  export action gates, Metal stub behavior, source-preview/no-processing flow, worker GPU
  configuration, all-file prefetch, export replay, and non-image white-margin behavior.
- **Technique**: add `AppLifecycleState` / `UiActionKind`, gate UI requests, persist edit controls
  per image, add explicit apply-all request handling, route per-image export recipes, add backend
  shutdown command and worker joins, add `NonImageMarginPolicy`, and keep Metal as a diagnostic
  stub behind the shared GPU backend contract.
- **Files changed**: `crates/silverturn-ui/src/app/types.rs`, `crates/silverturn-ui/src/app/state.rs`,
  `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/ui/inspector.rs`,
  `crates/silverturn-app/src/backend.rs`, `crates/silverturn-core/src/render/types.rs`,
  `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/gpu.rs`,
  `docs/architecture.md`, `docs/raw_render_pipeline.md`, `docs/gpu_pipeline.md`,
  `docs/performance.md`

### 2026-05-27: Full-frame region inversion and basic CUDA processing
- **Before**: the default non-image margin policy forced pixels outside the selected image region to
  neutral white after region-density inversion. During loaded-set processing, navigation was blocked,
  so clicking another thumbnail reported a busy state instead of showing whatever preview was already
  available. Selecting CUDA also stayed diagnostic-only for production UI work.
- **After**: the selected image region is used for statistics and density range selection, but the
  inversion result is applied to the full frame by default. `NeutralWhite` remains an explicit policy
  for specialized exports/previews. Navigation is allowed during processing/apply-all/editing, and
  the main preview can fall back to cached processed previews, source previews, or thumbnails without
  cancelling the running job. CUDA is now the default processing backend when an NVIDIA CUDA device is
  available, with basic production routing for the region-density normalize/base/log -> density ->
  noise -> render chain. D3D12 remains active for RAW proxy, display sRGB, and neutral-density paths
  that do not yet have CUDA kernels.
- **Speedup**: no Criterion run isolates the CUDA path yet. The immediate goal was correctness and
  proof that GUI production dispatch can enter CUDA instead of falling back to CPU. CUDA production
  records a `silverturn::gpu_trace`/GPU tab trace for the connected region-density path.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, and
  `cargo test --workspace` pass. Added `default_region_inversion_applies_to_full_frame` and updated
  CUDA backend selection coverage.
- **Files changed**: `crates/silverturn-core/src/render/types.rs`,
  `crates/silverturn-core/src/render/engine.rs`, `crates/silverturn-core/src/gpu.rs`,
  `crates/silverturn-core/src/color/neutral_negative.rs`,
  `crates/silverturn-ui/src/app/types.rs`, `crates/silverturn-ui/src/app/methods.rs`,
  `crates/silverturn-ui/src/ui/preferences.rs`, `docs/architecture.md`,
  `docs/raw_render_pipeline.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-05-27: Lightweight remake pass from 20260523 source-first behavior
- **Before**: the 20260527 state-machine build could keep the app in import/source-proxy build
  states after the current source preview was already available, and startup selected CUDA for the
  partial region-density path when a CUDA device was present. This made the app feel less like the
  fast 20260523 source-first build even though the D3D12 proxy/display work was still present.
- **After**: startup keeps D3D12 as the default production backend, with CUDA remaining an explicit
  region-density option. The splash minimum is shortened, all-source proxy warmup no longer blocks
  `SourceReady`, import/proxy-build states allow navigation, and switching images while a render is
  in flight clears the stale preview so the UI can fall back to cached processed previews, source
  previews, thumbnails, or the loading placeholder.
- **Speedup**: local Criterion with 10 samples measured `render_preview_warm_proxy`
  `97.523-102.25 ms` and `render_preview_hot_proxy_recipe_change` `2.4407-2.5899 ms`,
  both statistically improved against the stored baseline. This benchmark does not measure the
  source-first UI scheduling directly; the expected interactive improvement is lower
  time-to-first-visible-source-preview and fewer cases where background warmup prevents interaction.
- **Technique**: preserve the existing D3D12 Bayer proxy, display sRGB, production context cache, and
  processed preview cache; remove only the blocking parts of the later state-machine scheduling and
  restore D3D12-first production selection.
- **Files changed**: `crates/silverturn-ui/src/app/state.rs`,
  `crates/silverturn-ui/src/app/types.rs`, `crates/silverturn-ui/src/app/methods.rs`,
  `docs/performance.md`

### 2026-05-29: CUDA Slice 11 standalone display/output sRGB
- **Before**: explicit CUDA mode could run the region-density production chain, but standalone
  display/output sRGB transforms still rejected CUDA and used D3D12 or CPU fallback. This made CUDA
  traces disappear from display/export-tail work even when CUDA was manually selected.
- **After**: `CudaPipelineCache` owns a cached `display_srgb` PTX module and grow-only input/output
  buffers. `run_gpu_display_srgb()` now accepts `display_backend=Cuda`, uploads the RGBA32F display
  buffer once, runs the color-space-aware CUDA display kernel, and reads back the final sRGB output
  once. The kernel uses the same Linear Rec.2020 -> linear sRGB matrix and sRGB transfer curve as the
  CPU/D3D12 path.
- **Speedup**: not benchmarked separately yet. This slice is primarily a coverage and proof change:
  CUDA display traces now include real CUDA event timing, memory before/after, upload/readback bytes,
  `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.
- **Verification**: `cargo fmt --all -- --check`, `cargo check --workspace`, targeted CUDA smoke
  coverage, full workspace tests, RAW-feature release build, and release CLI CUDA self/stress tests.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`,
  `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-ui/src/app/methods.rs`,
  `crates/silverturn-ui/src/ui/preferences.rs`, `docs/cuda_api.md`,
  `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-06-02: CUDA Slice 12 neutral-density production
- **Before**: explicit CUDA mode accelerated the region-density chain and display/output sRGB, but
  the default neutral-density crop-and-invert workflow still rejected CUDA and used D3D12 or CPU
  fallback.
- **After**: `CudaPipelineCache` owns a cached `neutral_density` PTX module. CUDA-selected
  neutral-density preview/export work uploads the RGBA32F source once, applies the same
  film-base-relative density mapping, soft shoulder, gain, neutral tone curve, and highlight-white
  guard used by CPU/D3D12, then reads back one final RGBA32F output.
- **Speedup**: not benchmarked separately yet. This slice removes the CUDA coverage gap for the
  common neutral-density production branch and adds real CUDA timing/memory trace for that branch.
- **Verification**: CUDA self-test includes neutral-density CPU-vs-CUDA comparison; full workspace
  tests and RAW-feature release build are required for the Slice 12 exe.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`,
  `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-ui/src/app/methods.rs`,
  `crates/silverturn-ui/src/ui/preferences.rs`, `docs/cuda_api.md`,
  `docs/gpu_pipeline.md`, `docs/performance.md`

### 2026-06-02: CUDA Slice 13 Bayer RAW proxy
- **Before**: explicit CUDA mode accelerated inversion and display/output transforms, but Bayer RAW
  source proxy generation still rejected CUDA and used D3D12 or CPU fallback.
- **After**: `CudaPipelineCache` owns a cached `bayer_proxy` PTX module. CUDA-selected RAW proxy
  generation uploads the LibRaw Bayer mosaic as `u32`, applies the same CFA/black/white normalization
  and 2x2 macro-cell half-resolution proxy contract as D3D12/CPU, then reads back one RGBA32F proxy.
- **Speedup**: not benchmarked separately yet. This removes the main CUDA coverage gap in the
  source-preview path while preserving LibRaw file unpack on CPU.
- **Verification**: CUDA self-test includes Bayer proxy CPU-vs-CUDA comparison; RAW-feature release
  build and CLI GPU tests are required for the Slice 13 exe.
- **Files changed**: `crates/silverturn-core/src/gpu/cuda_driver.rs`,
  `crates/silverturn-core/src/gpu.rs`, `crates/silverturn-io/src/raw.rs`,
  `crates/silverturn-ui/src/app/methods.rs`, `crates/silverturn-ui/src/ui/preferences.rs`,
  `docs/cuda_api.md`, `docs/gpu_pipeline.md`, `docs/performance.md`

## 6. Profiling Guide

### macOS (Instruments)
```bash
cargo build --release
xcrun xctrace record --template 'Time Profiler' --launch target/release/silverturn -- --input ...
```

### Linux (perf)
```bash
cargo build --release
perf record -g target/release/silverturn -- --input ...
perf report
```

### Memory (DHAT via valgrind or built-in)
```bash
cargo build --release
valgrind --tool=dhat target/release/silverturn -- --input ...
```

### Key Hotspots to Watch
1. `invert_negative()` — inner loop, SIMD candidate
2. `auto_expose()` — histogram computation
3. `read_tiff_16bit()` — I/O + u16→f32 conversion
4. `write_tiff_16bit()` — f32→u16 conversion + I/O
5. `compute_metrics()` — full-image scan
6. `RenderEngine::render_preview()` — cache hit/miss balance
7. `decode_proxy()` — RAW proxy path
8. `RenderEngine::display_mip_image()` — first-hit MIP generation
9. `RenderEngine::compose_preview_tiles()` — tile cache churn and stitching cost
10. `RenderEngine::export_replay()` — full-resolution stage replay and output transform
11. `decode_export_source()` — high-quality RAW demosaic path

## 7. Regression Prevention

- Criterion benchmarks in CI (when set up)
- Performance golden tests: if a benchmark regresses > 10%, flag
- Record baseline numbers after M0 completion
- Compare on same hardware for valid comparison

## Latest Measurement

- Date: 2026-03-17
- Branch: chore/move-project-to-convertcodex
- Input: C:\Users\staff\Desktop\ConvertOutput\TestExcute\TestRaw\DSCF9922.tif
- Command:
  `cargo run --release -p silverturn-cli -- --jobs 1 --input C:\Users\staff\Desktop\ConvertOutput\TestExcute\TestRaw\DSCF9922.tif --output C:\Users\staff\Desktop\ConvertOutput\TestExcute\TestOutput`

### Result
- load_ms=345
- convert_ms=6701
- export_prep_ms=245
- write_ms=141
- other_ms=13
- total_ms=7447

### Interpretation
- convert_ms is the dominant cost
- next task is coarse internal stage timing inside silverturn-core pipeline
- optimization has not started yet

## New Bench Coverage

- `inspect_source`
- `decode_proxy`
- `render_preview_warm_proxy`
- `render_preview_hot_proxy_recipe_change`
- `export_replay_full_resolution`
- tile-cache hit/miss comparisons
- geometry-only invalidation replay
- MIP generation / selected-mip reuse

Preview performance should now be judged against the backend import/proxy path, not UI-owned workers.

## Latest Export Replay Measurement

- Date: 2026-04-16
- Command:
  `cargo bench -p silverturn-core --bench render_bench export_replay_full_resolution -- --noplot`
- Result:
  - `export_replay_full_resolution`: `419.74 ms .. 428.65 ms`
- Fixture:
  - synthetic `2400x1600` negative in `render_bench`

Interpretation:

- full-resolution replay is comfortably below the current 500 ms synthetic target on this fixture
- the remaining latency risk is concentrated in decode quality settings and full-size histogram/statistics work

## Latest Remake Preview/Export Measurement

- Date: 2026-05-27
- Command:
  `cargo bench -p silverturn-core --bench render_bench render_preview -- --sample-size 10 --noplot`
  `cargo bench -p silverturn-core --bench render_bench export_replay_full_resolution -- --sample-size 10 --noplot`
- Result:
  - `render_preview_warm_proxy`: `75.880 ms .. 78.108 ms`
  - `render_preview_hot_proxy_recipe_change`: `1.7940 ms .. 1.8730 ms`
  - `export_replay_full_resolution`: `260.27 ms .. 263.18 ms`
- Interpretation:
  - Preview no longer clears the currently displayed proxy while a replacement is pending.
  - Source thumbnail warmup skips paths that already have resident thumbnail textures.
  - The SourceMargin pink-edge stabilizer only scans the outer rebate strips, not the whole frame.
  - Proxy cache capacity is 32 entries to reduce repeated RAW proxy decodes while navigating a loaded set.

## CUDA Production Proof Slice 1

- Date: 2026-05-29
- Build: `silverturn-raw-remake-cuda-slice1.exe`
- Purpose: prove CUDA device identity, memory visibility, and real CUDA event timing before replacing production preview/export with a persistent CUDA pipeline.

### Verification

```text
silverturn-raw-remake-cuda-slice1.exe --cuda-self-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA input_len=1032 mean_abs_error=0.00000002 max_abs_error=0.00000012 p99_abs_error=0.00000012 elapsed_ms=503 passed=true

SILVERTURN_GPU_TRACE=1 silverturn-raw-remake-cuda-slice1.exe --cuda-pipeline-self-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 real_cuda_gpu_ms=Some(0.006144) upload_bytes=80 readback_bytes=80 intermediate_readback_count=0 kernel_count=1 smoke_wrapper_used=true device_resident_chain=false passed=true

silverturn-raw-remake-cuda-slice1.exe --gpu-adapter-self-test
selected_adapter="NVIDIA GeForce RTX 3070 Laptop GPU" actual_adapter="NVIDIA GeForce RTX 3070 Laptop GPU" adapter_match=true gpu_timestamp_ms=81.380352 fallback=false verification_passed=true
```

Interpretation:

- CUDA availability is not the bottleneck; the RTX 3070 Laptop GPU can run CUDA kernels and expose event timing.
- Slice 1 intentionally still reports `smoke_wrapper_used=true` and `device_resident_chain=false`; this makes the current production gap visible instead of hiding it.
- D3D12 remains the default production backend while CUDA production moves toward `CudaPipelineCache` and a single-upload/single-readback device-resident chain.

## CUDA Production Cache Slice 2

- Date: 2026-05-29
- Build: `silverturn-raw-remake-cuda-slice2.exe`
- Purpose: replace CUDA production smoke-wrapper chaining with a cached device-resident chain when CUDA is explicitly selected.

### Verification

```text
silverturn-raw-remake-cuda-slice2.exe --cuda-pipeline-self-test
cache_used=true smoke_wrapper_used=false device_resident_chain=true real_cuda_gpu_ms=Some(0.033792) passed=true

silverturn-raw-remake-cuda-slice2.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" input_len=257 mean_abs_error=0.00000002 max_abs_error=0.00000048 p99_abs_error=0.00000017 real_cuda_gpu_ms=Some(0.01536) upload_bytes=4112 readback_bytes=8224 device_bytes=20560 intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true
```

Interpretation:

- CUDA explicitly selected for region-density/full-density production no longer performs stage-by-stage CPU readback/reupload.
- The cached path still reads back both the linear pre-render buffer and final sRGB buffer because the current production return type expects both. It does not read back intermediates between kernels.
- Auto production remains D3D12 by default until CUDA render parameter parity and denoise radius policy are fixed.

## CUDA Correctness Guard Slice 3

- Date: 2026-05-29
- Build: `silverturn-raw-remake-cuda-slice3.exe`
- Purpose: prevent CUDA from returning visually incorrect output when current edit/noise settings require math the CUDA PTX does not yet implement.

Result:

- Full test suite: pass.
- `--cuda-full-density-pipeline-test`: pass on RTX 3070 Laptop GPU with the supported neutral render subset.
- CUDA production now returns an explicit fallback reason for unsupported tone curve, gamut, contrast, saturation, or radius > 3 instead of silently approximating them.

This may reduce CUDA usage under default Standard render settings, but it is the correct behavior until CUDA render parity is implemented. D3D12 remains the default production path for normal app use.

## CUDA App Stage Timing Slice 15

- Date: 2026-06-02
- Build: `silverturn-raw-remake-cuda-slice15.exe`
- Purpose: make app-level preview/export latency measurable before doing the next optimization pass.

Implemented:

- Preview and prefetch workers emit `silverturn::stage_timing` for source preview, processed
  preview, source prefetch, and processed prefetch.
- Preview timing records include `prep_ms`, `inversion_ms`, `auto_expose_ms`,
  `white_balance_ms`, `metrics_ms`, `other_ms`, and `total_ms`.
- Export worker emits one `silverturn::stage_timing event=exportFile` record per file with
  `inspect_ms`, `render_ms`, `write_ms`, `total_ms`, and `gpu_status`.
- `write_ms` covers output encode plus file write, so slow export can be separated from GPU render
  time.

Interpretation:

- This slice does not move more work to CUDA. It provides the measurement layer needed to decide
  whether the next speed slice should target RAW decode/proxy generation, inversion kernels,
  display composition, resize, encode, or disk write.

## Export Packing and Medium Resize Slice 16

- Date: 2026-06-03
- Build: `silverturn-raw-remake-cuda-slice16.exe`
- Purpose: reduce CPU-side export overhead after GPU render by cutting avoidable per-pixel work.

Implemented:

- `ImageBuffer::to_u16()` and `ImageBuffer::to_u8()` now use rayon parallel iteration. This keeps
  the exact same clamp/rounding rules while using all CPU cores for the large post-GPU packing step.
- PNG/JPEG exact export now reuses the parallel `ImageBuffer::to_u8()` path.
- The older non-exact raster writer also parallelizes its linear-to-sRGB 8-bit packing.
- `ExportResolution::Medium` now uses the existing fast box downsample when the requested output is
  exactly half dimensions, instead of running the generic bilinear resizer.
- Added a regression test that confirms Medium export uses 2x2 box averages for the integer-half
  case.

Expected impact:

- Faster TIFF/PNG/JPEG export preparation on large RAW-derived images.
- Faster Medium export resizing.
- No change to RAW decode, GPU dispatch, or file codec internals in this slice.

Verification:

- `cargo bench -p silverturn-core --bench tiff_io_bench tiff_write -- --sample-size 10 --warm-up-time 1 --measurement-time 3 --noplot`
  - `tiff_write/write_16bit/500x375`: `2.7243 ms .. 3.3060 ms`
  - `tiff_write/write_16bit/2000x1500`: `10.981 ms .. 11.311 ms`

## Export Output Transform Downscale Slice 17

- Date: 2026-06-03
- Build: `silverturn-raw-remake-cuda-slice17.exe`
- Purpose: reduce non-Original export work by shrinking the linear working image before the
  display/output transform.

Implemented:

- `RenderEngine::export_replay()` now resizes the linear full-resolution working image before
  `apply_output_transform_with_gpu()` when `ExportResolution::Medium` or `High` requests a smaller
  output.
- `ExportResolution::Original` still feeds the original working image into the output transform, so
  full-quality export semantics stay unchanged.
- The existing fast 2x2 Medium downsample is reused before sRGB conversion. This also reduces the
  pixel count sent through the D3D12/CPU display transform for Medium outputs.
- Added `export_replay_medium_resolution` to `render_bench` so reduced-size export replay is tracked
  separately from full-resolution export replay.
- Added a regression test proving Medium export downsamples the linear working image before display
  sRGB conversion, rather than sRGB-converting first and resizing afterward.

Expected impact:

- Faster Medium/High display-sRGB export tail, especially on large RAW files where the output
  transform and final packing were being run on pixels that would be discarded by resizing.
- More consistent color math for downscaled output because averaging happens in linear space before
  the display transfer curve.
- No change to RAW decode, full-resolution inversion, or final file encode time in this slice.

Verification:

- `cargo fmt --all -- --check`
- `cargo test --workspace`
- `cargo bench -p silverturn-core --bench render_bench export_replay_medium_resolution -- --sample-size 10 --warm-up-time 1 --measurement-time 3 --noplot`
  - `export_replay_medium_resolution`: `224.03 ms .. 288.18 ms`

## Loaded-Set Processing Modal and Edit Debounce Slice 18

- Date: 2026-06-04
- Build: `silverturn-raw-remake-cuda-slice18.exe`
- Purpose: make loaded-set inversion predictable and reduce UI-side redundant edit renders.

Implemented:

- `ProcessingLoadedSet` and `ApplyingCurrentEditToAll` now block navigation/edit/export/open actions
  and allow only cancel/shutdown until the loaded-set operation finishes.
- The UI draws a foreground modal with spinner, progress bar, completed count, current stage, and a
  cancel button while all loaded photos are being inverted/rebuilt.
- Changing proxy resolution after inversion now enters `ProcessingLoadedSet`, renders the current
  image first, then automatically runs `PrefetchProcessed` for the remaining loaded files. The user
  no longer has to click each image to trigger processed proxy rebuild.
- Edit sliders now use a short debounce before submitting processed preview work. This keeps the
  previous processed preview visible while dragging and avoids repeatedly cancelling/restarting
  backend work for intermediate slider values.

Performance notes:

- The edit hot-path still uses the existing proxy render path; it does not reopen full RAW for every
  slider change. The measured core hot-proxy recipe-change render remains small.
- The previous sluggishness was therefore treated as UI scheduling overhead: too many immediate
  preview requests during drag, not a full RAW replay path.

Verification:

- `cargo fmt --all -- --check`
- `cargo test --workspace`
- `cargo bench -p silverturn-core --bench render_bench render_preview_hot_proxy_recipe_change -- --sample-size 10 --warm-up-time 1 --measurement-time 3 --noplot`
  - `render_preview_hot_proxy_recipe_change`: `2.3184 ms .. 2.4403 ms`

## Film-Base WB and RAW Extension Coverage Slice 19

- Date: 2026-06-04
- Build: `silverturn-ui-raw-remake-cuda-slice19.exe`
- Purpose: prevent film-base WB sampling from introducing blue/cyan double correction and lock the
  requested camera RAW formats into loader/UI tests.

Implemented:

- The density-panel WB picker now stores the sampled unexposed film-base RGB for the inversion
  model without also changing edit-layer Temp/Tint. The computed delta is still displayed for
  diagnostics, but the edit controls remain unchanged.
- Resampling the film base while processed preview is active invalidates processed preview cache and
  refreshes the processed set through the normal render path.
- Added a blue-heavy WB delta regression test to confirm the edit-layer WB math itself neutralizes
  blue samples when used by a dedicated edit-WB tool.
- Added loader and UI open-filter regression tests for `.arw`, `.cr3`, `.cr2`, `.nef`, `.raf`,
  `.orf`, and `.dng` in RAW builds.
- Documented that the density-panel WB picker is a film-base sampler, not a global edit-WB
  eyedropper.

Expected impact:

- Avoids a common blue/cyan cast caused by applying the same film-base measurement twice: once as
  `RollProfile` base RGB and once as edit Temp/Tint.
- RAW files from Sony, Canon, Nikon, Fujifilm, Olympus, and DNG workflows stay visible in import
  dialogs and continue to route through the LibRaw-backed RAW path.

Verification:

- `cargo fmt --all -- --check`
- `cargo test --workspace`
- RAW release build on `stable-x86_64-pc-windows-gnu`
- `silverturn-raw-remake-cuda-slice19.exe --list-gpus`
- `silverturn-raw-remake-cuda-slice19.exe --gpu-self-test`
- `silverturn-raw-remake-cuda-slice19.exe --cuda-self-test`
- `silverturn-raw-remake-cuda-slice19.exe --gpu-adapter-self-test`
  - selected and actual D3D12 adapter both resolve to `NVIDIA GeForce RTX 3070 Laptop GPU`

## Clean-Room Tone Profile Presets Slice NLP-A

- Date: 2026-06-09
- Build: `silverturn-ui-raw-remake-nlp-sliceA.exe`
- Purpose: start closing the public Negative Lab Pro workflow gap without reading or copying the
  provided decompiled archive.

Implemented:

- Added `docs/nlp_cleanroom_gap_analysis.md`, explicitly documenting that `nlp_decompile.zip` was
  not opened and mapping public NLP-style workflow gaps to SilverTurn-native slices.
- Extended `RenderPreset` with SilverTurn clean-room starting points:
  `linear_flat`, `linear_deep`, `lab_soft`, `lab_hard`, `cinematic_flat`, and `cinematic_rich`.
- Updated UI render-preset selection and CLI/diagnostic parsers to accept the new preset labels.
- Updated `docs/current_color_inversion_algorithm.md` with the preset-to-setting table.
- Added a regression test for stable preset labels and valid `PositiveRenderSettings`.

Verification:

- `cargo fmt --all -- --check`
- `cargo test -p silverturn-core clean_room_render_presets_have_stable_labels_and_settings`
- `cargo check -p silverturn-ui -p silverturn-cli`

## WB Density Policy Slice NLP-B

- Date: 2026-06-09
- Build: `silverturn-ui-raw-remake-nlp-sliceB.exe`
- Purpose: add an explicit clean-room control for how WB/color-balance residuals interact with
  density after region-density inversion.

Implemented:

- Added `WhiteBalanceDensityPolicy` to `RegionDensitySettings`:
  `neutral_density`, `add_density`, and `subtract_density`.
- Default `neutral_density` is identity and keeps the existing D3D12/CUDA production tail eligible.
- Non-neutral policies run the CPU reference tail and emit a warning instead of returning a GPU
  approximation with different math.
- Added the policy to the processed-preview cache hash so changing it invalidates stale previews.
- Added UI selection under the density-v2 controls.
- Added `--wb-density-policy` to `diagnose-inversion` and recorded the value in diagnostics
  `settings.json`.
- Added CPU reference tests proving neutral identity, add-density darkening, subtract-density
  brightening, and gray-pixel stability.

Verification:

- `cargo fmt --all -- --check`
- `cargo test -p silverturn-core wb_density_policy`
- `cargo check -p silverturn-ui -p silverturn-cli`
- `cargo test --workspace`
- `cargo +stable-x86_64-pc-windows-gnu build --release -p silverturn-ui -p silverturn-cli --features silverturn-ui/libraw_vendor,silverturn-cli/libraw_vendor`
- `silverturn-raw-remake-nlp-sliceB.exe --list-gpus`
- `silverturn-raw-remake-nlp-sliceB.exe --gpu-self-test`
- `silverturn-raw-remake-nlp-sliceB.exe diagnose-inversion --help`
