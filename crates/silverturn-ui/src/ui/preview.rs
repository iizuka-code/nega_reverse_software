//! Central preview panel.
//!
//! This panel owns: pan/zoom of the rendered proxy texture, the WB sampling
//! click, scroll-to-zoom centred on the cursor, and drag-to-pan. The actual
//! proxy/texture comes from the backend — this module never touches pixels,
//! only display coordinates.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText, TextureHandle};
use silverturn_core::RetouchTool;

use super::components::{button, paint_workspace_surface, segmented, BtnKind};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;
use crate::util::preview_math::{
    clamp_preview_pan, preview_image_size, preview_pan_for_zoom_focus, preview_pan_limits,
    preview_zoom_factor_from_steps, stable_preview_layout_size,
};

const MIN_CROP_SPAN: f32 = 0.008;
const PREVIEW_LAYOUT_MAX_DIM: f32 = 1600.0;

pub struct PreviewSpec<'a> {
    pub title: &'a str,
    pub texture: Option<&'a TextureHandle>,
    pub busy_note: Option<&'a str>,
    pub click_note: &'a str,
    pub empty_note: &'a str,
    pub click_to_sample: bool,
    pub zoom_label: String,
    pub zoom_target_steps: f32,
    pub zoom_factor: f32,
    pub pan: egui::Vec2,
    pub pan_target: egui::Vec2,
    pub region_guides: &'a [RegionGuideSpec<'a>],
    pub crop_overlay: Option<CropOverlaySpec<'a>>,
    pub clone_overlay: Option<CloneBrushOverlaySpec<'a>>,
}

pub struct RegionGuideSpec<'a> {
    pub rect: [f32; 4],
    pub label: &'a str,
    pub color: Color32,
}

pub struct CropOverlaySpec<'a> {
    pub crop_rect: [f32; 4],
    pub hint: &'a str,
}

