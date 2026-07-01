# Manual Benchmarks

## Stable Manual QA Procedure

Use this checklist for GUI hardening slices before comparing performance numbers.

### Startup And Project
- Steps: launch the latest standalone build, create a new project, load an existing project JSON,
  then load a project with one intentionally missing source path.
- Expected: the app opens without localhost/dev-server errors in release builds; missing files remain
  listed but are marked as missing and are not previewed, thumbnailed, or exported.
- Metrics: launch to first paint, project load time, missing-file warning visibility.
- Notes: project files store edit state only; source images are not embedded.

### Preview And Thumbnail
- Steps: open 10/30/100 image sets, scroll thumbnails, switch current images repeatedly, and trigger
  preview edits.
- Expected: stale preview/thumbnail events are ignored; current-image preview wins over background
  work; no click is required to continue updates.
- Metrics: first source preview, all visible thumbnails, preview switch latency, stale event count if
  logged.

### Retouch And Undo
- Steps: add a clone stamp, add a heal operation if available, toggle/delete/reorder operations,
  then Undo/Redo several times.
- Expected: operations remain non-destructive; disabled operations are skipped in preview and export;
  Undo restores edit state, not image buffers or textures.
- Metrics: clone stamp to preview visible, Undo to restored preview, memory before/after retouch.

### Export
- Steps: export selected and all available images, cancel a running job, and retry after failure.
- Expected: UI shows queued/running/completed/failed/cancelled events; missing images are not included
  in the request; overlay graphics are not exported.
- Metrics: export throughput, cancel response time, failed job error code/message.

### Quality Gates
- Required automated checks: `cargo fmt --all -- --check`, `cargo check --workspace`,
  `cargo test --workspace`, Tauri Rust tests, `npm run test`, `npm run check`, `npm run build`.
- Optional heavy checks: `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace -- --ignored`, interactive release-build smoke test.

## Session 2026-06-18 Tauri Slice 24 Apple-Style Shell Layout

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: Tauri standalone release build verified
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: unchanged from Slice 23
- Proxy resolution: unchanged from Slice 23
- Test image format: UI shell/static Svelte checks
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Used the supplied `UI例.png` / `無題.svg` composition as the Tauri product UI direction.
2. Reworked `AppShell` into a bright Apple-style shell: top menu pills, left import/files panel,
   central photo preview, bottom preview list, right edit/details stack.
3. Switched Tauri visual tokens from dark to light grey surface colors.
4. Restyled panels, buttons, preview placeholder, thumbnail list, filmstrip, notifications, and
   inspector controls without changing render/export bridge behavior.
5. Documented the visual direction in `docs/ui_architecture_separation.md`.

### Metrics
- Launch to first paint: not measured
- Visual QA screenshot comparison: blocked, no browser/app capture tool was available in this turn
- UI compile/type diagnostics: automated
- Existing store behavior regression: automated

### Result
- Pass/fail: pass for automated checks; visual fidelity needs manual smoke review in the built app
- Observed problems: this slice is a shell/theme pass only. It does not yet polish every inner
  control to native macOS/Apple interaction quality.
- Reproduction steps: launch the standalone Tauri exe, confirm the bright rounded panel layout
  appears, open images, verify preview/thumbnail/export controls still respond.
- Screenshot/video path if any: none
- Hypothesis for next slice: refine the right inspector/detail controls and run a manual visual pass
  after opening a representative RAW folder.

### Verification
- `cargo fmt --all -- --check`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors / 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 23 Color Mix Matrix MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests use debug test profile; standalone release build verified
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: Tauri preview specs unchanged from Slice 22
- Test image format: unit-level render/bridge/project/UI state tests
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Added `EditRecipe::color_mix_matrix` as a preview/export replay parameter.
2. Applied the matrix in the core edit stage after exposure/WB/contrast using `[R G B] x matrix`.
3. Normalized the matrix contract: diagonal values are fixed to `1.0`; off-diagonal values are clamped to `-1.0..=0.0`.
4. Added a Tauri `set_color_mix_matrix` command and per-image bridge state.
5. Added a compact 3x3 matrix control to the Tauri Inspector.
6. Stored and restored the matrix through project recipe DTOs and JSON.

### Metrics
- Launch to first paint: not measured
- Matrix edit to preview visible: not measured
- Preview/export recipe consistency: automated
- Project roundtrip of color-mix matrix: automated

### Result
- Pass/fail: pass for automated verification; manual RAW smoke not run in this slice
- Observed problems: this is CPU edit-stage math in the shared render path. GPU-specialized color
  mix kernels are not implemented in this slice.
- Reproduction steps: open an image, edit one off-diagonal matrix value, confirm preview refreshes,
  save/load a project, and confirm the matrix is restored for the image.
- Screenshot/video path if any: none
- Hypothesis for next slice: add region/base controls for the Tauri inversion path or add a fast
  local edit debounce/cache path for matrix changes if manual latency is too high.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors / 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 22 Minimal Negative Inversion Command

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests use debug test profile; standalone release build verified
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: Tauri preview specs unchanged from Slice 21
- Test image format: unit-level bridge/project/UI state tests
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Added a per-image `set_negative_inversion` Tauri bridge command.
2. Stored the inversion toggle in project recipe DTOs and project JSON.
3. Made preview, thumbnail, and export tasks snapshot the same per-image `RollProfile`.
4. Added an Inspector checkbox that updates the current image, invalidates its thumbnail state, and requests a fresh preview.
5. Kept the slice intentionally minimal: ON uses `RollProfile::neutral_density_default()`, OFF uses `RollProfile::passthrough_preview()`.

### Metrics
- Launch to first paint: not measured
- Toggle to preview visible: not measured
- Preview/export recipe consistency: automated
- Project roundtrip of inversion state: automated

### Result
- Pass/fail: pass for automated checks; manual RAW smoke not run in this slice
- Observed problems: this is not yet the full region/base inversion workflow. It is a neutral-density
  inversion toggle suitable for wiring the Tauri command path.
- Reproduction steps: open an image, toggle `Invert negative`, confirm preview refreshes, save/load a
  project, and confirm the toggle state is restored for the image.
- Screenshot/video path if any: none
- Hypothesis for next slice: add the first real roll-profile controls, likely image/base region or
  the requested 3x3 color-mixing matrix, without breaking preview/export consistency.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `cargo test -p silverturn-tauri-bridge`: pass, 26 tests
- `cargo test --manifest-path apps\silverturn-tauri\src-tauri\Cargo.toml`: pass, 3 tests
- `npm --prefix apps\silverturn-tauri run test`: pass, 9 files / 34 tests
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors / 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable:
  `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 21 Preview Failure And Cache Cleanup MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests use debug test profile; standalone release build pending verification
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: Tauri preview specs unchanged from Slice 20
- Test image format: unit-level preview/thumbnail failure and cache pruning tests
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Reviewed Slice 20's real preview file MVP.
2. Replaced generic preview/thumbnail failure payloads with identity-bearing events.
3. Added Web listeners for `preview://failed` and `thumbnail://failed`.
4. Added stale-safe preview failure acceptance and thumbnail failure cache-state handling.
5. Added preview-pane error state and thumbnail-grid error cells.
6. Added temp preview-cache pruning with a bounded PNG file count and startup/worker cleanup calls.
7. Added Rust and TypeScript tests for the new failure/cache behavior.

### Metrics
- Launch to first paint: not measured
- Preview failure stale rejection: automated
- Thumbnail failure stale rejection and retryability: automated
- Preview cache pruning: automated, keeps PNG count bounded
- Peak memory during preview/thumbnail build: not measured

### Result
- Pass/fail: pending final full verification for this slice
- Observed problems: cache pruning is count-based, not byte-budget-based, and failed preview UI is
  still intentionally minimal.
- Reproduction steps: temporarily load an unsupported/missing image through the Tauri UI and verify
  the current preview shows `Preview failed`, stale failures do not replace newer previews, and
  errored thumbnails are retryable.
- Screenshot/video path if any: none
- Hypothesis for next slice: connect a minimal Tauri inversion command/control now that preview,
  thumbnail, and export all use rendered pixels.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass, 9 files / 34 tests
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors / 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable:
  `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 20 Real Preview File MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests use debug test profile; standalone release build pending verification
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: D3D12 selection is reused through the existing render engine path when available
- Proxy resolution: Tauri MVP preview specs are thumbnail 320/240, fit 1600, full 2400
- Test image format: synthetic TIFF source rendered to PNG preview/thumbnail cache
- Test image count: 2 automated write fixtures
- Average source image resolution: 24x16 and 640x480 automated fixtures

### Test Procedure
1. Read Slice 19 notes and the existing placeholder preview URL implementation.
2. Added `silverturn_app::render_preview_image()` and `write_preview_png()` as app-boundary helpers.
3. Added `PreparedPreviewTask`, `PreparedThumbnailTask`, and real PNG execution helpers in the
   Tauri bridge.
4. Changed Tauri `request_preview`, `request_thumbnail`, and retouch mutation refreshes to spawn
   render workers outside the bridge mutex.
5. Emitted `file://` preview/thumbnail URLs plus rendered dimensions.
6. Updated the Web preview pane to display the real image and use rendered aspect ratio.
7. Updated thumbnail grid and filmstrip to show rendered thumbnail images.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured interactively
- Folder open to all source thumbnails visible: not measured interactively
- Synthetic preview PNG write: automated
- Synthetic thumbnail PNG write: automated
- Preview dimensions preserved in event: automated through DTO/task tests
- Peak memory during preview/thumbnail build: not measured

### Result
- Pass/fail: pass for automated preview/thumbnail write checks and standalone Tauri release build
- Observed problems: preview/thumbnail failure events are emitted but the Web UI does not yet render
  a dedicated failed state. The cache currently uses temp-dir PNG files and does not yet have an LRU
  cleanup policy.
- Reproduction steps: open the standalone Tauri build, load PNG/TIFF/RAW images, select an image,
  and confirm the main preview and thumbnail grid show actual image pixels rather than URL text or
  status words.
- Screenshot/video path if any: none
- Hypothesis for next slice: add preview-cache cleanup/error UI, then connect Tauri inversion
  controls once preview/export both display real rendered pixels.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo test` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run check`: pass after external execution for clean Vite/esbuild loading
- `npm --prefix apps\silverturn-tauri run build`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 19 Export Write MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests use debug test profile; standalone release build pending verification
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: synthetic TIFF source exported through the Tauri bridge
- Test image count: 1 automated write fixture
- Average source image resolution: 16x12 automated fixture

### Test Procedure
1. Read the Slice 18 notes and the export queue placeholder implementation.
2. Connected Tauri `start_export` to prepared export task snapshots instead of placeholder sleeps.
3. Added `PreparedExportTask` and `execute_export_task()` in the Tauri bridge.
4. Replayed each source through `silverturn_app::render_export_image()` and wrote outputs with
   `write_export_result()`.
5. Kept Tauri UI ownership limited to job progress/events; image rendering and output writing stay
   in Rust.
