//! UI module root.
//!
//! Organisation:
//! - [`tokens`]       — spacing / radius / elevation / typography tokens.
//! - [`theme`]        — palette, fonts, egui style setup.
//! - [`components`]   — shared drawing primitives (frames, buttons, charts).
//! - [`menu_bar`]     — top menu bar.
//! - [`left_panel`]   — left navigator / film roll / history / presets.
//! - [`inspector`]    — right develop panel (collapsible sections).
//! - [`preview`]      — centre canvas with toolbar, pan/zoom, WB sampling.
//! - [`status_bar`]   — bottom status bar.
//! - [`toast`]        — bottom-left toast notifications.
//! - [`preferences`]  — preferences window (Appearance / GPU / Language).
//! - [`debug_window`] — developer diagnostics (negative report + GPU trace).
//! - [`stats_window`] — developer statistics (queue depth, timings, benchmarks).

pub mod components;
pub mod debug_window;
pub mod inspector;
pub mod left_panel;
pub mod menu_bar;
pub mod preferences;
pub mod preview;
pub mod stats_window;
pub mod status_bar;
pub mod theme;
pub mod toast;
pub mod tokens;