pub struct CloneBrushOverlaySpec<'a> {
    pub active: bool,
    pub source_point: Option<(f32, f32)>,
    pub brush_radius: f32,
    pub selected_operation_id: Option<u64>,
    pub selected_stroke_id: Option<u64>,
    pub operations: &'a [CloneOperationOverlaySpec],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneHandleKind {
    Source,
    Target,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneHandleDrag {
    pub operation_id: u64,
    pub handle: CloneHandleKind,
    pub point: (f32, f32),
    pub drag_started: bool,
    pub drag_finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneStrokeDrag {
    pub point: (f32, f32),
    pub drag_started: bool,
    pub drag_finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneOperationOverlaySpec {
    pub id: u64,
    pub tool: RetouchTool,
    pub enabled: bool,
    pub stroke_id: Option<u64>,
    pub target: (f32, f32),
    pub source: (f32, f32),
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
}

pub struct FilmstripContext<'a> {
    pub loaded_files: &'a [PathBuf],
    pub current_index: usize,
    pub thumbnails: &'a HashMap<PathBuf, TextureHandle>,
    pub thumbnail_busy: bool,
    pub thumbnail_scroll_x: &'a mut f32,
}

#[derive(Debug, Default)]
pub struct PreviewInteraction {
    pub click: Option<(f32, f32)>,
    pub clone_operation_selected: Option<u64>,
    pub clone_stroke_selected: Option<u64>,
    pub clone_handle_drag: Option<CloneHandleDrag>,
    pub clone_stroke_drag: Option<CloneStrokeDrag>,
    pub zoom_target_steps: Option<f32>,
    pub pan: Option<egui::Vec2>,
    pub pan_target: Option<egui::Vec2>,
    pub checkpoint_undo: bool,
    pub crop_changed: Option<[f32; 4]>,
    pub crop_apply: bool,
    pub crop_cancel: bool,
}

/// Draw the preview panel. Returns whatever interactions the user triggered
/// this frame; the caller applies them to its state.
pub fn draw_preview(
    ui: &mut egui::Ui,
    palette: UiPalette,
    spec: PreviewSpec<'_>,
) -> PreviewInteraction {
    let mut interaction = PreviewInteraction::default();
    let available = ui.available_size();

    let sense = if spec.click_to_sample {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click_and_drag()
    };
    let (workspace_rect, response) = ui.allocate_exact_size(available, sense);
    let painter = ui.painter_at(workspace_rect);
    paint_workspace_surface(&painter, workspace_rect, palette);

    // Overlay labels: file-like title top-left, zoom percent top-right.
    let overlay_rect = workspace_rect.shrink2(egui::vec2(18.0, 14.0));
    painter.text(
        overlay_rect.left_top(),
        egui::Align2::LEFT_TOP,
        spec.title,
        egui::FontId::proportional(14.0),
        palette.text_muted,
    );
    painter.text(
        overlay_rect.right_top(),
        egui::Align2::RIGHT_TOP,
        &spec.zoom_label,
        egui::FontId::proportional(13.0),
        palette.text_muted,
    );

    let viewport = workspace_rect.shrink2(egui::vec2(28.0, 28.0));

    let Some(texture) = spec.texture else {
        draw_placeholder(&painter, viewport, palette, spec.busy_note, spec.empty_note);
        return interaction;
    };

    let texture_size = texture.size_vec2();
    let layout_size = stable_preview_layout_size(texture_size, PREVIEW_LAYOUT_MAX_DIM);
    let zoom_factor = spec.zoom_factor;
    let mut pan = clamp_preview_pan(spec.pan, viewport.size(), layout_size, zoom_factor);
    let mut pan_target = clamp_preview_pan(
        spec.pan_target,
        viewport.size(),
        layout_size,
        preview_zoom_factor_from_steps(spec.zoom_target_steps),
    );

    // Scroll-to-zoom, keeping the cursor anchored on the same texel.
    if response.hovered() {
        let pointer_pos = response.hover_pos();
        let scroll_delta = ui.input(|input| input.raw_scroll_delta.y);
        if scroll_delta.abs() > 0.0 {
            let delta_steps = (scroll_delta / 120.0) * 0.55;
            let next_zoom_steps = crate::util::preview_math::clamp_preview_zoom_steps(
                spec.zoom_target_steps + delta_steps,
            );
            let next_zoom_factor = preview_zoom_factor_from_steps(next_zoom_steps);
            if (next_zoom_factor - preview_zoom_factor_from_steps(spec.zoom_target_steps)).abs()
                > 0.0001
            {
                if let Some(pointer_pos) = pointer_pos {
                    pan_target = preview_pan_for_zoom_focus(
                        pan_target,
                        viewport.size(),
                        layout_size,
                        preview_zoom_factor_from_steps(spec.zoom_target_steps),
                        next_zoom_factor,
                        viewport,
                        pointer_pos,
                    );
                }
                interaction.checkpoint_undo = true;
                interaction.zoom_target_steps = Some(next_zoom_steps);
                interaction.pan_target = Some(pan_target);
            }
        }
    }

    let mut crop_rect_for_draw = spec
        .crop_overlay
        .as_ref()
        .map(|overlay| normalize_crop_rect(overlay.crop_rect));
    let mut crop_drag_active = false;
    let mut crop_focus_corner = None;
    if let Some(crop_rect) = crop_rect_for_draw {
        let image_rect = egui::Rect::from_center_size(
            viewport.center() + pan,
            preview_image_size(viewport.size(), layout_size, zoom_factor),
        );
        let edit = interact_crop_edges(ui, image_rect, crop_rect);
        crop_drag_active = edit.drag_active;
        crop_focus_corner = edit.focus_corner;
        if let Some(updated) = edit.updated_crop {
            crop_rect_for_draw = Some(updated);
            interaction.crop_changed = Some(updated);
        }
    }

    // Drag-to-pan (disabled in WB sampling mode and while crop edges move).
    if !spec.click_to_sample && !crop_drag_active && response.dragged() {
        if response.drag_started() {
            interaction.checkpoint_undo = true;
        }
        let pointer_delta = ui.input(|input| input.pointer.delta());
        pan += pointer_delta;
        pan = clamp_preview_pan(pan, viewport.size(), layout_size, zoom_factor);
        pan_target = pan;
        if preview_pan_limits(viewport.size(), layout_size, zoom_factor).length_sq() > 0.0 {
            ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Grabbing);
        }
    } else if !spec.click_to_sample
        && response.hovered()
        && preview_pan_limits(viewport.size(), layout_size, zoom_factor).length_sq() > 0.0
    {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Grab);
    }
    interaction.pan = Some(pan);
    interaction.pan_target = interaction.pan_target.or(Some(pan_target));

    // Image placement: centre within viewport, apply pan.
    let size = preview_image_size(viewport.size(), layout_size, zoom_factor);
    let image_rect = egui::Rect::from_center_size(viewport.center() + pan, size);

    let matte_rect = image_rect.expand(4.0);
    painter.rect_filled(matte_rect, 2.0, Color32::from_black_alpha(68));
    painter.rect_stroke(
        matte_rect,
        2.0,
        egui::Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        image_rect.expand(1.0),
        2.0,
        egui::Stroke::new(1.0, palette.glass_highlight),
        egui::StrokeKind::Inside,
    );
    painter.with_clip_rect(viewport).image(
        texture.id(),
        image_rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );

    for guide in spec.region_guides {
        draw_region_guide(&painter, viewport, image_rect, guide);
    }

    if let (Some(overlay), Some(crop_rect)) = (spec.crop_overlay.as_ref(), crop_rect_for_draw) {
        draw_crop_overlay(&painter, viewport, image_rect, crop_rect, palette);
        if let Some(corner) = crop_focus_corner {
            draw_crop_corner_magnifier(
                &painter, viewport, image_rect, texture, crop_rect, corner, palette,
            );
        }
        draw_crop_hint(&painter, overlay_rect, palette, overlay.hint);
    }

    let hover_normalized = response
        .hover_pos()
        .filter(|pos| image_rect.contains(*pos))
        .map(|pos| display_point_to_normalized(image_rect, pos));
    if let Some(overlay) = spec.clone_overlay.as_ref() {
        draw_clone_brush_overlay(
            &painter,
            viewport,
            image_rect,
            palette,
            overlay,
            hover_normalized,
        );
        if overlay.active {
            interaction.clone_handle_drag = interact_clone_handles(ui, image_rect, overlay);
        }
    }

    // Badges: busy label or "click to sample" hint.
    if let Some(note) = spec.busy_note {
        draw_badge(&painter, overlay_rect, palette, note, palette.warning);
    } else if spec.click_to_sample {
        draw_badge(
            &painter,
            overlay_rect,
            palette,
            spec.click_note,
            palette.accent,
        );
    }

    if spec.click_to_sample && response.hovered() {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Crosshair);
    }
    if spec.click_to_sample
        && interaction.clone_handle_drag.is_none()
        && (response.drag_started() || response.dragged() || response.drag_stopped())
    {
        if let Some(pointer) = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|input| input.pointer.interact_pos()))
        {
            if let Some(overlay) = spec.clone_overlay.as_ref() {
                if response.drag_started() {
                    if let Some(hit) =
                        hit_test_retouch_operation_spec(overlay.operations, image_rect, pointer)
                    {
                        if ui.input(|input| input.modifiers.shift) {
                            if let Some(stroke_id) = hit.stroke_id {
                                interaction.clone_stroke_selected = Some(stroke_id);
                            } else {
                                interaction.clone_operation_selected = Some(hit.id);
                            }
                        } else {
                            interaction.clone_operation_selected = Some(hit.id);
                        }
                    }
                }
                if overlay.active
                    && interaction.clone_operation_selected.is_none()
                    && interaction.clone_stroke_selected.is_none()
                    && image_rect.contains(pointer)
                {
                    interaction.clone_stroke_drag = Some(CloneStrokeDrag {
                        point: display_point_to_normalized(image_rect, pointer),
                        drag_started: response.drag_started(),
                        drag_finished: response.drag_stopped(),
                    });
                }
            }
        }
    }
    if spec.click_to_sample
        && response.clicked()
        && interaction.clone_handle_drag.is_none()
        && interaction.clone_stroke_drag.is_none()
    {
        if let Some(pointer) = response.interact_pointer_pos() {
            if let Some(overlay) = spec.clone_overlay.as_ref() {
                if let Some(hit) =
                    hit_test_retouch_operation_spec(overlay.operations, image_rect, pointer)
                {
                    if ui.input(|input| input.modifiers.shift) {
                        if let Some(stroke_id) = hit.stroke_id {
                            interaction.clone_stroke_selected = Some(stroke_id);
                        } else {
                            interaction.clone_operation_selected = Some(hit.id);
                        }
                    } else {
                        interaction.clone_operation_selected = Some(hit.id);
                    }
                }
            }
            if interaction.clone_operation_selected.is_none()
                && interaction.clone_stroke_selected.is_none()
            {
                interaction.click = Some(display_point_to_normalized(image_rect, pointer));
            }
        }
    }

    interaction
}

