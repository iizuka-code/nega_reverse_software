//! Shared drawing primitives.
//!
//! Everything here is a pure function over an [`egui::Ui`] plus a palette and
//! returns whatever interaction it observed — no application state lives here.
//! Components share the spacing / radius / elevation / motion tokens from
//! [`super::tokens`] so the whole UI moves and breathes consistently.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::theme::UiPalette;
use super::tokens;

// ---- Colour / motion helpers --------------------------------------------

/// Linear blend between two colours (operates on stored premultiplied bytes;
/// exact for the opaque surface colours we animate between).
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Eased hover emphasis in `0..1` for a widget response.
fn hover_t(ui: &egui::Ui, id: egui::Id, hovered: bool) -> f32 {
    ui.ctx()
        .animate_bool_with_time(id, hovered, tokens::MOTION_FAST)
}

// ---- Surfaces ------------------------------------------------------------

/// A "chrome" frame for the outermost surfaces (menu bar, status bar).
pub fn chrome_frame(palette: UiPalette) -> egui::Frame {
    tokens::chrome_frame(palette)
}

/// Run `add_contents` inside an elevated card and paint the 1px top highlight
/// "lip" that makes the surface read as physically raised.
pub fn card<R>(
    ui: &mut egui::Ui,
    palette: UiPalette,
    level: u8,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let response = tokens::elevation_frame(palette, level).show(ui, add_contents);
    if level >= 1 {
        let rect = response.response.rect;
        let r = tokens::RADIUS_MD as f32;
        ui.painter().line_segment(
            [
                Pos2::new(rect.left() + r, rect.top() + 0.75),
                Pos2::new(rect.right() - r, rect.top() + 0.75),
            ],
            Stroke::new(1.0, palette.glass_highlight),
        );
    }
    response.inner
}

/// A collapsible, animated develop section wrapped in a card. Returns the
/// closure result when the section is open.
pub fn develop_section<R>(
    ui: &mut egui::Ui,
    palette: UiPalette,
    id_salt: &str,
    title: &str,
    default_open: bool,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let mut out = None;
    card(ui, palette, 1, |ui| {
        let header = RichText::new(title)
            .size(tokens::TEXT_SECTION)
            .strong()
            .color(palette.text_muted);
        egui::CollapsingHeader::new(header)
            .id_salt(id_salt)
            .default_open(default_open)
            .show_unindented(ui, |ui| {
                ui.add_space(tokens::SPACE_XS);
                out = Some(add_contents(ui));
            });
    });
    ui.add_space(tokens::SPACE_SM);
    out
}

/// A simple titled section card (non-collapsing). Used in windows.
pub fn section<R>(
    ui: &mut egui::Ui,
    palette: UiPalette,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let result = card(ui, palette, 1, |ui| {
        section_header(ui, palette, title);
        ui.add_space(tokens::SPACE_XS);
        add_contents(ui)
    });
    ui.add_space(tokens::SPACE_SM);
    result
}

/// A section header label row.
pub fn section_header(ui: &mut egui::Ui, palette: UiPalette, title: &str) {
    ui.label(
        RichText::new(title)
            .size(tokens::TEXT_SECTION)
            .strong()
            .color(palette.text_muted),
    );
}

// ---- Buttons -------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Danger is part of the button API surface; not yet used.
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// A motion-aware button. Hover and press tints are interpolated over time so
/// controls feel alive rather than snapping between states.
pub fn button(
    ui: &mut egui::Ui,
    palette: UiPalette,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    min_size: Vec2,
) -> bool {
    let desired = Vec2::new(min_size.x.max(0.0), min_size.y.max(28.0));
    let (rect, response) = ui.allocate_exact_size(
        desired,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );

    let t = if enabled {
        hover_t(ui, response.id, response.hovered())
    } else {
        0.0
    };
    let pressed = enabled && response.is_pointer_button_down_on();

    let (base, hover, mut text_color, border) = match kind {
        BtnKind::Primary => (
            palette.accent,
            lerp_color(palette.accent, Color32::WHITE, 0.12),
            Color32::WHITE,
            Stroke::NONE,
        ),
        BtnKind::Secondary => (
            palette.panel_alt,
            palette.panel_hover,
            palette.text,
            Stroke::new(1.0, palette.border),
        ),
        BtnKind::Ghost => (
            Color32::TRANSPARENT,
            palette.panel_alt,
            palette.text_muted,
            Stroke::NONE,
        ),
        BtnKind::Danger => (
            palette.danger,
            lerp_color(palette.danger, Color32::WHITE, 0.12),
            Color32::WHITE,
            Stroke::NONE,
        ),
    };
    let mut fill = lerp_color(base, hover, t);
    if pressed {
        fill = lerp_color(fill, Color32::BLACK, 0.10);
    }
    if !enabled {
        fill = fill.gamma_multiply(0.5);
        text_color = text_color.gamma_multiply(0.5);
    }

    let corner = tokens::radius(tokens::RADIUS_SM);
    let painter = ui.painter();
    painter.rect_filled(rect, corner, fill);
    if border != Stroke::NONE {
        painter.rect_stroke(rect, corner, border, egui::StrokeKind::Inside);
    }
    if matches!(kind, BtnKind::Primary | BtnKind::Danger) {
        // Subtle top lip on filled buttons.
        painter.line_segment(
            [
                Pos2::new(rect.left() + 6.0, rect.top() + 0.75),
                Pos2::new(rect.right() - 6.0, rect.top() + 0.75),
            ],
            Stroke::new(1.0, Color32::from_white_alpha(28)),
        );
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(tokens::TEXT_LABEL),
        text_color,
    );

    enabled && response.clicked()
}

