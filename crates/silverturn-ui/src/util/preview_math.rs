//! Preview zoom / pan maths.
//!
//! Zoom is stored in "steps" (integer-ish units) rather than raw factors so
//! the UI can animate smoothly between discrete steps while keeping the
//! factor bounded. `preview_zoom_factor_from_steps` converts step → factor.

use eframe::egui;

pub const PREVIEW_ZOOM_STEP: f32 = 1.2;
pub const PREVIEW_MIN_ZOOM_FACTOR: f32 = 0.1;
pub const PREVIEW_MAX_ZOOM_FACTOR: f32 = 50.0;

pub fn clamp_preview_zoom_steps(steps: f32) -> f32 {
    let min_steps = PREVIEW_MIN_ZOOM_FACTOR.log(PREVIEW_ZOOM_STEP);
    let max_steps = PREVIEW_MAX_ZOOM_FACTOR.log(PREVIEW_ZOOM_STEP);
    steps.clamp(min_steps, max_steps)
}

pub fn preview_zoom_factor_from_steps(steps: f32) -> f32 {
    PREVIEW_ZOOM_STEP.powf(clamp_preview_zoom_steps(steps))
}

pub fn fit_preview_scale(available: egui::Vec2, texture_size: egui::Vec2) -> f32 {
    if available.x <= 0.0 || available.y <= 0.0 || texture_size.x <= 0.0 || texture_size.y <= 0.0 {
        return 1.0;
    }

    (available.x / texture_size.x)
        .min(available.y / texture_size.y)
        .min(1.0)
        .max(0.1)
}

pub fn preview_image_size(
    available: egui::Vec2,
    texture_size: egui::Vec2,
    zoom_factor: f32,
) -> egui::Vec2 {
    texture_size
        * fit_preview_scale(available, texture_size)
        * zoom_factor.clamp(PREVIEW_MIN_ZOOM_FACTOR, PREVIEW_MAX_ZOOM_FACTOR)
}

pub fn stable_preview_layout_size(texture_size: egui::Vec2, target_max_dim: f32) -> egui::Vec2 {
    let largest = texture_size.x.max(texture_size.y);
    if largest <= 0.0 || target_max_dim <= 0.0 {
        return texture_size;
    }
    texture_size * (target_max_dim / largest)
}

pub fn preview_pan_limits(
    available: egui::Vec2,
    texture_size: egui::Vec2,
    zoom_factor: f32,
) -> egui::Vec2 {
    let size = preview_image_size(available, texture_size, zoom_factor);
    egui::vec2(
        ((size.x - available.x).max(0.0)) * 0.5,
        ((size.y - available.y).max(0.0)) * 0.5,
    )
}

pub fn clamp_preview_pan(
    pan: egui::Vec2,
    available: egui::Vec2,
    texture_size: egui::Vec2,
    zoom_factor: f32,
) -> egui::Vec2 {
    let limits = preview_pan_limits(available, texture_size, zoom_factor);
    egui::vec2(
        pan.x.clamp(-limits.x, limits.x),
        pan.y.clamp(-limits.y, limits.y),
    )
}

/// When the user scrolls to zoom, we recompute pan so the texel under the
/// pointer stays put (cinema-style zoom).
pub fn preview_pan_for_zoom_focus(
    pan: egui::Vec2,
    available: egui::Vec2,
    texture_size: egui::Vec2,
    current_zoom: f32,
    next_zoom: f32,
    viewport: egui::Rect,
    focus: egui::Pos2,
) -> egui::Vec2 {
    let current_size = preview_image_size(available, texture_size, current_zoom);
    if current_size.x <= 0.0 || current_size.y <= 0.0 {
        return clamp_preview_pan(pan, available, texture_size, next_zoom);
    }

    let current_rect = egui::Rect::from_center_size(viewport.center() + pan, current_size);
    let focus_uv = egui::vec2(
        ((focus.x - current_rect.min.x) / current_rect.width()).clamp(0.0, 1.0),
        ((focus.y - current_rect.min.y) / current_rect.height()).clamp(0.0, 1.0),
    );
    let next_size = preview_image_size(available, texture_size, next_zoom);
    let next_center = egui::pos2(
        focus.x + (0.5 - focus_uv.x) * next_size.x,
        focus.y + (0.5 - focus_uv.y) * next_size.y,
    );

    clamp_preview_pan(
        next_center - viewport.center(),
        available,
        texture_size,
        next_zoom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0e-4
    }

    #[test]
    fn preview_zoom_clamps_to_fit_and_upper_bound() {
        assert!(approx_eq(preview_zoom_factor_from_steps(-100.0), 0.1));
        assert!(approx_eq(preview_zoom_factor_from_steps(100.0), 50.0));
        assert!(approx_eq(preview_zoom_factor_from_steps(0.0), 1.0));
        assert!(preview_zoom_factor_from_steps(3.0) > 1.0);
    }

    #[test]
    fn preview_pan_stays_centered_at_fit_zoom() {
        let available = egui::vec2(800.0, 600.0);
        let texture_size = egui::vec2(1600.0, 1200.0);
        let pan = clamp_preview_pan(
            egui::vec2(120.0, -64.0),
            available,
            texture_size,
            preview_zoom_factor_from_steps(0.0),
        );

        assert!(approx_eq(pan.x, 0.0));
        assert!(approx_eq(pan.y, 0.0));
    }

    #[test]
    fn preview_pan_clamps_inside_zoomed_bounds() {
        let available = egui::vec2(800.0, 600.0);
        let texture_size = egui::vec2(1600.0, 1200.0);
        let zoom = preview_zoom_factor_from_steps(4.0);
        let limits = preview_pan_limits(available, texture_size, zoom);
        let pan = clamp_preview_pan(
            egui::vec2(10_000.0, -10_000.0),
            available,
            texture_size,
            zoom,
        );

        assert!(pan.x <= limits.x && pan.x >= -limits.x);
        assert!(pan.y <= limits.y && pan.y >= -limits.y);
    }

    #[test]
    fn cursor_zoom_keeps_pointer_on_same_texture_coordinate() {
        let available = egui::vec2(800.0, 600.0);
        let texture_size = egui::vec2(1600.0, 1200.0);
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, available);
        let focus = egui::pos2(620.0, 410.0);
        let current_zoom = preview_zoom_factor_from_steps(0.0);
        let next_zoom = preview_zoom_factor_from_steps(2.0);
        let next_pan = preview_pan_for_zoom_focus(
            egui::Vec2::ZERO,
            available,
            texture_size,
            current_zoom,
            next_zoom,
            viewport,
            focus,
        );
        let current_rect = egui::Rect::from_center_size(
            viewport.center(),
            preview_image_size(available, texture_size, current_zoom),
        );
        let next_rect = egui::Rect::from_center_size(
            viewport.center() + next_pan,
            preview_image_size(available, texture_size, next_zoom),
        );

        let current_uv = (
            (focus.x - current_rect.min.x) / current_rect.width(),
            (focus.y - current_rect.min.y) / current_rect.height(),
        );
        let next_uv = (
            (focus.x - next_rect.min.x) / next_rect.width(),
            (focus.y - next_rect.min.y) / next_rect.height(),
        );

        assert!(approx_eq(current_uv.0, next_uv.0));
        assert!(approx_eq(current_uv.1, next_uv.1));
    }
}
