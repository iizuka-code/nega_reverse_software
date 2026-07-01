//! Right develop panel: stacked, collapsible sections.
//!
//! Lightroom-style develop column. Sections are progressive-disclosure cards:
//! Basic, Crop & Geometry, Negative Inversion, Detail, Render/Look, and a
//! compact Activity footer. The dense numeric diagnostics and the film-roll /
//! watch list no longer live here — they moved to the Developer Diagnostics
//! window and the left panel respectively.
//!
//! The inspector owns no application state: it borrows a view and returns an
//! [`InspectorRequest`].

use eframe::egui::{self, RichText};
use silverturn_core::{
    CloneOperation, CloneStrokeId, GamutMode, HealOperation, NoisePreset, OperationId,
    RegionDensitySettings, RegionInversionMode, RenderPreset, RetouchTool, ToneCurveMode,
    WhiteBalanceDensityPolicy,
};

use super::components::{
    button, develop_section, hline, segmented, slider_row_with_reset, status_dot, BtnKind,
    SliderRowResponse,
};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;
use crate::app::types::{CropEditKind, PreferencesTab};
use crate::util::color::{WB_CONTROL_MAX, WB_CONTROL_MIN};

/// Editing controls mirrored from app state. The inspector mutates this
/// struct directly; the caller compares before/after to detect changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditingControls {
    pub exposure_ev: f32,
    pub temp: f32,
    pub tint: f32,
    pub contrast: f32,
    pub flip_horizontal: bool,
    pub region_density: RegionDensitySettings,
}

impl Default for EditingControls {
    fn default() -> Self {
        Self {
            exposure_ev: 0.0,
            temp: 0.0,
            tint: 0.0,
            contrast: 0.0,
            flip_horizontal: false,
            region_density: RegionDensitySettings::default(),
        }
    }
}

#[derive(Default)]
pub struct InspectorRequest {
    pub set_auto_refresh: Option<bool>,
    pub auto_crop: bool,
    pub manual_crop: bool,
    pub crop_and_invert: bool,
    pub edit_image_region: bool,
    pub edit_unexposed_region: bool,
    pub export_inversion_diagnostics: bool,
    pub set_experimental_d3d12_processing: Option<bool>,
    pub open_preferences: Option<PreferencesTab>,
    pub open_debug_window: bool,
    pub open_stats_window: bool,
    pub color_invert: bool,
    pub simple_color_invert: bool,
    pub apply_to_all: bool,
    pub show_source_preview: bool,
    pub show_processed_preview: bool,
    pub crop_apply: bool,
    pub crop_cancel: bool,
    pub toggle_wb_picker: bool,
    pub toggle_clone_brush: bool,
    pub set_retouch_tool: Option<RetouchTool>,
    pub reset_clone_source: bool,
    pub clear_clone_operations: bool,
    pub select_retouch_operation: Option<OperationId>,
    pub toggle_retouch_operation_enabled: Option<(OperationId, bool)>,
    pub delete_retouch_operation: Option<OperationId>,
    pub move_retouch_operation: Option<(OperationId, RetouchOperationMove)>,
    pub delete_selected_clone_operation: bool,
    pub delete_selected_heal_operation: bool,
    pub delete_selected_clone_stroke: bool,
    pub selected_clone_operation_update: Option<CloneOperation>,
    pub selected_heal_operation_update: Option<HealOperation>,
    pub selected_clone_stroke_update: Option<CloneStrokeUpdate>,
    pub clone_operation_edit_started: bool,
    pub clone_operation_edit_finished: bool,
    pub clone_stroke_edit_started: bool,
    pub clone_stroke_edit_finished: bool,
    pub controls_changed: bool,
    pub controls_snapshot_before: Option<EditingControls>,
    pub controls_edit_started: bool,
    pub controls_edit_finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetouchOperationMove {
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetouchOperationListItem {
    pub id: OperationId,
    pub tool: RetouchTool,
    pub enabled: bool,
    pub selected: bool,
    pub stroke_id: Option<CloneStrokeId>,
    pub radius: f32,
    pub opacity: f32,
    pub can_move_up: bool,
    pub can_move_down: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneStrokeUpdate {
    pub stroke_id: CloneStrokeId,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloneStrokeSelectionView {
    pub stroke_id: CloneStrokeId,
    pub stamp_count: usize,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
    pub radius_mixed: bool,
    pub feather_mixed: bool,
    pub opacity_mixed: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct CropEditView {
    pub kind: CropEditKind,
    pub rect: [f32; 4],
}

pub struct InspectorContext<'a> {
    pub ui_language: UiLanguage,

    pub controls: &'a mut EditingControls,
    pub auto_refresh: &'a mut bool,
    pub shared_crop_rect: Option<[f32; 4]>,
    pub image_region_rect: Option<[f32; 4]>,
    pub unexposed_region_rect: Option<[f32; 4]>,
    pub film_base_rgb_sample: Option<[f32; 3]>,
    pub crop_edit: Option<CropEditView>,
    pub inversion_enabled: bool,
    pub region_inversion_enabled: bool,
    pub has_source_preview: bool,
    pub has_processed_preview: bool,
    pub showing_processed_preview: bool,
    pub can_apply_to_all: bool,
    pub has_loaded: bool,

    pub render_busy_label: Option<&'a str>,
    pub thumbnail_busy: bool,
    pub export_busy_label: Option<&'a str>,
    pub export_busy_progress: Option<(usize, usize, &'a str)>,
    pub queued_export_labels: &'a [String],
    pub queued_export_extra: usize,
    pub gpu_self_test_running: bool,
    pub experimental_d3d12_processing: bool,

    pub dirty: bool,
    pub wb_active: bool,
    pub clone_brush_active: bool,
    pub retouch_tool: RetouchTool,
    pub clone_source_point: Option<(f32, f32)>,
    pub clone_brush_radius: &'a mut f32,
    pub clone_brush_feather: &'a mut f32,
    pub clone_brush_opacity: &'a mut f32,
    pub clone_brush_spacing_ratio: &'a mut f32,
    pub clone_operation_count: usize,
    pub heal_operation_count: usize,
    pub retouch_operations: &'a [RetouchOperationListItem],
    pub selected_clone_operation: Option<CloneOperation>,
    pub selected_heal_operation: Option<HealOperation>,
    pub selected_clone_stroke: Option<CloneStrokeSelectionView>,
}

pub fn draw_inspector(
    ctx: &egui::Context,
    palette: UiPalette,
    mut icx: InspectorContext<'_>,
) -> InspectorRequest {
    let mut req = InspectorRequest::default();
    let controls_before = *icx.controls;

    egui::SidePanel::right("inspector")
        .default_width(tokens::RIGHT_PANEL_WIDTH)
        .width_range(tokens::RIGHT_PANEL_MIN..=tokens::RIGHT_PANEL_MAX)
        .resizable(true)
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.add_space(tokens::SPACE_SM);
            egui::ScrollArea::vertical()
                .id_salt("inspector_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    draw_view_switch(ui, palette, &icx, &mut req);
                    if let Some(crop_edit) = icx.crop_edit {
                        draw_crop_edit_banner(ui, palette, icx.ui_language, crop_edit, &mut req);
                    }
                    draw_basic_section(ui, palette, &mut icx, &mut req, controls_before);
                    draw_crop_section(ui, palette, &mut icx, &mut req);
                    draw_inversion_section(ui, palette, &mut icx, &mut req, controls_before);
                    draw_detail_section(ui, palette, &mut icx, &mut req, controls_before);
                    draw_clone_brush_section(ui, palette, &mut icx, &mut req);
                    draw_render_section(ui, palette, &mut icx, &mut req, controls_before);
                    draw_activity_section(ui, palette, &icx, &mut req);
                });
        });

    if *icx.controls != controls_before {
        req.controls_changed = true;
    }

    req
}

// ---- View switch + crop banner -------------------------------------------

fn draw_view_switch(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &InspectorContext<'_>,
    req: &mut InspectorRequest,
) {
    let lang = icx.ui_language;
    super::components::card(ui, palette, 1, |ui| {
        ui.set_width(ui.available_width());
        let selected = if icx.showing_processed_preview { 1 } else { 0 };
        let choice = segmented(
            ui,
            palette,
            "inspector_view",
            &[
                (tr(lang, "Source", "処理前"), icx.has_source_preview),
                (tr(lang, "Processed", "処理後"), icx.has_processed_preview),
            ],
            selected,
        );
        match choice {
            Some(0) => req.show_source_preview = true,
            Some(1) => req.show_processed_preview = true,
            _ => {}
        }
        ui.add_space(tokens::SPACE_XS);
        ui.label(
            RichText::new(if icx.showing_processed_preview {
                tr(
                    lang,
                    "Viewing the processed preview.",
                    "処理後プレビューを表示中。",
                )
            } else {
                tr(
                    lang,
                    "Viewing the source. No inversion or correction applied.",
                    "処理前ソースを表示中。反転・補正は未適用です。",
                )
            })
            .size(tokens::TEXT_CAPTION)
            .color(palette.text_subtle),
        );
        if icx.dirty {
            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                status_dot(ui, palette.warning);
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Preview is not current yet.",
                        "プレビューは未更新です。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.warning),
                );
            });
        }
    });
    ui.add_space(tokens::SPACE_SM);
}

