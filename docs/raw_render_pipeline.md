# RAW Import / Preview Pipeline (Milestone 1-2)

## Goal

Milestone 1-3 adds a backend-owned source ingestion path for RAW / DNG import, metadata extraction, normalized proxy generation, stage-cached interactive preview replay, tile/MIP-based display composition, and full-resolution export replay from the original source.

The UI may:

- choose files or folders
- request a proxy render
- request backend auto-crop analysis for the loaded set
- show progress, cancellation, errors, and confirmation UI
- upload the returned preview image as a texture

The backend owns:

- source inspection
- RAW metadata extraction
- linearization-ready sensor normalization
- proxy generation
- proxy cache identity and invalidation
- render DAG stage execution
- fixed-size preview tiles and MIP levels
- histogram/statistics generation
- full-resolution export replay
- output transform selection and export color metadata emission

## Source Types

- TIFF / JPEG / PNG:
  - inspect dimensions
  - decode to linear working RGB
  - downscale to proxy as needed
- RAW in `raw` builds:
  - `.arw`, `.cr3`, `.cr2`, `.nef`, `.raf`, `.orf`, `.dng`, plus `.rw2`, `.fff`, `.pef`
  - inspect `.fff` with the FFF-specific path first; TIFF/3F-like FFF files enumerate IFDs and select the largest supported body image instead of treating the file as a Bayer RAW
  - for Hasselblad camera FFF or non-TIFF-like FFF, fall back to the LibRaw camera RAW path and log that path explicitly
  - inspect other RAW files with LibRaw and extract `RawMeta`
  - attempt Bayer sensor proxy generation for true Bayer RAW
  - fall back to LibRaw cooked RGB proxy for unsupported layouts
  - prefer LibRaw's Unicode file-open path on Windows before narrow-path fallback

## RAW Build Artifact

Windows RAW test artifacts must be built with the GNU toolchain from an ASCII-only source copy. Use
the helper script so the source copy, Cargo target directory, and output names stay consistent:

```powershell
pwsh -File scripts/build_raw_windows_gnu.ps1 -Package CliAndUi -Feature raw -Release
```

Default MSVC/default-feature release builds are not RAW-capable and should not be copied to
`silverturn-ui-raw-remake.exe` or `silverturn-raw-remake.exe`. The `libraw_vendor` feature is kept as
an explicit comparison option, but the default Windows RAW build path uses `raw` unless a slice is
specifically investigating vendored LibRaw behavior.

## Source / Processed Image Split

The load path and the processing path are deliberately separate:

- `sourceImage`: decoded source data. It is never inverted, tone-corrected, LUT-adjusted, or overwritten by processing output.
- `sourcePreview`: display-sized preview from `sourceImage`. Only resize and display color conversion are allowed.
- `processedImage`: generated only after an explicit user processing request.
- `processedPreview`: display-sized preview from `processedImage`.

Backend command split:

- `OpenSourcePreview` inspects and decodes a source preview. It must not call the render DAG inversion/tone stages and it does not run GPU inversion/color-processing work. It may still use the selected GPU for RAW proxy generation, because that is part of the shared source decode/proxy contract rather than negative conversion.
- The UI shows a timed `silverturn` startup splash while the app enumerates D3D12/CUDA devices,
  reads the DXGI video-memory budget, caps shared-memory reports to dedicated VRAM, and configures
  the backend to the safest high-memory D3D12 adapter before opening launch/watch-folder inputs.
- `OpenAsset` / `RenderPreview` are processed-preview commands. They may run inversion, edits, and GPU processing because they are dispatched only from explicit processing UI actions or from a user-enabled auto-refresh edit session.
- `PrefetchNeighbors` now uses source-preview rendering for every queued file, so folder navigation can reuse already decoded source thumbnails without creating processed images.
- `PrefetchProcessed` is enabled only after an explicit processed render. It refreshes the loaded set sequentially with the current `RollProfile` / `EditRecipe` and emits processed thumbnails; it is not scheduled by source load or selection alone.
- Processed refresh also emits display-sized processed previews. The UI keeps those previews in memory per path, so moving away from and back to an already processed image restores the processed proxy immediately instead of rerunning inversion. Paths already present in this processed-preview cache are skipped by later processed refresh queues.

