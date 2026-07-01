# SilverTurn — Architecture

## 1. System Overview

UI刷新と将来の Tauri + Web UI 移行に向けた責務分離方針は
[`docs/ui_architecture_separation.md`](ui_architecture_separation.md) にまとめる。現行 egui
版は短期的な検証 UI として残し、画像処理・編集状態・プレビュー生成・書き出しは
`silverturn-app` / `silverturn-core` 側へ寄せる。

Slice 12 introduced the Tauri v2 + Svelte product-UI track under `apps/silverturn-tauri/` and a
tested shared bridge crate, `silverturn-tauri-bridge`. Later slices connected image loading,
selection, backend-owned preview/thumbnail cache files, stale event rejection, edit commands,
region selection, color mixing, retouch operation state, export jobs, project persistence, and
backend-owned undo/redo. The egui app remains available as an internal verification UI while Tauri
reaches parity slice by slice. Preview/export math still lives in Rust (`silverturn-app` /
`silverturn-core`), not in Web UI components.

The Tauri product UI is currently governed by the sliceB parity plan in
[`docs/tauri_sliceB_parity_plan.md`](tauri_sliceB_parity_plan.md). Until that plan is complete,
Tauri work should prioritize restoring the proven
`silverturn-ui-raw-remake-nlp-sliceB.exe` workflow over decorative UI changes: source preview first,
explicit inversion, stable proxy sizing, processed-preview cache reuse, sliceB density/render
controls, and original-source export replay.

```
┌────────────────────────────────────────────────────┐
│                   silverturn-ui                    │
│   egui frontend: file selection, controls, theme, │
│   language, watch-folder workflow, texture upload │
└─────────────────────┬──────────────────────────────┘
                      │ submits commands / consumes events
┌─────────────────────┴──────────────────────────────┐
│                  silverturn-app                    │
│ ProcessingBackend: preview worker, export worker, │
│ thumbnail prefetch, export queue,                 │
│ progress/cancel event bridge,                     │
│ tile-aware preview and authoritative export       │
└─────────────────────┬──────────────────────────────┘
                      │ authoritative backend path
┌─────────────────────┴──────────────────────────────┐
│                silverturn-core + io                │
│ render/: SourceAsset, RawMeta, RollProfile,       │
│ EditRecipe, CacheKey, TileCache, RenderEngine,    │
│ render DAG, MIP/tile scheduler, export replay     │
│ io/: inspect_source, decode_source, decode_proxy, │
│ decode_export_source, raster/TIFF output          │
│ pipeline.rs: inversion / exposure / WB / metrics  │
└────────────────────────────────────────────────────┘
```

Core と IO は GUI/CLI に依存しない。UI は backend event を受けて texture を張るだけで、decode・proxy・render DAG・tile/MIP 合成・進捗/キャンセル・export replay は backend 側が保持する。preview/export は同じ backend color math を共有し、preview だけが proxy と display tile path を使い、export は必ず元ソースを reopen して full-resolution replay を行う。

## 1.1 App Lifecycle State Machine

The UI is now gated by an explicit `AppLifecycleState`. This is intentionally an application
control state, not an image-processing state. Image processing remains backend-owned.

| State | Allowed operator actions |
|---|---|
| `Starting` / `StartupPreparing` | no file open, inversion, edit, export, or navigation; startup progress only |
| `ReadyNoSession` | open file/folder, choose preferences/output settings |
| `ImportingSources` | navigation using already cached/source/thumbnail previews, cancel/shutdown |
| `BuildingAllSourceProxies` | navigation using already cached/source/thumbnail previews, cancel/shutdown |
| `SourceReady` | navigation, image/base region selection, explicit inversion request |
| `WaitingForRegionAndBaseSelection` | region/base adjustment and explicit inversion request |
| `ProcessingLoadedSet` | navigation using cached/source/thumbnail previews, progress/cancel/shutdown; open/edit/apply-all/export remain blocked |
| `ProcessedReady` | navigation, current-image edits, explicit apply-all, export |
| `EditingCurrentImage` | current-image edit render plus progress/cancel/shutdown |
| `ApplyingCurrentEditToAll` | navigation using cached/source/thumbnail previews, progress/cancel/shutdown; open/edit/apply-all/export remain blocked |
| `Exporting` | export cancel/shutdown only |
| `ShuttingDown` | all user actions disabled while queues, caches, workers, and GPU resources drain |
| `Error` | open/recover/shutdown actions only |