// ---- Segmented control ---------------------------------------------------

/// A two-or-more option segmented control with a sliding selection indicator.
/// Returns the index the user clicked this frame (if any). `options` carries
/// `(label, enabled)`.
pub fn segmented(
    ui: &mut egui::Ui,
    palette: UiPalette,
    id_salt: &str,
    options: &[(&str, bool)],
    selected: usize,
) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let height = 32.0;
    let full_width = ui.available_width();
    let (rect, _response) = ui.allocate_exact_size(Vec2::new(full_width, height), Sense::hover());
    let painter = ui.painter();
    let corner = tokens::radius(tokens::RADIUS_SM);
    painter.rect_filled(rect, corner, palette.panel_alt);

    let n = options.len() as f32;
    let seg_w = rect.width() / n;
    let pad = 3.0;

    // Animate the indicator's left edge to the selected segment.
    let target_x = rect.left() + seg_w * selected as f32;
    let anim_x = ui.ctx().animate_value_with_time(
        egui::Id::new((id_salt, "seg_x")),
        target_x,
        tokens::MOTION_MED,
    );
    let indicator = Rect::from_min_size(
        Pos2::new(anim_x + pad, rect.top() + pad),
        Vec2::new(seg_w - pad * 2.0, rect.height() - pad * 2.0),
    );
    ui.painter()
        .rect_filled(indicator, tokens::radius(tokens::RADIUS_SM), palette.panel);
    ui.painter().rect_stroke(
        indicator,
        tokens::radius(tokens::RADIUS_SM),
        Stroke::new(1.0, palette.border_strong),
        egui::StrokeKind::Inside,
    );

    let mut clicked = None;
    for (index, (label, enabled)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(rect.left() + seg_w * index as f32, rect.top()),
            Vec2::new(seg_w, rect.height()),
        );
        let response = ui.interact(
            seg_rect,
            egui::Id::new((id_salt, "seg", index)),
            if *enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let is_selected = index == selected;
        let color = if !*enabled {
            palette.text_subtle
        } else if is_selected {
            palette.text
        } else {
            palette.text_muted
        };
        ui.painter().text(
            seg_rect.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            egui::FontId::proportional(tokens::TEXT_LABEL),
            color,
        );
        if *enabled && response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

// ---- Sliders -------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct SliderRowResponse {
    pub changed: bool,
    pub checkpoint_undo: bool,
    pub edit_started: bool,
    pub edit_finished: bool,
}

impl std::ops::BitOrAssign for SliderRowResponse {
    fn bitor_assign(&mut self, rhs: Self) {
        self.changed |= rhs.changed;
        self.checkpoint_undo |= rhs.checkpoint_undo;
        self.edit_started |= rhs.edit_started;
        self.edit_finished |= rhs.edit_finished;
    }
}

/// A labelled slider with a value read-out and a compact per-control reset.
pub fn slider_row_with_reset(
    ui: &mut egui::Ui,
    palette: UiPalette,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    format: impl Fn(f32) -> String,
    reset_label: &str,
    default_value: f32,
) -> SliderRowResponse {
    let snapshot = *value;
    let mut reset_clicked = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .size(tokens::TEXT_LABEL)
                .color(palette.text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_reset = (*value - default_value).abs() > f32::EPSILON;
            if can_reset
                && button(
                    ui,
                    palette,
                    reset_label,
                    BtnKind::Ghost,
                    true,
                    Vec2::new(46.0, 22.0),
                )
            {
                *value = default_value;
                reset_clicked = true;
            }
            ui.add_space(tokens::SPACE_XS);
            ui.label(
                RichText::new(format(*value))
                    .color(palette.text_muted)
                    .monospace(),
            );
        });
    });
    let slider = egui::Slider::new(value, range)
        .show_value(false)
        .clamping(egui::SliderClamping::Always);
    let response = ui.add_sized([ui.available_width(), 18.0], slider);
    let changed = response.changed() || reset_clicked || (*value != snapshot);
    let edit_started = response.drag_started();
    let edit_finished = response.drag_stopped();
    let checkpoint_undo =
        reset_clicked || edit_started || (response.changed() && !response.dragged());
    ui.add_space(2.0);
    SliderRowResponse {
        changed,
        checkpoint_undo,
        edit_started,
        edit_finished,
    }
}