fn draw_clone_brush_overlay(
    painter: &egui::Painter,
    viewport: egui::Rect,
    image_rect: egui::Rect,
    palette: UiPalette,
    overlay: &CloneBrushOverlaySpec<'_>,
    hover_normalized: Option<(f32, f32)>,
) {
    let clip = viewport.intersect(image_rect);
    let painter = painter.with_clip_rect(clip);
    let source_color = Color32::from_rgb(96, 172, 240);
    let target_color = palette.accent;
    let selected_color = Color32::from_rgb(255, 214, 64);
    let selected_stroke_color = Color32::from_rgb(126, 231, 135);

    for operation in overlay.operations {
        let selected = overlay.selected_operation_id == Some(operation.id);
        let stroke_selected = !selected
            && operation
                .stroke_id
                .is_some_and(|stroke_id| overlay.selected_stroke_id == Some(stroke_id));
        let source = normalized_point_to_display(image_rect, operation.source);
        let target = normalized_point_to_display(image_rect, operation.target);
        let radius = normalized_radius_to_pixels(image_rect, operation.radius);
        let target_color = match operation.tool {
            RetouchTool::Clone => target_color,
            RetouchTool::Heal => Color32::from_rgb(198, 142, 255),
        };
        let stroke_color = if !operation.enabled {
            palette.text_muted.gamma_multiply(0.45)
        } else if selected {
            selected_color
        } else if stroke_selected {
            selected_stroke_color
        } else {
            target_color
        };
        let width = if !operation.enabled {
            1.0
        } else if selected {
            2.2
        } else if stroke_selected {
            2.0
        } else {
            1.4
        };

        painter.line_segment(
            [source, target],
            egui::Stroke::new(1.0, stroke_color.gamma_multiply(0.45)),
        );
        painter.circle_stroke(target, radius, egui::Stroke::new(width, stroke_color));
        painter.circle_stroke(
            target,
            radius * (1.0 - operation.feather.clamp(0.0, 1.0)).max(0.15),
            egui::Stroke::new(1.0, stroke_color.gamma_multiply(0.45)),
        );
        painter.circle_filled(
            target,
            if selected || stroke_selected {
                4.5
            } else {
                3.5
            },
            stroke_color,
        );
        painter.circle_filled(source, 3.2, source_color);
        painter.circle_stroke(source, 6.0, egui::Stroke::new(1.2, source_color));
        if selected {
            painter.text(
                target + egui::vec2(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                format!("#{}", operation.id),
                egui::FontId::proportional(11.0),
                selected_color,
            );
        } else if stroke_selected {
            if let Some(stroke_id) = operation.stroke_id {
                painter.text(
                    target + egui::vec2(8.0, -8.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("S#{}", stroke_id),
                    egui::FontId::proportional(10.0),
                    selected_stroke_color,
                );
            }
        }
    }

    if let Some(source) = overlay.source_point {
        let source = normalized_point_to_display(image_rect, source);
        painter.circle_stroke(source, 8.0, egui::Stroke::new(1.5, source_color));
        painter.line_segment(
            [source - egui::vec2(6.0, 0.0), source + egui::vec2(6.0, 0.0)],
            egui::Stroke::new(1.0, source_color),
        );
        painter.line_segment(
            [source - egui::vec2(0.0, 6.0), source + egui::vec2(0.0, 6.0)],
            egui::Stroke::new(1.0, source_color),
        );
    }

    if overlay.active {
        if let Some(point) = hover_normalized {
            let center = normalized_point_to_display(image_rect, point);
            let radius = normalized_radius_to_pixels(image_rect, overlay.brush_radius);
            painter.circle_stroke(center, radius, egui::Stroke::new(1.4, selected_color));
            painter.circle_stroke(
                center,
                3.0,
                egui::Stroke::new(1.0, selected_color.gamma_multiply(0.7)),
            );
        }
    }
}

fn display_point_to_normalized(image_rect: egui::Rect, point: egui::Pos2) -> (f32, f32) {
    (
        ((point.x - image_rect.min.x) / image_rect.width()).clamp(0.0, 1.0),
        ((point.y - image_rect.min.y) / image_rect.height()).clamp(0.0, 1.0),
    )
}

fn normalized_point_to_display(image_rect: egui::Rect, point: (f32, f32)) -> egui::Pos2 {
    egui::pos2(
        image_rect.left() + point.0.clamp(0.0, 1.0) * image_rect.width(),
        image_rect.top() + point.1.clamp(0.0, 1.0) * image_rect.height(),
    )
}

fn normalized_radius_to_pixels(image_rect: egui::Rect, radius: f32) -> f32 {
    (radius.clamp(0.0005, 0.5) * image_rect.width().min(image_rect.height())).max(1.0)
}

#[cfg(test)]
fn hit_test_clone_operation(
    operations: &[CloneOperationOverlaySpec],
    image_rect: egui::Rect,
    pointer: egui::Pos2,
) -> Option<u64> {
    hit_test_retouch_operation_spec(operations, image_rect, pointer).map(|operation| operation.id)
}

fn hit_test_retouch_operation_spec<'a>(
    operations: &'a [CloneOperationOverlaySpec],
    image_rect: egui::Rect,
    pointer: egui::Pos2,
) -> Option<&'a CloneOperationOverlaySpec> {
    operations
        .iter()
        .filter_map(|operation| {
            let target = normalized_point_to_display(image_rect, operation.target);
            let hit_radius =
                (normalized_radius_to_pixels(image_rect, operation.radius) + 8.0).max(14.0);
            let distance = target.distance(pointer);
            (distance <= hit_radius).then_some((operation, distance))
        })
        .min_by(|left, right| {
            left.1
                .partial_cmp(&right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(operation, _)| operation)
}

fn interact_clone_handles(
    ui: &mut egui::Ui,
    image_rect: egui::Rect,
    overlay: &CloneBrushOverlaySpec<'_>,
) -> Option<CloneHandleDrag> {
    let selected_id = overlay.selected_operation_id?;
    let operation = overlay
        .operations
        .iter()
        .find(|operation| operation.id == selected_id)?;
    let source_pos = normalized_point_to_display(image_rect, operation.source);
    let target_pos = normalized_point_to_display(image_rect, operation.target);
    let source_response = ui.interact(
        egui::Rect::from_center_size(source_pos, egui::vec2(28.0, 28.0)),
        egui::Id::new(("clone_handle_source", selected_id)),
        egui::Sense::drag(),
    );
    let target_response = ui.interact(
        egui::Rect::from_center_size(target_pos, egui::vec2(32.0, 32.0)),
        egui::Id::new(("clone_handle_target", selected_id)),
        egui::Sense::drag(),
    );

    let source_active = source_response.dragged()
        || source_response.drag_started()
        || source_response.drag_stopped();
    let target_active = target_response.dragged()
        || target_response.drag_started()
        || target_response.drag_stopped();
    if source_response.hovered() || target_response.hovered() {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Grab);
    }
    if source_response.dragged() || target_response.dragged() {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::Grabbing);
    }

    let (handle, response) = if target_active {
        (CloneHandleKind::Target, &target_response)
    } else if source_active {
        (CloneHandleKind::Source, &source_response)
    } else {
        return None;
    };
    let point = response
        .interact_pointer_pos()
        .or_else(|| ui.input(|input| input.pointer.interact_pos()))?;
    Some(CloneHandleDrag {
        operation_id: selected_id,
        handle,
        point: display_point_to_normalized(image_rect, point),
        drag_started: response.drag_started(),
        drag_finished: response.drag_stopped(),
    })
}