State violations are logged and rejected by the UI layer before commands reach the backend. This
prevents implicit inversion during import, selection changes, source preview generation, or startup
restore.

During source/proxy/processed batch work, navigation is intentionally allowed because it does not
mutate the editing state. The center preview chooses the best safe visual in this order:
identity-matched processed preview cache, current source preview, source thumbnail, then loading
placeholder. Current-image preview commands are prioritized ahead of batch thumbnail/prefetch work
by the backend preview queue. The processing progress panel remains visible, but it must not install
a full-screen input blocker; only destructive operations are rejected by lifecycle guards.

## 1.2 GUI Stability Invariants

The following invariants are part of the current UI/backend contract and are covered by unit tests
where practical:

- Undo restores editing/session state only. It must not store `TextureHandle`, `ImageBuffer`,
  thumbnail textures, or `processed_preview_cache` entries. Restored visuals are regenerated from
  backend requests after the state is restored.
- `source_thumbnail_textures` and `processed_thumbnail_textures` are separate maps. Processed mode
  may display a source thumbnail as fallback while processed work is pending, but that fallback is
  display-only and must not overwrite either map.
- `processed_preview_cache` is keyed by `PreviewCacheKey { image_id, edit_revision, preview_size }`.
  A hit also requires matching `loaded_content_id`, recipe hash, roll profile hash, preview spec
  hash, and proxy resolution. Path-based lookup is only a compatibility step that resolves the
  current session `ImageId` through `ImageStore`.
- Backend results are accepted only when their `request_id` or `content_id` matches the active UI
  request/generation. Late results from cancelled or superseded work are dropped before texture
  upload or cache insertion.
- Current processed preview renders carry a `PreviewJobId` and expected `PreviewCacheKey`. If an
  async result comes back for an older edit revision, image id, or preview size, the UI drops it
  before installing textures or cache entries.
- After user operations, Undo, menu actions, or delayed edit renders start backend work, egui repaint
  polling continues without requiring an extra mouse click.
- Current-image source/processed preview work has priority over batch thumbnail and batch processed
  prefetch work.
- Processed preview memory is bounded with approximate byte accounting and LRU-style eviction.
  Current and nearby images are protected first; processed thumbnails may remain as lightweight
  navigation feedback.
- Manual clone-brush retouching is represented by `CloneOperation` entries inside `EditRecipe`.
  Clone operations are normalized image-space commands, not mutations to the RAW/source buffer,
  source preview, processed preview cache, or texture cache. Preview and export both replay the same
  operation list after geometry, so proxy preview and full-resolution export differ only by spatial
  scale.

## 1.3 Known Stability Debt

- Decode, proxy generation, and GPU dispatch calls are still cancellable only at their API boundary;
  render-stage and display-tile cancellation are implemented as a foothold.
- GPU memory reporting exists in diagnostics, but UI texture memory is still budgeted by estimates.
- `OriginalRaw` processed preview caching intentionally uses a smaller effective budget and still
  needs real large-RAW memory traces.
- Export replay is tested to reopen the original source, but manual full-resolution RAW color/timing
  regression is still required for representative cameras.
- Watch-folder interactions with Undo, queued export, shutdown, and stale backend results need a
  dedicated manual regression pass.

## 1.4 Image Store Boundary

`silverturn-app` now exposes `ImageId`, `ImageRecord`, and `ImageStore` as the first shared
application model for future egui/Tauri UI reuse. `ImageId` is a session-local primary key; `PathBuf`
is retained as the source file location, not the long-term UI identity.

