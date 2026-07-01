# Tauri SliceB Parity Plan

Date: 2026-06-24

## Purpose

The Tauri UI must become a conservative, feature-compatible front end for the
fast RAW-capable `silverturn-ui-raw-remake-nlp-sliceB.exe` behavior. This is not
a visual redesign track first. The first target is restoring the workflow,
controls, preview behavior, and performance expectations that made the sliceB
egui build useful.

Reference build:

- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-ui-raw-remake-nlp-sliceB.exe`

Supporting docs:

- `docs/ui_design_handoff_20260609.md`
- `docs/performance.md`
- `docs/raw_render_pipeline.md`
- `docs/current_color_inversion_algorithm.md`
- `docs/gpu_pipeline.md`

## Non-Negotiable Product Contracts

- The UI is thin. RAW decode, color math, proxy generation, cache invalidation,
  GPU dispatch, and export replay stay in Rust/backend code.
- Source preview is shown first and must not run negative inversion or edit
  processing.
- Negative inversion only runs after explicit user action.
- Region selection is used for statistics/film-base sampling. The processed
  preview must invert the full image unless the user explicitly chooses a margin
  policy that crops or whites out non-image margins.
- Preview may use proxies, but export must reopen the original source and replay
  the same recipe at export resolution.
- The visible preview must not jump in layout size when thumbnail/proxy/full
  quality images replace each other.
- While a newer processed preview is being generated, the previous usable preview
  remains visible until the replacement is ready.
- CUDA/D3D12 status must be truthful. Do not claim CUDA is used for a path unless
  that path is actually connected.

## Conservative UI Baseline

Use the sliceB layout as the product baseline:

- top menu/actions
- left library/thumbnail list
- center preview with overlays and pan/zoom
- bottom filmstrip
- right inspector for inversion/edit/export
- status/progress surfaces

The Tauri UI may use reference HTML/CSS assets for polish, but it should not hide
basic commands behind decorative controls. The primary inversion button must be
obvious and labeled in plain Japanese.

## Slice Plan

### P0 - Parity Contract

Status: in progress

Fix the implementation target before adding more UI polish.

- Record the sliceB behavior contract in this document.
- Identify Tauri controls that already exist and controls that are missing.
- Treat this checklist as the acceptance contract for later slices.

Acceptance:

- This document exists.
- Later Tauri work references this plan instead of inventing new behavior.

### P1 - Bridge Control Parity

Expose missing sliceB controls through the Tauri bridge and TypeScript domain
types without changing the UI layout aggressively.

Required controls:

- preview proxy resolution: Auto, 540p, 720p, 1080p, 1440p, Original/No proxy
- export resolution: Low, Medium, High, Original, Custom
- render preset: `linear_flat`, `linear_deep`, `lab_soft`, `lab_hard`,
  `cinematic_flat`, `cinematic_rich`
- WB density policy: `neutral_density`, `add_density`, `subtract_density`
- processing backend status: D3D12 default, CUDA experimental/explicit only

Progress 2026-06-24:

- Render preset and WB density policy are represented in Tauri DTOs, project
  state, and the inspector.
- Export resolution mode is represented as Low / Medium / High / Original /
  Custom and is passed from UI export settings into the Rust export spec.
- Preview proxy resolution is represented in Tauri state, exposed in the inspector, sent with preview requests, and mapped to bridge `PreviewSpec` / preview cache labels.

Acceptance:

- Tauri DTOs can represent the same settings as sliceB.
- Project save/load can preserve the settings that affect render output.
- Changing a render-affecting control bumps edit revision and invalidates stale
  processed preview only for the correct image/settings identity.

### P2 - Inspector Parity

Make the right inspector conservative and complete.

Required UI groups:

- Source
- Inversion
- Density / film-base
- Render preset / WB density policy
- Edit
- Retouch
- Export

Acceptance:

- The user can find "写真を反転する" immediately.
- Region/base selection and processed/source mode are understandable.
- Advanced controls are grouped, not scattered.

### P3 - Preview/Cache Behavior Parity

Restore the sliceB feel for preview and navigation.

Required behavior:

- current source preview first
- current processed preview first after inversion
- loaded set processed in background only after current image is displayed
- processed cache hit returns immediately when revisiting an image
- proxy setting changes regenerate the needed previews automatically, without
  showing stale mismatched output as final
- old job results are ignored by request id/edit revision/cache identity

Progress 2026-06-25:

- Tauri now keeps a lightweight in-memory preview cache keyed by image id,
  edit revision, preview size, and proxy resolution.
- Image selection and explicit preview requests reuse a matching cached preview
  immediately instead of requesting a new render.
- Accepted preview events are stored in the cache, while edit operations clear
  the affected image cache and update per-image edit revisions.
- Undo/redo and project/session reload clear preview cache so old processed
  output is not reused across restored edit state.
Progress 2026-06-25, loaded-set inversion slice:

- The Tauri bridge now has a loaded-set negative inversion command that updates
  all loaded images as a single undoable edit operation.
- The Tauri UI requests the current image preview first after inversion, then
  queues the rest of the processed loaded set as background preview work.
- Background preview results are accepted into the identity-keyed preview cache
  even when they are not the active `pendingPreview`, so revisiting those images
  can use the processed cache instead of immediately re-rendering.
- Image-set replacement, folder import, refresh, undo/redo, and proxy changes
  cancel stale background preview queues before starting new work.

Acceptance:

- Revisiting an already processed image does not re-render unless recipe/proxy
  identity changed.
- A proxy/thumbnail/full-quality swap never changes viewport zoom/pan.

### P4 - Performance Transport

Reduce the Tauri-specific preview overhead.

Current suspected issue:

- The Tauri path writes preview PNG files and reloads them through WebView.
  This is safer but slower than the egui texture path.

Work:

- Keep PNG transport only as a fallback.
- Reuse cache files by identity.
- Avoid writing the same preview repeatedly.
- Investigate an in-memory or custom protocol transport after correctness is
  stable.

Progress 2026-06-25:

- Preview and thumbnail cache paths now use stable identity keys instead of
  per-request job ids.
- `execute_preview_task` checks for an existing valid PNG by reading only the
  PNG IHDR header and returns it as a cache hit without re-running render or
  rewriting the file.
- A regression test verifies that two preview requests with different job ids
  but the same image/edit/proxy identity resolve to the same cache file and the
  second execution is a cache hit.
- The Tauri `request_preview` command now checks that identity cache before
  spawning the preview worker. Cache hits return the cached file URL and
  dimensions directly in the request response, so the UI can update immediately
  without waiting for a `preview://ready` event.