fn draw_placeholder(
    painter: &egui::Painter,
    viewport: egui::Rect,
    palette: UiPalette,
    busy_note: Option<&str>,
    empty_note: &str,
) {
    if let Some(note) = busy_note {
        painter.rect_stroke(
            viewport.shrink(16.0),
            8.0,
            egui::Stroke::new(1.0, palette.warning.gamma_multiply(0.35)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            viewport.center(),
            egui::Align2::CENTER_CENTER,
            note,
            egui::FontId::proportional(16.0),
            palette.warning,
        );
    } else {
        painter.rect_stroke(
            viewport.shrink(16.0),
            8.0,
            egui::Stroke::new(1.0, palette.border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            viewport.center(),
            egui::Align2::CENTER_CENTER,
            empty_note,
            egui::FontId::proportional(16.0),
            palette.text_muted,
        );
    }
}

fn draw_badge(
    painter: &egui::Painter,
    overlay_rect: egui::Rect,
    palette: UiPalette,
    text: &str,
    text_color: Color32,
) {
    let badge_rect = egui::Rect::from_min_size(
        overlay_rect.left_bottom() - egui::vec2(0.0, 30.0),
        egui::vec2(230.0, 23.0),
    );
    painter.rect_filled(badge_rect, 4.0, palette.panel);
    painter.rect_stroke(
        badge_rect,
        4.0,
        egui::Stroke::new(1.0, text_color.gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(13.0),
        text_color,
    );
}

#[derive(Debug, Default)]
struct CropEdgeEdit {
    updated_crop: Option<[f32; 4]>,
    drag_active: bool,
    focus_corner: Option<CropCorner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CropCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

fn interact_crop_edges(
    ui: &mut egui::Ui,
    image_rect: egui::Rect,
    crop_rect: [f32; 4],
) -> CropEdgeEdit {
    let mut crop = normalize_crop_rect(crop_rect);
    let mut left = crop[0];
    let mut top = crop[1];
    let mut right = crop[0] + crop[2];
    let mut bottom = crop[1] + crop[3];
    let display = crop_display_rect(image_rect, crop);
    let hit = 18.0;
    let corner_hit = 32.0;

    let left_response = ui.interact(
        egui::Rect::from_min_max(
            egui::pos2(display.left() - hit * 0.5, display.top()),
            egui::pos2(display.left() + hit * 0.5, display.bottom()),
        ),
        egui::Id::new("preview_crop_left_edge"),
        egui::Sense::drag(),
    );
    let right_response = ui.interact(
        egui::Rect::from_min_max(
            egui::pos2(display.right() - hit * 0.5, display.top()),
            egui::pos2(display.right() + hit * 0.5, display.bottom()),
        ),
        egui::Id::new("preview_crop_right_edge"),
        egui::Sense::drag(),
    );
    let top_response = ui.interact(
        egui::Rect::from_min_max(
            egui::pos2(display.left(), display.top() - hit * 0.5),
            egui::pos2(display.right(), display.top() + hit * 0.5),
        ),
        egui::Id::new("preview_crop_top_edge"),
        egui::Sense::drag(),
    );
    let bottom_response = ui.interact(
        egui::Rect::from_min_max(
            egui::pos2(display.left(), display.bottom() - hit * 0.5),
            egui::pos2(display.right(), display.bottom() + hit * 0.5),
        ),
        egui::Id::new("preview_crop_bottom_edge"),
        egui::Sense::drag(),
    );
    let top_left_response = ui.interact(
        egui::Rect::from_center_size(display.left_top(), egui::vec2(corner_hit, corner_hit)),
        egui::Id::new("preview_crop_top_left_corner"),
        egui::Sense::drag(),
    );
    let top_right_response = ui.interact(
        egui::Rect::from_center_size(display.right_top(), egui::vec2(corner_hit, corner_hit)),
        egui::Id::new("preview_crop_top_right_corner"),
        egui::Sense::drag(),
    );
    let bottom_left_response = ui.interact(
        egui::Rect::from_center_size(display.left_bottom(), egui::vec2(corner_hit, corner_hit)),
        egui::Id::new("preview_crop_bottom_left_corner"),
        egui::Sense::drag(),
    );
    let bottom_right_response = ui.interact(
        egui::Rect::from_center_size(display.right_bottom(), egui::vec2(corner_hit, corner_hit)),
        egui::Id::new("preview_crop_bottom_right_corner"),
        egui::Sense::drag(),
    );

    let dx = ui.input(|input| input.pointer.delta().x) / image_rect.width().max(1.0);
    let dy = ui.input(|input| input.pointer.delta().y) / image_rect.height().max(1.0);
    let corner_focus = [
        (CropCorner::TopLeft, &top_left_response),
        (CropCorner::TopRight, &top_right_response),
        (CropCorner::BottomLeft, &bottom_left_response),
        (CropCorner::BottomRight, &bottom_right_response),
    ]
    .into_iter()
    .find_map(|(corner, response)| (response.hovered() || response.dragged()).then_some(corner));
    let horizontal_hover = left_response.hovered()
        || left_response.dragged()
        || right_response.hovered()
        || right_response.dragged()
        || corner_focus.is_some();
    let vertical_hover = top_response.hovered()
        || top_response.dragged()
        || bottom_response.hovered()
        || bottom_response.dragged()
        || corner_focus.is_some();
    if horizontal_hover {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::ResizeHorizontal);
    }
    if vertical_hover {
        ui.output_mut(|output| output.cursor_icon = egui::CursorIcon::ResizeVertical);
    }

    let corner_drag = top_left_response.dragged()
        || top_right_response.dragged()
        || bottom_left_response.dragged()
        || bottom_right_response.dragged();

    if !corner_drag && left_response.dragged() {
        left = (left + dx).clamp(0.0, right - MIN_CROP_SPAN);
    }
    if !corner_drag && right_response.dragged() {
        right = (right + dx).clamp(left + MIN_CROP_SPAN, 1.0);
    }
    if !corner_drag && top_response.dragged() {
        top = (top + dy).clamp(0.0, bottom - MIN_CROP_SPAN);
    }
    if !corner_drag && bottom_response.dragged() {
        bottom = (bottom + dy).clamp(top + MIN_CROP_SPAN, 1.0);
    }

    if top_left_response.dragged() {
        left = (left + dx).clamp(0.0, right - MIN_CROP_SPAN);
        top = (top + dy).clamp(0.0, bottom - MIN_CROP_SPAN);
    }
    if top_right_response.dragged() {
        right = (right + dx).clamp(left + MIN_CROP_SPAN, 1.0);
        top = (top + dy).clamp(0.0, bottom - MIN_CROP_SPAN);
    }
    if bottom_left_response.dragged() {
        left = (left + dx).clamp(0.0, right - MIN_CROP_SPAN);
        bottom = (bottom + dy).clamp(top + MIN_CROP_SPAN, 1.0);
    }
    if bottom_right_response.dragged() {
        right = (right + dx).clamp(left + MIN_CROP_SPAN, 1.0);
        bottom = (bottom + dy).clamp(top + MIN_CROP_SPAN, 1.0);
    }

    crop = normalize_crop_rect([left, top, right - left, bottom - top]);
    let changed = crop_changed(crop_rect, crop);
    let drag_active = left_response.dragged()
        || right_response.dragged()
        || top_response.dragged()
        || bottom_response.dragged()
        || corner_drag;
    CropEdgeEdit {
        updated_crop: changed.then_some(crop),
        drag_active,
        focus_corner: corner_focus,
    }
}

fn draw_crop_overlay(
    painter: &egui::Painter,
    viewport: egui::Rect,
    image_rect: egui::Rect,
    crop_rect: [f32; 4],
    palette: UiPalette,
) {
    let display = crop_display_rect(image_rect, crop_rect);
    let yellow = Color32::from_rgb(255, 214, 64);
    let dim = Color32::from_black_alpha(96);
    let outside = [
        egui::Rect::from_min_max(viewport.min, egui::pos2(viewport.right(), display.top())),
        egui::Rect::from_min_max(egui::pos2(viewport.left(), display.bottom()), viewport.max),
        egui::Rect::from_min_max(
            egui::pos2(viewport.left(), display.top()),
            egui::pos2(display.left(), display.bottom()),
        ),
        egui::Rect::from_min_max(
            egui::pos2(display.right(), display.top()),
            egui::pos2(viewport.right(), display.bottom()),
        ),
    ];
    for rect in outside {
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, dim);
        }
    }
    painter.rect_stroke(
        display,
        0.0,
        egui::Stroke::new(2.0, yellow),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        display.expand(3.0),
        0.0,
        egui::Stroke::new(1.0, yellow.gamma_multiply(0.35)),
        egui::StrokeKind::Inside,
    );

    let handle_fill = palette.panel;
    for point in [
        display.left_top(),
        display.right_top(),
        display.left_bottom(),
        display.right_bottom(),
    ] {
        painter.circle_filled(point, 4.0, handle_fill);
        painter.circle_stroke(point, 4.0, egui::Stroke::new(1.5, yellow));
    }
}

fn draw_crop_corner_magnifier(
    painter: &egui::Painter,
    viewport: egui::Rect,
    image_rect: egui::Rect,
    texture: &TextureHandle,
    crop_rect: [f32; 4],
    corner: CropCorner,
    palette: UiPalette,
) {
    let crop = normalize_crop_rect(crop_rect);
    let uv_center = match corner {
        CropCorner::TopLeft => egui::pos2(crop[0], crop[1]),
        CropCorner::TopRight => egui::pos2(crop[0] + crop[2], crop[1]),
        CropCorner::BottomLeft => egui::pos2(crop[0], crop[1] + crop[3]),
        CropCorner::BottomRight => egui::pos2(crop[0] + crop[2], crop[1] + crop[3]),
    };
    let display_corner = egui::pos2(
        image_rect.left() + uv_center.x * image_rect.width(),
        image_rect.top() + uv_center.y * image_rect.height(),
    );
    let size = egui::vec2(132.0, 132.0);
    let mut rect = egui::Rect::from_center_size(display_corner + egui::vec2(90.0, -90.0), size);
    if rect.right() > viewport.right() {
        rect = rect.translate(egui::vec2(viewport.right() - rect.right(), 0.0));
    }
    if rect.left() < viewport.left() {
        rect = rect.translate(egui::vec2(viewport.left() - rect.left(), 0.0));
    }
    if rect.top() < viewport.top() {
        rect = rect.translate(egui::vec2(0.0, viewport.top() - rect.top()));
    }
    if rect.bottom() > viewport.bottom() {
        rect = rect.translate(egui::vec2(0.0, viewport.bottom() - rect.bottom()));
    }

    let uv_radius = 0.035;
    let uv = egui::Rect::from_min_max(
        egui::pos2(
            (uv_center.x - uv_radius).clamp(0.0, 1.0),
            (uv_center.y - uv_radius).clamp(0.0, 1.0),
        ),
        egui::pos2(
            (uv_center.x + uv_radius).clamp(0.0, 1.0),
            (uv_center.y + uv_radius).clamp(0.0, 1.0),
        ),
    );
    painter.rect_filled(rect, 8.0, palette.panel.gamma_multiply(0.96));
    painter.image(texture.id(), rect.shrink(8.0), uv, Color32::WHITE);
    painter.rect_stroke(
        rect,
        8.0,
        egui::Stroke::new(1.5, Color32::from_rgb(255, 214, 64)),
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [rect.center_top(), rect.center_bottom()],
        egui::Stroke::new(1.0, Color32::from_rgb(255, 214, 64).gamma_multiply(0.65)),
    );
    painter.line_segment(
        [rect.left_center(), rect.right_center()],
        egui::Stroke::new(1.0, Color32::from_rgb(255, 214, 64).gamma_multiply(0.65)),
    );
}

fn draw_region_guide(
    painter: &egui::Painter,
    viewport: egui::Rect,
    image_rect: egui::Rect,
    guide: &RegionGuideSpec<'_>,
) {
    let display = crop_display_rect(image_rect, guide.rect);
    if !display.intersects(viewport) {
        return;
    }
    let clipped = display.intersect(viewport);
    painter.rect_stroke(
        clipped,
        0.0,
        egui::Stroke::new(1.6, guide.color),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        clipped.expand(3.0),
        0.0,
        egui::Stroke::new(1.0, guide.color.gamma_multiply(0.32)),
        egui::StrokeKind::Inside,
    );
    let label_rect = egui::Rect::from_min_size(
        clipped.left_top() + egui::vec2(6.0, 6.0),
        egui::vec2(112.0, 20.0),
    );
    painter.rect_filled(label_rect, 4.0, Color32::from_black_alpha(132));
    painter.text(
        label_rect.center(),
        egui::Align2::CENTER_CENTER,
        guide.label,
        egui::FontId::proportional(11.5),
        guide.color,
    );
}

fn draw_crop_hint(
    painter: &egui::Painter,
    overlay_rect: egui::Rect,
    palette: UiPalette,
    hint: &str,
) {
    let rect = egui::Rect::from_min_size(
        overlay_rect.left_bottom() + egui::vec2(0.0, 8.0),
        egui::vec2(330.0, 30.0),
    );
    painter.rect_filled(rect, 6.0, palette.panel.gamma_multiply(0.92));
    painter.rect_stroke(
        rect,
        6.0,
        egui::Stroke::new(1.0, Color32::from_rgb(255, 214, 64).gamma_multiply(0.55)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        hint,
        egui::FontId::proportional(12.0),
        palette.text,
    );
}

fn crop_display_rect(image_rect: egui::Rect, crop_rect: [f32; 4]) -> egui::Rect {
    let crop = normalize_crop_rect(crop_rect);
    egui::Rect::from_min_max(
        egui::pos2(
            image_rect.left() + crop[0] * image_rect.width(),
            image_rect.top() + crop[1] * image_rect.height(),
        ),
        egui::pos2(
            image_rect.left() + (crop[0] + crop[2]) * image_rect.width(),
            image_rect.top() + (crop[1] + crop[3]) * image_rect.height(),
        ),
    )
}

fn normalize_crop_rect(crop_rect: [f32; 4]) -> [f32; 4] {
    let left = crop_rect[0].clamp(0.0, 1.0 - MIN_CROP_SPAN);
    let top = crop_rect[1].clamp(0.0, 1.0 - MIN_CROP_SPAN);
    let right = (crop_rect[0] + crop_rect[2]).clamp(left + MIN_CROP_SPAN, 1.0);
    let bottom = (crop_rect[1] + crop_rect[3]).clamp(top + MIN_CROP_SPAN, 1.0);
    [left, top, right - left, bottom - top]
}

fn crop_changed(left: [f32; 4], right: [f32; 4]) -> bool {
    left.iter()
        .zip(right.iter())
        .any(|(left, right)| (left - right).abs() > 0.0005)
}

/// Inputs for the thin toolbar above the canvas.
pub struct CanvasToolbarContext<'a> {
    pub ui_language: UiLanguage,
    pub file_label: &'a str,
    pub showing_processed: bool,
    pub has_source: bool,
    pub has_processed: bool,
    pub wb_active: bool,
    pub clone_brush_active: bool,
    pub has_loaded: bool,
    pub zoom_label: String,
}

#[derive(Default)]
pub struct CanvasToolbarRequest {
    pub show_source: bool,
    pub show_processed: bool,
    pub toggle_wb: bool,
    pub toggle_clone_brush: bool,
    pub zoom_fit: bool,
    pub zoom_in: bool,
    pub zoom_out: bool,
}

/// A slim toolbar over the canvas: file label, Source/Processed switch, WB
/// eyedropper, and zoom controls.
pub fn draw_canvas_toolbar(
    ui: &mut egui::Ui,
    palette: UiPalette,
    tcx: CanvasToolbarContext<'_>,
) -> CanvasToolbarRequest {
    let lang = tcx.ui_language;
    let mut req = CanvasToolbarRequest::default();
    let frame = egui::Frame {
        fill: palette.chrome,
        corner_radius: tokens::radius(tokens::RADIUS_MD),
        inner_margin: egui::Margin::symmetric(tokens::SPACE_MD as i8, tokens::SPACE_XS as i8 + 1),
        stroke: egui::Stroke::new(1.0, palette.border),
        ..Default::default()
    };
    frame.show(ui, |ui| {
        ui.set_height(tokens::CANVAS_TOOLBAR_HEIGHT - 8.0);
        ui.horizontal_centered(|ui| {
            ui.label(
                RichText::new(tcx.file_label)
                    .strong()
                    .size(tokens::TEXT_LABEL)
                    .color(palette.text),
            );
            ui.add_space(tokens::SPACE_MD);
            ui.allocate_ui(egui::vec2(190.0, 30.0), |ui| {
                let selected = if tcx.showing_processed { 1 } else { 0 };
                match segmented(
                    ui,
                    palette,
                    "canvas_view",
                    &[
                        (tr(lang, "Source", "処理前"), tcx.has_source),
                        (tr(lang, "Processed", "処理後"), tcx.has_processed),
                    ],
                    selected,
                ) {
                    Some(0) => req.show_source = true,
                    Some(1) => req.show_processed = true,
                    _ => {}
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(&tcx.zoom_label)
                        .size(tokens::TEXT_CAPTION)
                        .monospace()
                        .color(palette.text_muted),
                );
                ui.add_space(tokens::SPACE_SM);
                if button(
                    ui,
                    palette,
                    "+",
                    BtnKind::Ghost,
                    true,
                    egui::vec2(30.0, 26.0),
                ) {
                    req.zoom_in = true;
                }
                if button(
                    ui,
                    palette,
                    "−",
                    BtnKind::Ghost,
                    true,
                    egui::vec2(30.0, 26.0),
                ) {
                    req.zoom_out = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Fit", "全体"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(52.0, 26.0),
                ) {
                    req.zoom_fit = true;
                }
                ui.add_space(tokens::SPACE_SM);
                let wb_kind = if tcx.wb_active {
                    BtnKind::Primary
                } else {
                    BtnKind::Ghost
                };
                if button(
                    ui,
                    palette,
                    tr(lang, "WB", "WB"),
                    wb_kind,
                    tcx.has_loaded,
                    egui::vec2(44.0, 26.0),
                ) {
                    req.toggle_wb = true;
                }
                let clone_kind = if tcx.clone_brush_active {
                    BtnKind::Primary
                } else {
                    BtnKind::Ghost
                };
                if button(
                    ui,
                    palette,
                    tr(lang, "Retouch", "補修"),
                    clone_kind,
                    tcx.has_loaded,
                    egui::vec2(72.0, 26.0),
                ) {
                    req.toggle_clone_brush = true;
                }
            });
        });
    });
    req
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}

pub fn draw_filmstrip(
    ui: &mut egui::Ui,
    palette: UiPalette,
    ctx: FilmstripContext<'_>,
) -> Option<usize> {
    if ctx.loaded_files.len() <= 1 {
        return None;
    }

    let mut clicked = None;
    let frame = egui::Frame {
        fill: palette.chrome,
        stroke: egui::Stroke::new(1.0, palette.border),
        corner_radius: egui::CornerRadius::same(4),
        inner_margin: egui::Margin::symmetric(8, 7),
        shadow: egui::epaint::Shadow::NONE,
        ..Default::default()
    };
    let frame_response = frame.show(ui, |ui| {
        ui.set_min_height(92.0);
        ui.horizontal(|ui| {
            let output = egui::ScrollArea::horizontal()
                .id_salt("center_filmstrip")
                .horizontal_scroll_offset(*ctx.thumbnail_scroll_x)
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, path) in ctx.loaded_files.iter().enumerate() {
                            let selected = index == ctx.current_index;
                            let item_rect = draw_filmstrip_item(
                                ui,
                                palette,
                                path,
                                ctx.thumbnails.get(path),
                                index,
                                ctx.loaded_files.len(),
                                selected,
                                ctx.thumbnail_busy,
                            );
                            if item_rect.clicked() {
                                clicked = Some(index);
                            }
                            ui.add_space(6.0);
                        }
                    });
                });
            *ctx.thumbnail_scroll_x = output.state.offset.x;
        });
    });
    if frame_response.response.hovered() {
        let wheel_y = ui.input(|input| input.raw_scroll_delta.y);
        if wheel_y.abs() > 0.0 {
            *ctx.thumbnail_scroll_x = (*ctx.thumbnail_scroll_x - wheel_y).max(0.0);
            ui.ctx().request_repaint();
        }
    }
    clicked
}