fn draw_crop_edit_banner(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    crop_edit: CropEditView,
    req: &mut InspectorRequest,
) {
    super::components::card(ui, palette, 1, |ui| {
        ui.set_width(ui.available_width());
        let label = match crop_edit.kind {
            CropEditKind::Auto => tr(lang, "Auto crop edit", "自動クロップ調整中"),
            CropEditKind::Manual => tr(lang, "Manual crop edit", "手動クロップ調整中"),
            CropEditKind::ImageRegion => tr(lang, "Image region edit", "像領域指定中"),
            CropEditKind::BaseRegion => tr(lang, "Base region edit", "ベース領域指定中"),
        };
        ui.horizontal(|ui| {
            status_dot(ui, palette.warning);
            ui.add_space(tokens::SPACE_XS);
            ui.label(RichText::new(label).strong().color(palette.warning));
        });
        region_label(
            ui,
            palette,
            tr(lang, "Editing", "編集中"),
            Some(crop_edit.rect),
        );
        ui.add_space(tokens::SPACE_XS);
        ui.horizontal(|ui| {
            let (done_label, close_label) = if matches!(
                crop_edit.kind,
                CropEditKind::ImageRegion | CropEditKind::BaseRegion
            ) {
                (tr(lang, "Done", "完了"), tr(lang, "Close", "閉じる"))
            } else {
                (tr(lang, "Apply", "適用"), tr(lang, "Cancel", "キャンセル"))
            };
            if button(
                ui,
                palette,
                done_label,
                BtnKind::Primary,
                true,
                egui::vec2(96.0, 28.0),
            ) {
                req.crop_apply = true;
            }
            if button(
                ui,
                palette,
                close_label,
                BtnKind::Secondary,
                true,
                egui::vec2(96.0, 28.0),
            ) {
                req.crop_cancel = true;
            }
        });
    });
    ui.add_space(tokens::SPACE_SM);
}

// ---- Basic ---------------------------------------------------------------

