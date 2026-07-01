# SilverTurn GPU Pipeline Plan

This document tracks the OS-native GPU migration for the color-negative inversion path.

## Current Phase

Phase 1 is implemented as a CPU-reference backend with GPU configuration, backend-selection
diagnostics, and timing fields. Phase 2a added Windows DXGI adapter enumeration so `--list-gpus`
can report real D3D12 candidates. Phase 2b added a small D3D12 compute smoke test for per-channel
density mapping. Phase 2c connects that D3D12 density-mapping kernel to
`diagnose-inversion --compare-cpu-gpu` so Windows builds can compare CPU and GPU `P_linear` output
on the actual diagnostic image. Phase 2d adds a D3D12 `render_srgb` kernel for
`P_linear/P_denoised -> final_srgb` and compares it against the CPU render path. Phase 3a adds a
D3D12 `noise_reduction` kernel for `P_linear -> P_denoised`. Phase 3b runs density mapping,
noise reduction, and final render in one D3D12 command list for diagnostic comparison. Phase 3c
also reads back the linear post-render image `P_gamut_mapped`, which is the boundary production
preview/export needs before the final display/output transform. Phase 3d adds a D3D12
`normalize_base_log` kernel for `input + black + base -> D = -log10(T)`. Phase 3e runs
normalize/base/log, density mapping, noise reduction, and final render in one D3D12 command list for
the experimental production preview/export hook and CPU/GPU diagnostics. CUDA Slice 1 adds dynamic
NVIDIA CUDA Driver API enumeration through `nvcuda.dll`, so Windows builds can show CUDA devices in
`--list-gpus` without requiring the CUDA Toolkit. CUDA Slice 2 adds a CUDA context/module scaffold
and a PTX `normalize_base_log` smoke kernel for `input + black + base -> D = -log10(T)`.
The production GUI/app default now pins the preferred D3D12 adapter by DXGI index and adapter name,
favoring the adapter with the largest usable free dedicated VRAM budget, then NVIDIA/high-performance
adapters. DXGI shared-memory reports are capped to the adapter's dedicated VRAM before ranking so
integrated GPUs cannot win because of system RAM. The production D3D12 hook keeps
CPU-authoritative base/range diagnostics, then runs normalize/base/log, density mapping, noise, and
render as one cached D3D12 production chain. The production path reads back only `P_gamut_mapped`
and `final_srgb`; full intermediate readback remains available for diagnostics comparison. The
same cached D3D12 context now also owns the pure display/output `linear -> sRGB` transform used by
preview display MIPs and Display sRGB export output when GPU processing is enabled. That display
kernel is color-space aware: when the backend working image is Linear Rec.2020, it uses the same
Linear Rec.2020 -> linear sRGB matrix as the CPU fallback before sRGB encoding. Bayer RAW
preview proxy generation now avoids LibRaw cooked-RGB demosaic for normal preview sizes: when D3D12
is enabled, LibRaw only unpacks the mosaic and the cached D3D12 context builds the 0.5x RGB sensor
proxy; if D3D12 cannot run, the same sensor-proxy math falls back to CPU before falling back again
to LibRaw cooked RGB for unsupported RAW layouts. The default neutral-density crop-and-invert
workflow now has its own cached D3D12 production kernel: CPU still owns source decode plus bounded
base/range/neutral parameter estimation, then D3D12 applies the per-pixel density normalization,
neutral gains, and neutral tone curve over the full preview/export image.

The current selection behavior is intentional:

- app/UI defaults pin a high-performance D3D12 adapter on Windows by index and name, favoring
  the largest usable free dedicated VRAM budget and then NVIDIA/high-performance adapters, and use
  the D3D12 production hook for the density/render segment.
- CLI `auto` prefers a high-performance D3D12 adapter on Windows and uses the D3D12 production hook
  for the density/render segment when available.
- `cpu` and `gpu-mode=off` select the CPU reference backend.
- `d3d12` explicitly enables the experimental production hook for
  `input -> D -> P_linear -> P_denoised -> P_gamut_mapped -> final_srgb`. It also enables the
  cached D3D12 Bayer preview proxy, neutral-density production kernel, and display/output sRGB
  transform for preview MIPs and Display sRGB export output. CPU still owns source file open/unpack,
  base estimation, percentile/range setup, diagnostic `S/T/D` buffers, preview MIP/tile composition,
  UI texture upload, and file encoding. Normal preview/export does not materialize `P_linear` or
  `P_denoised` on CPU from the region-density GPU path; use
  CPU/GPU comparison diagnostics when those intermediate images are needed.
