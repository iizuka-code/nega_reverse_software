# SilverTurn Tauri Product UI

This is the Tauri v2 + Svelte product-UI track. It coexists with the existing egui app while image processing, preview generation, project state, undo/redo, and export replay continue to live in Rust-owned backend code.

Current scope:

- Rust command bridge: `list_images`, `set_image_paths`, `select_image`, `request_preview`,
  `set_exposure`, `set_negative_inversion`, `request_thumbnail`, `request_thumbnails`,
  `set_color_mix_matrix`, `set_inversion_regions`, `set_retouch_tool`,
  `set_clone_source`, `add_clone_operation`, `list_retouch_operations`,
  `select_retouch_operation`, `delete_retouch_operation`, `start_export`, `cancel_export`,
  `list_export_jobs`, `save_project`, `load_project`, `new_project`, `undo_edit_state`, `redo_edit_state`
- Event foundation: `preview://ready`, `preview://failed`, `thumbnail://ready`,
  `thumbnail://failed`
- Export events: `export://started`, `export://progress`, `export://completed`,
  `export://failed`, `export://cancelled`
- TypeScript bridge wrappers in `src/bridge/tauri.ts`
- Minimal AppShell with virtual thumbnail grid, image selection, preview request/status, inspector
  exposure slider, negative-inversion toggle, 3x3 `[R G B] x matrix` color-mix matrix, bounded filmstrip, retouch overlay MVP, export panel, project panel, and
  notifications

Important contracts:

- UI components do not call `invoke` directly. They use `src/bridge/tauri.ts`.
- Preview events carry a local URL/reference and rendered dimensions, not Base64 image bytes.
- Preview events are accepted only when `imageId`, `editRevision`, `previewSize`, and `previewJobId` match the current pending request. Stale events are ignored.
- Preview requests now render PNG cache files through the Rust render path and the TypeScript
  bridge converts their local paths with Tauri `convertFileSrc` before assigning them to `<img>`.
- Thumbnail events carry a local URL/reference and rendered dimensions, not Base64 image bytes.
- Thumbnail events are accepted only when `imageId` still exists and both `editRevision` and `thumbnailJobId` match the loading thumbnail state for that image.
- Thumbnail requests now render small PNG cache files outside the bridge mutex. The grid and
  filmstrip display the rendered thumbnail image when ready.
- The thumbnail grid uses a visible-range + overscan virtual scroll helper and should not render a
  DOM node for every image in a large folder.
- Retouch overlay coordinates are normalized image-space points in the range 0.0-1.0. The Web UI
  converts them to screen-space for brush cursor, clone source marker, operation rings, and guide
  lines.
- Retouch operations are non-destructive command state in the Rust bridge. Preview URLs are
  backend-owned cache references, and preview/export task snapshots pass the same exposure,
  negative-inversion state, inversion regions, color-mix matrix, and retouch operations into the
  Rust render/write path.
- Export job state is owned by the Rust bridge. The Web UI sends start/cancel commands, registers the queued export job immediately after `start_export` returns, and then reconciles progress events from the worker.
- The current export worker writes real output files through `silverturn_app::render_export_image`
  and `silverturn_app::write_export_result`. It snapshots the same per-image `RollProfile` and
  `EditRecipe` as preview: passthrough when inversion is off, neutral-density when inversion is on
  without both regions, and region-density when image/base regions are present. Resize requests are now passed through as exact custom export dimensions, JPEG quality is passed through to the Rust JPEG writer and recorded in sidecar metadata, image-boundary cancellation remains the execution boundary, and the UI now reports a distinct cancelling state until the worker confirms cancellation.
- Preview/thumbnail cache files are written to the OS temp directory and pruned with a bounded PNG
  file count. Preview/thumbnail failures are identity-checked before updating UI state; the current
  failure UI is intentionally minimal and retryable.
- Project files are JSON with `schemaVersion: 1`. They store image paths, minimal edit state,
  per-image inversion regions, retouch operations, and export settings. They do not embed source image bytes.
- Runtime `ImageId` values are session-local. Project load remaps saved project image ids to fresh
  runtime ids and reports missing files without aborting the load.
- Missing project images are listed but disabled. They are excluded from preview requests, thumbnail
  requests, and export requests until relink support exists.
- User-facing bridge errors use stable `AppError` codes such as `invalidImageId`,
  `invalidOperation`, `invalidExportRequest`, `invalidExportJob`, `projectLoadFailed`,
  `projectSaveFailed`, and `unsupportedProjectVersion`.
- Edit history is backend-owned in the Rust bridge. `undo_edit_state` / `redo_edit_state` restore edit recipes and invalidate preview/thumbnail state; the Web UI never stores image buffers or preview URLs in undo snapshots.
- The egui build/test remains available as an internal verification UI while the Tauri product UI reaches parity slice by slice.

Project MVP controls:

- Enter a JSON project path in the Project panel.
- Save writes the current Tauri bridge state and export settings.
- Load restores the image list, exposure values, clone sources, retouch operations, and export
  settings. It also restores the per-image negative-inversion toggle and color-mix matrix.
- New clears the current Tauri project session.

Inversion region MVP controls:

- The Inspector exposes normalized 0.0-1.0 numeric rectangles for image region and film-base region.
- When negative inversion is enabled and both rectangles are present, preview/export requests use `RollProfile::region_color_negative_from_unexposed`.
- If either rectangle is missing, the bridge intentionally falls back to the existing neutral-density inversion behavior instead of guessing a film-base sample.
- The preview overlay can now set image/base rectangles by dragging while the corresponding Inspector mode is active.
- Numeric fields remain available and use the same bridge command as drag selection.
Retouch MVP controls:

- Alt-click the preview area to set a clone source.
- Click the preview area to add a clone target when a source exists.
- Click an operation ring to select it.
- Press Delete / Backspace or use the Inspector button to delete the selected operation.
- Use Edit > Undo / Redo, Ctrl+Z, Ctrl+Y, or Ctrl+Shift+Z to restore backend edit state and regenerate the current preview.

Startup note:

- `src-tauri\target\debug\silverturn-tauri.exe` is a dev binary. If it is opened directly without
  the Vite dev server, the WebView can show `ERR_CONNECTION_REFUSED` for `localhost`.
- For development, run `npm run tauri dev` from this folder.
- For standalone testing, run `npm run tauri build` and open
  `src-tauri\target\release\silverturn-tauri.exe`.

Useful commands from this folder after installing Node dependencies:

```powershell
npm install
npm run build
npm run check
npm run test
npm run tauri dev
npm run tauri build
```






