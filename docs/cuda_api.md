# SilverTurn CUDA API and Production Path Notes

Date: 2026-06-02

This document records the current CUDA invocation system in SilverTurn. CUDA is available and passes the basic self-test. As of CUDA Slice 13, the explicit CUDA region-density production path uses a cached, device-resident full-density chain instead of the older stage-by-stage smoke wrapper bridge, CUDA devices can be identified by ordinal, UUID, and Windows LUID, and explicit CUDA mode can also run RAW Bayer proxy generation, standalone display/output sRGB, and neutral-density inversion through CUDA. CUDA is still experimental and not the default production backend; D3D12 remains the short-term Auto/default path for Windows preview/export while CUDA receives more real-workload validation.

## Current Status

CUDA is implemented only on Windows through the NVIDIA CUDA Driver API loaded from `nvcuda.dll`.

Current measured command result on this machine:

```text
silverturn-raw-remake-cuda-slice13.exe --list-gpus
[4] NVIDIA GeForce RTX 3070 Laptop GPU | vendor=NVIDIA | backend=cuda | type=discrete | memory_mb=8191 | dedicated_vram_bytes=8588886016 | cuda_ordinal=0 | cuda_uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 | cuda_luid=00000000:00018EA1

silverturn-raw-remake-cuda-slice13.exe --cuda-self-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA input_len=1297 mean_abs_error=0.00000003 max_abs_error=0.00000024 p99_abs_error=0.00000024 elapsed_ms=707 passed=true
silverturn::gpu_trace function=run_gpu_bayer_sensor_proxy shader=bayer_proxy_cuda_cached ... real_cuda_gpu_ms=Some(0.021504) cuda_cache_used=true cuda_smoke_wrapper_used=false cuda_device_resident_chain=true fallback=false

silverturn-raw-remake-cuda-slice13.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 input_len=257 mean_abs_error=0.00000002 max_abs_error=0.00000030 p99_abs_error=0.00000018 real_cuda_gpu_ms=Some(0.041984) intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true

silverturn-raw-remake-cuda-slice13.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16
cuda-stress-test backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 fallback=false verification_passed=true allocated_device_bytes=536870912 real_cuda_gpu_ms=20.096096
cuda_memory_after_alloc ... delta_used=Some(536870912)
```

So the CUDA driver and device can be used. The remaining production issue is no longer the region-density, neutral-density, display, or Bayer proxy kernel chain itself. The remaining limitations are CUDA coverage and policy: decode, statistics, preview composition, UI texture upload, and encode still use CPU or OS graphics paths.

## Slice 1 Implementation Status - 2026-05-29

Slice 1 added observability and a dedicated CUDA pipeline self-test. It does not yet replace the production region-density path with a persistent device-resident CUDA chain.

Implemented:

- `CudaAdapterIdentity` records CUDA name, ordinal, UUID when available, Windows LUID when available, device-node mask, and total memory.
- CUDA trace records selected/actual CUDA identity, CUDA free/total memory before/after, kernel count, intermediate readback count, and whether the path used a smoke wrapper or a device-resident chain.
- `cuMemGetInfo_v2`, `cuDeviceGetUuid`, `cuDeviceGetLuid`, and CUDA event APIs are loaded optionally from `nvcuda.dll`.
- `--cuda-pipeline-self-test` runs an event-timed CUDA identity dispatch and prints real CUDA event time as `real_cuda_gpu_ms`.
- CUDA trace no longer uses CPU elapsed time as `gpu_timestamp_ms`; event timing is recorded separately as `real_cuda_gpu_ms`.
- CUDA ordinal selection now honors `gpu_index` when no forced name is supplied.

Still not implemented in Slice 1:

- `CudaPipelineCache` for production preview/export.
- Device-resident full-density chain for region-density inversion.
- Production removal of the stage-by-stage smoke wrapper bridge.
- UUID/LUID-pinned CUDA selection in persistent settings.
- CUDA render parameter parity for contrast, saturation, tone curve, and gamut mode.

## Slice 2 Implementation Status - 2026-05-29

Slice 2 introduced the production CUDA cache and connected the CUDA production density branches to it when the user explicitly selects CUDA.

Implemented:

- `CudaPipelineCache` is thread-local and owns `nvcuda.dll`, the selected CUDA context, PTX modules, function handles, and grow-only device buffers.
- `run_gpu_density_pipeline_production()` CUDA branch no longer calls `run_density_mapping_smoke()`, `run_noise_reduction_smoke()`, or `run_render_srgb_smoke()`.
- `run_gpu_full_density_pipeline_production()` CUDA branch no longer calls `run_normalize_base_log_smoke()`, `run_density_mapping_smoke()`, `run_noise_reduction_smoke()`, or `run_render_srgb_smoke()`.
- CUDA density tail now uploads once, launches density mapping, noise reduction, and render kernels in order on the device, then reads back the linear pre-render output and final sRGB output.
- CUDA full-density now uploads once, launches normalize/base/log, density mapping, noise reduction, and render kernels in order on the device, then reads back the linear pre-render output and final sRGB output.
- `--cuda-full-density-pipeline-test` and `--cuda-production-self-test` were added as CLI verification paths.
- `--cuda-pipeline-self-test` now uses the cached CUDA path and reports `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.

Current measured command result on this machine:

```text
silverturn-raw-remake-cuda-slice2.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 input_len=257 mean_abs_error=0.00000002 max_abs_error=0.00000048 p99_abs_error=0.00000017 real_cuda_gpu_ms=Some(0.01536) upload_bytes=4112 readback_bytes=8224 device_bytes=20560 intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true
```

Still not implemented after Slice 2:

- CUDA render parameter parity is still incomplete. The existing `render_srgb` PTX path is neutral/default only and does not yet fully implement contrast, saturation, tone curve, or gamut mode.
- CUDA noise radius still clamps to 3 internally. Radius 4/5 policy must be made explicit before enabling CUDA as default.
- CUDA remains experimental production. Auto mode still keeps D3D12 as the safer production default.
- UUID/LUID-pinned CUDA selection has not yet been added to persistent settings.

## Slice 3 Implementation Status - 2026-05-29

Slice 3 prevented incorrect CUDA output while the CUDA render kernel was still incomplete.

Implemented:

- CUDA production rejects noise radius above 3 instead of silently clamping higher requested values.
- Unsupported radius 4/5 returns an explicit error so normal mode can fall back to CPU/D3D12, while `SILVERTURN_GPU_REQUIRE=1` reports the mismatch as a hard diagnostic failure.
- Regression tests cover the unsupported radius 4/5 policy.

Slice 4 removed the temporary render-subset guard after implementing render parameter parity.

## Slice 4 Implementation Status - 2026-05-29

Slice 4 fixes CUDA render correctness and separates the mapped-linear and final-sRGB outputs.

Implemented:

- CUDA `render_srgb` PTX now accepts and uses `tone_curve_mode`, `gamut_mode`, `render_contrast`, `render_saturation`, and `epsilon`.
- CUDA production writes two distinct outputs from the render stage:
  - `p_gamut_mapped`: linear RGB after tone/saturation/gamut mapping.
  - `final_srgb`: sRGB-encoded display/output RGB.
- `run_render_srgb_smoke()` and cached production launches pass the expanded 9-argument CUDA kernel signature.
- The full-density cached CUDA self-test compares `p_gamut_mapped` against a CPU mapped-linear reference instead of comparing it to the pre-render `p_denoised` stage.
- Regression tests verify that render parameters change output, mapped-linear and final-sRGB are not conflated, and the CUDA full-density self-test reports cached/device-resident execution when CUDA is available.

Current verified Slice 4 release command:

```text
silverturn-raw-remake-cuda-slice4.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 input_len=257 mean_abs_error=0.00000003 max_abs_error=0.00000034 p99_abs_error=0.00000018 real_cuda_gpu_ms=Some(0.062464) upload_bytes=4112 readback_bytes=8224 device_bytes=24672 intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true
```

Still not implemented after Slice 4:

- CUDA RAW Bayer proxy generation.
- CUDA display/output sRGB transform outside the region-density render tail.
- CUDA neutral-density production.
- Durable CUDA UUID/LUID pinning in persisted settings.

## Slice 5 Implementation Status - 2026-05-29

Slice 5 adds a CUDA stress-test CLI that makes RTX-side CUDA memory allocation, kernel dispatch,
event timing, and memory accounting directly observable.

Implemented:

- `--cuda-stress-test` selects a CUDA device by adapter-name substring or CUDA LUID when available.
- The test creates a CUDA context on the selected device, loads the identity PTX, allocates bounded
  input/output device buffers, uploads sentinel pixels, dispatches repeated identity kernels, and
  reads back first/last sentinels for validation.
- The default allocation is capped to the 256-512 MB per-buffer stress range and shrinks safely when
  CUDA free-memory reports are lower.
- The output reports selected CUDA name, ordinal, UUID/LUID, allocated device bytes, upload/readback
  bytes, dispatch groups, real CUDA event timing, CPU upload/submit/readback times, and
  `cuMemGetInfo_v2` free/total memory before allocation, after allocation, after dispatch, and after
  free.
- `SILVERTURN_GPU_STRESS_HOLD_MB` can request the per-buffer stress size and keeps the allocation
  alive briefly so Task Manager has time to show dedicated VRAM movement.

Current verified command:

```text
silverturn-raw-remake-cuda-slice5.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16
cuda-stress-test backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 fallback=false verification_passed=true allocated_device_bytes=536870912 upload_bytes=268435456 readback_bytes=32 repeat=16 groups=131072 real_cuda_gpu_ms=20.164320
cuda_memory_after_alloc ... delta_used=Some(536870912)
```

## Slice 6 Implementation Status - 2026-05-29

Slice 6 aligns CUDA denoise radius policy with CPU/D3D12.

Implemented:

- CUDA `noise_reduction` PTX now clamps the requested radius to `0..=5` instead of `0..=3`.
- The CUDA smoke wrapper and cached production launch helpers now pass `params.radius.min(5)`.
- The CPU reference used by GPU/CUDA comparisons now also uses radius `0..=5`, matching the actual
  CPU/D3D12 production policy.
- The previous radius-5 fallback guard was removed. Only values above 5 are rejected explicitly,
  though normal production callers already clamp UI settings to 5.
- CUDA self-tests now exercise radius 5 in both the standalone CUDA smoke path and the cached
  full-density production path.

Current verified Slice 6 release command:

```text
silverturn-raw-remake-cuda-slice6.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" vendor=NVIDIA ordinal=Some(0) uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 luid=00000000:00018EA1 input_len=257 mean_abs_error=0.00000002 max_abs_error=0.00000030 p99_abs_error=0.00000018 real_cuda_gpu_ms=Some(0.050176) intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true
```

## Slice 7 Implementation Status - 2026-05-29

Slice 7 adds CUDA identity pinning and fixes a stress-test resource lifetime bug.

Implemented:

- `GpuSelectionConfig` now has `selected_cuda_identity`, which can carry a CUDA device name,
  ordinal, UUID, Windows LUID, device-node mask, and total memory.
- `GpuDeviceInfo` now exposes `cuda_ordinal`, `cuda_uuid`, `cuda_luid`, and
  `cuda_device_node_mask` for CUDA candidates.
- `select_cuda_device()` resolves CUDA devices by selected UUID first, then Windows LUID, then
  stable name/total-memory identity, before falling back to `force_gpu_name`, `gpu_index`, and
  high-performance selection.
- UI GPU auto/preferred CUDA config records the selected CUDA identity, so later backend dispatch
  can prove selected and actual CUDA identities instead of relying on a mixed global GPU index.
- UI GPU trace details now show selected CUDA identity, actual CUDA identity, real CUDA event time,
  and CUDA memory before/after fields when available.
- `--list-gpus` prints CUDA ordinal, UUID, and LUID for CUDA adapters.
- The CUDA stress test now destroys CUDA events before destroying the CUDA context. This fixes an
  unhandled Win32 exception that could appear after a stress run finished.

Current verified Slice 7 release commands:

```text
silverturn-raw-remake-cuda-slice7.exe --list-gpus
[4] NVIDIA GeForce RTX 3070 Laptop GPU | vendor=NVIDIA | backend=cuda | ... | cuda_ordinal=0 | cuda_uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 | cuda_luid=00000000:00018EA1