The current egui implementation still keeps `loaded_files: Vec<PathBuf>` and `current_index` as a
compatibility layer. `SilverTurnUi::image_store` is synchronized during single-image open, folder
open, Undo restore, navigation, and source preview requests. The remaining path-keyed maps
(`per_image_controls`, thumbnail texture maps, and backend path events) are explicit migration
targets for later slices.

Processed preview reuse has moved onto the session image model. The UI keeps a per-image
`EditRevision` that increments when current-image editing state is invalidated, including Undo/Redo
restore paths. `PreviewCacheKey` combines that revision with `ImageId` and `PreviewSize`, while
`ProcessedPreviewCacheIdentity` continues to guard recipe, roll profile, loaded content, preview
spec, and proxy resolution. This two-layer key prevents a late render from one image, edit revision,
or proxy size from replacing the visible preview for another.

Retouch state has moved to this boundary first. Per-image clone/heal operation maps are keyed by
`ImageId`, not `PathBuf`; path-based export and preview code resolves the current session image id
through `ImageStore` only when it needs the operation list. Undo snapshots store retouch operation
maps by `ImageId`, then retain only ids that exist in the restored loaded set. This keeps retouch
state tied to the session image record rather than to a filename string.

## 1.5 Manual Clone Brush Contract

The initial clone-brush tool is a deliberately small non-destructive retouching feature:

- The user enables clone mode, clicks once on the preview to set a sample source, then clicks target
  points to add circular clone stamps.
- Clone mode draws a non-destructive overlay: current brush cursor, current source marker, per-stamp
  source/target markers, target radius rings, and source-to-target guide lines.
- Clicking an existing clone target marker selects that `CloneOperation` instead of creating a new
  stamp. Hit testing uses normalized image coordinates mapped through the current preview layout and
  chooses the nearest target marker inside its brush radius.
- The inspector can display the selected operation's source, target, radius, feather, and opacity,
  and can delete only the selected operation. Clearing all operations remains a separate command.
- The inspector can edit only the selected operation's radius, feather, and opacity. These changes
  replace the matching `CloneOperation` by id and invalidate processed preview state without touching
  source buffers or thumbnail caches.
- In clone mode, the selected operation's source and target handles can be dragged on the preview.
  Dragging updates only the normalized source/target coordinates for that operation. A single undo
  snapshot is captured at drag start; subsequent drag frames update the same non-destructive command.
- Each stamp is stored as `CloneOperation { target, source, radius, feather, opacity }` in
  normalized image coordinates. The optional `image_id` is session metadata; rendering receives a
  recipe already scoped to the current image.
- Dragging with an existing clone source creates a continuous stroke. The stroke is stored as
  multiple normal `CloneOperation` entries sharing `CloneStrokeId` metadata and increasing
  `stroke_index`; rendering/export still replay the operation list in order and do not require
  stroke metadata for correctness.
- During a continuous stroke, the original source-target offset is preserved, so the sampled source
  moves with the brush like a standard clone stamp. Stamp spacing is controlled by the Inspector
  spacing ratio and is clamped to avoid zero-distance stamp floods.
- Continuous stroke Undo captures one snapshot before the first stamp. Multiple stamps created by a
  single drag therefore disappear with one Ctrl+Z and return with one Redo. Active stroke state is
  not saved in Undo snapshots and is cleared on image changes, source reset, or Undo restore.
- Retouch selection distinguishes individual `CloneOperation` targets from full `CloneStrokeId`
  targets. Normal marker click selects an individual stamp; Shift+click on a stamp with a
  `CloneStrokeId` selects the whole stroke so individual editing remains easy to reach.
- Selected strokes are overlay-highlighted as a group. Stroke-level delete and radius/feather/opacity
  edits update only the matching `CloneOperation` entries, preserve list order, invalidate processed
  preview state, and remain Undo/Redo-able. They do not touch source images, preview textures, or
  export overlay state.