- Source preview/import commands intentionally do not run GPU inversion or display processing.
  They establish the decoded source image first. GPU processing starts only after an explicit
  processed-preview/export request, so a color cast visible in source preview is traced to decode,
  metadata, color-space, or pixel-format handling before the inversion pipeline is involved.
- `cuda` enumerates NVIDIA CUDA devices through the installed driver and can run CUDA smoke kernels.
  GUI CUDA selection routes Bayer RAW proxy generation, the region-density inversion production
  chain, neutral-density inversion, and standalone display/output sRGB transform through cached
  device-resident CUDA paths. The region-density path keeps
  `input -> D -> P_linear -> P_denoised -> P_gamut_mapped -> final_srgb` on the CUDA device between
  one upload and the final readback pair, and the render stage honors tone curve, gamut mode,
  contrast, and saturation. The standalone display transform applies the same Linear Rec.2020 ->
  linear sRGB matrix and sRGB transfer curve as the CPU/D3D12 path. The neutral-density path follows
  the CPU/D3D12 film-base-relative density equation and highlight-white guard. The Bayer RAW proxy
  path follows the D3D12/CPU 2x2 macro-cell half-resolution proxy contract. CUDA
  denoise radius now matches the CPU/D3D12 `0..=5` policy. CUDA candidates expose ordinal, UUID,
  and Windows LUID; explicit CUDA selection is resolved by UUID/LUID before ordinal/name fallback
  so D3D12 adapter indices and CUDA ordinals are not conflated. The UI state file persists the
  selected CUDA backend and identity, then re-resolves it on startup against the current device list
  before falling back to the preferred D3D12 production adapter. Preferences now distinguish an
  explicit user-pinned CUDA backend from automatic startup selection, and processed preview/export
  progress reports whether CUDA production, D3D12 production, or GPU fallback actually occurred.
- `metal` is accepted as a setting and logged, but still falls back to CPU until the Metal phase.

## Backend Abstraction Policy

The CPU implementation remains the reference. OS-native GPU backends must be pluggable through a
shared backend contract instead of leaking D3D12 assumptions into render math:

- `GpuBackend` exposes backend identity, production readiness, and identity-test capability.
- D3D12 is the Windows production backend for RAW proxy, display/output sRGB, and neutral-density
  preview/export acceleration.
- CUDA has an experimental production connection for Bayer RAW proxy generation, region-density
  inversion, neutral-density inversion, and standalone display/output sRGB: Bayer proxy,
  normalize/base/log, density mapping, noise reduction, render, neutral-density, and display
  transforms run through cached device-resident CUDA paths when CUDA is explicitly selected. CUDA
  remains non-default until real-workload validation is complete.
- `MetalBackendStub` exists to reserve the macOS route. It reports `production_ready=false` and is
  expected to gain device selection, RGBA32F identity, Bayer proxy, neutral-density inversion,
  region-density inversion, display transform, and CPU/Metal diff diagnostics in a later phase.

The UI should phrase this as "CUDA processing" for the connected Bayer RAW proxy, region-density,
neutral-density, and display/output sRGB paths. On macOS, the same contract should allow Metal
without calling D3D12/CUDA-specific code.

## Shared Pipeline Contract

All backends must preserve this production path:

```text
input linear RGB
-> black/white normalization
-> film-base relative transmittance
-> D = -log10(max(T, epsilon))
-> per-channel density percentile mapping
-> clamp to P_linear
-> reduce_film_noise
-> render_positive_from_linear
-> sRGB display/output transform
```

Backends must not reintroduce common-luma as production output, legacy K stretching, mean-based
legacy correction, `1 - P`, `255 - value`, or `65535 - value` after density conversion.

## GPU Pixel Format Contract

The CPU image core and every GPU backend must keep the pixel transport contract separate from the
negative inversion model. A color cast in the pre-inversion negative preview must be debugged as a
pixel-format or RAW-normalization issue before any inversion constants are changed.

Current canonical formats:

- CPU `ImageBuffer`: tightly packed RGB `f32`, 3 channels, range `0.0..1.0`, row stride
  `width * 3` floats, `bytes_per_row = width * 12`.
- GPU processing buffers: explicit RGBA `f32`, 4 channels, range `0.0..1.0`, alpha fixed to `1.0`,
  row stride `width * 4` floats, `bytes_per_row = width * 16`.
- D3D12 production and diagnostic kernels use `StructuredBuffer<float4>` /
  `RWStructuredBuffer<float4>` resources. These are buffer resources, not D3D12 textures, so the
  active path has no texture row-padding to reinterpret. If a future texture backend is added, its
  padded `bytesPerRow` must be copied row-by-row and stripped before constructing an `ImageBuffer`.
