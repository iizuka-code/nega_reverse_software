# Design QA

- source visual truth path: `C:\Users\windo\Downloads\UI例.png`
- secondary visual reference: `C:\Users\windo\Downloads\無題.svg`
- implementation target: `apps\silverturn-tauri\src-tauri\target\release\silverturn-tauri.exe`
- viewport: intended desktop app viewport, approximately 1920x1090 reference
- state: empty Tauri shell / no images loaded
- implementation screenshot path: not captured
- full-view comparison evidence: blocked
- focused region comparison evidence: blocked

## Findings

- [P1] Rendered implementation could not be captured for visual comparison
  - Location: Tauri Apple-style shell layout
  - Evidence: The source reference image is available, and the release executable was rebuilt, but no browser/app capture tool was available in this turn to create an implementation screenshot.
  - Impact: Automated visual fidelity cannot be honestly marked as passed. The code compiles and builds, but spacing, typography, panel proportions, and overflow need manual review in the running app.
  - Fix: Launch the built executable, capture the empty-state screen at a comparable viewport, then compare against `UI例.png` and tune CSS spacing/radii/panel proportions.

## Required Fidelity Surfaces

- Fonts and typography: CSS now uses Apple/system Japanese-capable font fallbacks, but rendered optical weight was not captured.
- Spacing and layout rhythm: CSS was changed to match the supplied three-column shell with large rounded panels, but rendered proportions were not captured.
- Colors and visual tokens: Tauri tokens now use a light grey Apple-style palette, but sampled implementation colors were not captured.
- Image quality and asset fidelity: No custom raster assets were added; the shell uses CSS surfaces and existing image previews. Reference-vs-implementation asset fidelity was not captured.
- Copy and content: Major shell labels were changed toward the Japanese reference: `ファイル`, `編集`, `表示`, `ヘルプ`, `取り込む`, `写真`, `プレビュー一覧`, `反転/編集`, `詳細`.

## Patches Made

- Reworked `AppShell.svelte` into the reference shell structure.
- Switched Tauri tokens to a bright Apple-style palette.
- Restyled panels, top menu pills, preview canvas, thumbnail list, filmstrip, notifications, and inspector controls.
- Documented the Tauri product UI direction in `docs/ui_architecture_separation.md`.

## Implementation Checklist

- Capture the built app at the same empty state as `UI例.png`.
- Check panel widths, radii, and vertical alignment against the source.
- Verify actual loaded-image state after opening a RAW folder.
- Tune right-side inspector/detail overflow and control density.

final result: blocked