silverturn-raw-remake-cuda-slice7.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" ... real_cuda_gpu_ms=Some(0.04096) intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true

silverturn-raw-remake-cuda-slice7.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16
cuda-stress-test backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" ... fallback=false verification_passed=true allocated_device_bytes=536870912 real_cuda_gpu_ms=20.058817
cuda_memory_after_alloc ... delta_used=Some(536870912)
```

## Slice 8 Implementation Status - 2026-05-29

Slice 8 persists CUDA selection through the UI state file.

Implemented:

- UI persistence now saves `gpu_backend`.
- When CUDA is selected, UI persistence also saves CUDA name, ordinal, UUID, Windows LUID,
  device-node mask, and total memory.
- Startup restores the persisted CUDA backend request and resolves the saved CUDA identity against
  the current device list by UUID/LUID first, then stable name/total-memory identity.
- If the saved CUDA device is unavailable, startup falls back to the preferred D3D12 production
  config instead of forcing a stale CUDA ordinal.
- Switching GPU backend from the preferences UI now writes the updated GPU backend and selected
  CUDA identity to `ui_state.toml`.
- Regression tests cover UI-state roundtrip for CUDA identity and verify that a persisted CUDA
  identity wins over a higher-ranked CUDA device.

Current verified Slice 8 release commands:

```text
silverturn-raw-remake-cuda-slice8.exe --list-gpus
[4] NVIDIA GeForce RTX 3070 Laptop GPU | vendor=NVIDIA | backend=cuda | ... | cuda_ordinal=0 | cuda_uuid=7d67b47e-576c-ce3b-6694-1b81d91a8508 | cuda_luid=00000000:00018EA1

silverturn-raw-remake-cuda-slice8.exe --cuda-full-density-pipeline-test
backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" ... real_cuda_gpu_ms=Some(0.026624) intermediate_readback_count=0 kernel_count=4 cache_used=true smoke_wrapper_used=false device_resident_chain=true passed=true