- Retouch tooling has a small abstraction layer for multiple tools. `RetouchTool` represents the
  active retouch tool family, and `RetouchOperation` can wrap clone or heal operations. For
  compatibility, clone and heal are still stored in explicit operation lists instead of a single
  ordered retouch list; Slice 9 is reserved for list/order management.
- `HealOperation` is now a first non-clone retouch command. It is stored alongside
  `clone_operations` in `EditRecipe.heal_operations`; Undo snapshots store the operation list, not
  pixels or textures. Preview and export both replay clone operations first and heal operations
  second in the `Retouched` stage.
- Clone and heal operations carry an `enabled` flag. Disabled operations remain in the
  non-destructive edit state and in the Inspector retouch list, but preview/export skip them. The
  flag participates in recipe hashing so processed preview cache entries are not reused across
  visibility changes.
- The Inspector retouch list is a view over the current image's operation state. It can select,
  hide/show, delete, and reorder operations without owning pixels or textures. All list mutations
  push Undo snapshots and invalidate processed preview state.
- Retouch ordering is intentionally conservative in the current split model: clone operations are
  ordered within `EditRecipe.clone_operations`, heal operations are ordered within
  `EditRecipe.heal_operations`, and render/export still apply all clone operations before all heal
  operations. Cross-tool ordering is deferred until clone/heal move into one unified retouch list.
- The current heal MVP is a lightweight source-based blend: it samples source detail, combines it
  with a blurred target base, then applies feather and opacity. It is intended to sit visually closer
  to the target surroundings than a direct clone, but it is not AI inpainting or content-aware fill.
- Undo/Redo restores the operation list as editing state. It does not store or restore `ImageBuffer`,
  `TextureHandle`, or cache entries.
- `RenderEngine` applies clone operations after crop/rotate/flip geometry and before display/export
  output transforms. This keeps preview and export mathematically aligned while allowing the same
  operation coordinates to scale from proxy preview to full-resolution export.
- Export jobs with per-image clone operations are queued per file so each image receives its own
  operation list. Shared batch export remains available when no image has clone operations.
- This slice intentionally does not implement automatic dust detection, healing/inpaint,
  multi-stroke selection, stroke translation/warping/reordering, patch search, or GPU acceleration.

## 1.6 Heal Brush Limitations

- Heal is a CPU MVP based on source/target patch blending, not AI inpainting.
- Content-aware fill and advanced Poisson blending are not implemented.
- Heal quality may vary near high-contrast edges or repeated textures.
- Heal uses the same UI-only overlay system as clone; overlay graphics are never exported.
- Stroke-level selection and bulk editing currently remain clone-focused; heal stamps can be
  selected, deleted, edited, and dragged individually.

## 2. Crate Responsibilities

| Crate | 責務 | 依存 |
|---|---|---|
| `silverturn-core` | source metadata types, sensor normalization helpers, render DAG, proxy cache, stage cache, display tile cache, preview/export replay, metrics | rayon, serde, thiserror, tracing |
| `silverturn-io` | inspect/decode(proxy/full/export), RAW/TIFF/raster read/write | image, tiff, rsraw-sys(feature gated) |
| `silverturn-app` | authoritative backend controller, worker loop, progress/cancel event API, deterministic export queue, output metadata sidecar writing | silverturn-core, silverturn-io |
| `silverturn-cli` | CLI引数パース、進捗表示、既存書き出しフロー | silverturn-app, clap, indicatif, tracing-subscriber |
| `silverturn-ui` | GUI。単画像/フォルダ読込、監視フォルダ自動取込、プレビュー texture upload、WBスポイト、左右反転、調整スライダー、出力先指定 | silverturn-app, silverturn-core, egui, eframe |
| `silverturn-tauri-bridge` | Tauri/Web UI 用 DTO と最小 session bridge。`ImageStore` を使って image list / selection / preview request generation を表現する | silverturn-app, serde |

## 2.1 Tauri Prototype Boundary