6. Added automated coverage for task preparation, per-image recipe preservation, output path naming,
   and actual output file/sidecar creation.
7. Did not run an interactive GUI export pass in this automated environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Export selected synthetic TIFF to PNG: automated write path covered
- Export throughput: not measured interactively
- Cancel response time: image-boundary cancellation only; not measured interactively
- Failed job error code/message: `exportFailed` added to the stable error-code contract
- Peak memory during export: not measured

### Result
- Pass/fail: pass for automated export write checks and standalone Tauri release build
- Observed problems: Tauri export now writes real files, but it is still an MVP. It uses passthrough roll profile replay plus the Tauri bridge's current exposure/retouch state. Custom resize requests and JPEG quality now flow through the Rust export path, with sidecar metadata recording both settings.
- Reproduction steps: open the standalone Tauri build, load a small PNG/TIFF/RAW, choose an output
  folder and format, start export, and confirm the output file plus color metadata sidecar appear.
- Screenshot/video path if any: none
- Hypothesis for next slice: connect Tauri preview URLs to real preview files/cache so preview and
  export are both backed by rendered pixels rather than placeholder preview references.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo test` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run check`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 18 Quality Hardening

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests used debug test profile; standalone release build completed
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: synthetic render tests plus Tauri DTO/project state
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 18 prompt.
2. Audited `unwrap` / `expect` / `panic` occurrences with focus on runtime GUI/project/export paths.
3. Added `ImageRecordDto.missing` so project-loaded missing files are visible to the Web UI.
4. Filtered missing images out of Tauri preview selection, thumbnail requests, and export requests.
5. Added preview/export consistency tests for retouch operations.
6. Added AppError code contract coverage.
7. Did not run an interactive GUI pass in this automated environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Project load with missing file: automated DTO/UI-state guard only
- Preview/export consistency: automated synthetic tests
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured

### Result
- Pass/fail: pass for automated quality checks and standalone Tauri release build
- Observed problems: manual release-build smoke testing is still required for real RAW/project/export
  workflows.
- Reproduction steps: load a project with at least one missing source path, confirm missing files are
  disabled in grid/filmstrip and excluded from export; run a clone/heal retouch preview and export.
- Screenshot/video path if any: none
- Hypothesis for next slice: connect Tauri export to the full production render/write pipeline after
  the quality gates remain stable.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo test -p silverturn-tauri-bridge`: pass
- `cargo test -p silverturn-core --test render_pipeline`: pass
- `cargo test` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run check`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 17 Project Persistence MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests used debug test profile; standalone release build completed
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: Tauri project JSON state
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 17 prompt.
2. Added `ProjectFileV1` with `schemaVersion: 1`.
3. Added bridge save/load/new project state methods and Tauri commands.
4. Persisted image paths, exposure values, clone source, retouch operations, and export settings.
5. Added missing-file load reporting and unsupported schema error handling.
6. Added Tauri `ProjectPanel` and UI state mapping helpers.
7. Did not run an interactive GUI save/load pass in this automated environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated persistence tests and standalone Tauri release build
- Observed problems: project persistence currently targets the Tauri MVP state, not the full egui production `EditRecipe`.
- Reproduction steps: open the standalone Tauri build, load images, change exposure / add retouch operations / adjust export settings, save project, create new project, load project, confirm restored state.
- Screenshot/video path if any: none
- Hypothesis for next slice: hardening should verify project save/load with real interactive flows, then connect persistence to the production recipe/export replay model.

### Verification
- `cargo test -p silverturn-tauri-bridge`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass
- `npm --prefix apps\silverturn-tauri run check`: pass
- `cargo check` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo test` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass after external execution because sandbox blocked esbuild child process with `spawn EPERM`
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone executable: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 16 Export Queue MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests used debug test profile; standalone release build completed
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: Tauri export queue placeholder path
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 16 prompt.
2. Added Rust bridge export DTOs, job state, validation, start/cancel/list methods, and progress event payloads.
3. Added Tauri commands and export event emission.
4. Added Web UI ExportPanel and notification surface.
5. Added TypeScript export queue and notification helpers with unit tests.
6. Did not run an interactive GUI export pass in this automated environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: Tauri export queue currently emits progress/cancel/error events but is not yet connected to real full-resolution render/write output.
- Reproduction steps: open the standalone Tauri build, load images, choose export scope/output/format, start export, observe progress, try cancel.
- Screenshot/video path if any: none
- Hypothesis for next slice: project/session persistence should save image list, edit state, retouch operations, and export settings before real export replay is wired into Tauri.

### Verification
- `cargo test -p silverturn-tauri-bridge`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass
- `npm --prefix apps\silverturn-tauri run check`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass
- `cargo check` in `apps/silverturn-tauri/src-tauri`: pass after fixing worker lock lifetime
- `cargo test` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone exe: `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-18 Tauri Slice 15 Retouch Overlay MVP

### Environment
- Date: 2026-06-18
- Git commit: unavailable in the current workspace (`git status` reports this root is not a git repository)
- Build profile: automated tests used debug test profile; standalone release build pending at this entry point
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: placeholder Tauri preview URL surface
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read the previous slice notes and Slice 15 prompt.
2. Added Tauri bridge retouch DTOs and commands for clone source, operation add/list/select/delete.
3. Added normalized preview coordinate transform helpers and hit-test helpers with unit tests.
4. Added Tauri preview overlay drawing for brush cursor, clone source marker, clone target rings,
   selection highlight, disabled operation styling, and source-target guide line.
5. Wired Alt-click source selection, normal click clone operation creation, operation click select,
   and Delete/Backspace or Inspector button delete.
6. Did not run an interactive GUI pass in this automated environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; retouch preview refresh uses edit revision events
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: Tauri retouch operation state is now connected, but real pixel compositing into preview/export is still future work
- Reproduction steps: open the standalone Tauri build, load images, Alt-click preview area to set clone source, click to add operation, click ring to select, press Delete to remove
- Screenshot/video path if any: none
- Hypothesis for next slice: connect bridge retouch operations to a backend preview/export render path, keeping overlay state and pixel operation replay separate.

### Verification
- `cargo test -p silverturn-tauri-bridge`: pass
- `npm --prefix apps\silverturn-tauri run test`: pass
- `npm --prefix apps\silverturn-tauri run check`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `cargo check` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo test` in `apps/silverturn-tauri/src-tauri`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass
- Standalone exe: `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

Manual benchmark entries are required for GUI stability work that touches undo, thumbnails, preview rendering, cache invalidation, async processing, or memory retention. Keep measurements reproducible enough to compare one slice against the next.

## Session 2026-06-15 Tauri Thumbnail Grid Slice 14

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug checks/tests plus Tauri frontend build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not connected in this Tauri slice
- Proxy resolution: thumbnail/fit placeholders
- Test image format: bridge-level paths only; no production thumbnail render yet
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 14 from `silverturn_slice5_and_future_prompts.md`.
2. Added `request_thumbnail`, `request_thumbnails`, and `thumbnail://ready` to the Tauri Rust bridge.
3. Added TypeScript thumbnail state keyed by `ImageId`, with edit-revision stale event rejection.
4. Added a pure virtual-scroll helper that returns visible range plus overscan.
5. Added keyboard navigation helper for left/right/up/down/home/end selection.
6. Replaced the left placeholder list with a virtual `ThumbnailGrid`.
7. Replaced the bottom status-only panel with a bounded `Filmstrip` around the selected image.
8. Kept thumbnail payloads as URL/reference placeholders; no Base64 image bytes are sent over IPC.
9. Did not run manual Tauri interaction with real RAW images in this environment.

### Metrics
- Launch to first paint: not measured interactively
- Folder open to current source preview visible: placeholder bridge only
- Folder open to all source thumbnails visible: placeholder thumbnail events only
- Inversion click to current processed preview visible: not implemented in Tauri slice
- Inversion click to all processed thumbnails visible: not implemented in Tauri slice
- Ctrl+Z to source preview visible without click: not implemented in Tauri slice
- Ctrl+Z to all source thumbnails restored: not implemented in Tauri slice
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not applicable; stale thumbnail event tests pass
- Any mixed source/processed thumbnails? not applicable
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured
- Tauri Web build size: `index.html` 0.39 kB, CSS 3.10 kB, JS 52.50 kB

### Result
- Pass/fail: pass for Slice 14 automated checks; manual product workflow remains future work
- Observed problems: thumbnails are still placeholder URL references, not decoded image files; this is
  intentional until backend-owned preview/thumbnail file handles are connected.
- Reproduction steps: load several paths through the Tauri app, scroll the left thumbnail grid, and
  verify only visible range + overscan gets requested; use arrow keys to change selected image.
- Screenshot/video path if any: none
- Hypothesis for next slice: Tauri retouch overlay can reuse the ImageId selection, stale preview
  contract, and bounded visual surfaces introduced here.

### Verification
- `npm --prefix apps\silverturn-tauri run test`: pass, 12 Vitest tests
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors, 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `cargo test -p silverturn-tauri-bridge`: pass, 7 tests
- `cargo fmt --all -- --check`: pass
- `cargo check` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo test` in `apps\silverturn-tauri\src-tauri`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass; built
  `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-15 Tauri AppShell Slice 13

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug checks/tests plus Tauri release build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not connected in this Tauri slice
- Proxy resolution: placeholder `fit`
- Test image format: bridge-level paths only; no production RAW render yet
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Reviewed the user screenshot showing `ERR_CONNECTION_REFUSED` in the Tauri window.
2. Confirmed this is expected when opening `src-tauri\target\debug\silverturn-tauri.exe` directly
   without the Vite dev server; standalone use requires `npm run tauri build`.
3. Connected the Svelte AppShell to the bridge through service functions rather than direct component
   `invoke` calls.
4. Added file dialog loading, list refresh without reopening the dialog, image selection, preview
   request, `preview://ready` listener, and stale event rejection.
5. Added a minimal exposure slider command that bumps the selected image edit revision and requests a
   new preview.
6. Kept preview payload as a URL/reference placeholder; no Base64 image bytes or production RAW pixels
   are sent through WebView IPC.
7. Built a standalone Tauri release exe so the next manual test does not depend on localhost.

### Metrics
- Launch to first paint: not measured interactively
- Folder open to current source preview visible: placeholder bridge only
- Folder open to all source thumbnails visible: not implemented in Tauri slice
- Inversion click to current processed preview visible: not implemented in Tauri slice
- Inversion click to all processed thumbnails visible: not implemented in Tauri slice
- Ctrl+Z to source preview visible without click: not implemented in Tauri slice
- Ctrl+Z to all source thumbnails restored: not implemented in Tauri slice
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? automated stale preview event tests pass
- Any mixed source/processed thumbnails? not applicable
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured
- Tauri Web build size: `index.html` 0.39 kB, CSS 2.11 kB, JS 41.81 kB

### Result
- Pass/fail: pass for Slice 13 automated checks and standalone release build; manual product workflow
  remains future work
- Observed problems: `npm install` reports 7 vulnerabilities (2 moderate, 4 high, 1 critical). No
  automatic audit fix was applied because it may change the frontend dependency graph.