fn draw_basic_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
    controls_before: EditingControls,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_basic",
        tr(lang, "Basic", "基本"),
        true,
        |ui| {
            let controls = &mut *icx.controls;
            let reset = tr(lang, "Reset", "初期化");
            let mut edit = SliderRowResponse::default();
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Exposure", "露出"),
                &mut controls.exposure_ev,
                -4.0..=4.0,
                |v| format!("{v:+.2} EV"),
                reset,
                0.0,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Temperature", "色温度"),
                &mut controls.temp,
                WB_CONTROL_MIN..=WB_CONTROL_MAX,
                |v| format!("{v:+.2}"),
                reset,
                0.0,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Tint", "色かぶり"),
                &mut controls.tint,
                WB_CONTROL_MIN..=WB_CONTROL_MAX,
                |v| format!("{v:+.2}"),
                reset,
                0.0,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Contrast", "コントラスト"),
                &mut controls.contrast,
                -0.75..=0.75,
                |v| format!("{v:+.2}"),
                reset,
                0.0,
            );

            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                let dirty_controls = controls.exposure_ev != 0.0
                    || controls.temp != 0.0
                    || controls.tint != 0.0
                    || controls.contrast != 0.0;
                if button(
                    ui,
                    palette,
                    tr(lang, "Reset all", "すべて初期化"),
                    BtnKind::Ghost,
                    dirty_controls,
                    egui::vec2(120.0, 28.0),
                ) {
                    edit.changed = true;
                    edit.checkpoint_undo = true;
                    edit.edit_started = true;
                    edit.edit_finished = true;
                    controls.exposure_ev = 0.0;
                    controls.temp = 0.0;
                    controls.tint = 0.0;
                    controls.contrast = 0.0;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Apply to all", "全てに適用"),
                    BtnKind::Secondary,
                    icx.can_apply_to_all,
                    egui::vec2(120.0, 28.0),
                ) {
                    req.apply_to_all = true;
                }
            });

            propagate_edit(req, edit, controls_before);

            ui.add_space(tokens::SPACE_XS);
            let mut auto_refresh = *icx.auto_refresh;
            if ui
                .checkbox(
                    &mut auto_refresh,
                    tr(lang, "Auto refresh preview", "プレビュー自動更新"),
                )
                .changed()
            {
                req.set_auto_refresh = Some(auto_refresh);
            }
        },
    );
}

// ---- Crop & Geometry -----------------------------------------------------

fn draw_crop_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
) {
    let lang = icx.ui_language;
    let controls_before = *icx.controls;
    develop_section(
        ui,
        palette,
        "sec_crop",
        tr(lang, "Crop & Geometry", "クロップ・整形"),
        false,
        |ui| {
            ui.horizontal(|ui| {
                if button(
                    ui,
                    palette,
                    tr(lang, "Auto Crop", "自動クロップ"),
                    BtnKind::Secondary,
                    icx.has_loaded,
                    egui::vec2(120.0, 28.0),
                ) {
                    req.auto_crop = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Manual Crop", "手動クロップ"),
                    BtnKind::Secondary,
                    icx.has_loaded,
                    egui::vec2(120.0, 28.0),
                ) {
                    req.manual_crop = true;
                }
            });
            ui.add_space(tokens::SPACE_XS);
            if ui
                .checkbox(
                    &mut icx.controls.flip_horizontal,
                    tr(lang, "Flip horizontally", "左右反転"),
                )
                .changed()
            {
                req.controls_snapshot_before = Some(controls_before);
            }
            if let Some(crop_rect) = icx.shared_crop_rect {
                ui.add_space(tokens::SPACE_XS);
                let left = crop_rect[0] * 100.0;
                let top = crop_rect[1] * 100.0;
                let right = (1.0 - (crop_rect[0] + crop_rect[2])).max(0.0) * 100.0;
                let bottom = (1.0 - (crop_rect[1] + crop_rect[3])).max(0.0) * 100.0;
                ui.label(
                    RichText::new(format!(
                        "{} · L {left:.1}% T {top:.1}% R {right:.1}% B {bottom:.1}%",
                        tr(lang, "Shared crop", "共通クロップ")
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_subtle),
                );
            }
            ui.add_space(tokens::SPACE_XS);
            let crop_ready = icx.shared_crop_rect.is_some();
            let label = if icx.inversion_enabled {
                tr(lang, "Crop + Invert (active)", "クロップ反転（有効）")
            } else {
                tr(lang, "Crop + Invert", "クロップして反転")
            };
            let kind = if icx.inversion_enabled {
                BtnKind::Primary
            } else {
                BtnKind::Secondary
            };
            if button(
                ui,
                palette,
                label,
                kind,
                icx.has_loaded && crop_ready,
                egui::vec2(ui.available_width(), 30.0),
            ) {
                req.crop_and_invert = true;
            }
            if icx.has_loaded && !crop_ready {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Set a crop before inversion.",
                        "反転前にクロップ範囲を指定してください。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_subtle),
                );
            }
        },
    );
}

// ---- Negative Inversion --------------------------------------------------