// ---- Small bits ----------------------------------------------------------

/// A thin separator line.
pub fn hline(ui: &mut egui::Ui, palette: UiPalette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, palette.border),
    );
}

/// A coloured status dot.
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// A clickable navigation/list row (left panel film roll, history, presets).
pub fn nav_row(
    ui: &mut egui::Ui,
    palette: UiPalette,
    selected: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    // Immediate-mode hover animation: drive the fill from last frame's hover
    // state (stored in ctx memory), then record this frame's state for next.
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let was_hovered = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let t = hover_t(ui, id, was_hovered);
    let fill = if selected {
        palette.accent_soft
    } else {
        lerp_color(Color32::TRANSPARENT, palette.panel_alt, t)
    };
    let frame = egui::Frame {
        fill,
        stroke: if selected {
            Stroke::new(1.0, palette.accent.gamma_multiply(0.7))
        } else {
            Stroke::NONE
        },
        corner_radius: tokens::radius(tokens::RADIUS_SM),
        inner_margin: egui::Margin::symmetric(tokens::SPACE_SM as i8, tokens::SPACE_XS as i8 + 1),
        ..Default::default()
    };
    let inner = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        add_contents(ui);
    });
    let response = inner.response.interact(Sense::click());
    ui.data_mut(|d| d.insert_temp(id, response.hovered()));
    response
}

// ---- Stats / debug widgets ----------------------------------------------

/// A compact metric card: small label over a large monospace value.
pub fn stat_card(ui: &mut egui::Ui, palette: UiPalette, label: &str, value: &str, sub: &str) {
    card(ui, palette, 0, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(label)
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_subtle),
        );
        ui.label(
            RichText::new(value)
                .size(tokens::TEXT_TITLE)
                .monospace()
                .color(palette.text),
        );
        if !sub.is_empty() {
            ui.label(
                RichText::new(sub)
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );
        }
    });
}

/// A key / value table (aligned label column + monospace value).
pub fn kv_table(ui: &mut egui::Ui, palette: UiPalette, rows: &[(String, String)]) {
    for (key, value) in rows {
        ui.horizontal(|ui| {
            ui.add_sized(
                [128.0, 16.0],
                egui::Label::new(
                    RichText::new(key)
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                )
                .truncate(),
            );
            ui.label(
                RichText::new(value)
                    .size(tokens::TEXT_NUMBER)
                    .monospace()
                    .color(palette.text),
            );
        });
    }
}

/// A stacked horizontal bar (e.g. render-stage timing breakdown).
pub fn stacked_bar(
    ui: &mut egui::Ui,
    palette: UiPalette,
    height: f32,
    segments: &[(f32, Color32)],
) {
    let total: f32 = segments.iter().map(|(v, _)| v.max(0.0)).sum();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    let corner = tokens::radius(tokens::RADIUS_SM);
    painter.rect_filled(rect, corner, palette.panel_alt);
    if total <= 0.0 {
        return;
    }
    let mut x = rect.left();
    for (value, color) in segments {
        let w = (value.max(0.0) / total) * rect.width();
        if w <= 0.0 {
            continue;
        }
        let seg = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(w, rect.height()));
        painter.rect_filled(seg, 0.0, *color);
        x += w;
    }
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
}

/// A line sparkline of recent values, auto-scaled to its own min/max.
pub fn sparkline(ui: &mut egui::Ui, palette: UiPalette, values: &[f32], height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, tokens::radius(tokens::RADIUS_SM), palette.panel_alt);
    if values.len() < 2 {
        return;
    }
    let min = values.iter().cloned().fold(f32::INFINITY, f32::min);
    let max = values.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let span = (max - min).max(1e-6);
    let inner = rect.shrink(4.0);
    let step = inner.width() / (values.len() - 1) as f32;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = inner.left() + step * i as f32;
            let y = inner.bottom() - ((v - min) / span) * inner.height();
            Pos2::new(x, y)
        })
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, palette.accent)));
}

// ---- Backgrounds ---------------------------------------------------------

pub fn paint_background(ctx: &egui::Context, palette: UiPalette) {
    let rect = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.rect_filled(rect, 0.0, palette.background);
}

/// Paint the dark-neutral canvas surface inside the preview panel.
pub fn paint_workspace_surface(painter: &egui::Painter, rect: Rect, palette: UiPalette) {
    painter.rect_filled(rect, 0.0, palette.workspace);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
}