- Reproduction steps: open the debug exe directly to reproduce `localhost` refusal; use
  `npm run tauri dev` for dev mode or open
  `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe` after `npm run tauri build`
  for standalone mode.
- Screenshot/video path if any:
  `C:\Users\windo\AppData\Local\Temp\codex-clipboard-23777311-8897-480a-8b0b-a4e754634963.png`
- Hypothesis for next slice: replace placeholder preview URLs with backend-owned preview file/cache
  handles while keeping ImageId/EditRevision validation and no large image bytes in IPC.

### Verification
- `npm --prefix apps\silverturn-tauri install`: pass with network access; reports 7 vulnerabilities
- `npm --prefix apps\silverturn-tauri run test`: pass, 4 Vitest tests
- `npm --prefix apps\silverturn-tauri run check`: pass, 0 errors, 0 warnings
- `npm --prefix apps\silverturn-tauri run build`: pass
- `cargo check --config net.offline=false` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo test --config net.offline=false` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo fmt --all -- --check`: pass
- `cargo fmt --all -- --check` in `apps\silverturn-tauri\src-tauri`: pass
- `cargo check --workspace`: pass
- `cargo test -p silverturn-tauri-bridge`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass
- `npm --prefix apps\silverturn-tauri run tauri build`: pass; built
  `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`

## Session 2026-06-15 Tauri Bridge Slice 12

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build plus Vite production build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured interactively
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 12 in `silverturn_slice5_and_future_prompts.md`.
2. Added `crates/silverturn-tauri-bridge` as a workspace crate for DTOs and minimal session bridge state.
3. Added `apps/silverturn-tauri` with Tauri v2 + Svelte + TypeScript + Vite scaffold.
4. Added Rust command foundation: `list_images`, `set_image_paths`, `select_image`, and `request_preview`.
5. Added event foundation: `preview://ready` with URL/reference payload instead of Base64 image bytes.
6. Added TypeScript bridge wrappers in `src/bridge/tauri.ts`; Svelte components do not call `invoke` directly.
7. Added minimal AppShell with image list, preview, inspector, and filmstrip placeholders.
8. Reused the existing SilverTurn icon asset for Tauri `icon.png` / `icon.ico`.
9. Did not run interactive Tauri desktop UI manually; this slice verifies scaffold build/test only.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured
- Tauri Web build size: `index.html` 0.39 kB, CSS 1.80 kB, JS 42.03 kB

### Result
- Pass/fail: pass for scaffold verification; manual Tauri UI workflow still required in later slices
- Observed problems: `npm install` reported 4 high-severity audit findings in transitive frontend dependencies; no automatic `npm audit fix` was applied because it may introduce breaking changes
- Reproduction steps: from `apps/silverturn-tauri`, run `npm run build` and `npm run check`; from `apps/silverturn-tauri/src-tauri`, run `cargo check`, `cargo test`, and `cargo build`
- Screenshot/video path if any: none
- Hypothesis for next slice: connect the Tauri AppShell to real preview-ready output from the backend rather than a placeholder URL, while keeping large image bytes out of IPC payloads.

### Verification
- `npm --prefix apps\silverturn-tauri install`: pass
- `npm --prefix apps\silverturn-tauri run build`: pass with escalated execution because sandboxed esbuild spawn returned `EPERM`
- `npm --prefix apps\silverturn-tauri run check`: pass with escalated execution; 0 errors, 0 warnings
- `cargo check` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo test` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo build` in `apps/silverturn-tauri/src-tauri`: pass
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-tauri-bridge`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 Preview Revision Slice 11

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured interactively
- Proxy resolution: not measured interactively
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 11 in `silverturn_slice5_and_future_prompts.md`.
2. Added `EditRevision`, `PreviewSize`, `PreviewCacheKey`, and `PreviewJobId` to the UI app value types.
3. Changed the processed preview cache from `HashMap<PathBuf, ...>` to `HashMap<PreviewCacheKey, ...>`.
4. Added per-image edit revisions keyed by `ImageId`; invalidation and Undo/Redo restore paths increment the current image revision.
5. Added expected `PreviewCacheKey` and `PreviewJobId` to active processed preview render state.
6. Made current processed preview responses compare the returned path's current key against the key captured at request time before texture upload/cache insertion.
7. Kept recipe/roll/profile/proxy checks through `ProcessedPreviewCacheIdentity`, so cache hits require both the session preview key and render identity to match.
8. Updated architecture docs to describe the two-layer cache identity and stale async result guard.
9. Did not run interactive GUI RAW/manual timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively
- Ctrl+Z to all source thumbnails restored: not measured interactively
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; stale async processed preview responses are now rejected by `PreviewCacheKey`
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated Slice 11 checks; manual GUI observation still required
- Observed problems: none in automated checks
- Reproduction steps: load several RAW files, start processed preview generation, change an edit/proxy setting or Undo before the old render returns, then verify the old result does not replace the new preview.
- Screenshot/video path if any: none
- Hypothesis for next slice: Tauri bridge work can consume the new `ImageId` / preview revision / job generation contract, but `per_image_controls`, thumbnail texture maps, and backend path events still need later migration away from path-keyed UI ownership.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-ui preview_cache`: pass
- `cargo test -p silverturn-ui preview_result_key_accepts_only_matching_generation`: pass
- `cargo check -p silverturn-ui`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 ImageId Retouch State Slice 10

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured interactively
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 10 in `silverturn_slice5_and_future_prompts.md`.
2. Strengthened `ImageStore` with `insert_path`, `get`, `get_mut`, `id_for_path`, `path_for_id`, and `iter` helpers.
3. Migrated egui per-image clone/heal operation maps from `HashMap<PathBuf, ...>` to `HashMap<ImageId, ...>`.
4. Updated Undo snapshot capture/restore so retouch operation maps are stored by `ImageId` and retained only for image ids in the restored loaded set.
5. Updated export and current preview recipe wiring to resolve operation lists through `ImageStore` when starting from a path.
6. Left path-keyed `per_image_controls`, thumbnail texture maps, processed preview cache, and backend path events for later slices.
7. Did not run interactive GUI RAW/manual timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Retouch operation lookup by ImageId: covered by automated helper/build checks, not timed
- Ctrl+Z after retouch state changes: not measured interactively
- Export with per-image retouch operations: wiring updated; full manual export not measured
- Peak memory during retouch operation storage: not measured
- Any stale processed preview shown? not measured interactively
- Any required click to refresh? not measured interactively

### Result
- Pass/fail: pass for automated Slice 10 checks; manual GUI observation still required
- Observed problems: none in automated checks
- Reproduction steps: load a folder, create clone/heal operations on different images, navigate, Undo/Redo, and export; verify retouch state follows the selected image id rather than filename-only lookup
- Screenshot/video path if any: none
- Hypothesis for next slice: preview cache should move to `ImageId + edit_revision + preview_size` so stale async results cannot overwrite current display.

### Verification
- `cargo fmt --all -- --check`: pass after applying `cargo fmt --all`
- `cargo test -p silverturn-app image_store`: pass
- `cargo test -p silverturn-ui retouch`: pass
- `cargo test -p silverturn-ui image`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 Retouch Operation List Slice 9

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured interactively
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 9 in `silverturn_slice5_and_future_prompts.md`.
2. Added `enabled` metadata to `CloneOperation` and `HealOperation` with default `true` for older serialized data.
3. Updated recipe hashing and the `Retouched` render stage so disabled operations are skipped in preview/export and cache identity changes when visibility changes.
4. Added an Inspector retouch list for the current image. Rows can select operations, toggle visibility, delete operations, and move operations up/down within their tool list.
5. Kept the current low-risk ordering contract: clone operations can reorder against clone operations, heal operations against heal operations, and render/export still applies all clone operations before all heal operations.
6. Updated overlay rendering so disabled operations are dimmed while remaining selectable from the operation list.
7. Did not run interactive GUI RAW/manual retouch timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Retouch list selection to preview update: not measured interactively
- Enabled toggle to processed preview update: not measured interactively; automated render tests cover disabled skip
- Operation reorder to processed preview update: not measured interactively; helper bounds covered by unit test
- Ctrl+Z after enable/delete/reorder: not measured interactively; code path pushes existing undo snapshots before metadata mutation
- Export visibility/order consistency: shared `EditRecipe` replay covers enabled skip and per-tool ordering; full manual export not measured
- Peak memory during retouch list edits: not measured
- Any stale processed preview shown? not measured interactively
- Any required click to refresh? not measured interactively

### Result
- Pass/fail: pass for automated Slice 9 checks; manual GUI observation still required
- Observed problems: `retouch_move_target()` initially used eager `then_some(index - 1)` and underflowed at index 0; fixed with `checked_sub(1)`
- Reproduction steps: create clone/heal stamps, use the Inspector retouch list to select, hide/show, delete, move up/down, then verify preview/export and Ctrl+Z/Redo
- Screenshot/video path if any: none
- Hypothesis for next slice: a future unified `retouch_operations` list is needed for cross-tool ordering and grouped stroke list rows; current split model is intentionally per-tool only.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core clone --lib`: pass
- `cargo test -p silverturn-core heal --lib`: pass
- `cargo test -p silverturn-ui retouch`: pass after the `checked_sub(1)` fix
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 Heal Brush Slice 8

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 8 in `silverturn_slice5_and_future_prompts.md`.
2. Added `EditRecipe.heal_operations` and included it in recipe hashing/change detection.
3. Added a CPU heal MVP in the `Retouched` stage after clone operations.
4. Added egui tool selection for Clone/Heal while reusing the existing non-destructive brush input model.
5. Added per-image heal operations, Undo snapshot persistence, preview recipe wiring, export recipe wiring, overlay display, selection, deletion, editing, and handle drag support for individual heal stamps.
6. Did not run interactive GUI RAW/manual retouch timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Heal click to processed preview visible: not measured interactively
- Heal drag stroke to final processed preview visible: not measured interactively
- Ctrl+Z after heal create/edit/delete: not measured interactively; code path uses existing operation snapshot model
- Preview/export heal consistency: covered by shared recipe/render stage wiring; full manual export not measured
- Peak memory during heal brush use: not measured
- Any stale processed preview shown? not measured interactively
- Any required click to refresh? not measured interactively

### Result
- Pass/fail: pass for automated Slice 8 checks; manual GUI observation still required
- Observed problems: none in the scoped implementation so far
- Reproduction steps: choose Heal in the retouch section, enable the retouch brush, set a clean source, click or drag over dust, edit/delete the selected heal stamp, then verify Ctrl+Z/Redo and export replay
- Screenshot/video path if any: none
- Hypothesis for next slice: Slice 9 should introduce a retouch operation list so clone/heal visibility, order, and stroke grouping can be managed explicitly.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core heal --lib`: pass
- `cargo test -p silverturn-core clone --lib`: pass
- `cargo test -p silverturn-ui retouch`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 Retouch Abstraction Slice 7

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 7 in `silverturn_slice5_and_future_prompts.md`.
2. Added `RetouchTool`, `RetouchOperation`, `RetouchStrokeId`, and a `HealOperation` skeleton in core render types.
3. Kept `EditRecipe.clone_operations` as the production render/export source of truth.
4. Renamed UI retouch selection variants from clone-specific targets to generic operation/stroke targets.
5. Moved the central overlay hit-test helper toward retouch-generic naming without changing overlay output.
6. Did not run interactive GUI RAW/manual retouch timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Clone output before/after abstraction: covered by existing automated clone/render tests, not measured interactively
- Heal rendering: not implemented in Slice 7
- Ctrl+Z after clone operation/stroke edits: not measured interactively; existing undo paths are unchanged
- Any stale processed preview shown? not measured interactively
- Any required click to refresh? not measured interactively