Once the operator presses the inversion button, the UI marks the loaded session as processing and
queues the whole loaded set sequentially. Later edit-control changes rerender only the selected
image. The loaded set is refreshed again only when the operator presses the explicit Apply Current
Edit to All action.

Required event ordering:

1. `importQueued`
2. `metadataLoaded`
3. `sourceDecodeStarted`
4. `sourceDecodeFinished`
5. `sourcePreviewCreated`
6. `sourceDisplayed`
7. `processRequested`
8. `processStarted`
9. `processFinished`
10. `processedDisplayed`

`processStarted` must not appear before `sourceDisplayed`, and it must not appear without a preceding `processRequested`.

## UI State Barriers

Import is a barriered source operation:

1. create an import session
2. enumerate all supported files in deterministic order
3. inspect metadata
4. create source-preview tasks for every loaded file
5. finish all source-preview tasks
6. enter `SourceReady`

Source preview generation may resize and apply the display transform, but it must not run film-base
removal, inversion, tone/LUT correction, or edit recipes. A selection change restores a cached
source or processed preview; it does not imply a render request by itself.

Processing is a separate barriered operation:

1. require an image region and a film-base ROI or manual base RGB
2. receive an explicit process request from the inversion button
3. enter `ProcessingLoadedSet`
4. process every loaded file sequentially
5. write per-path processed previews into the UI memory cache
6. enter `ProcessedReady`

The edit model is per image. The current slider draft is copied to other images only by the Apply
Current Edit to All button, which enters `ApplyingCurrentEditToAll` and rebuilds the processed
preview cache sequentially.

## Current Processed Pipeline Order

1. `inspect_source(path)`
2. classify format
3. build `SourceAsset`
4. if RAW, extract `RawMeta`
5. proxy request enters backend worker
6. decode source for proxy:
   - raster/TIFF: decode linear RGB then downscale
   - Bayer RAW: for normal proxy sizes, unpack the RAW mosaic and build a 0.5x RGB sensor proxy directly. D3D12-enabled builds run this proxy generation on the selected GPU; CPU uses the same 2x2 sensor-proxy math as fallback.
   - unsupported RAW layouts, missing mosaic buffers, or `No proxy (original RAW)`: fall back to LibRaw cooked RGB half-size/decode path
   - Bayer color-matrix extraction folds the second green row into the preview/export RGB path when LibRaw exposes four-channel CFA metadata
  - the current UI requests a selectable edit proxy budget (`Auto`, `No proxy (original RAW)`, `540p`, `720p`, `1080p`, or `1440p`) to balance navigation latency and preview detail
  - `No proxy (original RAW)` skips the spatial proxy limit for editing; cache entries are capped much more tightly because full-resolution RAW-derived buffers are memory-heavy
7. cache proxy by `(source_revision, preview_spec, decoder_mode)`. Source previews and processed previews use this same key, so selecting a photo or switching from source view to processed view does not rebuild the proxy when the source revision and proxy settings are unchanged.
8. source preview display transform uses the selected D3D12 display path when enabled, without
   running inversion or edit stages
9. replay backend render DAG on the proxy image:
   - capture white balance
   - camera transform
   - working-space normalization
   - roll normalization
   - inversion
   - baseline auto exposure
   - immutable `EditRecipe` tone stage
   - immutable `EditRecipe` geometry stage
10. cache stage outputs by `CacheKey`
10. build display MIP levels
11. schedule preview tiles in this order:
   - visible
   - neighbors
   - prefetch
12. return preview image, statistics, progress, or error to the UI
13. optional auto-crop analysis:
   - render preview-sized display images in the backend
   - detect shared left/top/right/bottom rebate trim across the loaded set with stronger edge/detail sensitivity, including a more aggressive horizontal-row pass for top/bottom rebate
   - return the proposed normalized trim rectangle to the UI without rendering a separate confirmation preview
   - allow the UI to adjust the rectangle directly on the current preview with a zoom-synced yellow crop overlay before applying it non-destructively
   - return a normalized `crop_rect` for the UI to apply non-destructively after confirmation