- The TypeScript bridge converts cached file paths to WebView asset URLs and the
  Svelte app stores those hits in the same identity-keyed preview cache used by
  normal preview events.

Acceptance:

- Editing sliders do not force full RAW replay for every small preview change.
- Preview requests that hit cache return without rewriting files.

### P5 - GPU Status and Fallback Truthfulness

Bring the concise sliceB GPU status into Tauri.

Required behavior:

- D3D12 is the Windows production default.
- CUDA is shown as explicit/experimental unless the selected path is actually
  wired.
- Fallback reason is visible but not noisy.

Acceptance:

- A user can tell whether the last processed preview/export used D3D12, CUDA, or
  CPU fallback.

Progress 2026-06-25:

- Added a Tauri-facing GPU status DTO over `last_gpu_trace_snapshot()` with requested/actual backend, adapter names, GPU timing, transfer bytes, and fallback reason.
- Added `get_gpu_status` as a Tauri command and wired it through the TypeScript bridge, image service, and session state.
- Added a compact GPU status card to the right detail panel. It reports D3D12/CUDA/CPU fallback truthfully and keeps fallback reasons visible without verbose trace logs.
- Preview and export events refresh the GPU status best-effort without blocking image display or export progress.

### P6 - Export Parity

Restore export behavior from sliceB.

Required behavior:

- export never uses preview/proxy as final image
- output size options match sliceB semantics
- side effects are deterministic and progress is visible

Progress 2026-06-24:

- The Tauri export panel exposes Low / Medium / High / Original / Custom.
- `startImageExport` now sends the selected resolution mode to Rust.
- The bridge maps the mode to `ExportResolution` and has a regression test for
  the mapping.

Progress 2026-06-25:

- Export job state now carries `resolution_mode`, optional custom resize, and an explicit `source_replay` flag.
- The Export panel shows the effective output size and states that preview/proxy images are not used for final export.
- Bridge tests now pin the source replay contract by checking export tasks keep the original input path and high-quality decode spec.
- The TypeScript export queue preserves resolution settings before the Rust started event arrives.

Acceptance:

- Low/Medium/High/Original/Custom produce expected dimensions.
- Export replay uses original source and current recipe.

### Folder Import Progress

Progress 2026-06-25:

- Tauri now has a folder import path separate from multi-file import.
- The Rust side recursively enumerates supported RAW/image files and sorts paths
  deterministically before creating the image session.
- The File menu exposes both "画像を開く..." and "フォルダを開く..." so folder
  import does not masquerade as a file-only picker.
### P7 - Manual RAW Regression Pass

Run representative files through the Tauri build.

Formats:

- RW2
- FFF
- ARW
- CR3
- CR2
- NEF
- RAF
- ORF
- DNG
- PNG/TIFF/JPEG

Acceptance:

- Unsupported variants fail with a friendly UI error, not a browser error page or
  silent empty preview.
- Supported files show source preview first, then processed preview only after
  explicit inversion.

Progress 2026-06-25:

- Preview worker failures now use `previewFailed` instead of `exportFailed`, so decode/preview errors are classified separately from export errors.
- Tauri notifications and preview status labels now translate RAW-disabled and unsupported RAW/FFF decoder errors into friendly Japanese guidance.
- Added `docs/tauri_raw_regression_checklist.md` to standardize the manual RAW pass across RW2/FFF/ARW/CR3/CR2/NEF/RAF/ORF/DNG and raster controls.

## Current Tauri Gaps Observed

- `apps/silverturn-tauri/src/types/domain.ts` does not yet model sliceB render
  preset or WB density policy.
- `apps/silverturn-tauri/src/components/EditPanel.svelte` exposes inversion,
  exposure, region selection, color mix, and retouch, but not all sliceB density
  and render controls.
- `crates/silverturn-tauri-bridge/src/lib.rs` stores per-image inversion and
  region data, but the public DTO surface still needs parity settings for proxy
  resolution, render preset, WB density policy, and export resolution semantics.
- Current Tauri preview transport is file/PNG oriented, which can feel slower
  than egui's direct texture path.

## Lazyweb Usage

Lazyweb design review should be used after P1-P3 restore behavior. Until then,
external visual references should not override the sliceB workflow baseline.
When used, Lazyweb output should validate conservative layout clarity, not push
the app toward a decorative landing-page style.