### Result
- Pass/fail: pass for automated Slice 7 checks; manual GUI observation still required
- Observed problems: none in the scoped refactor so far
- Reproduction steps: run clone single stamp, continuous stroke, Shift+click stroke selection, stroke edit/delete, Undo/Redo; verify output matches Slice 6 behavior
- Screenshot/video path if any: none
- Hypothesis for next slice: Slice 8 can add HealOperation rendering/UI without rewriting clone render/export.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core clone --lib`: pass
- `cargo test -p silverturn-ui clone`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-15 Clone Brush Slice 6

### Environment
- Date: 2026-06-15
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read Slice 6 in `silverturn_slice5_and_future_prompts.md`.
2. Added `SelectedRetouchTarget` to distinguish individual clone stamps from full clone strokes.
3. Added stroke grouping helpers for lookup, removal, update, and selection summary.
4. Added Shift+click stroke selection while preserving normal-click individual operation selection.
5. Added selected-stroke overlay highlighting and Inspector stroke delete / radius / feather / opacity bulk edit.
6. Did not run interactive GUI RAW/manual retouch timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Clone stroke Shift+click selection latency: not measured interactively
- Stroke delete to processed preview visible: not measured interactively
- Stroke bulk edit to processed preview visible: not measured interactively
- Ctrl+Z after stroke delete/bulk edit: not measured interactively; code path uses one snapshot per command/slider gesture
- Peak memory during clone stroke editing: not measured
- Any stale processed preview shown? not measured interactively
- Any required click to refresh? not measured interactively

### Result
- Pass/fail: pass for automated Slice 6 checks; manual GUI observation still required
- Observed problems: none in automated clone helper tests
- Reproduction steps: create a drag clone stroke, Shift+click any stamp in that stroke, adjust stroke radius/feather/opacity, delete stroke, then verify Ctrl+Z/Redo restore the group
- Screenshot/video path if any: none
- Hypothesis for next slice: Slice 7 should abstract clone-specific selection/overlay into retouch-tool structures before adding HealOperation.

### Verification
- `cargo test -p silverturn-ui clone`: pass
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-14 Clone Brush Slice 5

### Environment
- Date: 2026-06-14
- Git commit: unavailable in this workspace (`git status` reports no repository at the root)
- Build profile: debug tests/build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured interactively
- Test image count: not measured interactively
- Average source image resolution: not measured

### Test Procedure
1. Read `silverturn_slice5_and_future_prompts.md` and confirmed Slice 5 is the next scoped change.
2. Added `CloneStrokeId` plus optional `stroke_id` / `stroke_index` metadata to `CloneOperation`.
3. Added active clone-stroke UI state, stroke ID generation, source-target offset preservation, and brush spacing ratio.
4. Updated preview pointer handling so selected operation handles and target selection keep priority over new stroke creation.
5. Added continuous drag sampling helper tests and clone-stroke metadata tests.
6. Did not run interactive GUI RAW/manual retouch timing in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Clone click to processed preview visible: not measured interactively
- Clone drag stroke to final processed preview visible: not measured interactively
- Ctrl+Z to remove full clone stroke: not measured interactively; implementation captures one snapshot before stroke creation
- Ctrl+Y / Ctrl+Shift+Z to restore full clone stroke: not measured interactively
- Peak memory during clone brush use: not measured
- Any stale processed preview shown? not measured interactively
- Any mixed source/processed thumbnails? not applicable
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated Slice 5 checks; manual GUI observation still required
- Observed problems: none in automated clone/core tests
- Reproduction steps: enable clone brush, click clean source, drag over dust; Ctrl+Z once should remove every stamp from the drag stroke, Redo once should restore them
- Screenshot/video path if any: none
- Hypothesis for next slice: stroke-level selection/deletion/editing should use `CloneStrokeId`; current Slice 5 still edits/deletes individual `CloneOperation` entries.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core clone --lib`: pass
- `cargo test -p silverturn-ui clone`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session Template

### Environment
- Date:
- Git commit:
- Build profile:
- OS:
- CPU:
- GPU:
- RAM:
- Display scale:
- GPU backend setting:
- Proxy resolution:
- Test image format:
- Test image count:
- Average source image resolution:

### Test Procedure
1. Launch application.
2. Open test folder.
3. Wait until first source preview appears.
4. Wait until all source thumbnails appear.
5. Run neutral inversion or region-density inversion.
6. Wait until current processed preview appears.
7. Wait until all processed thumbnails appear.
8. Press Ctrl+Z.
9. Do not click anything.
10. Observe whether source preview and source thumbnails return automatically.
11. Repeat inversion and Undo 3 times.
12. Navigate between images during/after processing if allowed by current lifecycle policy.

### Metrics
- Launch to first paint:
- Folder open to current source preview visible:
- Folder open to all source thumbnails visible:
- Inversion click to current processed preview visible:
- Inversion click to all processed thumbnails visible:
- Ctrl+Z to source preview visible without click:
- Ctrl+Z to all source thumbnails restored:
- Peak memory during source thumbnail build:
- Peak memory during processed batch:
- Memory after processed batch:
- Memory after Ctrl+Z:
- Memory after second inversion:
- Any stale processed preview shown? yes/no
- Any mixed source/processed thumbnails? yes/no
- Any required click to refresh? yes/no
- Any wrong image displayed? yes/no

### Result
- Pass/fail:
- Observed problems:
- Reproduction steps:
- Screenshot/video path if any:
- Hypothesis for next slice:

## Fixed Comprehensive Regression Procedure

Use this procedure for every GUI stability regression run after Slice 10. Record 10-image, 30-image,
and 100-image-equivalent sets separately when possible. If the machine cannot fit a 100-image RAW
set in memory, use a smaller real set and note the limit.

1. Launch the RAW-capable debug build.
2. Open a folder of supported RAW/raster images.
3. Measure time to first current source preview.
4. Measure time to all source thumbnails.
5. Select image region and film-base/base-region as needed.
6. Run neutral inversion or region-density inversion.
7. Measure time to current processed preview.
8. Wait for processed thumbnails and record whether any source/processed thumbnails mix incorrectly.
9. Navigate during `ProcessingLoadedSet` or `ApplyingCurrentEditToAll`; confirm cached processed, source preview, source thumbnail, or placeholder is shown without allowing destructive edit/export/open operations.
10. Press Ctrl+Z and do not click. Confirm source preview and source thumbnails restore without user input.
11. Repeat inversion and Undo 3 times; record stale previews, wrong images, required clicks, and memory after each cycle.
12. Change proxy resolution after processing; confirm processed cache invalidates and regenerated previews follow the new proxy setting.
13. Export current and loaded set; confirm export uses original-source replay and the displayed/current edit controls.
14. Start a processed batch, then Cancel or Ctrl+Z mid-batch; measure time until UI settles and verify late processed thumbnails/previews are ignored.
15. Close the app; confirm shutdown does not hang and memory/GPU resources are released.

### Required Manual Metrics
- Test set size: 10 / 30 / 100-equivalent
- First source preview latency
- All source thumbnail latency
- Current processed preview latency
- All processed thumbnail latency
- Ctrl+Z restore latency without click
- Cancel-to-settled latency
- Export throughput and final dimensions
- Peak memory during source thumbnails
- Peak memory during processed batch
- Memory after Ctrl+Z
- Memory after repeated inversion/Undo
- GPU backend selected / fallback reason if any

## Stabilization Rollup Through Slice 10

### Improved
- Slice 1: repaint continuation is scheduled after user actions and deferred render scheduling, reducing the "click required to refresh" class of bugs.
- Slice 2: Undo restores editing/session state and per-image controls, not image buffers or textures.
- Slice 3: source thumbnails and processed thumbnails are stored separately; processed mode fallback to source thumbnails is display-only.
- Slice 4: processed preview cache entries require full identity match instead of path-only reuse.
- Slice 5: processed preview cache now has approximate byte accounting and LRU-style eviction, with current/nearby images protected first.
- Slice 6: current source/processed preview requests outrank batch thumbnail/prefetch work.
- Slice 7: lifecycle policy allows navigation during long processed/apply-all jobs while blocking destructive operations.
- Slice 8: processed render and prefetch cancellation can stop at render-stage and tile boundaries; late results are guarded by content IDs.
- Slice 9: export controls fallback matches the current visible controls, and failed region-density validation no longer mutates controls.

### Remaining Design Debt
- Tile-level cancel exists as a foothold, but decode, proxy generation, and GPU dispatch calls still stop only at their current API boundary.
- GPU memory tracking is diagnostic-oriented; UI cache budgets still use estimates rather than live GPU texture memory.
- Full OriginalRaw processed preview cache policy remains conservative and may evict aggressively; real memory traces are still required.
- Export pipeline consistency has automated tests for original-source replay, but manual full-resolution RAW export timing and color checks remain required.
- Watch folder interaction with Undo, queued export, and shutdown needs a dedicated manual regression run.
- Manual benchmark entries still lack real timing/memory measurements for 10/30/100-image RAW sets.

## Session 2026-06-13 Clone Brush Slice 2

### Environment
- Date: 2026-06-13
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: synthetic buffers and unit-level UI recipe/export routing
- Test image count: synthetic/unit tests only
- Average source image resolution: not measured

### Test Procedure
1. Added `CloneOperation` and `OperationId` to the core render recipe model.
2. Stored manual clone-brush operations as per-image non-destructive UI state.
3. Added a minimal clone-brush UI mode: first preview click sets the source point, later clicks add circular target stamps.
4. Routed clone operations through preview recipe construction and export replay.
5. Kept clone operations out of `ImageBuffer`, `TextureHandle`, and preview thumbnail/source caches.
6. Added unit tests for operation normalization, recipe hash/change detection, pixel blending, recipe conversion, and export grouping.
7. Did not run an interactive RAW GUI clone-brush timing pass in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Clone source click to source point set: not measured interactively
- Clone target click to processed preview refresh: not measured interactively
- Ctrl+Z to clone operation removed without click: not measured interactively; Undo stores operation state only
- Export replay with clone operation: not measured interactively; export recipe routing covered by unit tests
- Peak memory during clone brush use: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual RAW GUI retouch/export observation still required
- Observed problems: previous implementation had no non-destructive manual retouch command, so dust cleanup could only be simulated outside the edit recipe
- Reproduction steps: enable Clone Brush, click source point, click target dust spot, Undo, then export current image and compare preview/export placement
- Screenshot/video path if any: none
- Hypothesis for next slice: if retouch feels slow, the likely cost is full processed-preview regeneration after each click; stroke coalescing and preview-only debounce should be considered before GPU optimization.