fn draw_inversion_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
    controls_before: EditingControls,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_inversion",
        tr(lang, "Negative Inversion", "ネガ反転"),
        true,
        |ui| {
            // Keep the production inversion mode pinned to Density (v2).
            if icx.controls.region_density.inversion_mode != RegionInversionMode::Density {
                icx.controls.region_density.inversion_mode = RegionInversionMode::Density;
                req.controls_snapshot_before = Some(controls_before);
            }
            ui.label(
            RichText::new(tr(lang, "Density-based D → P mapping (v2).", "濃度ベース D→P マッピング（v2）。"))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_subtle),
        )
        .on_hover_text(tr(
            lang,
            "WB base → relative transmittance → -log10(T) density → percentile tonal range. RGB f32; per-channel density levels.",
            "WBベース→相対透過率→-log10(T)濃度→パーセンタイル階調。RGB f32・チャンネル別濃度レベル。",
        ));

            region_label(
                ui,
                palette,
                tr(lang, "Image region", "像領域"),
                icx.image_region_rect,
            );
            region_label(
                ui,
                palette,
                tr(lang, "Base region", "ベース領域"),
                icx.unexposed_region_rect,
            );
            let base = icx
                .film_base_rgb_sample
                .map(|rgb| format!("R {:.3} G {:.3} B {:.3}", rgb[0], rgb[1], rgb[2]))
                .unwrap_or_else(|| tr(lang, "Not sampled", "未取得").to_string());
            ui.label(
                RichText::new(format!("{}: {base}", tr(lang, "WB base", "WBベース")))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );

            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                if button(
                    ui,
                    palette,
                    tr(lang, "Image Region", "像領域指定"),
                    BtnKind::Secondary,
                    icx.has_loaded,
                    egui::vec2(116.0, 28.0),
                ) {
                    req.edit_image_region = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Base Region", "ベース領域"),
                    BtnKind::Secondary,
                    icx.has_loaded,
                    egui::vec2(116.0, 28.0),
                ) {
                    req.edit_unexposed_region = true;
                }
            });
            let wb_label = if icx.wb_active {
                tr(lang, "Cancel WB", "WB取得解除")
            } else {
                tr(lang, "Sample WB Base", "WB取得")
            };
            if button(
                ui,
                palette,
                wb_label,
                if icx.wb_active {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                icx.has_loaded,
                egui::vec2(ui.available_width(), 28.0),
            ) {
                req.toggle_wb_picker = true;
            }
            if icx.wb_active {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Click the preview; WB samples the source.",
                        "プレビューをクリック。WBは元ソースから取得します。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.accent),
                );
            }

            ui.add_space(tokens::SPACE_XS);
            if button(
                ui,
                palette,
                tr(lang, "Run D → P Inversion", "D→P反転を実行"),
                if icx.region_inversion_enabled {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                icx.has_loaded,
                egui::vec2(ui.available_width(), 30.0),
            ) {
                req.color_invert = true;
            }

            ui.add_space(tokens::SPACE_SM);
            hline(ui, palette);
            ui.add_space(tokens::SPACE_SM);

            let density = &mut icx.controls.region_density;
            let defaults = RegionDensitySettings::default();
            let reset = tr(lang, "Reset", "初期化");
            let mut edit = SliderRowResponse::default();
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Black percentile", "黒点パーセンタイル"),
                &mut density.density_black_percentile,
                0.0..=5.0,
                |v| format!("{v:.2}%"),
                reset,
                defaults.density_black_percentile,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "White percentile", "白点パーセンタイル"),
                &mut density.density_white_percentile,
                95.0..=100.0,
                |v| format!("{v:.2}%"),
                reset,
                defaults.density_white_percentile,
            );
            density.use_per_channel_density_range = true;

            ui.add_space(tokens::SPACE_XS);
            ui.label(
                RichText::new(tr(lang, "WB density policy", "WB濃度ポリシー"))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );
            egui::ComboBox::from_id_salt("region_wb_density_policy")
                .selected_text(wb_density_policy_label(lang, density.wb_density_policy))
                .show_ui(ui, |ui| {
                    for policy in [
                        WhiteBalanceDensityPolicy::NeutralDensity,
                        WhiteBalanceDensityPolicy::AddDensity,
                        WhiteBalanceDensityPolicy::SubtractDensity,
                    ] {
                        if ui
                            .selectable_value(
                                &mut density.wb_density_policy,
                                policy,
                                wb_density_policy_label(lang, policy),
                            )
                            .clicked()
                        {
                            edit.mark_full();
                        }
                    }
                });

            ui.add_space(tokens::SPACE_XS);
            let diagnostics_ready = icx.has_loaded
                && icx.image_region_rect.is_some()
                && icx.unexposed_region_rect.is_some();
            if button(
                ui,
                palette,
                tr(lang, "Export Diagnostics", "診断一式を書き出し"),
                BtnKind::Ghost,
                diagnostics_ready,
                egui::vec2(ui.available_width(), 26.0),
            ) {
                req.export_inversion_diagnostics = true;
            }

            propagate_edit(req, edit, controls_before);
        },
    );
}

// ---- Detail (noise reduction) --------------------------------------------

fn draw_detail_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
    controls_before: EditingControls,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_detail",
        tr(lang, "Detail", "ディテール"),
        false,
        |ui| {
            let density = &mut icx.controls.region_density;
            let defaults = RegionDensitySettings::default();
            let reset = tr(lang, "Reset", "初期化");
            let mut edit = SliderRowResponse::default();

            ui.label(
                RichText::new(tr(lang, "Noise reduction", "ノイズ低減"))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );
            egui::ComboBox::from_id_salt("region_noise_preset")
                .selected_text(noise_preset_label(lang, density.noise_preset))
                .show_ui(ui, |ui| {
                    for preset in [
                        NoisePreset::Off,
                        NoisePreset::ChromaLight,
                        NoisePreset::Standard,
                        NoisePreset::Strong,
                    ] {
                        if ui
                            .selectable_value(
                                &mut density.noise_preset,
                                preset,
                                noise_preset_label(lang, preset),
                            )
                            .clicked()
                        {
                            let s = preset.settings();
                            density.luma_denoise_strength = s.luma_denoise_strength;
                            density.chroma_denoise_strength = s.chroma_denoise_strength;
                            density.denoise_radius = s.denoise_radius;
                            density.denoise_spatial_sigma = s.denoise_spatial_sigma;
                            density.denoise_range_sigma = s.denoise_range_sigma;
                            density.edge_protection = s.edge_protection;
                            edit.mark_full();
                        }
                    }
                });
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Luma NR", "輝度NR"),
                &mut density.luma_denoise_strength,
                0.0..=0.5,
                |v| format!("{v:.2}"),
                reset,
                defaults.luma_denoise_strength,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Chroma NR", "色NR"),
                &mut density.chroma_denoise_strength,
                0.0..=0.9,
                |v| format!("{v:.2}"),
                reset,
                defaults.chroma_denoise_strength,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Edge protection", "エッジ保護"),
                &mut density.edge_protection,
                0.0..=3.0,
                |v| format!("{v:.2}"),
                reset,
                defaults.edge_protection,
            );

            propagate_edit(req, edit, controls_before);
        },
    );
}

// ---- Clone Brush ---------------------------------------------------------