silverturn-raw-remake-cuda-slice8.exe --cuda-stress-test --adapter-name NVIDIA --seconds 2 --width 2048 --height 2048 --repeat 16
cuda-stress-test backend=cuda adapter="NVIDIA GeForce RTX 3070 Laptop GPU" ... fallback=false verification_passed=true allocated_device_bytes=536870912 real_cuda_gpu_ms=21.598047
cuda_memory_after_alloc ... delta_used=Some(536870912)
```

Remaining CUDA slices after Slice 8:

- Slice 9/10 adds UI pin-state persistence and live preview/export proof. The remaining issue is
  backend coverage, not CUDA identity.
- CUDA RAW Bayer proxy generation. Completed in Slice 13.
- CUDA standalone display/output sRGB transform outside the region-density render tail. Completed in Slice 11.
- CUDA neutral-density production. Completed in Slice 12.

## Slice 9/10 Implementation Status - 2026-05-29

Slice 9 and 10 were implemented together because both affect the UI-facing proof of which backend
actually ran.

Implemented:

- UI state now persists whether the GPU backend was explicitly pinned by the user.
- Startup restores CUDA only when the backend was pinned; otherwise Auto startup keeps the safer
  preferred D3D12 production adapter.
- Preferences > GPU now explains the active pin state and splits CUDA/D3D12 responsibility.
  This text was updated again in Slice 14 so explicit CUDA mode lists the connected RAW Bayer
  proxy, region-density, neutral-density, and standalone display/output sRGB paths.
- Processed preview status now detects production GPU warnings case-insensitively and reports
  `CUDA production active`, `D3D12 production active`, or `GPU fallback`.
- Processed preview and processed prefetch log `silverturn::pipeline` events with `gpu_detail`.
- Export progress now carries per-file `gpu_status`, and the export worker logs
  `silverturn::pipeline event=exportRendered ... gpu_status=...`.
- Full-density GPU fallback warnings now include `production`, so UI/export status parsing can
  detect fallback instead of silently showing a generic processed/exported message.

This does not make CUDA the default. It makes it clear when explicit CUDA region-density production
is active in real preview/export work, and when a CUDA-unwired path is using D3D12 or CPU fallback.

## Slice 11 Implementation Status - 2026-05-29

Slice 11 connects the standalone display/output sRGB transform to CUDA when the user explicitly pins
the CUDA backend.

Implemented:

- `CudaPipelineCache` now loads a `display_srgb` PTX module and reuses the same CUDA context,
  function set, event timing, and grow-only buffer pool used by the full-density production chain.
- `run_gpu_display_srgb()` accepts `display_backend=Cuda` and dispatches
  `run_display_srgb_production_cached()` instead of rejecting CUDA display work.
- The CUDA display kernel applies the same Linear Rec.2020 -> linear sRGB matrix as the CPU/D3D12
  display path when the input image is tagged as Linear Rec.2020, then applies the sRGB transfer
  function and clamps the display output.
- CUDA display traces report real CUDA event timing, memory before/after, upload/readback bytes,
  `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.
- The CUDA self-test now includes the Rec.2020 display/output sRGB transform.
- Explicit CUDA UI selection now sets `display_backend=Cuda`; Auto startup still keeps D3D12 as the
  production default unless the user pinned CUDA.

Remaining CUDA-unwired paths after Slice 11:

- RAW Bayer proxy generation.
- Neutral-density production.
- RAW/FFF/TIFF decode, statistics, preview composition, UI texture upload, and file encode/write.

## Slice 12 Implementation Status - 2026-06-02

Slice 12 connects the neutral-density crop-and-invert production path to CUDA when the user
explicitly pins the CUDA backend.

Implemented:

- `CudaPipelineCache` now loads a cached `neutral_density` PTX module and reuses the same CUDA
  context, events, and grow-only input/output buffers as the other CUDA production kernels.
- `run_gpu_neutral_density_production()` accepts `processing_backend=Cuda` and dispatches
  `run_neutral_density_production_cached()` instead of rejecting CUDA.
- The CUDA kernel follows the CPU/D3D12 neutral-density equation:
  film-base-relative transmission, log-density mapping, per-channel black/white scaling,
  soft-limit, gain, neutral tone curve, and high-luminance low-chroma white neutralization.
- CUDA neutral-density traces report real CUDA event timing, memory before/after, upload/readback
  bytes, `cache_used=true`, `smoke_wrapper_used=false`, and `device_resident_chain=true`.
- The CUDA self-test now includes neutral-density CPU-vs-CUDA comparison.
- Preferences > GPU now lists CUDA as handling region-density, neutral-density, and standalone
  display/output sRGB when CUDA is explicitly selected.

Remaining CUDA-unwired paths after Slice 12:

- RAW/FFF/TIFF decode, statistics, preview composition, UI texture upload, and file encode/write.

## Slice 13 Implementation Status - 2026-06-02

Slice 13 connects Bayer RAW preview proxy generation to CUDA when the user explicitly pins the CUDA
backend.

Implemented:

- `CudaPipelineCache` now loads a cached `bayer_proxy` PTX module and reuses the CUDA context,
  event timing, and grow-only input/output buffers.
- `run_gpu_bayer_sensor_proxy()` accepts `processing_backend=Cuda` and dispatches
  `run_bayer_proxy_production_cached()` instead of rejecting CUDA.
- The CUDA kernel matches the existing D3D12/CPU proxy contract: it reads a `u32` Bayer mosaic,
  uses the LibRaw CFA filter pattern and color description, subtracts per-CFA black levels,
  normalizes by white level, and emits half-resolution RGBA32F proxy pixels from 2x2 macro cells.
- The CUDA self-test now includes the Bayer proxy CPU-vs-CUDA comparison.
- RAW proxy metadata uses the backend-neutral `raw_sensor_proxy_bayer_gpu` decoder mode for GPU
  proxy output instead of a D3D12-specific name.