### Verification
- `cargo test -p silverturn-core clone --lib`: pass
- `cargo test -p silverturn-ui`: pass

## Session 2026-06-14 Clone Brush Slice 3

### Environment
- Date: 2026-06-14
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: unit-level overlay/hit-test and UI history checks
- Test image count: synthetic/unit tests only
- Average source image resolution: not measured

### Test Procedure
1. Added clone-brush preview overlay data separate from the core `CloneOperation` model.
2. Drew brush cursor, current clone source marker, per-operation source/target markers, target radius rings, and guide lines.
3. Added target-marker hit testing in preview coordinates; selecting a marker does not create a new operation.
4. Added selected-operation state to the UI, with Inspector display for source, target, radius, feather, and opacity.
5. Added deletion of only the selected `CloneOperation`; delete pushes an undo snapshot and invalidates only processed preview state.
6. Added a lightweight redo stack using the same `UndoSnapshot` contract. Redo stores no image buffers, textures, or cache entries.
7. Added unit tests for clone-marker hit testing.
8. Did not run an interactive RAW GUI clone-brush overlay/export pass in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Clone overlay hover cursor latency: not measured interactively
- Clone marker click to selected-operation display: not measured interactively
- Selected clone delete to processed preview refresh: not measured interactively
- Ctrl+Z after selected clone delete: not measured interactively; uses UndoSnapshot state restore
- Ctrl+Y / Ctrl+Shift+Z redo after Undo: not measured interactively; redo stack added
- Peak memory during clone overlay use: not measured
- Any stale processed preview shown? not measured
- Any wrong clone operation selected? not measured interactively; nearest-target hit-test covered by unit tests

### Result
- Pass/fail: pass for automated verification; manual RAW GUI overlay/selection/export observation still required
- Observed problems: Slice 2 clone operations were non-destructive but invisible and could only be cleared as a whole
- Reproduction steps: enable Clone Brush, add multiple stamps, click a target marker to select it, delete selected, Undo, Redo, then export current image and compare preview/export placement
- Screenshot/video path if any: none
- Hypothesis for next slice: remaining usability gaps are continuous brush strokes, drag repositioning, and preview debouncing; these should remain command-based and avoid baking pixels into source caches.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-ui clone_hit_test`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-14 Clone Brush Slice 4

### Environment
- Date: 2026-06-14
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: unit-level operation replacement and preview-handle routing
- Test image count: synthetic/unit tests only
- Average source image resolution: not measured

### Test Procedure
1. Added selected-operation adjustment sliders for radius, feather, and opacity.
2. Added id-based `CloneOperation` replacement with normalization instead of recreating unrelated operations.
3. Added draggable preview handles for the selected operation's source and target points.
4. Routed handle drags into normalized source/target coordinate updates.
5. Captured Undo at clone-operation slider edit start or handle drag start; Redo reuses the same `UndoSnapshot` contract.
6. Kept preview/export replay on the same `CloneOperation` list, so export receives edited values automatically.
7. Did not run an interactive RAW GUI clone-handle/export pass in this environment.

### Metrics
- Selected radius/feather/opacity edit to preview refresh: not measured interactively
- Source handle drag to preview refresh: not measured interactively
- Target handle drag to preview refresh: not measured interactively
- Undo after handle drag: not measured interactively
- Redo after clone operation edit: not measured interactively
- Export replay with edited clone operation: not measured interactively; recipe routing unchanged and id replacement covered by unit tests
- Peak memory during selected clone editing: not measured
- Any stale processed preview shown? not measured

### Result
- Pass/fail: pass for automated verification; manual RAW GUI handle-drag/export observation still required
- Observed problems: Slice 3 allowed selection and deletion, but modifying a stamp required clearing/recreating it
- Reproduction steps: add a clone stamp, select it, adjust radius/feather/opacity, drag source and target handles, Undo, Redo, then export current image and compare preview/export placement
- Screenshot/video path if any: none
- Hypothesis for next slice: if editing feels slow, debounce processed-preview refresh during drag while keeping final export replay exact.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-ui clone`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass

## Session 2026-06-11 Slice 9

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `request_export_loaded()` and `request_region_color_invert()` in `crates/silverturn-ui/src/app/methods.rs`.
3. Unified export controls lookup through `export_controls_for_path()`, using the current visible controls as the fallback when no per-image controls exist.
4. Routed loaded-set all-equal export grouping through `loaded_export_controls_match_current()`, so grouping and per-file export use the same missing-controls rule.
5. Moved region-density inversion mode mutation after validation succeeds.
6. Added validation helper tests for missing image region and missing film-base/base-region inputs.
7. Did not run the interactive GUI manual export/validation procedure in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Region invert validation failure leaves controls unchanged: not measured interactively; validated by helper ordering and unit tests
- Export fallback for missing per-image controls matches visible controls: not measured interactively; covered by unit tests
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI export/validation observation still required
- Observed problems: previous loaded-set export used current controls in the all-equal check but default controls in the per-file fallback path, and region color invert changed `inversion_mode` before validation could fail
- Reproduction steps: press region-density inversion with no image/base region, then check controls; export a loaded set with mixed explicit/missing per-image controls and compare output settings
- Screenshot/video path if any: none
- Hypothesis for next slice: remaining visible instability is more likely in async result ordering/cache invalidation than in export controls fallback.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-ui`: pass
- `cargo test --workspace`: pass

## Session 2026-06-11 Slice 8

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed preview worker cancellation in `crates/silverturn-app/src/backend.rs`.
3. Confirmed `PrefetchNeighbors` and `PrefetchProcessed` already check cancellation between images, but not during `render_preview_with_tiles()`.
4. Added `render_preview_with_tiles_cancellable()` with a small cancel callback contract in `crates/silverturn-core/src/render/engine.rs`.
5. Added render-stage and display-tile boundary cancellation checks.
6. Wired preview worker `OpenAsset`, `RenderPreview`, and `PrefetchProcessed` to drain control commands through the cancel callback while the render is running.
7. Added result-send guards so cancelled source/processed prefetches do not emit stale thumbnail or processed-preview events after cancellation.
8. Confirmed UI already rejects stale `ProcessedPreviewReady` and `ProcessedThumbnailReady` by `processed_content_id`.
9. Did not run the interactive GUI manual cancellation procedure in this environment; it requires user-observed RAW batch processing.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Cancel to UI settled: not measured interactively; backend can now stop at processed render stage/tile boundaries rather than only after the whole image render returns
- Any stale processed preview shown? not measured interactively; result-send guards and UI content IDs both reject stale events
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI cancellation timing still required
- Observed problems: old code could receive Cancel only between images for batch prefetch, while a long processed render continued until `render_preview_with_tiles()` returned
- Reproduction steps: start a multi-image processed batch on large RAW files, press Ctrl+Z or Cancel mid-batch, and measure time until UI stops receiving old processed results
- Screenshot/video path if any: none
- Hypothesis for next slice: if Cancel still feels slow, the remaining heavy regions are decode/proxy generation and GPU kernel calls that do not yet accept cancellation until the current decode/dispatch boundary completes.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core render::engine::tests::render_preview_with_tiles_cancel_check_stops_between_tiles`: pass
- `cargo test --workspace`: pass

## Session 2026-06-10 Slice 0

### Environment
- Date: 2026-06-10
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: not launched for manual timing; documentation-only slice
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read the requested UI/backend/doc files before editing.
2. Confirmed `docs/manual_benchmarks.md` did not exist.
3. Added this manual benchmark template and this initial Slice 0 record.
4. Added an architecture note requiring this file to be updated during GUI stability work.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass
- Observed problems: no runtime behavior changed in this slice
- Reproduction steps: use the Session Template above for the next GUI run
- Screenshot/video path if any: none
- Hypothesis for next slice: Undo should restore state by invalidating and regenerating preview/thumbnail surfaces from state keys, not by preserving stale `TextureHandle` or path-only processed cache entries.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-10 Slice 3

### Environment
- Date: 2026-06-10
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed all `thumbnail_textures` references in UI state, backend event handling, left panel, and filmstrip preview.
3. Replaced the single thumbnail map with `source_thumbnail_textures` and `processed_thumbnail_textures`.
4. Routed `ThumbnailReady` and source preview completions to the source thumbnail map.
5. Routed `ProcessedThumbnailReady` and current processed preview completions to the processed thumbnail map.
6. Built a display-only thumbnail map each frame: source mode uses source thumbnails only; processed mode overlays processed thumbnails on top of source thumbnails as fallback.
7. Verified the standalone `thumbnail_textures` map name is gone with `rg -n "\bthumbnail_textures\b" crates\silverturn-ui\src`.
8. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed multi-image RAW workflow.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively
- Ctrl+Z to all source thumbnails restored: not measured interactively; Undo now clears processed thumbnails and keeps source thumbnails only for restored loaded files
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively
- Any mixed source/processed thumbnails? not measured interactively; source and processed thumbnails are now stored separately
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: previous state allowed source and processed thumbnails to overwrite each other in one `HashMap<PathBuf, TextureHandle>`
- Reproduction steps: use the Session Template above with at least 10 images and observe the filmstrip during processed batch generation and after Ctrl+Z
- Screenshot/video path if any: none
- Hypothesis for next slice: if processed thumbnail reuse still becomes stale, the remaining cause is cache identity/generation, because this slice only separated storage and display fallback.

### Specification Notes
- Source thumbnails and processed thumbnails are stored in separate maps.
- Processed display mode may fallback to source thumbnails for images whose processed thumbnails are not ready yet, but that fallback is display-only and does not overwrite processed state.
- Undo clears processed thumbnails and processed preview cache. Source thumbnails are retained only for paths still present in the restored loaded set.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-10 Slice 4

### Environment
- Date: 2026-06-10
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `ProcessedPreviewCacheEntry`, `store_processed_preview_cache()`, `show_cached_processed_preview()`, and `queue_processed_refresh_for_loaded_set()`.
3. Added processed preview cache identity fields: `loaded_content_id`, `recipe_hash`, `roll_profile_hash`, `preview_spec_hash`, and `proxy_resolution`.
4. Added deterministic helper hashing for `EditRecipe`, `RollProfile`, and explicit `PreviewSpec` fields.
5. Made cache storage attach the current identity to each entry.
6. Made `show_cached_processed_preview()` reject entries whose identity does not match current loaded content, recipe, roll profile, preview spec, or proxy resolution.
7. Made loaded-set processed refresh treat a path as complete only when the processed preview cache entry identity matches and a processed thumbnail exists.
8. Verified path-only completion checks are gone with `rg -n "processed_preview_cache\.contains_key" crates\silverturn-ui\src\app`.
9. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed multi-image RAW workflow.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively
- Ctrl+Z to all source thumbnails restored: not measured interactively
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; cache hit now requires full processed identity match
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: previous processed preview cache entries were keyed by path and could be considered valid after recipe, roll profile, proxy, or loaded-content changes
- Reproduction steps: process an image, change exposure/WB/crop/inversion/proxy settings, then verify old processed preview does not reappear before the new render completes
- Screenshot/video path if any: none
- Hypothesis for next slice: if stale imagery remains, the likely source is stale backend responses or active texture state, not the processed preview cache hit predicate.