14. when export is requested, reopen `SourceAsset.path`
15. decode full-resolution source with export decode settings:
   - RAW export prefers higher-quality LibRaw demosaic (`user_qual=11`) when enabled
   - preview proxy shortcuts are not reused for export
16. replay the same backend color/edit stages on the full-resolution image
17. convert working Linear Rec.2020 to linear sRGB before the display/output sRGB transfer curve
18. apply output transform
19. resize according to `ExportResolution`:
   - `Low`: keep the decoded output size from the export decode path
   - `Medium`: half dimensions, about one quarter of the pixels
   - `High`: `1 / sqrt(2)` linear scale, about half of the pixels
   - `Original`: keep the full decoded source dimensions
20. write deterministic color metadata sidecar when requested, including the selected export resolution

## Preview Display Stability

The UI treats decoded textures and preview layout as separate concepts:

- the backend texture may be a tiny embedded thumbnail, a low-resolution source proxy, or a sharper processed preview
- the on-screen layout uses a stable logical image size derived from the loaded image, capped for practical UI dimensions
- zoom and pan operate against that logical size, not the transient texture dimensions
- replacing a thumbnail with a proxy or full-quality preview must not change the apparent image size or reset the current view
- fit-relative zoom is clamped from `0.1x` to `50.0x`, exposed to the operator as 10% through 5000%

This keeps low-resolution placeholders useful without making the image visibly shrink or grow as
background decode work finishes.

## FFF Handling

FFF is not assumed to be the same kind of source as RW2:

- TIFF/3F-like FFF:
  - identify by TIFF/BigTIFF header, not by extension alone
  - enumerate IFDs
  - select the largest supported RGB/RGBA/Gray/GrayA body image
  - preserve 16-bit body images as 16-bit-derived `ImageBuffer` data
  - handle chunky RGB through normal TIFF decode and planar RGB by reading each strip band and reconstructing interleaved RGB explicitly
  - ignore alpha/extra samples for processing input; alpha is not treated as a color channel
  - log byte order, IFD count, selected image index/reason, bits per sample, sample format, photometric interpretation, planar configuration, compression, orientation, ICC presence, extra samples, channel ranges, and top-left/center/bottom-right RGBA samples
- Hasselblad camera FFF / unknown non-TIFF-like FFF:
  - fall back to LibRaw
  - log LibRaw version, make/model, raw/visible size, filters/color pattern, black/white levels, WB multipliers, camera matrix, ICC presence, and postprocess parameters
- unsupported FFF:
  - fail explicitly instead of treating a thumbnail or embedded preview as a successful body decode
  - report the decoder path in logs so a bad decode can be distinguished from a processing/color issue

## RAW Normalization in Milestone 1

For current Bayer RAW preview proxies, the backend avoids LibRaw cooked RGB demosaic for interactive
preview sizes and keeps the color path aligned with export by tagging the proxy decoder mode:

1. packed RAW unpack through LibRaw
2. D3D12 or CPU 2x2 Bayer sensor proxy generation to normalized linear RGB
3. downstream render stages apply capture WB and camera matrix because the proxy is tagged as a raw sensor proxy
4. unsupported layouts fall back to LibRaw demosaic / cooked RGB decode and are tagged as LibRaw processed RGB

This keeps the frontend out of RAW-specific logic while moving the expensive preview demosaic path
out of the common Bayer case. A cooked RGB fallback remains for RAW variants where LibRaw does not
expose the mosaic cleanly.

The fast Bayer proxy is intentionally closer to physical sensor-linear negative data than LibRaw's
cooked preview RGB, but it must not change RGB component order or alpha semantics. Before tuning
inversion or color-correction parameters for a RAW preview color cast, run the GPU identity tests
and pixel-boundary logs described in `gpu_pipeline.md`. If CPU RGB and GPU identity output match
but a pre-inversion Bayer proxy still differs from the CPU preview, the next suspect is RAW mosaic
CFA interpretation, black/white normalization, capture WB, or camera-space transform rather than
RGBA/BGRA transport.

## Film-Base WB Sampling