fn draw_filmstrip_item(
    ui: &mut egui::Ui,
    palette: UiPalette,
    path: &Path,
    texture: Option<&TextureHandle>,
    index: usize,
    total: usize,
    selected: bool,
    thumbnail_busy: bool,
) -> egui::Response {
    let width = 104.0;
    let height = 74.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click());
    let fill = if selected {
        palette.accent_soft
    } else if response.hovered() {
        palette.panel_hover
    } else {
        palette.panel_alt
    };
    let stroke = egui::Stroke::new(
        if selected { 1.6 } else { 1.0 },
        if selected {
            palette.accent
        } else {
            palette.border
        },
    );
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter()
        .rect_stroke(rect, 3.0, stroke, egui::StrokeKind::Inside);

    let thumb_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(6.0, 6.0),
        egui::vec2(width - 12.0, 46.0),
    );
    ui.painter().rect_filled(thumb_rect, 2.0, palette.workspace);
    if let Some(texture) = texture {
        ui.painter().image(
            texture.id(),
            thumb_rect.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let text = if thumbnail_busy { "..." } else { "--" };
        ui.painter().text(
            thumb_rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::monospace(12.0),
            palette.text_subtle,
        );
    }

    ui.painter().text(
        egui::pos2(rect.left() + 7.0, rect.bottom() - 15.0),
        egui::Align2::LEFT_CENTER,
        short_file_name(path),
        egui::FontId::proportional(10.5),
        palette.text_muted,
    );
    ui.painter().text(
        egui::pos2(rect.right() - 7.0, rect.bottom() - 15.0),
        egui::Align2::RIGHT_CENTER,
        format!("{}/{}", index + 1, total),
        egui::FontId::monospace(10.5),
        palette.text_subtle,
    );
    response
}