### Specification Notes
- `processed_preview_cache` remains indexed by path for lookup speed, but path lookup is not sufficient for a hit.
- A hit requires matching `loaded_content_id`, recipe hash, roll profile hash, preview spec hash, and proxy resolution.
- Loaded-set processed refresh no longer treats `processed_preview_cache.contains_key(path)` as complete.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-11 Slice 5

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `ProcessedPreviewCacheEntry`, processed cache clear/remove/store paths, Undo restore, import reset, shutdown cleanup, and proxy-resolution reset.
3. Added processed preview cache byte accounting and an approximate LRU order.
4. Added per-entry estimated bytes using RGB32F working image bytes plus an RGBA8-equivalent texture estimate.
5. Added cache max fields to UI state with a lower effective limit for `OriginalRaw`.
6. Made cache stores subtract replaced entries, touch LRU order, add estimated bytes, and evict oldest entries when over budget.
7. Protected the current image and nearby loaded-set images first, then fell back to preserving only the current image if the cache is still over budget.
8. Routed cache clears and current-entry removal through helpers so texture handles and `Arc<ImageBuffer>` entries are dropped and byte accounting is reset.
9. Added unit tests for byte estimation and protected loaded-set paths.
10. Did not run the interactive GUI manual memory procedure in this environment; it requires a user-observed 20+ image RAW workflow with Task Manager or equivalent memory monitoring.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively
- Ctrl+Z to all source thumbnails restored: not measured interactively
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured interactively; processed preview cache now has a 384 MiB default budget and 96 MiB effective budget for OriginalRaw
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured interactively; Undo clears processed preview cache accounting
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; Slice 4 identity checks remain in place
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual memory observation still required
- Observed problems: previous processed preview cache had no explicit memory budget and could retain many `Arc<ImageBuffer>` plus texture handles
- Reproduction steps: use the Session Template above with at least 20 RAW images, then compare peak/settled memory before and after this slice
- Screenshot/video path if any: none
- Hypothesis for next slice: if memory still rises unexpectedly, inspect source/proxy caches and processed thumbnail retention separately from processed preview cache.

### Specification Notes
- At Slice 5 time, `processed_preview_cache` remained a `HashMap<PathBuf, ProcessedPreviewCacheEntry>` with bounded storage. This was superseded by Slice 11, where processed preview cache entries are keyed by `PreviewCacheKey`.
- Current image and nearby images are preferred; older non-neighbor processed previews are evicted first.
- Evicted entries drop their `TextureHandle` and `Arc<ImageBuffer>` references. Processed thumbnails are intentionally retained as lightweight navigation feedback.
- A single OriginalRaw processed preview may exceed the effective budget; in that case the current image is preserved and other processed previews are evicted.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-11 Slice 6

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed Undo restore ordering, source preview requests, source thumbnail batch requests, processed batch prefetch, backend `pending` queue, and cancellation handling.
3. Changed Undo restore to request the current source preview first, then start source thumbnail refresh after that request is submitted.
4. Added a backend preview command priority queue.
5. Made preview worker selection drain newly arrived commands before continuing pending batch work, so current preview requests outrank batch thumbnail/prefetch work.
6. Preserved cancellation handling and content/request-id based stale result filtering.
7. Added unit tests proving current source preview commands outrank pending batch prefetch commands.
8. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed 30+ image RAW workflow.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively; Undo now submits current source preview before thumbnail refresh
- Ctrl+Z to all source thumbnails restored: not measured interactively
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively
- Any mixed source/processed thumbnails? not measured interactively
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured
- Current source preview while thumbnail batch is active: not measured interactively; backend priority tests pass
- Current processed/source request while batch prefetch is pending: not measured interactively; backend priority tests pass

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: previous Undo restore submitted thumbnail refresh before current source preview, and the backend could continue pending batch work before checking for newer current-image commands
- Reproduction steps: open 30+ RAW files, navigate while thumbnails are warming, then run inversion/batch work and press Ctrl+Z; measure time from action to current source preview display
- Screenshot/video path if any: none
- Hypothesis for next slice: if current preview still feels delayed, the remaining bottleneck is likely inside the active decode/render call itself rather than queue ordering.

### Specification Notes
- Current-image preview commands have higher backend priority than source thumbnail and processed prefetch batches.
- Batch work remains cooperative: if a batch sees new work at a file boundary, it requeues its remaining paths and lets the higher-priority current request run.
- Existing request/content id filtering remains the stale-result guard.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-11 Slice 7

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `AppLifecycleState::allows()`, lifecycle tests, `docs/architecture.md`, and `performance_now.md`.
3. Aligned `ProcessingLoadedSet` and `ApplyingCurrentEditToAll` with the intended Lightroom-style policy: navigation/cancel/shutdown are allowed, while open/edit/apply-all/export stay blocked.
4. Updated the related lifecycle unit test to expect responsive navigation during loaded-set processing.
5. Confirmed the safe display priority remains identity-matched processed cache, source preview, source thumbnail, then loading placeholder.
6. Removed the full-screen input blocker from the processing progress panel so the progress UI remains visible without preventing filmstrip/side-panel navigation.
7. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed RAW workflow during active batch processing.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively
- Ctrl+Z to all source thumbnails restored: not measured interactively
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; cache identity rules from Slice 4 remain the guard
- Any mixed source/processed thumbnails? not measured interactively; separated thumbnail maps from Slice 3 remain in place
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured
- Navigation during ProcessingLoadedSet: not measured interactively; lifecycle policy and non-blocking progress panel now allow it
- Navigation during ApplyingCurrentEditToAll: not measured interactively; lifecycle policy and non-blocking progress panel now allow it

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: docs and intended behavior allowed navigation during batch processing, while the previous lifecycle test and processing overlay behavior could still block it
- Reproduction steps: start loaded-set inversion on a multi-image folder, click another image in the filmstrip while the progress panel is visible, and verify the UI shows cached processed/source/thumbnail content without allowing edit/export/open
- Screenshot/video path if any: none
- Hypothesis for next slice: if navigation still feels delayed, the bottleneck is likely inside the active decode/render stage or an individual request guard rather than the lifecycle policy table.

### Specification Notes
- `ProcessingLoadedSet` and `ApplyingCurrentEditToAll` allow `Navigate`, `Cancel`, and `Shutdown`.
- `Open`, `EditCurrent`, `ApplyAll`, and `Export` remain blocked in those states.
- The processing progress panel is non-blocking except for its own Cancel button; lifecycle guards are responsible for rejecting destructive operations.
- Safe display fallback order is identity-matched processed preview cache, current source preview, source thumbnail, then loading placeholder.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-ui`: pass, but non-RAW default-feature exe only
- `cargo build -p silverturn-ui --features libraw_vendor`: failed with MSVC `cl.exe` rejecting Unix-style LibRaw flags (`-Wno-deprecated-declarations`, `-pthread`)
- `cargo +stable-x86_64-pc-windows-gnu build -p silverturn-ui --features libraw_vendor`: pass; updated RAW-capable `D:\User\Codex_dev\target\debug\silverturn-ui.exe`

## Session 2026-06-11 Pre-Slice 8 GPU Fallback Hotfix

### Environment
- Date: 2026-06-11
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: NVIDIA GeForce RTX 3070 Laptop GPU observed through D3D12 self-test
- RAM: not measured
- Display scale: not measured
- GPU backend setting: D3D12
- Proxy resolution: not measured
- Test image format: synthetic GPU self-test/stress inputs
- Test image count: not applicable
- Average source image resolution: not applicable

### Test Procedure
1. Investigated the reported trace: `RenderEngine::display_ready_clone_with_gpu` selected the RTX 3070 D3D12 adapter but fell back with `0x80070057`.
2. Confirmed small `--gpu-self-test` display sRGB dispatch still passed on the RTX 3070.
3. Identified the likely production-only failure: large RAW/proxy images can require more than 65,535 compute groups in the X dimension when dispatching as `Dispatch(group_count, 1, 1)`.
4. Updated D3D12 HLSL kernels to flatten `SV_DispatchThreadID.x/y` into one linear pixel index.
5. Added a D3D12 helper that dispatches large 1D workloads as `Dispatch(groups_x, groups_y, 1)` with each dimension inside the D3D12 limit.
6. Replaced production and self-test D3D12 `Dispatch(group_count, 1, 1)` calls with the bounded helper.
7. Added a unit test for the dispatch grid boundary at exactly and just above 65,535 groups.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured
- D3D12 self-test on RTX 3070: pass, selected/actual adapter matched, display sRGB fallback=false
- D3D12 stress test: pass, selected/actual adapter matched, fallback=false; note that the current stress command caps input to 2M pixels, so the new >65,535 group path is covered by the dispatch-grid unit test rather than by stress input size

### Result
- Pass/fail: pass for automated verification; manual RAW GUI observation still required
- Observed problems: the previous D3D12 production path could exceed the maximum X-dimension dispatch group count for large images, producing `E_INVALIDARG (0x80070057)` and falling back to CPU
- Reproduction steps: open or render a large RAW/proxy that sends more than 4,194,240 pixels through D3D12 display sRGB; before this fix, `Dispatch(group_count, 1, 1)` could fail
- Screenshot/video path if any: none
- Hypothesis for next slice: if GPU fallback still appears after this fix, the next likely cause is a different D3D12 API call or a setting-level disablement, not adapter selection.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-core gpu::d3d12_smoke::tests::dispatch_grid_keeps_group_dimensions_within_d3d12_limit`: pass
- `cargo test --workspace`: pass
- `cargo build -p silverturn-cli`: pass
- `SILVERTURN_GPU_TRACE=1 .\target\debug\silverturn.exe --gpu-self-test`: pass
- `SILVERTURN_GPU_TRACE=1 .\target\debug\silverturn.exe --gpu-stress-test --backend d3d12 --adapter-name NVIDIA --seconds 1 --width 8192 --height 8192 --repeat 1`: pass, fallback=false

## Session 2026-06-10 Slice 2

### Environment
- Date: 2026-06-10
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `UndoSnapshot`, `capture_undo_snapshot()`, `restore_undo_snapshot()`, and the UI processed-preview cache fields.
3. Added `per_image_controls` to `UndoSnapshot`.
4. Made snapshot capture clone `self.per_image_controls` while forcing the current `input_path` to store the current `controls`.
5. Made undo restore `per_image_controls`, reconcile `loaded_files` / `input_path` / `current_index`, clear processed images and processed cache, then reload the current source preview.
6. Confirmed Undo still does not store `TextureHandle`, `ImageBuffer`, thumbnail textures, or `processed_preview_cache`.
7. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed multi-image RAW workflow.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively; restore now discards processed surfaces and reloads source preview
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured interactively; processed cache is cleared during restore
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured interactively
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: previous Undo snapshots restored global `controls` but not per-image edit state, which could leave loaded-set images with stale edits after batch/apply-all operations
- Reproduction steps: use the Session Template above with at least 5 images, then verify Ctrl+Z after batch/apply-all returns to source view without stale processed previews
- Screenshot/video path if any: none
- Hypothesis for next slice: if thumbnails still mix source and processed states, the next likely cause is storing source and processed thumbnails in the same `thumbnail_textures` map.

