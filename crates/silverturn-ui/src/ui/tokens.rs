//! Centralized design tokens.
//!
//! Everything visual that used to be a magic number (spacing, corner radius,
//! elevation depth, type sizes) lives here so the whole UI shares one rhythm.
//! The scale is an 8pt-ish system on a base unit of 4px, radii are a small
//! consistent set, and panel proportions are tuned with the golden ratio so
//! the canvas always reads as the hero of the frame.

use eframe::egui::{self, CornerRadius, Margin, Stroke};

use super::theme::UiPalette;

// ---- Spacing scale (base unit = 4px) -------------------------------------

pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;
pub const SPACE_XXL: f32 = 40.0;

// ---- Corner radii --------------------------------------------------------

pub const RADIUS_SM: u8 = 6;
pub const RADIUS_MD: u8 = 10;
pub const RADIUS_LG: u8 = 14;

#[inline]
pub fn radius(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}

// ---- Golden ratio --------------------------------------------------------

pub const PHI: f32 = 1.618_034;

// ---- Panel geometry (defaults; panels stay resizable) --------------------

pub const LEFT_PANEL_WIDTH: f32 = 252.0;
pub const LEFT_PANEL_MIN: f32 = 208.0;
pub const LEFT_PANEL_MAX: f32 = 360.0;
pub const RIGHT_PANEL_WIDTH: f32 = 312.0;
pub const RIGHT_PANEL_MIN: f32 = 288.0;
pub const RIGHT_PANEL_MAX: f32 = 420.0;
pub const MENU_BAR_HEIGHT: f32 = 40.0;
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
pub const CANVAS_TOOLBAR_HEIGHT: f32 = 38.0;

// ---- Typography roles (point sizes) --------------------------------------
//
// A modular scale (ratio ≈ 1.2). Numeric values use a monospace family for
// stable, tabular-like alignment so digits don't jitter as values change.

pub const TEXT_DISPLAY: f32 = 30.0;
pub const TEXT_TITLE: f32 = 20.0;
pub const TEXT_PANEL_TITLE: f32 = 15.0;
pub const TEXT_SECTION: f32 = 12.5;
pub const TEXT_BODY: f32 = 13.0;
pub const TEXT_LABEL: f32 = 12.5;
pub const TEXT_CAPTION: f32 = 11.5;
pub const TEXT_NUMBER: f32 = 12.0;

// ---- Motion --------------------------------------------------------------

/// Fast UI feedback (hover / press tint).
pub const MOTION_FAST: f32 = 0.10;
/// Standard transition (section open / close, tab slide).
pub const MOTION_MED: f32 = 0.16;
/// Slower reveal (splash crossfade).
pub const MOTION_SLOW: f32 = 0.30;

// ---- Elevation -----------------------------------------------------------
//
// A small depth ladder. Higher levels float further off the background with
// softer, larger shadows. `card()` in `components` adds the 1px top highlight
// "lip" that makes a surface read as physically raised.

/// Returns the fill / corner radius / shadow for a given elevation level.
pub fn elevation_frame(palette: UiPalette, level: u8) -> egui::Frame {
    let (fill, corner, blur, offset_y, spread, inner) = match level {
        0 => (palette.panel_alt, RADIUS_SM, 0u8, 0i8, 0u8, SPACE_MD),
        1 => (palette.panel, RADIUS_MD, 14u8, 3i8, 0u8, SPACE_MD),
        2 => (palette.panel, RADIUS_MD, 24u8, 8i8, 0u8, SPACE_LG),
        _ => (palette.panel, RADIUS_LG, 40u8, 16i8, 1u8, SPACE_LG),
    };
    let shadow = if blur == 0 {
        egui::epaint::Shadow::NONE
    } else {
        egui::epaint::Shadow {
            offset: [0, offset_y],
            blur,
            spread,
            color: palette.shadow,
        }
    };
    egui::Frame {
        fill,
        stroke: Stroke::new(1.0, palette.border),
        corner_radius: radius(corner),
        inner_margin: Margin::same(inner as i8),
        outer_margin: Margin::ZERO,
        shadow,
    }
}

/// A chrome surface (menu bar / status bar): flat, square, hairline edge.
pub fn chrome_frame(palette: UiPalette) -> egui::Frame {
    egui::Frame {
        fill: palette.chrome,
        stroke: Stroke::NONE,
        corner_radius: CornerRadius::ZERO,
        inner_margin: Margin::symmetric(SPACE_MD as i8, (SPACE_XS + 1.0) as i8),
        outer_margin: Margin::ZERO,
        shadow: egui::epaint::Shadow::NONE,
    }
}