The Tauri prototype lives outside the main Rust workspace at `apps/silverturn-tauri/`, while its
testable DTO/session logic is in the workspace crate `silverturn-tauri-bridge`.

Current commands:

- `list_images`
- `set_image_paths`
- `select_image`
- `request_preview`
- `set_exposure`
- `set_negative_inversion`
- `request_thumbnail`
- `request_thumbnails`
- `set_color_mix_matrix`
- `set_inversion_regions`
- `set_retouch_tool`
- `set_clone_source`
- `add_clone_operation`
- `list_retouch_operations`
- `select_retouch_operation`
- `delete_retouch_operation`
- `start_export`
- `cancel_export`
- `list_export_jobs`
- `save_project`
- `load_project`
- `new_project`
- `undo_edit_state`
- `redo_edit_state`

Current event foundation:

- `preview://ready`
- `preview://failed`
- `thumbnail://ready`
- `thumbnail://failed`

The bridge returns `PreviewReadyEventDto { image_id, edit_revision, preview_size, preview_job_id, url, width, height }`. The event payload must not contain Base64 or large image bytes. The Tauri command layer
snapshots a `PreparedPreviewTask` while holding the bridge lock, then renders through
`silverturn_app::render_preview_image()` and writes a PNG cache file on a background thread. The
event URL is a `file://` reference to that backend-owned cache file. The Tauri frontend stores a
pending preview request and accepts a preview event only when its `image_id`, `edit_revision`, `preview_size`, and `preview_job_id` match. Older events are display-status only and cannot replace the current preview.

Frontend components in `apps/silverturn-tauri/src` must not call Tauri `invoke` directly. They call
wrapper functions in `src/bridge/tauri.ts`, which keeps UI components independent from IPC details.
Tauri edit bridge commands are backend-owned. `set_exposure` stores a clamped value in the bridge
state. `set_negative_inversion` stores a per-image inversion toggle. `set_inversion_regions` stores
normalized image/base rectangles for region-density inversion. `set_color_mix_matrix` stores a
per-image 3x3 RGB mixing matrix. These commands increment the target image edit revision, and
preview/export tasks snapshot the current `EditRecipe` plus the same per-image `RollProfile`.
Inversion uses passthrough when disabled, neutral-density when enabled without both rectangles, and
region-density when image/base rectangles are present. The color mix matrix is a tone edit in
`EditRecipe`: diagonal values are fixed to `1.0`, off-diagonal values are clamped to `-1.0..=0.0`,
and the same matrix is replayed for preview and export. The matrix follows the UI contract
`[R G B] x matrix = [R' G' B']`.

Tauri edit history is owned by `silverturn-tauri-bridge`. `undo_edit_state` / `redo_edit_state`
restore edit-state maps and bump edit revisions; they do not store or restore image buffers,
textures, preview URLs, or thumbnail URLs. The Web UI projects the returned recipe list into stores,
clears stale preview/thumbnail state, and requests the current preview again.

Thumbnail events follow the same generation rule as preview events. The frontend requests thumbnails
only for the visible virtual-scroll range plus overscan. The command layer snapshots
`PreparedThumbnailTask` values and writes small PNG thumbnail cache files outside the bridge lock. A
thumbnail is accepted only when the image still exists and the event edit revision plus `thumbnail_job_id` match the loading thumbnail state for that `ImageId`. The thumbnail grid and filmstrip display the rendered
thumbnail URL and keep a bounded DOM surface for large folders.

The current Tauri preview file cache is an MVP. It uses OS temp-dir PNG files and count-based
cleanup rather than a byte-budget LRU. Preview/thumbnail failures carry the same identity fields as
ready events, so the Web UI can stale-check them before updating state. The preview pane shows a
minimal failed state and notification, while thumbnail cells enter a retryable error state without
mixing failed source/processed cache entries.