Remaining CUDA-unwired paths after Slice 13:

- RAW/FFF/TIFF file decode and LibRaw unpack.
- Base/statistics setup, preview MIP/tile composition, UI texture upload, and file encode/write.

## Slice 14 Implementation Status - 2026-06-02

Slice 14 aligns the UI and docs with the actual Slice 13 CUDA coverage. It does not move more
image math to CUDA; it prevents stale diagnostics from saying RAW proxy/display are still
CUDA-unwired after those paths were connected.

Implemented:

- Preferences > GPU now says explicit CUDA mode handles connected RAW Bayer proxy,
  region-density inversion, neutral-density inversion, and standalone display/output sRGB.
- The CUDA enable toast/status message uses the same connected-path wording.
- The pipeline docs now describe CUDA source proxy/display coverage and keep decode, statistics,
  preview composition, UI texture upload, and encode as the remaining non-CUDA work.
- The measured command block in this document now uses the Slice 13 release and records the
  `bayer_proxy_cuda_cached` trace with CUDA event timing.

## Main Files

| File | Role |
|---|---|
| `crates/silverturn-core/src/gpu/cuda_driver.rs` | Dynamic `nvcuda.dll` loading, CUDA device enumeration, PTX strings, CUDA kernel launch helpers. |
| `crates/silverturn-core/src/gpu.rs` | Public GPU configuration, CUDA smoke test, CUDA/D3D12 wrapper functions, production dispatch selection. |
| `crates/silverturn-core/src/color/neutral_negative.rs` | Region-density inversion calls the GPU production hook. |
| `crates/silverturn-core/src/render/engine.rs` | Render engine chooses neutral-density or region-density inversion path. |
| `crates/silverturn-ui/src/app/methods.rs` | UI GPU backend selection, CUDA self-test, backend configuration. |
| `crates/silverturn-ui/src/ui/preferences.rs` | GPU preferences UI text and CUDA option. |
| `crates/silverturn-cli/src/main.rs` / `args.rs` | `--cuda-self-test` and backend flags. |

## API Loading

`cuda_driver.rs` does not link to CUDA Toolkit libraries at build time. It dynamically loads `nvcuda.dll`:

```rust
LoadLibraryA("nvcuda.dll")
GetProcAddress(...)
```

This means the NVIDIA display driver is enough to run the current Driver API path.

Loaded CUDA symbols:

| Rust function pointer | CUDA API | Arguments |
|---|---|---|
| `CuInit` | `cuInit` | `flags: c_uint` |
| `CuDeviceGetCount` | `cuDeviceGetCount` | `count: *mut c_int` |
| `CuDeviceGet` | `cuDeviceGet` | `device: *mut CuDevice`, `ordinal: c_int` |
| `CuDeviceGetName` | `cuDeviceGetName` | `name: *mut c_char`, `len: c_int`, `device: CuDevice` |
| `CuDeviceTotalMemV2` | `cuDeviceTotalMem_v2` | `bytes: *mut usize`, `device: CuDevice` |
| `CuCtxCreateV2` | `cuCtxCreate_v2` | `context: *mut CuContext`, `flags: c_uint`, `device: CuDevice` |
| `CuCtxDestroyV2` | `cuCtxDestroy_v2` | `context: CuContext` |
| `CuCtxSynchronize` | `cuCtxSynchronize` | no arguments |
| `CuModuleLoadData` | `cuModuleLoadData` | `module: *mut CuModule`, `image: *const c_void` |
| `CuModuleUnload` | `cuModuleUnload` | `module: CuModule` |
| `CuModuleGetFunction` | `cuModuleGetFunction` | `function: *mut CuFunction`, `module: CuModule`, `name: *const c_char` |
| `CuMemAllocV2` | `cuMemAlloc_v2` | `ptr: *mut CuDevicePtr`, `bytes: usize` |
| `CuMemFreeV2` | `cuMemFree_v2` | `ptr: CuDevicePtr` |
| `CuMemcpyHtoDV2` | `cuMemcpyHtoD_v2` | `dst_device: CuDevicePtr`, `src_host: *const c_void`, `bytes: usize` |
| `CuMemcpyDtoHV2` | `cuMemcpyDtoH_v2` | `dst_host: *mut c_void`, `src_device: CuDevicePtr`, `bytes: usize` |
| `CuLaunchKernel` | `cuLaunchKernel` | `function`, `grid_x/y/z`, `block_x/y/z`, `shared_mem_bytes`, `stream`, `kernel_params`, `extra` |
| `CuMemGetInfoV2` | `cuMemGetInfo_v2` | `free: *mut usize`, `total: *mut usize` |
| `CuDeviceGetUuid` | `cuDeviceGetUuid` | `uuid: *mut CUuuid`, `device: CuDevice` |
| `CuDeviceGetLuid` | `cuDeviceGetLuid` | `luid: *mut c_char`, `device_node_mask: *mut c_uint`, `device: CuDevice` |
| `CuEventCreate` | `cuEventCreate` | `event: *mut CUevent`, `flags: c_uint` |
| `CuEventDestroy` | `cuEventDestroy_v2` | `event: CUevent` |
| `CuEventRecord` | `cuEventRecord` | `event: CUevent`, `stream: CUstream` |
| `CuEventSynchronize` | `cuEventSynchronize` | `event: CUevent` |
| `CuEventElapsedTime` | `cuEventElapsedTime` | `ms: *mut f32`, `start: CUevent`, `end: CUevent` |