The density panel's WB picker is a film-base sampler, not a global edit WB eyedropper. The sampled
unexposed film-base RGB is stored in `RollProfile` and used by the negative inversion model. It
must not also add a Temp/Tint edit delta, because that double-corrects the same base measurement and
can push color negatives toward blue/cyan after inversion. The computed delta remains useful for
diagnostics, but the edit controls stay unchanged unless a future dedicated edit-WB tool is added.

The display/output path must not apply the sRGB transfer curve directly to Linear Rec.2020 working
values. CPU fallback and the D3D12 display shader now both run the same Linear Rec.2020 -> linear
sRGB primary conversion before sRGB encoding. Neutral negative conversion also preserves the input
working color-space tag instead of relabeling the result as generic linear RGB, so the display stage
can make the same conversion for CPU and GPU output.

## Why 4-Plane Sensor Proxy Is Not Used Yet

The current stack uses a 3-channel `ImageBuffer` end to end:

- preview renderer expects RGB buffers
- histogram/statistics code expects RGB buffers
- texture upload path expects RGB buffers
- existing conversion stages operate on RGB images

Because of that, a true 0.5x 4-plane proxy would force a broader buffer/model refactor in milestone 1.  
The current least invasive faithful alternative is:

- use D3D12/CPU 0.5x Bayer sensor proxy for normal preview sizes
- use LibRaw cooked RGB proxy decode for unsupported layouts and original-resolution RAW preview
- keep the backend authoritative
- preserve cancellation/progress/cache behavior

This keeps the import/proxy milestone small while avoiding a temporary UI-owned decode path.

## Supported / Unsupported Proxy Cases

### Current preview path

- Bayer RAW
- X-Trans
- monochrome RAW
- Foveon / unknown sensor layouts
- RAW files where LibRaw does not expose the mosaic buffer or active area cleanly

Current behavior:

- Bayer RAW normal proxy: unpack through LibRaw, generate 0.5x sensor RGB proxy via D3D12 when enabled or CPU fallback, then apply capture WB / camera transform in the render DAG
- unsupported/original RAW proxy: decode through LibRaw cooked RGB
- cooked fallback prefers half-size output when it fits the requested proxy budget
- cooked fallback treats the result as already white-balanced / color-converted linear RGB and moves it once into the working space
- preserve downstream RGB preview behavior instead of failing the load

## Render DAG and Invalidation

- upstream preview stages:
  - `CaptureWhiteBalanced`
  - `CameraTransformed`
  - `WorkingSpace`
  - `RollNormalized`
  - `Inverted`
  - `ToneMapped`
  - `Edited`
  - `Geometry`
- preview-only stages:
  - `DisplayMip`
  - `DisplayTile`
- statistics stage:
  - `Statistics`

Invalidation rules in M2:

- source revision changed:
  - drop metadata, proxy, stage, statistics, and tile cache entries
- proxy setting changed:
  - UI/backend clear all render caches, cancel stale processed prefetch work, rebuild source proxies
    at the new size, and rebuild processed proxies only for an already processed session using the
    existing per-image recipes
- roll profile capture white balance changed:
  - invalidate color-dependent downstream stages
- roll normalization parameters changed:
  - invalidate `RollNormalized` and downstream stages
- exposure / temp / tint / contrast changed:
  - invalidate `Edited` and downstream stages
- flip / crop / rotate changed:
  - invalidate `Geometry` and downstream stages
- display transform / preview sizing changed:
  - invalidate `DisplayMip` / `DisplayTile` only

Export replay uses the same backend-owned color and edit stages, but it never reads from the proxy cache. The authoritative export path is:

- `inspect_source()`
- `decode_export_source()`
- capture white balance
- camera transform
- working-space normalization
- roll normalization
- inversion
- baseline auto exposure
- `EditRecipe`
- output transform
- explicit export-resolution resize

When D3D12 processing is enabled, the default neutral-density crop-and-invert path runs its
per-pixel density normalization, neutral gain, and tone stage in the cached D3D12 production
kernel. CPU remains responsible for source decode, parameter estimation, metadata/statistics,
preview tiling, and file encoding.
- encode

## Neutral Density Inversion Prototype