Project-loaded image records carry a `missing` flag. Loading a project must not fail solely because
one source file moved or disappeared, but missing records are display-only until relink support
exists. The Tauri UI marks them as missing and excludes them from preview requests, thumbnail
requests, and export requests so a stale placeholder cannot masquerade as a decoded source image.

User-facing Tauri failures are normalized as `AppErrorDto { code, message, detail }`. The tested
bridge codes currently include `invalidImageId`, `invalidOperation`, `invalidExportRequest`,
`invalidExportJob`, `projectLoadFailed`, `projectSaveFailed`, and `unsupportedProjectVersion`.
These codes are part of the Web UI contract and should be extended deliberately when new failure
classes are added.

## 2.2 Quality Gate And Hardening Policy

Before a Tauri/egui quality slice is treated as complete, run the stable checks recorded in
[`docs/manual_benchmarks.md`](manual_benchmarks.md):

- `cargo fmt --all -- --check`
- `cargo check --workspace`
- `cargo test --workspace`
- Tauri Rust crate tests from `apps/silverturn-tauri/src-tauri`
- `npm --prefix apps\silverturn-tauri run test`
- `npm --prefix apps\silverturn-tauri run check`
- `npm --prefix apps\silverturn-tauri run build`

Preview/export consistency is a core regression target. Preview may use proxy dimensions, but when
the test source and preview/export dimensions are matched, the same `EditRecipe` and `RollProfile`
should remain numerically close. Retouch operations are covered by this rule: disabled operations
must be skipped in both preview and export, and enabled clone/heal operations must be replayed by
the shared render stage rather than by UI-only overlay pixels.

## 3. Data Flow

```
ファイルシステム
  ↓ inspect_source()
SourceAsset { path, format, size, revision, raw_meta }
  ↓ decode_proxy()
ImageBuffer { normalized proxy / working linear }
  ↓ RenderEngine render DAG
RollProfile + EditRecipe
  ↓ statistics / MIP / tile cache
Preview image + metrics

Export flow:

```
ファイルシステム
  ↓ inspect_source()
SourceAsset
  ↓ decode_export_source()
Full-resolution ImageBuffer
  ↓ RenderEngine export replay
RollProfile + EditRecipe + output transform
  ↓ writer + color metadata sidecar
TIFF / PNG / JPEG
```
```

**所有権**: 各ステージは `&mut ImageBuffer` を in-place で変更。コピーは `convert()` の先頭で1回のみ。

## 4. Concurrency Model

### Manual GUI Stability Benchmarks

GUI stability work that changes undo, thumbnail display, preview rendering, cache invalidation,
async processing, or memory retention must update `docs/manual_benchmarks.md` before and after each
slice. The manual record keeps reproduction steps, timings, memory observations, stale-preview
checks, and the next-slice hypothesis beside the code changes so regressions can be compared against
the same workflow.

### 画像内並列
- `rayon::par_chunks_mut()` で行ブロック単位に色処理を並列化
- preview 表示は fixed-size tile と MIP で backend が合成順を管理

### バッチ並列
- `rayon::ThreadPool` でN画像を同時処理
- メモリ予算セマフォで同時展開数を制限

### UI非同期
- `silverturn-app::ProcessingBackend` は preview/prefetch/auto-crop/WB sampling 用 worker と export 用 worker を分け、`std::thread + mpsc` で処理する
- UI スレッドは command を送るだけで、画像処理を持たない
- startup configures GPU selection and distributes `ConfigureGpu` to both preview and export workers
  before the app enters `ReadyNoSession`
- 書き出し中でも preview/open/prefetch command は preview worker 側で進む。export は元ソース reopen + full-resolution replay のまま別 worker で進める
- visible tile → neighbor tile → prefetch の順序は core scheduler が決める
- preview は proxy replay、export は full-resolution replay を backend が再実行する
- export queue は case-insensitive sort で順序を固定し、cancel は cooperative に扱う
- shutdown sends a backend shutdown command, cancels queued work, clears render caches, joins workers,
  and then lets the window close

