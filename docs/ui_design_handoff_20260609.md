# SilverTurn UI Design Handoff

Date: 2026-06-09

## Purpose

This document is a handoff guide for UI/UX review and redesign of SilverTurn.
It summarizes the current interface structure, product constraints, and the files
an external designer or UI engineer should inspect before proposing changes.

SilverTurn is a standalone film-negative inversion app. It is not a Lightroom,
Capture One, or darktable clone. The target user is scanning or camera-scanning
film negatives and wants fast source preview, reliable inversion, simple batch
processing, and correct export from the original RAW/source file.

## Current Build to Review

Use the newest RAW-capable UI build unless a specific experiment is being reviewed:

- UI executable:
  `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-ui-raw-remake-nlp-sliceB.exe`
- CLI executable:
  `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-raw-remake-nlp-sliceB.exe`
- Current icon:
  `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\assets\silverturn_icon_04.png`

Older experimental exe files exist in the repository root. They should be used
only when comparing historical behavior, not as the current UI baseline.

## Product and Architecture Constraints

The UI must stay thin. It should display state, accept user intent, and send
commands to the backend. It must not own RAW decoding, color transforms,
histogram logic, cache invalidation, or export replay.

Core constraints:

- Source image and processed image are separate.
- Source preview must not run inversion or edits.
- Inversion runs only after explicit user action.
- Export must reopen the original source and replay the edit at full/export size.
- Preview may use proxies, but export must never use a proxy as final output.
- UI should remain responsive when background proxy or processed-preview work is running.
- GPU/CUDA/D3D12 status should be truthful and concise; do not imply CUDA is used for paths that are not connected.

## Current UI Layout

The current UI is an `eframe` / `egui` desktop application.

Main regions:

- Top menu bar: file, edit, view/window/help commands.
- Left tool rail: compact action shortcuts.
- Center preview: image preview, crop/region overlays, pan/zoom, WB picking.
- Bottom filmstrip: loaded image navigation and thumbnail/processed preview status.
- Right inspector: main controls for source info, inversion, density parameters, queue/status.
- Bottom status bar: current state and backend progress.
- Toasts: non-blocking notifications for preview worker, proxy warmup, export, GPU diagnostics.
- Modal overlay: loaded-set processing progress when batch inversion is running.
- Preferences window: language, theme, GPU tab.
- Startup/shutdown surfaces: splash/preparing screen and shutdown screen.

## Main UI Source Files

Primary files for visual review:

- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\main.rs`
  - App entry point, window size, icon, high-performance GPU export hints.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\app\methods.rs`
  - Main `eframe::App` update loop, layout assembly, backend event handling, modals, toasts.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\app\state.rs`
  - UI-owned state, textures, loaded file list, processed preview cache.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\app\types.rs`
  - UI lifecycle states, proxy/export settings, busy state, progress types.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\theme.rs`
  - Light/dark palettes, fonts, egui visual style.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\components.rs`
  - Shared frames, buttons, section headers, sliders, background surfaces.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\menu_bar.rs`
  - Top menu.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\tool_rail.rs`
  - Left tool rail.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\preview.rs`
  - Center preview, filmstrip, overlays, pan/zoom visual behavior.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\inspector.rs`
  - Right inspector, adjustment controls, inversion controls, source summary, queue/status panels.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\preferences.rs`
  - Preferences window, language/theme/GPU tab.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\status_bar.rs`
  - Bottom status bar.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\ui\toast.rs`
  - Toast cards.

Supporting UI utilities:

- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\util\preview_math.rs`
  - Zoom/pan calculations. Important for "image size should not jump when proxy quality changes."
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\util\persist.rs`
  - Saved UI settings, language, theme, GPU preferences, output options.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\util\files.rs`
  - File ordering, watch-folder helper logic, output naming.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\util\image.rs`
  - Texture/image conversion helpers.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-ui\src\util\color.rs`
  - UI white-balance bounds.

## Backend Interfaces That Affect UI

The designer does not need to redesign backend internals, but these files explain
what the UI can truthfully show:

- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-app\src\backend.rs`
  - Backend commands/events/progress emitted to UI.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-core\src\render\engine.rs`
  - Preview/export render behavior, cache use, full-resolution replay.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-core\src\render\types.rs`
  - Preview/export specs, roll profile, edit recipe, cache keys.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\crates\silverturn-core\src\gpu.rs`
  - GPU device listing and backend status.

## Existing Documentation to Read First

- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\AGENTS.md`
  - Project charter and hard constraints.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\architecture.md`
  - Architecture overview.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\raw_render_pipeline.md`
  - RAW/proxy/render pipeline.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\current_color_inversion_algorithm.md`
  - Current inversion workflow and controls.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\gpu_pipeline.md`
  - GPU policy and diagnostics.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\performance.md`
  - Performance history and why certain UI/background choices exist.
- `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\docs\nlp_cleanroom_gap_analysis.md`
  - Clean-room feature gap plan. Important IP boundary: do not copy decompiled third-party code.

## Current User-Facing Workflows

Primary workflow:

1. Open a file or folder.
2. Show current source preview as fast as possible.
3. User selects image region and film-base/WB sample.
4. User clicks inversion.
5. Current image is processed first; loaded set can be processed/cached in background or modal state depending on current implementation.
6. User navigates processed previews.
7. User edits current image.
8. "Apply to all" is explicit, not automatic.
9. Export reopens original source and writes selected resolution/formats.

Important UI behavior:

- Source and processed preview modes must be visibly distinguishable.
- Proxy resolution changes should not visually resize/jump the image viewport.
- While a replacement processed preview is being generated, the previous usable preview should remain visible until the new one is ready.
- Background work should expose progress without making the app feel frozen.

## Known Design Pain Points to Review

These are good starting points for an external UI audit:

- Right inspector is dense and mixes source status, inversion settings, render settings, queue state, and diagnostics.
- GPU settings can be technically accurate but hard for non-engineers to interpret.
- Processing modal should clearly explain what is blocked, what is still safe, and what cancel does.
- Filmstrip/thumb status needs clearer distinction between source, processed, stale, loading, failed.
- Preview/proxy/full-resolution wording should be simpler.
- Some controls are expert-level and need grouping or progressive disclosure.
- Japanese labels should be checked for brevity and consistency.
- Status bar and toast messages should avoid repeating the same progress in competing places.
- Preferences should separate "production GPU" from "diagnostic CUDA" without overexplaining.

## Suggested Expert Deliverables

Ask the reviewer/designer to produce:

- Information architecture map of the current app.
- Screen-by-screen critique with priority levels.
- Proposed main layout wireframe.
- Proposed inspector grouping model.
- Proposed progress/loading/error language.
- Component inventory: buttons, sliders, segmented controls, badges, rows, cards, modal, toast.
- Visual tokens: palette, spacing, typography, radius, border, icon use.
- Interaction rules for processing, caching, stale previews, cancellation, export.
- Accessibility pass: contrast, text size, keyboard path, disabled state clarity.
- Japanese UI copy review.

## Implementation Guardrails for Redesign

Do not move image processing into the UI.
Do not make a landing page or marketing-style first screen.
Do not hide GPU fallback reasons entirely; simplify them.
Do not let visual polish create layout jumps in preview/filmstrip.
Do not make export use preview/proxy buffers.
Do not remove source/processed separation.

Prefer small, testable UI slices:

1. Visual token cleanup in `theme.rs` and `components.rs`.
2. Inspector information architecture cleanup.
3. Preview/filmstrip status cleanup.
4. Preferences/GPU copy simplification.
5. Processing modal/progress language cleanup.
6. Accessibility and text-fit pass.

## Redesign Delivered (2026-06-09 full overhaul)

A full visual + IA overhaul was implemented in the `silverturn-ui` crate.
Summary for future maintainers:

- **Design tokens** — new `crate::ui::tokens` centralizes spacing (4px base
  scale), corner radii, an elevation ladder, a modular type scale, motion
  durations, and golden-ratio panel geometry. `theme.rs` was reworked to a
  graded non-black dark palette over a dark-neutral canvas (and a warm light
  palette); `components.rs` gained motion-aware `button`/`segmented`/`nav_row`,
  collapsible `develop_section`, `card` (with a 1px top-highlight "lip"), and
  chart primitives (`stacked_bar`, `sparkline`, `stat_card`, `kv_table`).
- **Dual-panel layout** — Lightroom-style: new left panel
  (`crate::ui::left_panel`: Navigator / Film Roll + watch jobs / History /
  Presets), centre canvas with a slim toolbar (`preview::draw_canvas_toolbar`),
  and a right develop inspector reorganized into collapsible sections
  (Basic, Crop & Geometry, Negative Inversion, Detail, Render/Look, Activity).
- **Diagnostics relocation** — the dense negative-conversion numbers + GPU
  trace moved out of the inspector to a **Developer Diagnostics** window
  (`crate::ui::debug_window`, Window menu).
- **Statistics window** — new developer dashboard (`crate::ui::stats_window`,
  Window menu): live backlog, last render-stage breakdown (real
  `ConversionStageTimings`), last GPU op timings (`last_gpu_trace_snapshot`),
  and a render-time history sparkline (UI ring buffer `perf_history`).
  **Benchmarks are NOT implemented**; the file's top doc-comment specifies
  exactly what metrics the responsible engineer should feed in and from where
  (extend `ConversionStageTimings` / add a backend benchmark event).
- **Swappable fonts** — `theme::FontConfig` (latin/jp family lists, optional
  custom font file, UI scale), persisted in `util::persist` and editable live
  via Preferences → Appearance, or by hand-editing the UI-state file.
- **Startup screen** — refined splash with fade-in + film-frame motif.

Build / verify notes:
- The UI compiles, lints (clippy clean for `silverturn-ui/src`), tests
  (`cargo test -p silverturn-ui`, 36 pass), and links under default features.
- The `raw` feature still requires a **non-MSVC (GNU) toolchain**: `rsraw-sys`
  panics "MSVC is not supported" at build time. Build the RAW remake exe with
  the GNU target as before; the only raw-gated UI code is two label strings
  (window title + splash build label).
- True frosted-glass blur is not available in egui; depth is emulated with
  translucency + highlight + shadow. A future wgpu blur pass could add it.