The core crate now contains `color::neutral_negative`, an explainable density-based conversion
model ported from the Python validation harness. It is wired into the backend render/export path
when `RollProfile.stock_model` is set to `neutral_density_v0_1`. `RollProfile::neutral_density_default()`
is the shared application profile for the crop-and-invert path and the `silverturn` CLI export
path. The UI can also send `passthrough_no_inversion_v0_1` so newly loaded watch-folder jobs can
be inspected and cropped before color inversion. Both modes still route through the backend.

Current prototype order:

1. treat source RGB as linear transmission
2. estimate film base from manual RGB, manual ROI, or bright-pixel RGB-ratio clustering
3. fall back to the global top-luminance mean when the cluster is too small or abnormal
4. compute film-base-relative optical density with `D = -log10(clamp(I / B, eps, 1.0))`
5. normalize per-channel density ranges with robust percentiles
6. apply bounded midtone-neutral gains from low-chroma midtone candidates
7. apply a conservative neutral tone curve with a soft shoulder
8. neutralize only high-luminance, low-chroma output whites so rebate/film-edge whites do not keep a pink or green residual cast

The automatic film-base estimator first samples the bright/thin luminance tail from a bounded
representative set (currently capped at 250k pixels for full-resolution replay), widens the
candidate set when highlights would otherwise dominate, clusters normalized RGB ratios with a
small deterministic k-means, and selects the lowest-variance cluster that still looks like a
negative film base (`R >= G >= B` with non-zero blue absorption). It reports base RGB, RG/BG
ratios, base luminance, and `mask_strength = 1 - B/B_R`.

### Region-Based Density Color Negative Inversion

`region_color_negative_v0_1` is a second backend-owned inversion mode for RAW camera scans where
the operator explicitly marks or samples:

- the photographed image region
- the unexposed film-base point on a rebate / film edge

The UI stores the image rectangle and a small source-space rectangle centered on the film-base
eyedropper click in `RollProfile`. The render engine then replays the conversion from the decoded
source image; it does not reuse a processed preview as input. The current implementation uses the
v2 film-density model rather than the older linear `rgb / base -> 1 - x` approach:

1. treat the current backend working buffer as RAW-derived linear RGB after upstream black subtraction and white normalization
2. estimate sampled `base_rgb` from the clicked unexposed film-base region using finite, positive, mostly unsaturated pixels
3. subtract the current black level, currently `[0, 0, 0]` because the render pipeline has already normalized the buffer
4. compute transmittance `T = signal_rgb / base_rgb` without clipping values above `1.0`
5. compute optical density with `D = -log10(max(T, eps))`; negative densities from `T > 1` are preserved until final mapping
6. apply user-adjustable per-channel density gains, defaulting to identity
7. compute black/white density points from the photographed image region per RGB density channel
8. map density to positive RGB with `(D_c - density_black_c) / (density_white_c - density_black_c)`
9. apply continuous output contrast around `0.5`, optional exposure offset, and optional gray-world correction only when explicitly enabled
10. clamp to `P_linear`
11. apply lightweight film-noise reduction on `P_linear` before tone/saturation (`off`, `chroma_light`, `standard`, `strong`)
12. apply luminance-preserving render tone, luminance-preserving saturation, gamut mapping, and sRGB output transfer

The production density range is per-channel. The old shared-luminance range is retained only as a
diagnostic reference because it can collapse the red density span and produce cyan/green previews.
Diagnostics include the
sampled `base_rgb`, black level, corrected base signal, base saturation percentage, valid sample
counts, transmittance percentiles, density percentiles, density black/white/range, density gains,
noise reduction preset/residuals, render preset/gamut diagnostics, input bit depth, internal data
type, whether the input was marked linear RGB, and white/black clipping percentages measured before
the final clamp. This mode is meant for controlled camera
scans and depends on the operator clicking clean unexposed film base rather than image content,
dust, saturated rebate, or scanner border.

This path intentionally avoids proprietary lab-look names and is a neutral approximation. Preview
and export share the same backend stage when the stock model switch is enabled. The next integration
slice should add operator-facing status/debug reporting and real-negative regression comparisons
before tuning constants further.

## Progress, Cancellation, Errors

