# SilverTurn

Film negative → positive conversion engine.
Standalone desktop/CLI application for high-speed, high-quality inversion of scanned film negatives.

## Status

**Pre-alpha** — Engine under development.

## Features

- Automatic exposure correction (robust statistics)
- Film base / orange mask estimation and removal
- RAW input support through LibRaw-backed decoding (`.dng`, `.rw2`, `.fff`, and related camera RAW formats) in raw-enabled builds
- TIFF / JPEG / PNG input support
- TIFF / JPEG / PNG export
- Selectable export resolution: `low` keeps the current decoded output size, `medium` uses half dimensions, `high` targets roughly half the original pixel count, and `original` keeps the full decoded source size
- Dust detection tool integration (adapter layer)
- Native UI with a timed `silverturn` startup splash that probes GPU/driver memory before enabling processing, backend-authoritative proxy preview rendering, selectable in-memory proxy resolution (`Auto`, `No proxy (original RAW)`, `540p`, `720p`, `1080p`, `1440p`), whole-folder proxy warmup for watched folder jobs, a larger edited-only preview, cursor-centered smooth mouse-wheel zoom plus up/down arrow-key zoom, horizontally wheel-scrollable preview lists with click-to-jump and left/right arrow navigation, a darker desktop-editor-style workspace with textured chrome, floating preview presentation, and right-side inspector panels, bottom-left toast notifications for proxy generation / auto crop / export activity, a separately selectable persistent watch folder that watches child folders only, a watched-folder inbox that auto-opens the oldest pending folder job, queued exports with current/next job visibility, `_baked` export naming for watched-folder jobs and single-image edits, persisted UI language and dark/light theme settings, horizontal flip, backend-owned WB eyedropper sampling from the original source path, backend-driven auto crop for shared four-side trim across the loaded set with an inline yellow crop overlay, a separate manual crop entry point, crop-first neutral negative inversion, region-based density color inversion using a user-marked image rectangle plus a one-click unexposed film-base eyedropper, lightweight color-noise reduction before final tone/saturation, expanded density diagnostics, grouped slider undo, broader `Ctrl+Z` undo, and batch export
- After the operator explicitly renders/inverts one image, the UI marks the loaded set as processed, refreshes the remaining processed thumbnails sequentially, and automatically reapplies subsequent slider/setting changes to the current image before refreshing the loaded set again
- Source previews reuse the same GPU-capable RAW proxy decode path and cache identity as processed previews when the source revision, preview spec, and decoder mode are unchanged
- The preview canvas keeps a stable logical image size while thumbnail/proxy/full-quality textures swap in, so zoom/pan no longer jumps as sharper proxies arrive; fit-relative zoom is clamped to 10% through 5000%
- Superseded processed-set refreshes are cancelled/ignored so rapid setting changes do not leave stale background thumbnail work fighting the current recipe

## Quick Start

```bash
# Build (requires Rust toolchain)
cargo build --release

# Run desktop UI
silverturn-ui

# Run CLI
silverturn --input ./scans --output ./positives --jobs 8

# Export at the full decoded source size. Use low / medium / high / original.
silverturn --input ./scans --output ./positives --export-resolution original

# Also emit dust mask TIFF, XMP, and JSON sidecar files per image
silverturn --input ./scans --output ./positives --jobs 8 --dust-mask

# List processing devices. Windows builds report DXGI/D3D12 adapter candidates.
silverturn --list-gpus

# Run the current Windows D3D12 compute smoke test against the CPU reference path.
silverturn --gpu-self-test

# Run the current Windows CUDA normalize/base/log smoke test against the CPU reference path.
silverturn --cuda-self-test
```

### Windows RAW Build