### UI配置
- 上部メニュー: ファイル操作、監視/出力フォルダ、出力形式、プロキシ解像度、表示/言語設定
- 中央: backend 生成 preview texture、crop overlay、WB sampling click、filmstrip
- 右上: edit recipe controls、自動/手動 crop、auto/manual WB entry
- 右下: preview/proxy/export worker status、export queue、watch inbox

## 5. Extension Points

| トレイト / 型 | 用途 | マイルストーン |
|---|---|---|
| `render::RenderSourceProvider` | inspect/decode 実装差し替え | 現在 |
| `render::RollProfile` | ロール/フィルム単位のベース調整 | 現在 |
| `render::EditRecipe` | 非破壊編集レシピ | 現在 |
| `render::PreviewTileRequest` | UI から backend への tile 要求 | 現在 |
| `dust::DustDetector` (trait) | 埃検出ツール連携 | 継続 |

## 5.1 Session Jobs

SilverTurn keeps the source/processed split through three explicit jobs:

- `ImportSession`: records deterministic input order, source revision, proxy spec, progress counters,
  and errors. Import is complete only after every loaded file has a source preview task.
- `ProcessLoadedSetJob`: created only by the inversion button. It processes the loaded set
  sequentially with the current `RollProfile` and `EditRecipe`, stores processed previews per path,
  and then returns to `ProcessedReady`.
- `ApplyToAllJob`: created only by the explicit Apply Current Edit to All action. It copies the
  current image's edit draft to all loaded files, invalidates processed previews, and rebuilds them
  sequentially.

Slider changes do not create an apply-all job. They update only the selected image's edit recipe and
processed preview cache entry. Export uses the per-image recipe map and always reopens the original
source file instead of using a proxy as final output.

## 5.2 Tauri Retouch Overlay MVP

The Tauri prototype keeps retouch interaction separate from pixel processing:

- Rust bridge owns the retouch command state keyed by `ImageId`.
- Web UI stores only view state needed to draw the overlay and mirror the latest bridge response.
- Retouch coordinates are normalized image-space points (`x`, `y` in `0.0..=1.0`), not screen
  pixels and not file-path keys.
- `set_clone_source` records the source marker without incrementing edit revision.
- `add_clone_operation` and `delete_retouch_operation` increment the target image edit revision,
  then request preview/thumbnail refresh so stale events are filtered by the existing
  `imageId + editRevision + previewSize` acceptance rule.
- The current Tauri slice draws brush cursor, clone source marker, operation rings, selection
  highlight, disabled-operation styling, and source-target guide line as an overlay. It does not yet
  composite clone pixels into real preview/export output.

This preserves the non-destructive editing contract: source images remain immutable, UI surfaces do
not become the source of truth, and future preview/export retouch rendering must replay the same
operation list rather than reading from the overlay.

## 5.3 Tauri Export Queue MVP

The Tauri prototype now exposes export as a Rust-owned job queue:

- UI sends `start_export`, `cancel_export`, and `list_export_jobs` commands.
- Rust bridge owns `ExportJobStateDto` records and normalizes invalid requests into `AppErrorDto`.
- Progress is pushed through `export://started`, `export://progress`, `export://completed`,
  `export://failed`, and `export://cancelled` events.
- Web UI maintains only a display copy of job progress and notification messages.
- Export jobs carry selected image ids, output directory, format, quality, and optional resize
  request. They do not carry preview image bytes or overlay drawing state.
- Retouch operation counts are available in progress events for diagnostics, but overlay SVG is UI
  only and is never considered output content.

The current Tauri worker is connected to a small real export-write MVP. `start_export` snapshots
per-image `PreparedExportTask` values, then the worker executes each task outside the bridge mutex
by calling `silverturn_app::render_export_image()` and `silverturn_app::write_export_result()`.
Progress events remain UI-facing only; preview bytes and overlay drawing state are never sent over
IPC. Export output is written from the source file path through Rust replay, not from Web UI
thumbnail or preview state.