- The logical GPU format is `RGBA32Float`. The D3D12 buffer resource uses `DXGI_FORMAT_UNKNOWN`
  because typed texture formats are not used on this path.
- CPU RGB input is never passed to a 4-channel GPU buffer by reinterpretation. Upload expands each
  pixel as `[r, g, b, 1.0]`.
- GPU readback drops only alpha and copies `[r, g, b]` back to CPU RGB. Alpha must not be read as a
  color channel.
- UI display upload uses `egui::ColorImage::from_rgb`, so the app hands RGB8 to egui. There is no
  BGRA handoff in the current UI path. If a platform display target later requires BGRA, conversion
  must happen exactly once at that final display boundary.

`SILVERTURN_GPU_PIXEL_DEBUG=1` prints upload/readback/display boundary records with dimensions,
channel count, dtype, value range, stride, `bytes_per_row`, logical texture/buffer format, and
top-left/center/bottom-right RGBA samples. This is intentionally independent of inversion tuning.

The D3D12 and CUDA smoke tests now start with an RGBA32F identity kernel. The sentinel pixels are
red, green, blue, white, and a color-negative-like orange sample (`230,120,80,255`). The identity
stage must pass before the density, render, or display kernels are trusted.

## CLI Surface

The CLI now accepts these GPU-related options:

```powershell
.\target\release\silverturn.exe --list-gpus

.\target\release\silverturn.exe --gpu-identity-self-test

.\target\release\silverturn.exe --gpu-self-test

.\target\release\silverturn.exe --cuda-self-test

.\target\release\silverturn.exe --cuda-full-density-pipeline-test

.\target\release\silverturn.exe --cuda-stress-test `
  --adapter-name NVIDIA `
  --seconds 15 `
  --width 8192 `
  --height 8192 `
  --repeat 1000

.\target\release\silverturn.exe --gpu-adapter-self-test

.\target\release\silverturn.exe --gpu-stress-test `
  --backend d3d12 `
  --adapter-name NVIDIA `
  --seconds 15 `
  --width 8192 `
  --height 8192 `
  --repeat 1000

.\target\release\silverturn.exe --gpu-stress-test `
  --backend d3d12 `
  --adapter-luid 00000000:00000000 `
  --seconds 15

.\target\release\silverturn.exe diagnose-inversion `
  --input input.tif `
  --output diagnostics\case01 `
  --base-area 120,220,400,120 `
  --image-area 300,400,2400,1500 `
  --processing-backend auto `
  --export-backend auto `
  --display-backend auto `
  --gpu-mode auto `
  --compare-cpu-gpu