`rsraw-sys` in this repository does not build on the MSVC Rust target.  
For RAW-enabled Windows builds, use the GNU Rust toolchain and build from an ASCII-only temporary
source copy. The supported helper script mirrors the repository outside the OneDrive/non-ASCII path,
uses an ASCII Cargo target directory, and copies the resulting executable back to the requested output
folder.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup target add x86_64-pc-windows-gnu
pwsh -File scripts/build_raw_windows_gnu.ps1 -Package CliAndUi -Feature raw -Release
```

The script writes `silverturn-raw-current.exe` and/or `silverturn-ui-raw-current.exe` to the chosen
output directory. Use `-Package Cli`, `-Package Ui`, `-Package CliAndUi`, or `-Package Tauri`. Use
`-Feature raw` by default; `-Feature libraw_vendor` is available for comparison but should be treated
as experimental on Windows.

## Supported Inputs

- TIFF: `.tif`, `.tiff`
- Raster: `.jpg`, `.jpeg`, `.png`
- RAW in raw-enabled builds: `.dng`, `.rw2`, `.fff`, `.arw`, `.cr2`, `.cr3`, `.nef`, `.raf`, `.orf`, `.pef`

The desktop UI can open a single image or a whole folder, keep the interface responsive while the backend handles inspect/decode/proxy generation, choose an edit proxy resolution from `Edit -> Proxy Resolution` including a memory-heavy `No proxy (original RAW)` mode, choose final export size from `Edit -> Export Resolution`, warm the full loaded set of watched-folder proxies into backend memory, use lighter cooked-RGB proxy previews during editing, show a large edited preview without a side-by-side source pane, zoom that preview smoothly around the current mouse cursor with the mouse wheel or by using the up/down arrow keys from 10% through 5000% relative to fit view, keep the apparent image size stable while thumbnail/proxy/full-quality textures replace each other, scroll the preview list horizontally with the mouse wheel without triggering image loads, remember a watch folder separately from Open Folder across restarts, ignore standalone files that land directly in that watch root, list child folders under that watch root as folder jobs, auto-open the oldest pending watched folder once both the watch folder and output folder are set, let operators switch to another watched folder manually, switch the interface language between English and Japanese, toggle between dark and light themes, surface backend work as bottom-left toast notifications, sample white balance through the backend from the original source path, flip the result horizontally, run a backend-owned auto crop pass that finds a stronger shared four-side trim across the loaded images, adjust that trim directly on the current preview with a zoom-synced yellow four-edge crop overlay, start the same crop UI from a separate manual crop button, mark the photographed-image rectangle and sample the unexposed film-base area with one preview click for backend density color inversion, apply shared lightweight film-noise reduction presets (`off`, `chroma_light`, `standard`, `strong`) after `P_linear` and before final render, inspect density input/black-level/T/D diagnostics, undo a whole slider drag as one action with `Ctrl+Z`, choose an output folder, queue multiple exports with a visible current/next job list, and export the current image or the full loaded set as TIFF / PNG / JPEG. After the first explicit processed render, the loaded set is refreshed sequentially with the same recipe, and later edit-control changes auto-render the current image and refresh the set. Watched-folder jobs export into `<folder>_baked/` while preserving source stems inside that output folder, and standalone image edits export as `<stem>_baked.<ext>`.

## Milestone 1 RAW Backend

Milestone 1 focuses on import and proxy generation:

- `SourceAsset`, `RawMeta`, `EditRecipe`, and `CacheKey` now participate in backend-owned ingestion and proxy cache identity
- RAW / DNG import inspects metadata before preview work starts
- RAW preview now prefers LibRaw cooked RGB proxy decode so preview and export stay closer on sharp highlights and film edges
- Source previews and processed previews share the same backend proxy cache and can both use the D3D12 Bayer proxy generator when GPU processing is enabled
- X-Trans, monochrome, Foveon / unknown layouts, or RAW files without a usable mosaic buffer fall back to LibRaw cooked RGB proxy decode
- Bayer camera matrices now fold the second green row before preview color conversion, which avoids green / magenta casts on cameras that expose four-channel color metadata
- LibRaw cooked RGB fallback is now treated as already white-balanced / color-converted linear RGB and is converted into the working space without reapplying capture white balance or camera matrix stages
- Windows RAW open now prefers LibRaw's Unicode filename API before falling back to narrow paths, which improves `.fff` / `.rw2` loads from non-ASCII folders
- progress, cancellation, and file-context errors are surfaced through the backend event stream

## GPU Backend Phase 1

SilverTurn now has a GPU backend selection layer, timing diagnostics, Windows DXGI/D3D12 adapter
enumeration, CUDA Driver API device enumeration, a D3D12 full density-pipeline smoke path, and a
diagnostic CPU/GPU comparison path for the real
`D -> P_linear -> P_denoised -> P_gamut_mapped -> final_srgb` chain. The diagnostic chain runs
density mapping, noise reduction, and render in one D3D12 command list, then reads back the
comparison images.
Production preview and export use the D3D12 production hook when the D3D12 backend is selected;
the default neutral-density crop-and-invert workflow now dispatches its full-image per-pixel
normalization/gain/tone pass on D3D12 after CPU-owned parameter estimation. Source decode, base
estimation, diagnostic `S/T` buffers, and percentile setup remain CPU-owned.
At UI startup, SilverTurn probes DXGI video-memory budget and current usage, caps shared-memory
reports to dedicated VRAM for safety, and automatically selects the D3D12 adapter with the most
usable free dedicated GPU memory.
CUDA now has a first smoke kernel for `input + black + base -> D = -log10(T)`. The full CUDA
preview/export path is not enabled yet; non-smoke CUDA processing still falls back to the CPU
reference path until density mapping, noise reduction, and render kernels are added.

Accepted diagnostic options include:

- `--gpu-mode auto|off|custom`
- `--processing-backend auto|cpu|d3d12|cuda|metal`
- `--export-backend auto|cpu|d3d12|cuda|metal`
- `--display-backend auto|cpu|d3d12|cuda|metal`
- `--compare-cpu-gpu`
- `--tile-size auto|1024|2048|4096`
- `--tile-halo auto|N`

In this phase, `auto` prefers a discrete D3D12 adapter on Windows when available. Explicit `d3d12`
enables the experimental production hook for
`input + black + base -> D -> P_linear -> P_denoised -> P_gamut_mapped -> final_srgb` and the
neutral-density crop-and-invert production kernel; RAW/decode, base estimation, diagnostic `S/T`
buffers, and percentile setup remain CPU-owned. Explicit `cuda`
selects a CUDA device from `nvcuda.dll` when the NVIDIA driver exposes one, then reports a clear CPU
fallback reason for production work because the full CUDA chain is not wired into preview/export yet. Use
`--cuda-self-test` to run the current CUDA normalize/base/log, density mapping, noise reduction, and
neutral render/sRGB kernels against the CPU reference. Use
`--gpu-self-test` on Windows to verify that the selected D3D12 adapter can compile and dispatch the current
normalize/base/log, density mapping, noise, and render shaders. Use
`diagnose-inversion --compare-cpu-gpu` to write
`gpu_compare/cpu_D.png`, `gpu_compare/gpu_D.png`, `gpu_compare/diff_D.png`,
`gpu_compare/cpu_P_linear.png`, `gpu_compare/gpu_P_linear.png`,
`gpu_compare/diff_P_linear.png`, `gpu_compare/cpu_P_denoised.png`,
`gpu_compare/gpu_P_denoised.png`, `gpu_compare/diff_P_denoised.png`,
`gpu_compare/cpu_P_gamut_mapped.png`, `gpu_compare/gpu_P_gamut_mapped.png`,
`gpu_compare/diff_P_gamut_mapped.png`, `gpu_compare/cpu_final_srgb.png`,
`gpu_compare/gpu_final_srgb.png`, `gpu_compare/diff_final_srgb.png`, and numeric
`cpu_gpu_compare` error metrics for the real diagnostic image. See
[docs/gpu_pipeline.md](docs/gpu_pipeline.md).

The GUI "export inversion diagnostics" action also enables the same CPU/D3D12 comparison when a
D3D12 adapter is available, writing the `gpu_compare` folder alongside the normal diagnostic
images.
The GUI also exposes a lightweight GPU diagnostics panel in the right-side queue area and under
`Edit > Preferences > GPU`. Use **Refresh GPU List** to confirm the selected Windows D3D12 adapter
and **Run D3D12 Self-Test** to run the same compute smoke test without leaving the app. The same
menu has **Use GPU for negative inversion preview/export**. With D3D12 selected, normal
neutral-density inversion and region-density inversion both use D3D12 production kernels for the
full-image per-pixel work while leaving source decode, base estimation, diagnostic `S/T` buffers,
percentile setup, UI texture upload, and file encoding on CPU.

A true 4-plane sensor proxy is not used yet because the current preview/statistics/texture path is RGB-only. The M1 proxy path therefore keeps the existing RGB buffer contract and uses the closest faithful alternative for Bayer sensors.

## Milestone 2 Interactive Preview Backend

Milestone 2 moves interactive color/edit processing deeper into the backend:

- `RollProfile` and `EditRecipe` now feed a staged preview replay path instead of a single monolithic preview convert
- the backend owns render DAG stages for capture white balance, camera transform, working-space normalization, roll normalization, inversion, tone mapping, editing, geometry, statistics, MIP generation, and tile composition
- preview rendering now uses fixed-size tiles plus MIP levels with stage-level invalidation
- tile scheduling prefers visible tiles first, then neighboring tiles, then prefetch work
- geometry-only changes reuse upstream color stages, while tone changes reuse inversion and earlier stages
- the current UI still receives a stitched preview image, but tile requests now cross the backend boundary explicitly

Current limitations:

- the UI currently sends a full-frame tile request by default, so visible-tile selection is backend-ready rather than fully viewport-driven
- difficult Hasselblad `.fff` variants still depend on the LibRaw 0.21.3 decoder bundled through `rsraw-sys`
- camera-matrix handling still follows the current extracted-matrix/fallback path and does not yet cover every vendor-specific RAW edge case

## Milestone 3 Full-Resolution Export Replay

Milestone 3 moves export onto the same backend-owned render path:

- export always reopens the original source and replays `EditRecipe` at full resolution
- preview proxy images are never used as export inputs
- RAW export decode can request higher-quality LibRaw settings than the preview path
- export resolution is explicit per export:
  - low: current decoded output size
  - medium: half dimensions
  - high: about half the original pixel count
  - original: full decoded source size
- output transform is explicit per export:
  - display-referred sRGB
  - linear Rec.2020
- color metadata is currently emitted as a deterministic JSON sidecar alongside the written file
- export queue cancellation is cooperative and export order is deterministic across identical input sets

Current limitations:

- embedded ICC payloads are not written yet; the current export path records profile labeling in sidecar metadata
- difficult DNG / FFF vendor quirks still depend on LibRaw support and fallback behavior
- preview/export color stays aligned through shared math, but proxy downscaling remains a spatial approximation

## Dust Mask Export

When `--dust-mask` is enabled, SilverTurn writes a white-on-black mask TIFF, a custom XMP sidecar embedding that mask as base64 PNG, and a JSON report for each processed image. The current XMP output is host-neutral; it does not claim native Lightroom / Camera Raw local-mask compatibility yet.

See [docs/dust_masking_v1.md](docs/dust_masking_v1.md) for details.

## Project Structure

```
silverturn-core/   — image pipeline library (Rust)
silverturn-cli/    — CLI frontend
silverturn-ui/     — native GUI frontend
docs/              — specifications, architecture, benchmarks
tests/             — integration tests + golden image tests
bench/             — performance benchmarks
```

## License

Proprietary — All Rights Reserved. See [LICENSE](LICENSE).

Third-party dependency licenses are tracked in `THIRD_PARTY_NOTICES.md` (created when dependencies are added).