CUDA APIs still useful for production performance:

- `cuCtxGetCurrent` / `cuCtxSetCurrent` or primary-context APIs for safer context reuse.
- `cuMemAllocHost` / pinned host memory and async copy APIs for lower transfer overhead.
- stream APIs for overlapping upload, kernel execution, and readback.

## Device Enumeration

Entry point:

```rust
list_available_gpus()
  -> enumerate_native_gpus()
     -> enumerate_d3d12_gpus()
     -> cuda_driver::enumerate_cuda_gpus()
```

CUDA device enumeration:

```rust
cuInit(0)
cuDeviceGetCount(&mut count)
for ordinal in 0..count:
    cuDeviceGet(&mut device, ordinal)
    cuDeviceGetName(name_buffer, 256, device)
    cuDeviceTotalMem_v2(&mut total_mem, device)
```

The returned `GpuDeviceInfo` for CUDA has:

- `api_backend = GpuApiBackend::Cuda`
- `vendor = "NVIDIA"`
- `memory_total_mb = cuDeviceTotalMem_v2 / 1024 / 1024`
- `memory_available_mb = None`
- `adapter_luid_* = None`
- `vendor_id/device_id = None`
- `dedicated_video_memory_bytes = total_mem`

Important limitation: CUDA devices do not currently expose LUID, UUID, vendor_id, or device_id in SilverTurn. D3D12 has strong selected/actual adapter proof; CUDA does not.

Slice 1 update: CUDA devices now expose `CudaAdapterIdentity` with UUID and Windows LUID when the installed driver exports the relevant Driver API functions. CUDA still does not expose vendor_id/device_id through SilverTurn the way D3D12 does.

CUDA selection:

```rust
select_cuda_device(devices, config)
```

Selection order:

1. If `config.force_gpu_name` exists, choose the first CUDA device whose name contains that string.
2. Else if `config.gpu_index` exists, choose the CUDA device whose SilverTurn index or CUDA ordinal matches it.
3. Else if `config.prefer_high_performance_gpu`, choose first discrete/high-performance-looking CUDA device.
4. Else choose first CUDA device.

Remaining limitation: there is not yet a persisted `cuda_uuid` or `cuda_luid` selection field. UUID/LUID are recorded for proof and diagnostics, but not yet used for durable CUDA device pinning.

## Data Contract

Internal CPU image data is `ImageBuffer`, RGB float32, 3 channels per pixel.

Before CUDA upload:

```rust
image_to_gpu_rgba32f(stage, image) -> Vec<[f32; 4]>
```

Rules:

- CPU RGB32F becomes GPU RGBA32F.
- R, G, B are copied in order.
- Alpha is forced to `1.0`.
- One pixel is 16 bytes.

After CUDA readback:

```rust
image_from_gpu_rgba32f(stage, width, height, color_space, metadata_source, pixels)
```

Rules:

- RGBA32F readback becomes CPU RGB32F.
- Alpha is ignored.
- Color space is assigned by caller.

This channel contract is correct for avoiding RGB/BGR/BGRA confusion. The performance problem is that every CUDA stage currently converts through CPU memory.

For a `11904 x 8842` frame:

- Pixel count is about 105.3 million.
- One RGBA32F buffer is about 1.68 GB.
- One stage with upload and readback moves about 3.36 GB across CPU/GPU.
- Current four-stage CUDA full-density path can move roughly 13 GB or more, because each stage reads back to CPU and the next stage uploads again.

## PTX Kernels

All CUDA kernels are embedded as PTX strings in `cuda_driver.rs`.

Common launch settings:

```rust
THREADS_PER_BLOCK = 128
blocks = input.len().div_ceil(THREADS_PER_BLOCK)
cuLaunchKernel(function, blocks, 1, 1, 128, 1, 1, 0, null_stream, args, null_extra)
cuCtxSynchronize()
```

### `identity_rgba32f`

PTX entry:

```text
identity_rgba32f(input, output, len)
```

Rust arguments:

```rust
input_arg: CuDevicePtr
output_arg: CuDevicePtr
len_arg: u32
```

Behavior:

- Copies R, G, B.
- Writes alpha as `1.0`.
- Used by `run_identity_smoke()` and `run_gpu_identity_roundtrip()`.

### `normalize_base_log`

PTX entry:

```text
normalize_base_log(
    input, output, len,
    black0, black1, black2,
    base0, base1, base2,
    gain0, gain1, gain2,
    chroma_gain,
    epsilon
)
```

Rust source parameters:

```rust
NormalizeBaseLogParams {
    black: [f32; 3],
    base: [f32; 3],
    density_gains: [f32; 3],
    chroma_density_gain: f32,
    epsilon: f32,
}
```

Runtime clamps:

```rust
chroma_gain = params.chroma_density_gain.clamp(0.5, 2.0)
epsilon = params.epsilon.max(1.0e-12)
```

Behavior:

- Subtracts per-channel black.
- Divides by per-channel film base.
- Computes log density using approximate `lg2.approx` times `-0.30102999566`.
- Applies per-channel density gains.
- Applies chroma density gain around luma.
- Outputs RGBA32F with alpha `1.0`.

### `density_mapping`

PTX entry:

```text
density_mapping(
    input, output, len,
    black0, black1, black2,
    white0, white1, white2,
    epsilon
)
```

Rust source parameters:

```rust
DensityMappingParams {
    black: [f32; 3],
    white: [f32; 3],
    epsilon: f32,
}
```

Behavior:

- Maps each density channel from black/white points to `0.0..1.0`.
- Clamps output to `0.0..1.0`.
- Outputs alpha `1.0`.

### `noise_reduction`

PTX entry:

```text
noise_reduction(
    input, output, len,
    width, height, radius_param,
    luma_strength_param,
    chroma_strength_param,
    spatial_sigma_param,
    range_sigma_param,
    edge_protection_param,
    epsilon_param
)
```

Rust source parameters:

```rust
NoiseReductionParams {
    width: u32,
    height: u32,
    radius: u32,
    luma_strength: f32,
    chroma_strength: f32,
    spatial_sigma: f32,
    range_sigma: f32,
    edge_protection: f32,
    epsilon: f32,
}
```

Runtime clamps:

```rust
radius = params.radius.min(3)
luma_strength = params.luma_strength.clamp(0.0, 1.0)
chroma_strength = params.chroma_strength.clamp(0.0, 1.0)
spatial_sigma = params.spatial_sigma.max(0.25)
range_sigma = params.range_sigma.max(0.005)
edge_protection = params.edge_protection.max(0.0)
epsilon = params.epsilon.max(1.0e-12)
```

Problem: higher-level wrappers use `denoise_radius.min(5)`, but the CUDA PTX wrapper clamps to `3`. That means CUDA and CPU/D3D12 can silently diverge for radius 4 or 5.

### `render_srgb`

PTX entry:

```text
render_srgb(
    input, output, len,
    tone_curve_mode,
    gamut_mode,
    render_contrast,
    render_saturation,
    epsilon
)
```

Rust source parameters:

```rust
RenderSrgbParams {
    tone_curve_mode: u32,
    gamut_mode: u32,
    render_contrast: f32,
    render_saturation: f32,
    epsilon: f32,
}
```

Current PTX behavior:

- Clamps input RGB to `0.0..1.0`.
- Applies linear-to-sRGB transfer.
- Writes alpha `1.0`.

Important problem: the PTX currently declares `tone_curve_mode`, `gamut_mode`, `render_contrast`, `render_saturation`, and `epsilon`, but the shown PTX body does not actually load or use the tone/gamut/contrast/saturation parameters. CUDA render output can therefore ignore user editing settings that the CPU/D3D12 render path may apply.

## Per-Kernel Runtime Sequence

Every CUDA kernel helper follows this pattern:

```rust
CudaDriver::load()
enumerate_cuda_devices()
select_cuda_device()
cuDeviceGet(&mut device, ordinal)
cuCtxCreate_v2(&mut context, 0, device)
cuModuleLoadData(&mut module, PTX.as_ptr())
cuModuleGetFunction(&mut function, module, "kernel_name")
byte_len = size_of_val(input)
cuMemAlloc_v2(&mut input_device, byte_len)
cuMemAlloc_v2(&mut output_device, byte_len)
cuMemcpyHtoD_v2(input_device, input.as_ptr(), byte_len)
cuLaunchKernel(...)
cuCtxSynchronize()
cuMemcpyDtoH_v2(output.as_mut_ptr(), output_device, byte_len)
cuMemFree_v2(output_device)
cuMemFree_v2(input_device)
cuModuleUnload(module)
cuCtxDestroy_v2(context)
FreeLibrary(nvcuda.dll)
```

This is acceptable for smoke tests. It is not good production architecture.

## UI and CLI Entry Points

### CLI

`crates/silverturn-cli/src/args.rs` exposes:

```text
--cuda-self-test
--processing-backend cuda
--export-backend cuda
--display-backend cuda
```

`crates/silverturn-cli/src/main.rs`:

```rust
if args.cuda_self_test {
    run_cuda_smoke_test(&GpuSelectionConfig::default())
}
```

### UI

`set_gpu_backend(GpuApiBackend::Cuda)`:

- Sets UI backend to CUDA.
- Invalidates processed preview cache.
- If experimental GPU processing is enabled, sends `BackendCommand::ConfigureGpu`.

`gpu_config_for_selected_backend()`:

- For CUDA, tries `preferred_cuda_processing_config_from_devices()`.
- If no CUDA device is found, falls back to D3D12 config.

