#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! SilverTurn UI entry point.
//!
//! The UI layer is intentionally thin: it owns *only* presentation state,
//! dispatches user intent as `BackendCommand`s, and renders whatever the
//! backend sends back. All RAW/DNG decoding, colour transforms, proxy
//! generation, histogram / statistics, and export replay happen inside
//! `silverturn-app` / `silverturn-core`, never here.
//!
//! Module layout:
//! - `app`  — application state (`SilverTurnUi`), action handlers, backend
//!            event plumbing, undo snapshots, watch-folder polling.
//! - `ui`   — pure drawing code. No mutable state beyond what is passed in.
//! - `util` — shared helpers (preview math, file scanning, colour sampling,
//!            persistent state, image conversion).

mod app;
mod ui;
mod util;

use app::SilverTurnUi;
use eframe::{egui, NativeOptions};
use std::sync::Arc;

const WINDOW_TITLE: &str = if cfg!(feature = "raw") {
    "SilverTurn RAW Remake - LibRaw enabled - 2026-05-27"
} else {
    "SilverTurn"
};

#[cfg(windows)]
#[used]
#[no_mangle]
pub static NvOptimusEnablement: u32 = 1;

#[cfg(windows)]
#[used]
#[no_mangle]
pub static AmdPowerXpressRequestHighPerformance: u32 = 1;

fn main() -> eframe::Result<()> {
    // Default size uses the golden ratio (1600 / 988 ≈ 1.618) so the dual-panel
    // workspace opens balanced; the minimum keeps both side panels usable.
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1600.0, 988.0])
        .with_min_inner_size([1240.0, 800.0])
        .with_title(WINDOW_TITLE);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(SilverTurnUi::new(cc)))),
    )
}

fn app_icon() -> Option<Arc<egui::IconData>> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/silverturn_icon_04.png"))
        .ok()
        .map(Arc::new)
}