### Specification Notes
- Undo restores edit state only.
- Undo snapshots include `per_image_controls` but never include `TextureHandle`, `ImageBuffer`, thumbnail textures, or `processed_preview_cache`.
- After Undo restore, `show_processed_preview` is set to `false`. The source preview is the visible truth until processed previews are explicitly regenerated.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-10 Slice 1

### Environment
- Date: 2026-06-10
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: automated tests used default debug test profile
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read this file before editing.
2. Reviewed `App::update` repaint scheduling in `crates/silverturn-ui/src/app/methods.rs`.
3. Added a shared continuation repaint helper used before drawing and again after user/menu/Undo/render-dispatch handling.
4. Added a pure unit test for the continuation repaint delay policy.
5. Did not run the interactive GUI manual procedure in this environment; it requires a user-observed RAW folder workflow.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Ctrl+Z to source preview visible without click: not measured interactively; code path now schedules repaint after Undo-triggered work starts
- Ctrl+Z to all source thumbnails restored: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Memory after processed batch: not measured
- Memory after Ctrl+Z: not measured
- Memory after second inversion: not measured
- Any stale processed preview shown? not measured
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured interactively; this slice targets the missing post-operation repaint reservation
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual GUI observation still required
- Observed problems: previous code only reserved steady repaint before shortcut/menu handling, so Ctrl+Z or menu operations could start backend work after the last steady repaint decision for that frame
- Reproduction steps: use the Session Template above, focusing on Ctrl+Z immediately after processed preview appears
- Screenshot/video path if any: none
- Hypothesis for next slice: if mixed processed/source thumbnails remain after repaint continuity is fixed, the cause is likely thumbnail cache identity and shared source/processed thumbnail storage rather than UI polling.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo test --workspace`: pass

## Session 2026-06-20 Tauri Slice 25 Inversion Region MVP

### Environment
- Date: 2026-06-20
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: debug tests plus Tauri frontend checks
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read the current Tauri bridge, session store, project store, AppShell, and EditPanel code before editing.
2. Added a normalized `ImageRectDto` contract to the Tauri bridge.
3. Added per-image image-region and film-base-region state to the bridge and Web UI session.
4. Added the `set_inversion_regions` command and TypeScript service wrapper.
5. Connected numeric 0.0-1.0 region controls in the Inspector.
6. Saved and loaded region rectangles through project JSON.
7. Verified that negative inversion uses `RollProfile::region_color_negative_from_unexposed` only when both rectangles exist.
8. Did not run interactive GUI RAW validation in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Inversion region edit to current preview visible: not measured interactively
- Inversion click to current processed preview visible: not measured
- Inversion click to all processed thumbnails visible: not measured
- Peak memory during source thumbnail build: not measured
- Peak memory during processed batch: not measured
- Any stale processed preview shown? not measured interactively; stale event guards remain unchanged
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual RAW observation still required
- Observed problems: previous Tauri negative inversion toggle had no user-editable image/base region contract, so it could not reliably exercise region-density inversion from the Web UI.
- Reproduction steps: open images in the Tauri build, select an image, enable negative inversion, set image region and base region in the Inspector, and confirm preview/export use the same saved project state after reload.
- Screenshot/video path if any: none
- Hypothesis for next slice: add drag-based region selection overlay so the numeric rectangles can be set visually without typing normalized coordinates.

### Verification
- `cargo fmt --all -- --check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `cargo test -p silverturn-tauri-bridge`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `cargo test --workspace`: pass

## Session 2026-06-20 Tauri Slice 26 Inversion Region Drag Overlay

### Environment
- Date: 2026-06-20
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: Tauri frontend checks plus bridge tests
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Read the current Tauri PreviewPane, AppShell, EditPanel, session store, and preview transform helpers.
2. Added `InversionRegionEditMode` state with Off / image / base modes.
3. Added preview transform helpers for normalized image rectangles and screen-space overlay rectangles.
4. Added image-region and base-region overlay drawing to PreviewPane.
5. Added drag-to-set behavior: when image/base mode is active, pointer drag commits a normalized rect to the existing `set_inversion_regions` bridge command.
6. Kept retouch pointer handling disabled while region mode is active so clone operations do not accidentally get created.
7. Did not run interactive GUI RAW validation in this environment.

### Metrics
- Launch to first paint: not measured
- Folder open to current source preview visible: not measured
- Folder open to all source thumbnails visible: not measured
- Region drag to preview request: not measured interactively
- Inversion click to current processed preview visible: not measured
- Peak memory during source thumbnail build: not measured
- Any stale processed preview shown? not measured interactively; existing pending preview guards remain unchanged
- Any mixed source/processed thumbnails? not measured
- Any required click to refresh? not measured
- Any wrong image displayed? not measured

### Result
- Pass/fail: pass for automated verification; manual RAW observation still required
- Observed problems: before this slice, users had to type normalized coordinates. This was accurate but not practical for film region/base selection.
- Reproduction steps: open images in the Tauri build, click 像領域 or ベース in the Inspector, drag over the preview, and confirm the numeric fields update and the preview request runs.
- Screenshot/video path if any: none
- Hypothesis for next slice: connect the remaining edit commands to backend-owned undo/redo so Tauri can restore region/color/retouch edits like the egui path.

### Verification
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-tauri-bridge`: pass

## Session 2026-06-21 Tauri Slice 35 Export Started/Cancel Race Guard

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: Tauri release build plus workspace tests
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Inspected the Tauri export queue store added in Slice 34.
2. Added a guard so late `export://started` snapshots cannot overwrite `cancelling` or `cancelled` jobs.
3. Added unit tests for late started events after cancel requested and after final cancelled state.
4. Ran frontend checks, Vitest, Rust workspace checks/tests, and Tauri release build.

### Metrics
- Export start to queued UI visible: not measured interactively; Slice 34 behavior unchanged
- Cancel click to cancelling UI visible: not measured interactively; store-level state transition covered by tests
- Late started event after cancel: automated test confirms state remains `cancelling`
- Late started event after cancelled: automated test confirms state remains `cancelled`
- Export throughput: not measured
- Any stale export running state after cancel? not measured interactively; race covered by unit tests

### Result
- Pass/fail: pass for automated verification
- Observed problems: sandboxed Vite build failed with `spawn EPERM`; reran the same command with elevated permissions and it passed.
- Reproduction steps: start export, cancel immediately before the worker started event arrives, confirm UI remains cancelling until the final cancelled event.
- Screenshot/video path if any: none
- Hypothesis for next slice: continue export UX hardening or move to the next Tauri feature slice; deeper cancellation still occurs at image/stage boundaries, not arbitrary encode/write interrupts.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass after elevated rerun due sandbox `spawn EPERM`
- `npm.cmd --prefix apps\silverturn-tauri run tauri build`: pass

## Session 2026-06-21 Tauri Slice 36 Export Unknown Event Guard

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: Tauri frontend checks plus release build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Inspected Tauri export worker event emission and bridge job ownership.
2. Kept `started` as the event that may create or replace a visible export job.
3. Changed progress/completed/failed/cancelled store reducers to ignore unknown job ids.
4. Changed App export event listeners so ignored events do not update status or notifications.
5. Added a store-level regression test for unknown progress/completed/failed/cancelled events.

### Metrics
- Unknown export progress event: automated test confirms no job is created
- Unknown export completed event: automated test confirms no job is created
- Unknown export failed event: automated test confirms no job is created
- Unknown export cancelled event: automated test confirms no job is created
- Interactive stale event after project reset: not measured
- Export throughput: not measured

### Result
- Pass/fail: pass for automated frontend verification; release build pending in this session entry until final verification below
- Observed problems: none in TypeScript checks/tests
- Reproduction steps: stale worker event for an old job id should not create a visible export job or notification after UI state has reset.
- Screenshot/video path if any: none
- Hypothesis for next slice: continue toward project/export lifecycle cleanup or GPU/status visibility in the Tauri UI.

### Verification
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass after elevated rerun due sandbox `spawn EPERM`
- `npm.cmd --prefix apps\silverturn-tauri run tauri build`: pass

## Session 2026-06-21 Tauri Slice 37 Runtime Work Reset On Image Set Replacement

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: Tauri frontend checks plus release build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Inspected Tauri open image, project load, and new project flows.
2. Added `createClearedRuntimeWorkState()` to define which transient runtime work must be cleared when the image set changes.
3. Wired open image, project load, and new project flows to reset preview, pending preview, thumbnail, and export queue state.
4. Added session-store tests confirming active export jobs are dropped by the runtime reset helper.

### Metrics
- Open images during/after export: not measured interactively
- Project load during/after export: not measured interactively
- New project during/after export: not measured interactively
- Stale export active job after image-set replacement: automated test covers helper; App wiring covered by type checks
- Export throughput: not measured

### Result
- Pass/fail: pass for frontend automated verification; full verification below
- Observed problems: none in TypeScript checks/tests
- Reproduction steps: start an export, replace the image set through Open/Load/New, and confirm no old active export job remains in the UI.
- Screenshot/video path if any: none
- Hypothesis for next slice: continue lifecycle hardening around project/save/export interactions or move to GPU/status visibility in Tauri.

### Verification
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass after elevated rerun due sandbox `spawn EPERM`
- `npm.cmd --prefix apps\silverturn-tauri run tauri build`: pass

## Session 2026-06-21 Tauri Slice 38 Menu Parity And Help/View Activation

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: Tauri frontend checks plus release build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Audited the Tauri top menu and found `表示` and `ヘルプ` were no-op buttons.
2. Added dropdowns for View and Help.
3. Connected View to panel visibility toggles, preview refresh, file refresh, and zoom reset.
4. Connected top `- / +` zoom buttons to center zoom in the preview transform.
5. Added `docs/tauri_feature_parity_audit.md` to track old UI parity and remaining gaps.

### Metrics
- View menu opens: not measured interactively; Svelte check covers syntax/type contract
- Help menu opens: not measured interactively; Svelte check covers syntax/type contract
- Zoom +/- changes preview transform: covered by unit test
- Old UI feature parity: documented audit added

### Result
- Pass/fail: pass for frontend automated verification; full verification below
- Observed problems: `表示`, `ヘルプ`, and zoom controls were previously clickable but inactive.
- Reproduction steps: click `表示`, `ヘルプ`, and `+/-`; each should now produce visible UI behavior.
- Screenshot/video path if any: none
- Hypothesis for next slice: expose GPU/preferences/watch-folder parity or add pan support for zoomed previews.