fn draw_clone_brush_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_clone_brush",
        tr(lang, "Retouch Brush", "補修ブラシ"),
        false,
        |ui| {
            if let Some(index) = segmented(
                ui,
                palette,
                "retouch_tool",
                &[
                    (tr(lang, "Clone", "複製"), true),
                    (tr(lang, "Heal", "ヒール"), true),
                ],
                match icx.retouch_tool {
                    RetouchTool::Clone => 0,
                    RetouchTool::Heal => 1,
                },
            ) {
                req.set_retouch_tool = Some(match index {
                    1 => RetouchTool::Heal,
                    _ => RetouchTool::Clone,
                });
            }
            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                let mode_label = if icx.clone_brush_active {
                    tr(lang, "Exit retouch", "終了")
                } else {
                    tr(lang, "Retouch", "補修")
                };
                if button(
                    ui,
                    palette,
                    mode_label,
                    if icx.clone_brush_active {
                        BtnKind::Primary
                    } else {
                        BtnKind::Secondary
                    },
                    icx.has_loaded,
                    egui::vec2(92.0, 28.0),
                ) {
                    req.toggle_clone_brush = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "New source", "元を再指定"),
                    BtnKind::Ghost,
                    icx.clone_source_point.is_some(),
                    egui::vec2(104.0, 28.0),
                ) {
                    req.reset_clone_source = true;
                }
            });

            ui.add_space(tokens::SPACE_XS);
            let source_label = icx
                .clone_source_point
                .map(|(x, y)| format!("source {:.1}%, {:.1}%", x * 100.0, y * 100.0))
                .unwrap_or_else(|| tr(lang, "source not set", "複製元未設定").to_string());
            ui.label(
                RichText::new(source_label)
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );
            ui.label(
                RichText::new(format!(
                    "{} {} / {} {}",
                    tr(lang, "Operations", "操作数"),
                    icx.clone_operation_count,
                    tr(lang, "Heal", "ヒール"),
                    icx.heal_operation_count
                ))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
            );

            draw_retouch_operation_list(ui, palette, icx, req);

            if let Some(operation) = &icx.selected_clone_operation {
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(format!(
                        "{} #{}",
                        tr(lang, "Selected operation", "選択中の操作"),
                        operation.id.0
                    ))
                    .strong()
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}%, {:.1}% / {} {:.1}%, {:.1}%",
                        tr(lang, "Target", "補修先"),
                        operation.target_x * 100.0,
                        operation.target_y * 100.0,
                        tr(lang, "Source", "複製元"),
                        operation.source_x * 100.0,
                        operation.source_y * 100.0
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}%  {} {:.0}%  {} {:.0}%",
                        tr(lang, "Radius", "半径"),
                        operation.radius * 100.0,
                        tr(lang, "Feather", "ぼかし"),
                        operation.feather * 100.0,
                        tr(lang, "Opacity", "不透明度"),
                        operation.opacity * 100.0
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                let reset = tr(lang, "Reset", "初期化");
                let mut updated = operation.clone();
                let mut operation_edit = SliderRowResponse::default();
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(lang, "Selected operation adjustment", "選択操作の調整"))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected radius", "選択半径"),
                    &mut updated.radius,
                    0.003..=0.12,
                    |v| format!("{:.1}%", v * 100.0),
                    reset,
                    0.035,
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected feather", "選択ぼかし"),
                    &mut updated.feather,
                    0.0..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    0.55,
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected opacity", "選択不透明度"),
                    &mut updated.opacity,
                    0.05..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    1.0,
                );
                if operation_edit.edit_started || operation_edit.checkpoint_undo {
                    req.clone_operation_edit_started = true;
                }
                if operation_edit.changed {
                    req.selected_clone_operation_update = Some(updated.normalized());
                }
                if operation_edit.edit_finished
                    || (operation_edit.checkpoint_undo && !operation_edit.edit_started)
                {
                    req.clone_operation_edit_finished = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Delete selected", "選択操作を削除"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(132.0, 28.0),
                ) {
                    req.delete_selected_clone_operation = true;
                }
            } else if let Some(operation) = &icx.selected_heal_operation {
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(format!(
                        "{} #{}",
                        tr(lang, "Selected heal operation", "選択中のヒール操作"),
                        operation.id.0
                    ))
                    .strong()
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}%, {:.1}% / {} {:.1}%, {:.1}%",
                        tr(lang, "Target", "補修先"),
                        operation.target_x * 100.0,
                        operation.target_y * 100.0,
                        tr(lang, "Source", "複製元"),
                        operation.source_x * 100.0,
                        operation.source_y * 100.0
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                let reset = tr(lang, "Reset", "初期化");
                let mut updated = operation.clone();
                let mut operation_edit = SliderRowResponse::default();
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(lang, "Selected heal adjustment", "選択ヒールの調整"))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected radius", "選択半径"),
                    &mut updated.radius,
                    0.003..=0.12,
                    |v| format!("{:.1}%", v * 100.0),
                    reset,
                    0.035,
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected feather", "選択ぼかし"),
                    &mut updated.feather,
                    0.0..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    0.55,
                );
                operation_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Selected opacity", "選択不透明度"),
                    &mut updated.opacity,
                    0.05..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    1.0,
                );
                if operation_edit.edit_started || operation_edit.checkpoint_undo {
                    req.clone_operation_edit_started = true;
                }
                if operation_edit.changed {
                    req.selected_heal_operation_update = Some(updated.normalized());
                }
                if operation_edit.edit_finished
                    || (operation_edit.checkpoint_undo && !operation_edit.edit_started)
                {
                    req.clone_operation_edit_finished = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Delete selected", "選択操作を削除"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(132.0, 28.0),
                ) {
                    req.delete_selected_heal_operation = true;
                }
            } else if let Some(stroke) = &icx.selected_clone_stroke {
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(format!(
                        "{} #{}",
                        tr(lang, "Selected stroke", "選択中のストローク"),
                        stroke.stroke_id.get()
                    ))
                    .strong()
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        tr(lang, "Stamps", "スタンプ数"),
                        stroke.stamp_count
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                let mixed_label = |mixed: bool| {
                    if mixed {
                        format!(" {}", tr(lang, "(mixed)", "（混在）"))
                    } else {
                        String::new()
                    }
                };
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}%{}  {} {:.0}%{}  {} {:.0}%{}",
                        tr(lang, "Radius", "半径"),
                        stroke.radius * 100.0,
                        mixed_label(stroke.radius_mixed),
                        tr(lang, "Feather", "ぼかし"),
                        stroke.feather * 100.0,
                        mixed_label(stroke.feather_mixed),
                        tr(lang, "Opacity", "不透明度"),
                        stroke.opacity * 100.0,
                        mixed_label(stroke.opacity_mixed)
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );

                let reset = tr(lang, "Reset", "初期化");
                let mut updated = CloneStrokeUpdate {
                    stroke_id: stroke.stroke_id,
                    radius: stroke.radius,
                    feather: stroke.feather,
                    opacity: stroke.opacity,
                };
                let mut stroke_edit = SliderRowResponse::default();
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Selected stroke adjustment",
                        "選択ストロークの調整",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                stroke_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Stroke radius", "ストローク半径"),
                    &mut updated.radius,
                    0.003..=0.12,
                    |v| format!("{:.1}%", v * 100.0),
                    reset,
                    0.035,
                );
                stroke_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Stroke feather", "ストロークぼかし"),
                    &mut updated.feather,
                    0.0..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    0.55,
                );
                stroke_edit |= slider_row_with_reset(
                    ui,
                    palette,
                    tr(lang, "Stroke opacity", "ストローク不透明度"),
                    &mut updated.opacity,
                    0.05..=1.0,
                    |v| format!("{:.0}%", v * 100.0),
                    reset,
                    1.0,
                );
                if stroke_edit.edit_started || stroke_edit.checkpoint_undo {
                    req.clone_stroke_edit_started = true;
                }
                if stroke_edit.changed {
                    req.selected_clone_stroke_update = Some(updated);
                }
                if stroke_edit.edit_finished
                    || (stroke_edit.checkpoint_undo && !stroke_edit.edit_started)
                {
                    req.clone_stroke_edit_finished = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Delete stroke", "ストロークを削除"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(132.0, 28.0),
                ) {
                    req.delete_selected_clone_stroke = true;
                }
            } else if icx.clone_operation_count + icx.heal_operation_count > 0 {
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Click a retouch marker to select it.",
                        "マーカーをクリックすると個別補修を選択できます。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
            }

            ui.add_space(tokens::SPACE_XS);
            let reset = tr(lang, "Reset", "初期化");
            let _ = slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Radius", "半径"),
                icx.clone_brush_radius,
                0.003..=0.12,
                |v| format!("{:.1}%", v * 100.0),
                reset,
                0.035,
            );
            let _ = slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Feather", "ぼかし"),
                icx.clone_brush_feather,
                0.0..=1.0,
                |v| format!("{:.0}%", v * 100.0),
                reset,
                0.55,
            );
            let _ = slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Opacity", "不透明度"),
                icx.clone_brush_opacity,
                0.05..=1.0,
                |v| format!("{:.0}%", v * 100.0),
                reset,
                1.0,
            );
            let _ = slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Spacing", "間隔"),
                icx.clone_brush_spacing_ratio,
                0.10..=1.0,
                |v| format!("{:.0}%", v * 100.0),
                reset,
                0.35,
            );

            ui.add_space(tokens::SPACE_XS);
            if button(
                ui,
                palette,
                tr(lang, "Clear current", "現在の補修を消去"),
                BtnKind::Ghost,
                icx.clone_operation_count + icx.heal_operation_count > 0,
                egui::vec2(144.0, 28.0),
            ) {
                req.clear_clone_operations = true;
            }
        },
    );
}