Current Tauri export limitations are explicit:

- Preview and export now snapshot the same per-image `RollProfile` and `EditRecipe`. That covers
  passthrough, neutral-density inversion, region-density inversion, exposure, color-mix matrix, and
  retouch operations available through the Tauri bridge.
- Optional resize requests from Tauri are represented as `ExportResolution::Custom { width, height }` and are applied as exact output dimensions during export replay.
- JPEG quality is carried from the Tauri export request into `ExportSpec.jpeg_quality`, used by the Rust JPEG writer, and recorded in export sidecar metadata.
- Cancellation is cooperative at image boundaries.
- RAW/FFF decode behavior is still inherited from `silverturn-app`; unsupported source variants
  must fail through the Rust pipeline instead of being guessed in the Web UI.

## 5.4 Tauri Project Persistence MVP

Tauri project persistence uses a versioned JSON document:

- `ProjectFileV1.schemaVersion` is currently `1`.
- The file stores image records, minimal edit recipes, retouch operations, and export settings.
- Source image bytes are never embedded in the project file.
- File paths are saved as locations only. Runtime `ImageId` values are session-local and are
  re-created on load.
- Each saved image has a `projectImageId` so recipe records can be mapped back to newly assigned
  runtime `ImageId`s during load.
- Missing files do not abort project loading. They are returned as `missingImageIds`; preview/export
  commands can then report normal image/file errors later.
- Unknown schema versions return `unsupportedProjectVersion` rather than panicking.
- `save_project` marks the bridge state clean, while image import, exposure changes, clone source
  changes, retouch operation mutations, and export setting changes mark the UI project state dirty.

This MVP persists only the Tauri bridge state that exists today: exposure, clone source, retouch
operations, image list, and export settings. Full egui production `EditRecipe` persistence should be
connected after recipe ownership is moved out of UI surfaces.

## 6. Error Handling

- `SilverTurnError` (thiserror 派生): I/O, デコード, パイプライン, 設定
- バッチモード: 画像ごとにキャッチ。失敗はログ + 失敗リスト。バッチ全体は続行
- CLI: エラーは stderr に tracing で出力。終了コード: 0=全成功, 1=一部失敗, 2=致命的

## 7. Configuration

```toml
# config.toml
[pipeline]
film_base_method = "auto"     # "auto" | "border" | "manual"
film_base_rgb = [0.0, 0.0, 0.0]  # manual のみ
exposure_black_percentile = 0.001
exposure_white_percentile = 0.999

[output]
format = "tiff16"             # "tiff16" | "tiff8" | "jpeg" | "png"
jpeg_quality = 95

[batch]
max_jobs = 0                  # 0 = auto (num_cpus / 2)
max_memory_gb = 8.0

[sweet_spot]                  # M1
enabled = true
grid_size = 20
```

`ConversionConfig` は TOML から `serde` でデシリアライズ。

## 8. Dependencies

| Crate | Version | License | Purpose |
|---|---|---|---|
| tiff | >=0.9 | MIT | TIFF 16-bit read/write |
| image | 0.25 | MIT/Apache-2.0 | Raster inspect/read/write |
| rayon | 1.10 | MIT/Apache-2.0 | Data parallelism |
| clap | 4.x | MIT/Apache-2.0 | CLI arguments |
| serde + serde_json | 1.x | MIT/Apache-2.0 | Config / metrics serialization |
| toml | 0.8 | MIT/Apache-2.0 | Config file parsing |
| thiserror | 2.x | MIT/Apache-2.0 | Error derivation |
| tracing | 0.1 | MIT | Structured logging |
| tracing-subscriber | 0.3 | MIT | Log formatting |
| criterion | 0.5 | MIT/Apache-2.0 | Benchmarks |
| indicatif | 0.17 | MIT | CLI progress bars |
| egui + eframe | 0.30+ | MIT/Apache-2.0 | GUI (M2) |

GPL 依存なし。LibRaw (M1, CDDL) は feature-gated。