`preferred_cuda_processing_config_from_devices()` returns:

```rust
GpuSelectionConfig {
    gpu_mode: Custom,
    use_gpu_display: true,
    use_gpu_processing: true,
    use_gpu_export: true,
    processing_backend: Cuda,
    export_backend: Cuda,
    display_backend: Cuda,
    gpu_index: Some(cuda_device.index),
    force_gpu_name: Some(cuda_device.name.clone()),
    prefer_high_performance_gpu: true,
    ...
}
```

The UI text correctly says CUDA is wired for region-density inversion, neutral-density inversion,
RAW Bayer proxy generation, and standalone display/output sRGB when explicitly selected, while
decode, statistics, preview composition, UI upload, and encode remain outside CUDA.

## Production Pipeline Connections

### Connected CUDA production paths

When the user explicitly pins CUDA, these paths use cached CUDA production kernels:

- RAW Bayer preview proxy:
  `decode_proxy_with_gpu()` -> `run_gpu_bayer_sensor_proxy()` ->
  `cuda_driver::run_bayer_proxy_production_cached()`.
- Region-density full pipeline:
  `invert_color_negative_density_with_gpu()` -> `run_gpu_full_density_pipeline_production()` ->
  `cuda_driver::run_full_density_pipeline_production_cached()`.
- Density-tail pipeline:
  `run_gpu_density_pipeline_production()` ->
  `cuda_driver::run_density_pipeline_production_cached()`.
- Neutral-density pipeline:
  `convert_neutral_negative_with_gpu()` -> `run_gpu_neutral_density_production()` ->
  `cuda_driver::run_neutral_density_production_cached()`.
- Standalone display/output sRGB:
  `run_gpu_display_srgb()` -> `cuda_driver::run_display_srgb_production_cached()`.

All of these use the thread-local `CudaPipelineCache`, so the CUDA context, loaded PTX modules,
function handles, event pair, and grow-only buffers are reused inside the worker thread. Region
density and density-tail paths keep their intermediate stages device-resident; normal production
does not read back every stage.

### Work that remains outside CUDA

CUDA still does not own the full application pipeline:

- RAW/FFF/TIFF file open and decode.
- LibRaw unpack and non-Bayer fallback demosaic.
- Base estimation, region statistics, percentile/range setup, and most diagnostics.
- Preview MIP/tile composition and UI texture upload.
- Export encoding and file writing.

This is why Task Manager will not show CUDA as the only active part of SilverTurn even when CUDA is
correctly used for the connected kernels.

## Current Trace Behavior

CUDA production traces now record:

- selected and actual CUDA identity: name, ordinal, UUID, Windows LUID, and total memory when the
  driver exposes them.
- CUDA free/total memory before and after dispatch via `cuMemGetInfo_v2`.
- upload/readback/device bytes.
- kernel count and intermediate readback count.
- `cuda_cache_used`, `cuda_smoke_wrapper_used`, and `cuda_device_resident_chain`.
- real CUDA event timing as `real_cuda_gpu_ms`.
- `gpu_timestamp_ms=None` for CUDA, so D3D12 timestamp queries are not confused with CUDA event
  timings.

`SILVERTURN_GPU_TRACE=1` prints these records to stderr. `SILVERTURN_GPU_REQUIRE=1` keeps the
diagnostic hard-fail behavior if a requested GPU path cannot run and would otherwise fall back.

## Current Limitations

1. Auto mode still prefers D3D12 on Windows. CUDA is explicit and experimental until more real RAW
   preview/export workloads are validated.
2. CUDA uses embedded PTX and dynamic Driver API loading; there is no CUDA Toolkit build-time
   dependency, but PTX changes are verified only by runtime self-tests.
3. Decode, statistics, UI upload, and encode can still dominate preview/export time.
4. CUDA traces can prove connected kernel dispatch, but they do not prove decode or encode
   acceleration because those stages are intentionally not CUDA-owned yet.

## Recommended Next Fix Order

1. Run representative RAW/RW2/FFF manual tests with `SILVERTURN_GPU_TRACE=1` and confirm which stage
   is actually limiting wall-clock time.
2. Add lightweight per-stage timing around decode, proxy generation, inversion, display transform,
   resize, encode, and file write in the app pipeline.
3. Consider pinned host memory and async copy for the connected CUDA paths if transfer time becomes
   the bottleneck.
4. Keep D3D12 as automatic production default until CUDA has enough real workload coverage to avoid
   becoming a slower user-facing default.

## Practical Diagnosis

If CUDA self-test passes but preview/export still feels slow, the likely bottleneck is no longer the
CUDA kernel chain itself. Check the trace and per-stage timings for CPU decode, LibRaw unpack,
statistics, preview composition, UI texture upload, resize, encode, and file write.

If the image differs between CPU/D3D12 and CUDA, focus on pixel-format contracts, color-space tags,
and approximate PTX math. The previous large correctness gaps, including smoke-wrapper production,
`p_gamut_mapped`/`final_srgb` conflation, render-parameter omission, and radius 4/5 divergence, have
been addressed by the earlier CUDA slices.