fn draw_retouch_operation_list(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &InspectorContext<'_>,
    req: &mut InspectorRequest,
) {
    if icx.retouch_operations.is_empty() {
        return;
    }
    let lang = icx.ui_language;
    ui.add_space(tokens::SPACE_XS);
    ui.label(
        RichText::new(tr(lang, "Retouch list", "補修リスト"))
            .size(tokens::TEXT_CAPTION)
            .strong()
            .color(palette.text),
    );
    egui::Grid::new("retouch_operation_list")
        .num_columns(5)
        .spacing(egui::vec2(5.0, 4.0))
        .striped(false)
        .show(ui, |ui| {
            for item in icx.retouch_operations {
                let mut enabled = item.enabled;
                if ui.checkbox(&mut enabled, "").changed() {
                    req.toggle_retouch_operation_enabled = Some((item.id, enabled));
                }

                let tool_label = match item.tool {
                    RetouchTool::Clone => tr(lang, "Clone", "複製"),
                    RetouchTool::Heal => tr(lang, "Heal", "ヒール"),
                };
                let stroke_suffix = item
                    .stroke_id
                    .map(|stroke_id| format!(" S#{}", stroke_id.get()))
                    .unwrap_or_default();
                let row_label = format!("{tool_label} #{}{}", item.id.0, stroke_suffix);
                if ui
                    .selectable_label(
                        item.selected,
                        RichText::new(row_label).size(tokens::TEXT_CAPTION),
                    )
                    .clicked()
                {
                    req.select_retouch_operation = Some(item.id);
                }

                ui.label(
                    RichText::new(format!(
                        "{:.1}% / {:.0}%",
                        item.radius * 100.0,
                        item.opacity * 100.0
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );

                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(item.can_move_up, egui::Button::new("Up"))
                        .clicked()
                    {
                        req.move_retouch_operation = Some((item.id, RetouchOperationMove::Up));
                    }
                    if ui
                        .add_enabled(item.can_move_down, egui::Button::new("Dn"))
                        .clicked()
                    {
                        req.move_retouch_operation = Some((item.id, RetouchOperationMove::Down));
                    }
                });

                if ui.small_button("X").clicked() {
                    req.delete_retouch_operation = Some(item.id);
                }
                ui.end_row();
            }
        });
}

