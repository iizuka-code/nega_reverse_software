# Tauri UI Feature Parity Audit

Last updated: 2026-06-21

This document tracks whether the Tauri UI exposes the same practical workflows that users had in the previous SilverTurn UI. The goal is not to copy the old UI pixel-for-pixel; it is to make the same editing and export work reachable, understandable, and backed by the same Rust processing pipeline.

## Restored / Available In The Tauri UI

- File loading
  - Top menu: `ファイル > 画像を開く`
  - Left library: `+` button
- Image list and thumbnails
  - Left library grid
  - Bottom preview list / filmstrip
- Preview display
  - Center preview pane
  - `表示 > プレビューを再生成`
  - Top toolbar `プレビュー`
- Preview zoom
  - Top toolbar `- / +`
  - `表示 > ズームをリセット`
- Panel visibility
  - `表示 > ライブラリを表示`
  - `表示 > 編集パネルを表示`
  - `表示 > プレビュー一覧を表示`
- Edit undo / redo
  - `編集 > 元に戻す`
  - `編集 > やり直し`
  - Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z
- Negative inversion controls
  - Right `反転/編集` panel
  - Image region / base region numeric controls
  - Preview drag region selection
- Exposure
  - Right `反転/編集` panel
- Color mix matrix
  - Right `Color mix` 3x3 matrix
- Manual retouch / clone spot MVP
  - Alt-click source
  - Click target
  - Radius / feather / opacity sliders
  - Delete selected operation
- Project save/load/new
  - `ファイル` menu
  - Right details panel
- Export
  - Right details panel
  - Scope, format, JPEG quality, custom resize, start/cancel progress
- Help entry
  - `ヘルプ` menu now opens a short in-app help panel instead of doing nothing.

## Known Gaps Compared With The Older egui UI

- GPU diagnostics/preferences are not yet exposed as a full Tauri preference screen.
- CUDA/D3D12 actual adapter proof remains mostly in CLI/docs/logs, not in a polished Tauri settings panel.
- Watch folder controls are not yet exposed in the Tauri UI.
- Some old diagnostic/debug panels are intentionally not migrated yet.
- Preview pan is not implemented yet. Slice 38 adds center zoom; pan can be a follow-up.
- Old raw/FFF edge-case diagnostics are backend-level and need clearer Tauri error surfaces.

## Rule For Future Slices

If a visible top-level menu item exists, it must either open a useful menu/panel or be disabled with a clear reason. Do not leave clickable no-op menu items in the product UI.