- backend emits progress stages for inspect / proxy preparation / preview render / tile composition
- UI can submit cancellation when a newer load or rerender supersedes the current one
- neutral-density and region-density inversion diagnostics are attached to backend render statistics and
  shown by the UI: film-base RGB, estimation method, confidence, orange-mask ratios/strength, density
  range, transmittance/density percentiles, sample counts, clipping percentages, input bit depth,
  internal data type, and the first warning
- cancellation is cooperative:
  - the worker can drop stale results between backend stages
  - it does not interrupt LibRaw mid-call
- errors are returned with file-context in the message so the UI can surface them directly
- export queue ordering is deterministic because inputs are sorted case-insensitively before processing
- cancelled export jobs finish with an explicit cancelled state instead of silently succeeding
- operator-facing progress/status cards are surfaced as bottom-left toast notifications in the UI while the backend remains authoritative
- close requests enter `ShuttingDown`, cancel preview/prefetch/processed/export work at safe
  boundaries, clear caches, join workers, and close only after backend shutdown completes

## Cache Behavior

- metadata cache:
  - `source_revision -> SourceAsset`
- proxy cache:
  - `(source_revision, preview_spec, decoder_mode) -> proxy image`
  - shared by source-preview and processed-preview requests
  - bounded to a small LRU-style window by default
  - watched-folder folder loads can raise the window to the current loaded-set size so all generated proxies stay warm during operator navigation
- stage cache:
  - `CacheKey(source, render_kind, stage, roll_hash, recipe_hash, mip)`
- display tile cache:
  - `CacheKey(..., stage=DisplayTile, mip_level, tile_xy)`

Export replay intentionally bypasses proxy cache and preview-only display tile cache. Preview and export share stage math where implemented, but export always starts from the original source decode.

On first load, the UI now requests the main preview before warming neighboring thumbnails. Thumbnail
proxy prefetch still runs after the first preview result, but it no longer blocks the first visible
preview behind a batch of background proxy jobs.

Processed thumbnail refresh is supersession-aware. When the operator explicitly processes the loaded
set or applies the current edit to all, the UI cancels the previous processed-refresh content id,
clears only the affected processed-preview cache entries, starts a new queue, and ignores stale
processed thumbnail or processed-preview responses. A normal slider change invalidates only the
selected image. The backend worker also checks for cancellation between files in `PrefetchProcessed`
and `PrefetchNeighbors`, keeping older background work from competing with the current operator
action.

## Non-Image Margin Policy

`RollProfile` carries `image_region_rect`, `film_base_roi`, and `non_image_margin_policy`.
Statistics for density percentiles, auto exposure, midtone neutral gains, and clipping diagnostics
use only the image region. Film-base estimation uses only the film-base ROI or manual base RGB and
rejects invalid, saturated, or too-small samples with warnings.

The default margin policy is `SourceMargin`: the selected image region is used for statistics, but
the inversion is applied to the whole frame. This keeps the operator's region selection from
blanking the rest of the photo. `NeutralWhite` remains available for cases where the outside region
must be forced to neutral white after inversion, and `CropOut` is reserved for geometry/export paths
that can remove the outside region without changing preview layout unexpectedly.

## Supported / Current Limits

- preview/export now share the same backend color/edit stages where implemented
- RAW camera transform currently uses the extracted matrix when available and otherwise falls back to the cooked-RGB working-space path
- crop is stored as a normalized rectangle in `EditRecipe`
- preview requests are tile-aware in the backend, while the current UI still consumes a stitched preview image
- export can write TIFF / PNG / JPEG from the full-resolution replay result
- export resolution is explicit (`Low`, `Medium`, `High`, `Original`) and is recorded in the color metadata sidecar
- export color metadata currently uses a deterministic JSON sidecar that records the selected output transform, profile label, and export resolution
- embedded ICC output is not implemented yet; the current path labels the output profile without embedding binary ICC payloads

## Current Limitations After Milestone 3

- stronger RAW variant handling for difficult DNG / FFF metadata edge cases still depends on LibRaw 0.21.3 behavior
- preview/export consistency is maintained through shared stage math, but proxy downsampling remains a lossy spatial approximation
- the current UI still sends coarse tile requests instead of precise viewport-driven visibility
- export cancellation is cooperative between files or backend stages; it does not interrupt a decoder call that is already in flight