fn short_file_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    if name.chars().count() <= 16 {
        name
    } else {
        let mut compact: String = name.chars().take(13).collect();
        compact.push_str("...");
        compact
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_crop_rect_keeps_minimum_visible_area() {
        let crop = normalize_crop_rect([0.98, 0.98, 0.5, 0.5]);
        assert!(crop[2] >= 0.007);
        assert!(crop[3] >= 0.007);
        assert!(crop[0] + crop[2] <= 1.0);
        assert!(crop[1] + crop[3] <= 1.0);
    }

    #[test]
    fn crop_display_rect_tracks_image_zoom_rect() {
        let image = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(200.0, 100.0));
        let crop = crop_display_rect(image, [0.25, 0.10, 0.50, 0.80]);
        assert!((crop.left() - 60.0).abs() < 0.001);
        assert!((crop.top() - 30.0).abs() < 0.001);
        assert!((crop.right() - 160.0).abs() < 0.001);
        assert!((crop.bottom() - 110.0).abs() < 0.001);
    }

    #[test]
    fn clone_hit_test_selects_nearest_target_marker() {
        let image = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 500.0));
        let operations = [
            CloneOperationOverlaySpec {
                id: 1,
                tool: RetouchTool::Clone,
                enabled: true,
                stroke_id: Some(10),
                target: (0.5, 0.5),
                source: (0.1, 0.1),
                radius: 0.03,
                feather: 0.5,
                opacity: 1.0,
            },
            CloneOperationOverlaySpec {
                id: 2,
                tool: RetouchTool::Clone,
                enabled: true,
                stroke_id: Some(10),
                target: (0.54, 0.5),
                source: (0.1, 0.1),
                radius: 0.03,
                feather: 0.5,
                opacity: 1.0,
            },
        ];

        assert_eq!(
            hit_test_clone_operation(&operations, image, egui::pos2(538.0, 250.0)),
            Some(2)
        );
    }

    #[test]
    fn clone_hit_test_exposes_stroke_metadata() {
        let image = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 500.0));
        let operations = [CloneOperationOverlaySpec {
            id: 3,
            tool: RetouchTool::Clone,
            enabled: true,
            stroke_id: Some(44),
            target: (0.5, 0.5),
            source: (0.1, 0.1),
            radius: 0.03,
            feather: 0.5,
            opacity: 1.0,
        }];

        let hit = hit_test_retouch_operation_spec(&operations, image, egui::pos2(500.0, 250.0))
            .expect("expected clone hit");

        assert_eq!(hit.id, 3);
        assert_eq!(hit.stroke_id, Some(44));
    }

    #[test]
    fn clone_hit_test_ignores_far_clicks() {
        let image = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 500.0));
        let operations = [CloneOperationOverlaySpec {
            id: 1,
            tool: RetouchTool::Clone,
            enabled: true,
            stroke_id: None,
            target: (0.5, 0.5),
            source: (0.1, 0.1),
            radius: 0.02,
            feather: 0.5,
            opacity: 1.0,
        }];

        assert_eq!(
            hit_test_clone_operation(&operations, image, egui::pos2(100.0, 100.0)),
            None
        );
    }
}