// ---- Render / Look -------------------------------------------------------

fn draw_render_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &mut InspectorContext<'_>,
    req: &mut InspectorRequest,
    controls_before: EditingControls,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_render",
        tr(lang, "Render / Look", "描画・ルック"),
        false,
        |ui| {
            let density = &mut icx.controls.region_density;
            let defaults = RegionDensitySettings::default();
            let reset = tr(lang, "Reset", "初期化");
            let mut edit = SliderRowResponse::default();

            ui.label(
                RichText::new(tr(lang, "Positive render preset", "ポジ描画プリセット"))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
            );
            egui::ComboBox::from_id_salt("region_render_preset")
                .selected_text(render_preset_label(lang, density.render_preset))
                .show_ui(ui, |ui| {
                    for preset in [
                        RenderPreset::Neutral,
                        RenderPreset::LinearFlat,
                        RenderPreset::LinearDeep,
                        RenderPreset::LabSoft,
                        RenderPreset::Standard,
                        RenderPreset::LabHard,
                        RenderPreset::CinematicFlat,
                        RenderPreset::CinematicRich,
                        RenderPreset::Punchy,
                    ] {
                        if ui
                            .selectable_value(
                                &mut density.render_preset,
                                preset,
                                render_preset_label(lang, preset),
                            )
                            .clicked()
                        {
                            let s = preset.settings();
                            density.render_contrast = s.render_contrast;
                            density.render_saturation = s.render_saturation;
                            density.tone_curve_mode = s.tone_curve_mode;
                            density.gamut_mode = s.gamut_mode;
                            density.output_transfer = s.output_transfer;
                            edit.mark_full();
                        }
                    }
                });
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Render contrast", "描画コントラスト"),
                &mut density.render_contrast,
                0.8..=1.4,
                |v| format!("{v:.2}x"),
                reset,
                defaults.render_contrast,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Render saturation", "描画彩度"),
                &mut density.render_saturation,
                0.5..=2.0,
                |v| format!("{v:.2}x"),
                reset,
                defaults.render_saturation,
            );

            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(lang, "Tone", "トーン"))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                );
                egui::ComboBox::from_id_salt("region_tone_curve")
                    .selected_text(density.tone_curve_mode.label())
                    .show_ui(ui, |ui| {
                        for mode in [
                            ToneCurveMode::None,
                            ToneCurveMode::LinearContrast,
                            ToneCurveMode::LogitSCurve,
                        ] {
                            if ui
                                .selectable_value(&mut density.tone_curve_mode, mode, mode.label())
                                .clicked()
                            {
                                edit.mark_full();
                            }
                        }
                    });
                egui::ComboBox::from_id_salt("region_gamut_mode")
                    .selected_text(density.gamut_mode.label())
                    .show_ui(ui, |ui| {
                        for mode in [GamutMode::Clip, GamutMode::DesaturateToFit] {
                            if ui
                                .selectable_value(&mut density.gamut_mode, mode, mode.label())
                                .clicked()
                            {
                                edit.mark_full();
                            }
                        }
                    });
            });
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Exposure offset", "露光オフセット"),
                &mut density.output_exposure_offset,
                -0.5..=0.5,
                |v| format!("{v:+.2}"),
                reset,
                defaults.output_exposure_offset,
            );
            edit |= slider_row_with_reset(
                ui,
                palette,
                tr(lang, "Continuous contrast", "連続コントラスト"),
                &mut density.output_contrast,
                0.25..=2.0,
                |v| format!("{v:.2}x"),
                reset,
                defaults.output_contrast,
            );

            ui.add_space(tokens::SPACE_XS);
            if button(
                ui,
                palette,
                tr(lang, "Reset density v2", "濃度v2を初期化"),
                BtnKind::Ghost,
                *density != defaults,
                egui::vec2(ui.available_width(), 26.0),
            ) {
                *density = defaults;
                edit.mark_full();
            }

            propagate_edit(req, edit, controls_before);
        },
    );
}

// ---- Activity (compact footer) -------------------------------------------