```

On Windows, `--list-gpus` reports the CPU reference backend plus DXGI/D3D12 adapter candidates and,
when the NVIDIA driver is present, CUDA Driver API candidates. D3D12 candidates include adapter
LUID, `vendor_id`, `device_id`, optional subsystem/revision fields, software-adapter status, and
dedicated VRAM bytes. The LUID is used only for runtime verification; persisted selection is
re-resolved from stable identity fields such as name, vendor/device id, and dedicated VRAM because
Windows may change LUIDs across boots.
`--gpu-identity-self-test` runs the explicit CPU RGB32F -> GPU RGBA32F -> GPU identity kernel ->
CPU RGB32F roundtrip and verifies exact RGB8 equality for red, green, blue, white, and
`230,120,80`.
`--gpu-self-test` compiles and dispatches the current D3D12 Bayer proxy, normalize/base/log, density
mapping, noise, render, and Linear Rec.2020 display-transform HLSL kernels, then compares the
result against the CPU reference path.
`--cuda-self-test` creates a CUDA context through the Driver API, loads embedded PTX, dispatches the
current normalize/base/log, density mapping, noise reduction, and render/sRGB kernels, and compares
the result against the CPU reference path. `--cuda-full-density-pipeline-test` exercises the
cached production chain and must report `cache_used=true`, `smoke_wrapper_used=false`,
`device_resident_chain=true`, zero intermediate readbacks, and a real CUDA event timing.
`--cuda-stress-test` creates a CUDA context on the selected CUDA device, allocates bounded
input/output device buffers, dispatches the identity kernel repeatedly, validates sentinel readback,
and prints `cuMemGetInfo_v2` before/after allocation so RTX dedicated-memory movement is visible.
CUDA stress-test CUDA events are destroyed before the CUDA context is destroyed; this ordering is
required to avoid driver-side unhandled exceptions at process shutdown.
`--gpu-adapter-self-test` creates a production-style D3D12 device on the preferred adapter, reads
`ID3D12Device::GetAdapterLuid()`, resolves that LUID back through DXGI enumeration, and prints both
the selected adapter identity and the actual device adapter identity.
`--gpu-stress-test` creates the D3D12 device on the requested adapter, allocates a bounded
256-512 MB default-heap workload when the local video-memory budget allows it, repeatedly dispatches
the identity compute shader, records GPU timestamp query duration, prints
`QueryVideoMemoryInfo` budget/current usage before/after, and readbacks sentinel pixels for
verification. Use `SILVERTURN_GPU_STRESS_HOLD_MB=512` when a longer-lived VRAM allocation is needed
to make Task Manager's dedicated VRAM graph easier to observe.
`diagnose-inversion --compare-cpu-gpu` writes
`gpu_compare/cpu_D.png`, `gpu_compare/gpu_D.png`, `gpu_compare/diff_D.png`,
`gpu_compare/cpu_P_linear.png`, `gpu_compare/gpu_P_linear.png`,
`gpu_compare/diff_P_linear.png`, `gpu_compare/cpu_P_denoised.png`,
`gpu_compare/gpu_P_denoised.png`, `gpu_compare/diff_P_denoised.png`,
`gpu_compare/cpu_P_gamut_mapped.png`, `gpu_compare/gpu_P_gamut_mapped.png`,
`gpu_compare/diff_P_gamut_mapped.png`, `gpu_compare/cpu_final_srgb.png`,
`gpu_compare/gpu_final_srgb.png`, and `gpu_compare/diff_final_srgb.png` when a D3D12 adapter is
available. `--processing-backend cuda` selects CUDA for the connected RAW Bayer proxy,
region-density production, neutral-density production, and standalone display/output sRGB kernels,
then records a CUDA trace for the latest production dispatch. Decode, statistics, preview
composition, UI texture upload, and encode remain on CPU or the windowing stack. Native adapter
enumeration for macOS is reserved for the Metal phase.

The GUI export-diagnostics action uses the same app-side diagnostic writer and now enables this
CPU/D3D12 comparison by default.

The GUI exposes GPU control in `Edit > Preferences... > GPU`. The right queue panel only shows a
compact GPU status and opens the same preferences window. The GPU tab lists the detected D3D12 and
CUDA candidates, can refresh the device list, and can run the selected backend self-test
asynchronously, so Windows GPU availability can be checked without launching the CLI. In automatic
mode SilverTurn still prefers the safer high-performance D3D12 production path. If the user pins
CUDA, the connected Bayer RAW proxy, region-density, neutral-density, and standalone
display/output sRGB paths route through cached CUDA kernels while source open/unpack, base
estimation, diagnostic `S/T/D` buffers, percentile setup, preview MIP/tile composition, UI texture
upload, and output encoding remain CPU/windowing work.

Diagnostic environment variables:

- `SILVERTURN_GPU_TRACE=1`: print GPU trace records including selected/actual adapter identity,
  requested backend, processing/export/display backend, GPU mode, GPU use flags, pinned D3D12
  identity, upload/default/readback bytes, queue type, dispatch groups, CPU upload/submit/readback
  timings, GPU timestamp when available, and local video-memory budget/current usage.
- `SILVERTURN_GPU_REQUIRE=1`: disable silent CPU fallback for GPU processing paths. Normal app
  mode still keeps CPU fallback for safety, but this diagnostic mode returns an explicit error if
  D3D12 selection, device creation, dispatch, or readback fails.
- `SILVERTURN_GPU_STRESS_HOLD_MB=256`: request a stress-test default-heap hold allocation size.
  The stress test clamps this request to the DXGI local memory budget and aborts before an unsafe
  allocation.

Each D3D12 production dispatch now records both the adapter selected by SilverTurn and the adapter
that `ID3D12Device::GetAdapterLuid()` proves the created device is using. The trace is expected to
show matching LUIDs before the dispatch is accepted. In `SILVERTURN_GPU_REQUIRE=1` mode, adapter
selection failure, device creation failure, selected/actual LUID mismatch, shader/dispatch/readback
failure, disabled GPU processing, or CPU fallback is treated as an error instead of a successful
CPU-rendered result.

The app startup flow configures GPU before accepting imports. It enumerates adapters, caps shared
memory reports to dedicated VRAM for ranking, picks the safest high-performance D3D12 adapter on
Windows, and distributes the same `GpuSelectionConfig` to preview and export workers. Production
cache keys are tied to the D3D12 adapter identity/LUID rather than a loose global index.

For NVIDIA Optimus laptops, the primary guarantee is explicit D3D12 adapter selection:
`D3D12CreateDevice` receives the selected `IDXGIAdapter`, then the created device LUID is checked
against DXGI enumeration. If Windows still routes the process unexpectedly, set Windows
**Settings > System > Display > Graphics > SilverTurn > Options > High performance** for both the UI
and CLI executable.

## Diagnostics JSON

`diagnostics.json` now includes:

- `gpu`: selected backend, requested mode, fallback reason, estimated memory, tile size, tile halo
- `performance`: stage timings such as load, normalize, base estimation, density log, mapping,
  noise reduction, render, encode, and total
- `cpu_gpu_compare`: actual CPU/D3D12
  `D_normalize_base_log_P_linear_noise_render_single_dispatch_chain` error metrics when
  `--compare-cpu-gpu` can run, or an explicit skipped reason when it cannot

## Next Phases

0. CUDA production proof slice 1:
   - completed: CUDA adapter identity records name, ordinal, UUID when available, Windows LUID when available, and total memory
   - completed: CUDA trace records memory before/after via `cuMemGetInfo_v2`
   - completed: `--cuda-pipeline-self-test` reports real CUDA event timing as `real_cuda_gpu_ms`
   - completed: CUDA trace separates `gpu_timestamp_ms` from CUDA event timing instead of storing CPU elapsed time as a fake GPU timestamp
   - completed: trace flags identify smoke-wrapper use versus future cached/device-resident CUDA paths
1. CUDA production cache slice 2:
   - completed: thread-local `CudaPipelineCache` owns the CUDA context, PTX modules, function handles, and grow-only device buffers
   - completed: CUDA production density tail runs density mapping -> noise reduction -> render in a single device-resident chain
   - completed: CUDA production full-density path runs normalize/base/log -> density mapping -> noise reduction -> render in a single device-resident chain
   - completed: standard CUDA production path now reports HtoD once, intermediate_readback_count=0, real CUDA event timing, and smoke_wrapper_used=false
   - completed: `--cuda-full-density-pipeline-test` exercises the cached four-kernel chain
   - completed: CUDA render parameter parity and radius 4/5 policy are now covered by later slices
   - not completed: durable UUID/LUID CUDA pinning
2. CUDA correctness guard slice 3:
   - completed: CUDA production rejected unsupported render settings while the PTX render path was incomplete
   - superseded: Slice 4 now implements render parameter parity, so the temporary render-setting guard was removed
   - superseded: Slice 6 now supports denoise radius 0..=5, so radius 5 no longer forces fallback
   - completed: tests cover render parameter effects and radius policy
3. CUDA Slice 2:
   - completed: context/module scaffold, embedded PTX normalize/base/log kernel, CPU/CUDA smoke comparison
4. CUDA Slice 3:
   - completed: density mapping and neutral render/sRGB CUDA kernels, CPU/CUDA smoke comparison
   - keep CPU exact percentile setup authoritative
5. CUDA Slice 4:
   - completed: CUDA noise reduction kernel and full staged CUDA self-test chain
   - connect opt-in CUDA preview/export only after CPU/CUDA comparison is reliable
6. Windows D3D12 cleanup:
   - completed: app/UI default pins preferred D3D12 adapter by index/name
   - completed: production hook reuses CPU density preparation and avoids the full D3D12
     normalize/base/log readback path
   - completed: production hook reads back only `P_gamut_mapped` and `final_srgb` instead of all
     intermediate GPU buffers
   - completed: production hook reuses a thread-local D3D12 device, root signature, pipeline
     states, command queue, command allocator/list, fence, and grow-only buffers across repeated
     preview/export invocations on the same worker thread
   - completed: production hook can run normalize/base/log and the render tail as one cached D3D12
     chain without reading back intermediate `D`, `P_linear`, or `P_denoised`
   - completed: display/output sRGB transform uses the cached D3D12 production context for preview
     MIPs and Display sRGB export output
   - completed: display/output sRGB transform matches CPU Linear Rec.2020 -> linear sRGB primary
     conversion before sRGB encoding
   - completed: Bayer RAW preview proxy generation can use the cached D3D12 production context and
     avoids LibRaw cooked-RGB demosaic for normal preview sizes
   - completed: UI first-load scheduling requests the main preview before neighboring thumbnail
     prefetch so proxy warmup cannot hide the first preview behind background work
   - reduce the remaining CPU diagnostic `S/T` work when diagnostics are not requested
   - next: move RAW decode/proxy/export scheduling and film-base/percentile statistics toward
     parallel or GPU-assisted execution
7. macOS Metal MVP:
   - Metal device selection
   - matching Metal kernels
   - CPU/Metal diff diagnostics
8. GPU ROI statistics:
   - histogram/reduction kernels
   - exact CPU percentile comparison