### Verification
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run test`: pass
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test --workspace`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass after elevated rerun due sandbox `spawn EPERM`
- `npm.cmd --prefix apps\silverturn-tauri run tauri build`: pass

## Session 2026-06-21 Tauri RAW/GPU/UI Processing Fix

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: workspace debug tests plus RAW-enabled Tauri GNU release build
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: D3D12 default path, CUDA not changed
- Proxy resolution: not measured
- Test image format: automated synthetic PNG/preview tasks; manual RAW file not available in this run
- Test image count: automated tests only
- Average source image resolution: not measured

### Test Procedure
1. Reproduced the Tauri RAW wiring problem by checking the Tauri crate feature graph.
2. Added RAW/libraw feature passthrough from `silverturn-tauri` to `silverturn-tauri-bridge` and `silverturn-app`.
3. Added a source-only preview path so PNG/source preview requests do not run the full processed render pipeline until negative inversion or edits are enabled.
4. Fixed D3D12 production UAV binding where single-output shaders could bind the same buffer as multiple UAV outputs, producing `0x80070057`.
5. Made the negative inversion action explicit in the Tauri edit panel with a primary `写真を反転する` button.
6. Built the RAW-enabled Tauri executable with the GNU toolchain from an ASCII `C:\tmp` source copy because the RAW dependencies do not build with MSVC and GNU `windres` fails on the original non-ASCII workspace path.

### Metrics
- Folder open to current source preview visible: not measured interactively
- PNG source preview path: covered by bridge task test, now source-only until processing is requested
- RAW import: build-level support verified; manual RAW open not measured in this run
- GPU D3D12 display transform: duplicate-UAV validation failure fixed; hardware dispatch not manually measured
- UI inversion discoverability: primary button added; not measured with a user study
- Generated RAW-enabled exe: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-tauri-raw-gpu-ui-fix.exe`

### Result
- Pass/fail: pass for automated verification and RAW-enabled release build
- Observed problems: normal MSVC Tauri build cannot include RAW because the current RAW dependencies require the GNU target; GNU builds must avoid non-ASCII source paths for Tauri resource generation.
- Reproduction steps: open PNG/RAW in the generated RAW-enabled exe, confirm source preview appears before pressing `写真を反転する`, then enable inversion and confirm processed preview generation.
- Screenshot/video path if any: none
- Hypothesis for next slice: run a manual RAW/PNG timing pass and record whether remaining slowness is decode, source preview, D3D12 display transform, processed render, or export.

### Verification
- `cargo fmt --all -- --check`: pass
- `cargo check --workspace`: pass
- `cargo test -p silverturn-tauri-bridge bridge_prepare_preview_uses_source_path_until_processing_is_requested`: pass
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass
- `cargo test --workspace`: pass
- RAW-enabled Tauri check: `cargo +stable-x86_64-pc-windows-gnu check` from `C:\tmp\silverturn_raw_tauri_src_20260621_032647\apps\silverturn-tauri\src-tauri`: pass
- RAW-enabled Tauri release build: `cargo +stable-x86_64-pc-windows-gnu build --release` from `C:\tmp\silverturn_raw_tauri_src_20260621_032647\apps\silverturn-tauri\src-tauri`: pass

## Session 2026-06-21 Tauri Localhost Load Error Fix

### Environment
- Date: 2026-06-21
- Git commit: unavailable in the current workspace (`.git` is not present at the root)
- Build profile: RAW-enabled Tauri GNU direct release build with `devUrl` removed
- OS: Windows
- CPU: not measured
- GPU: not measured
- RAM: not measured
- Display scale: not measured
- GPU backend setting: not measured
- Proxy resolution: not measured
- Test image format: not measured
- Test image count: not measured
- Average source image resolution: not measured

### Test Procedure
1. Investigated the Edge/WebView error page showing `localhost` connection refused.
2. Identified the cause as the previous RAW-enabled exe being built through direct Cargo while Tauri still had `devUrl: http://localhost:1420` configured.
3. Removed `devUrl` from the Tauri config so packaged/direct release builds do not try to load a Vite dev server.
4. Rebuilt the RAW-enabled executable with `cargo +stable-x86_64-pc-windows-gnu build --release` from an ASCII temporary source path.
5. Confirmed the rebuilt exe no longer contains `localhost:1420`.

### Metrics
- App launch: not manually timed
- `localhost:1420` in generated exe: absent
- RAW support: build-level RAW support retained through the GNU RAW-enabled build

### Result
- Pass/fail: pass for build-level verification
- Observed problems: Tauri CLI production build from the default MSVC host still breaks RAW bindgen; direct GNU toolchain build is required for the current RAW dependency stack.
- Reproduction steps: run the rebuilt `silverturn-tauri-raw-gpu-ui-fix.exe`; it should load embedded/local frontend assets instead of the Edge `localhost` error page.
- Screenshot/video path if any: none
- Hypothesis for next slice: move or mirror the repo to an ASCII path for normal Tauri production builds, or replace the RAW dependency path so MSVC builds can be used.

### Verification
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass
- `cargo +stable-x86_64-pc-windows-gnu build --release`: pass from `C:\tmp\silverturn_tauri_prod_src_20260621_142935\apps\silverturn-tauri\src-tauri`
- `rg -a "localhost:1420" silverturn-tauri-raw-gpu-ui-fix.exe`: no match
- `cargo fmt --all -- --check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass

## Session: Tauri Console and RAW Diagnostic Log Cleanup

### Environment
- Date: 2026-06-21
- Build profile: release
- OS: Windows
- GPU backend setting: D3D12 preferred, CUDA diagnostic/partial
- Test image format: FFF/RW2/PNG user workflow logs

### Change Summary
- Suppressed verbose FFF/LibRaw diagnostic stderr output during normal runs.
- Added `SILVERTURN_RAW_TRACE=1` gate for RAW/FFF diagnostics; `SILVERTURN_GPU_TRACE=1` also enables the same raw trace for correlated GPU debugging.
- Set the Tauri release binary subsystem to `windows` so the GUI build does not open a PowerShell/console window.
- Removed stale duplicate D3D12 root UAV bindings where the same buffer was bound as both UAV 2 and UAV 3 in helper/smoke production paths.
- Rebuilt `silverturn-tauri-raw-gpu-ui-fix.exe` with RAW vendor support from an ASCII temp workspace.

### Result
- `cargo fmt --all -- --check`: pass
- `cargo test -p silverturn-io`: pass
- `cargo test -p silverturn-core d3d12`: pass
- `cargo test --workspace`: pass
- `npm --prefix apps/silverturn-tauri run check`: pass
- Release build: pass
- Built exe: `silverturn-tauri-raw-gpu-ui-fix.exe`
- `rg -a "localhost:1420|devUrl" silverturn-tauri-raw-gpu-ui-fix.exe`: no matches

### Notes
- The repeated `silverturn::fff` and `silverturn::raw event=librawMetadata` lines in `エラー.txt` were diagnostic logs, not fatal errors.
- The `silverturn::gpu_fallback ... 0x80070057` lines are real D3D12 fallback events. The app continues on CPU fallback, but preview/export can become slower. This slice fixed a duplicate UAV binding candidate; if the fallback remains in a new run, continue with D3D12 trace focused on the remaining failing production call.

## Session 2026-06-21 Tauri Reference Toggles UI Build

### Environment
- Date: 2026-06-21
- Git commit: unavailable in this workspace root (`.git` is not present)
- Build profile: RAW-enabled Tauri GNU release build
- OS: Windows
- GPU backend setting: unchanged; backend processing behavior not modified in this slice
- Test image format: not manually measured in this slice

### Change Summary
- Applied the supplied `refference_toggles` visual language to the Tauri UI without changing the Rust image-processing backend.
- Restyled the top menu, dropdowns, zoom controls, panels, edit sliders, numeric inputs, reset buttons, inversion action, and work-status notification with a restrained liquid-glass treatment.
- Added a compact glass work-status surface for preview/render/export/import states using existing store state.
- Kept the UI dense and photo-editor oriented; the reference motion/glass expression was applied to controls rather than turning the app into a landing page.
- Rebuilt the RAW-enabled executable as `silverturn-tauri-raw-gpu-ui-fix.exe` and verified it does not contain `localhost:1420` or `devUrl`.

### Result
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass
- RAW-enabled Tauri release build: pass from an ASCII temporary workspace
- `rg -a "localhost:1420|devUrl" silverturn-tauri-raw-gpu-ui-fix.exe`: no matches
- Built exe: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-tauri-raw-gpu-ui-fix.exe`

### Notes
- This slice intentionally does not change RAW decode, GPU dispatch, negative inversion math, export replay, or cache behavior.
- The old Edge/WebView `localhost` error should not occur with this rebuilt exe because it uses embedded production assets.
- Remaining manual check: open a RAW/PNG set in the rebuilt exe and confirm the new controls are visually acceptable and existing commands still call the same backend actions.
## Session 2026-06-22 Tauri Reference HTML Exactness Pass

### Environment
- Date: 2026-06-22
- Git commit: unavailable in this workspace root (`.git` is not present)
- Build profile: RAW-enabled Tauri GNU release build
- OS: Windows
- GPU backend setting: unchanged; this slice only changed Tauri UI structure/CSS and loader placement
- Test image format: not manually measured in this slice

### Change Summary
- Fixed top-left menu hit-testing/visibility by raising the topbar/dropdown z-index above library/preview panels.
- Reworked the Tauri menu markup to use the reference HTML class structure: `dropdown-wrapper`, `liquid-btn`, `viscous-thread`, `dropdown-menu`, and `dropdown-item`.
- Reworked edit sliders to carry the reference slider class names: `slider-wrapper`, `slider-label`, `value-input`, `liquid-slider`, and `reset-btn`.
- Added the `ロード7` style loader inside the preview pane during preview loading and export jobs; it remains animated while the job state is active.
- Changed the overall Tauri surface closer to the reference background tone (`#abb4db`) and liquid glass panels.
- Kept Rust image processing, RAW decode, GPU dispatch, inversion math, and export behavior unchanged.

### Result
- `npm.cmd --prefix apps\silverturn-tauri run check`: pass
- `npm.cmd --prefix apps\silverturn-tauri run build`: pass
- `cargo fmt --all -- --check`: pass
- RAW-enabled Tauri release build: pass (`54m 50s`) from ASCII temporary workspace
- `rg -a "localhost:1420|devUrl" silverturn-tauri-raw-gpu-ui-fix.exe`: no matches
- Built exe: `C:\Users\windo\OneDrive\ドキュメント\Codex_projects\ConvertCodex\silverturn-tauri-raw-gpu-ui-fix.exe`

### Notes
- The loader is intentionally state-driven rather than fixed-duration; it keeps moving until preview/export loading state clears.
- The reference background mood was applied to the app surface and glass panels. Separate decorative background orb DOM elements were not added to avoid layering and pointer-event regressions.
- Remaining manual check: open the rebuilt exe and confirm the top-left menu buttons are clickable above the panels, then load an image/export and confirm the preview-pane loader remains visible until completion.