fn draw_activity_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    icx: &InspectorContext<'_>,
    req: &mut InspectorRequest,
) {
    let lang = icx.ui_language;
    develop_section(
        ui,
        palette,
        "sec_activity",
        tr(lang, "Activity", "処理状況"),
        true,
        |ui| {
            let mut active = 0usize;
            if let Some(label) = icx.render_busy_label {
                active += 1;
                worker_row(
                    ui,
                    palette,
                    tr(lang, "Preview", "プレビュー"),
                    label,
                    palette.accent,
                );
            }
            if icx.thumbnail_busy {
                active += 1;
                worker_row(
                    ui,
                    palette,
                    tr(lang, "Proxy", "プロキシ"),
                    tr(
                        lang,
                        "Generating in-memory previews",
                        "切替用プロキシを生成中",
                    ),
                    palette.text_muted,
                );
            }
            if let Some(label) = icx.export_busy_label {
                active += 1;
                worker_row(
                    ui,
                    palette,
                    tr(lang, "Export", "書き出し"),
                    label,
                    palette.warning,
                );
                if let Some((completed, total, current)) = icx.export_busy_progress {
                    let fraction = if total == 0 {
                        0.0
                    } else {
                        completed as f32 / total as f32
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
                            .text(format!("{completed}/{total}  {current}")),
                    );
                }
            }
            if active == 0 {
                worker_row(
                    ui,
                    palette,
                    tr(lang, "Ready", "準備完了"),
                    tr(lang, "No heavy task is running.", "重い処理はありません。"),
                    palette.success,
                );
            }

            if !icx.queued_export_labels.is_empty() {
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(tr(lang, "Waiting", "待機中"))
                        .size(tokens::TEXT_CAPTION)
                        .strong()
                        .color(palette.text_muted),
                );
                for (index, label) in icx.queued_export_labels.iter().enumerate() {
                    ui.label(
                        RichText::new(format!("{}. {label}", index + 1))
                            .size(tokens::TEXT_CAPTION)
                            .color(palette.text_muted),
                    );
                }
                if icx.queued_export_extra > 0 {
                    ui.label(
                        RichText::new(format!(
                            "+{} {}",
                            icx.queued_export_extra,
                            tr(lang, "more", "件さらに待機")
                        ))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_subtle),
                    );
                }
            }

            ui.add_space(tokens::SPACE_SM);
            hline(ui, palette);
            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                status_dot(
                    ui,
                    if icx.experimental_d3d12_processing {
                        palette.success
                    } else {
                        palette.warning
                    },
                );
                ui.add_space(tokens::SPACE_XS);
                ui.label(
                    RichText::new(if icx.experimental_d3d12_processing {
                        tr(lang, "GPU acceleration on", "GPU高速化 ON")
                    } else {
                        tr(lang, "CPU path active", "CPU経路")
                    })
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                if icx.gpu_self_test_running {
                    ui.spinner();
                }
            });
            ui.add_space(tokens::SPACE_XS);
            ui.horizontal(|ui| {
                if button(
                    ui,
                    palette,
                    tr(lang, "GPU…", "GPU設定…"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(80.0, 26.0),
                ) {
                    req.open_preferences = Some(PreferencesTab::Gpu);
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Diagnostics…", "診断…"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(96.0, 26.0),
                ) {
                    req.open_debug_window = true;
                }
                if button(
                    ui,
                    palette,
                    tr(lang, "Statistics…", "統計…"),
                    BtnKind::Ghost,
                    true,
                    egui::vec2(90.0, 26.0),
                ) {
                    req.open_stats_window = true;
                }
            });
        },
    );
}

fn worker_row(
    ui: &mut egui::Ui,
    palette: UiPalette,
    title: &str,
    body: &str,
    color: egui::Color32,
) {
    egui::Frame {
        fill: palette.panel_alt,
        corner_radius: tokens::radius(tokens::RADIUS_SM),
        inner_margin: egui::Margin::symmetric(tokens::SPACE_SM as i8, tokens::SPACE_XS as i8 + 1),
        ..Default::default()
    }
    .show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            status_dot(ui, color);
            ui.add_space(tokens::SPACE_XS);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(title)
                        .size(tokens::TEXT_CAPTION)
                        .strong()
                        .color(palette.text),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(body)
                            .size(tokens::TEXT_CAPTION)
                            .color(palette.text_muted),
                    )
                    .wrap(),
                );
            });
        });
    });
    ui.add_space(tokens::SPACE_XS);
}

// ---- Shared --------------------------------------------------------------

impl SliderRowResponse {
    fn mark_full(&mut self) {
        self.changed = true;
        self.checkpoint_undo = true;
        self.edit_started = true;
        self.edit_finished = true;
    }
}

fn propagate_edit(
    req: &mut InspectorRequest,
    edit: SliderRowResponse,
    controls_before: EditingControls,
) {
    if edit.edit_started {
        req.controls_edit_started = true;
    }
    if edit.edit_finished {
        req.controls_edit_finished = true;
    }
    if edit.changed && edit.checkpoint_undo {
        req.controls_snapshot_before = Some(controls_before);
    }
}

fn region_label(ui: &mut egui::Ui, palette: UiPalette, label: &str, rect: Option<[f32; 4]>) {
    let text = if let Some(rect) = rect {
        format!(
            "{label} · L {:.1}% T {:.1}% W {:.1}% H {:.1}%",
            rect[0] * 100.0,
            rect[1] * 100.0,
            rect[2] * 100.0,
            rect[3] * 100.0
        )
    } else {
        format!("{label} · --")
    };
    ui.label(
        RichText::new(text)
            .size(tokens::TEXT_CAPTION)
            .color(palette.text_subtle),
    );
}

fn wb_density_policy_label(lang: UiLanguage, policy: WhiteBalanceDensityPolicy) -> &'static str {
    match policy {
        WhiteBalanceDensityPolicy::NeutralDensity => tr(lang, "Neutral density", "濃度を維持"),
        WhiteBalanceDensityPolicy::AddDensity => tr(lang, "Add density", "濃度を加える"),
        WhiteBalanceDensityPolicy::SubtractDensity => tr(lang, "Subtract density", "濃度を引く"),
    }
}

fn noise_preset_label(lang: UiLanguage, preset: NoisePreset) -> &'static str {
    match preset {
        NoisePreset::Off => tr(lang, "Off", "オフ"),
        NoisePreset::ChromaLight => tr(lang, "Chroma light", "色ノイズ軽め"),
        NoisePreset::Standard => tr(lang, "Standard", "標準"),
        NoisePreset::Strong => tr(lang, "Strong", "強め"),
    }
}

fn render_preset_label(lang: UiLanguage, preset: RenderPreset) -> &'static str {
    match preset {
        RenderPreset::Neutral => tr(lang, "Neutral", "ニュートラル"),
        RenderPreset::LinearFlat => tr(lang, "Linear Flat", "リニア・フラット"),
        RenderPreset::LinearDeep => tr(lang, "Linear Deep", "リニア・ディープ"),
        RenderPreset::LabSoft => tr(lang, "Lab Soft", "ラボ・ソフト"),
        RenderPreset::Standard => tr(lang, "Standard", "標準"),
        RenderPreset::LabHard => tr(lang, "Lab Hard", "ラボ・ハード"),
        RenderPreset::CinematicFlat => tr(lang, "Cinematic Flat", "シネマ・フラット"),
        RenderPreset::CinematicRich => tr(lang, "Cinematic Rich", "シネマ・リッチ"),
        RenderPreset::Punchy => tr(lang, "Punchy", "強め"),
    }
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
