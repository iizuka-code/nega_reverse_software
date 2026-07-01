//! Left panel: Navigator, Film Roll, History, Presets.
//!
//! Lightroom-style left column. It owns no application state — it takes a
//! borrowed view and returns a [`LeftPanelRequest`] describing what the user
//! asked for. The app applies the request after drawing.

use std::collections::HashMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText, TextureHandle};
use silverturn_core::RenderPreset;

use super::components::{card, nav_row, section_header, status_dot};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;

pub const RENDER_PRESETS: [RenderPreset; 9] = [
    RenderPreset::Neutral,
    RenderPreset::LinearFlat,
    RenderPreset::LinearDeep,
    RenderPreset::LabSoft,
    RenderPreset::Standard,
    RenderPreset::LabHard,
    RenderPreset::CinematicFlat,
    RenderPreset::CinematicRich,
    RenderPreset::Punchy,
];

#[derive(Clone)]
pub struct WatchJobView {
    pub folder: PathBuf,
    pub display_name: String,
    pub file_count: usize,
    pub exported: bool,
}

pub struct LeftPanelContext<'a> {
    pub ui_language: UiLanguage,
    pub loaded_files: &'a [PathBuf],
    pub current_index: usize,
    pub source_root: Option<&'a Path>,
    pub thumbnails: &'a HashMap<PathBuf, TextureHandle>,
    pub navigator_texture: Option<&'a TextureHandle>,
    pub thumbnail_busy: bool,
    pub zoom_label: String,

    pub undo_len: usize,
    pub current_render_preset: RenderPreset,

    pub watch_folder: Option<&'a Path>,
    pub watch_enabled: bool,
    pub watch_jobs: &'a [WatchJobView],
    pub current_watch_job: Option<&'a Path>,
    pub exporting_watch_job: Option<&'a Path>,
    pub queued_watch_jobs: &'a HashSet<PathBuf>,
}

#[derive(Default)]
pub struct LeftPanelRequest {
    pub navigate_index: Option<usize>,
    pub zoom_fit: bool,
    pub zoom_in: bool,
    pub zoom_out: bool,
    pub set_render_preset: Option<RenderPreset>,
    pub undo_to_index: Option<usize>,
    pub watch_job: Option<PathBuf>,
    pub set_watch_enabled: Option<bool>,
}

pub fn draw_left_panel(
    ctx: &egui::Context,
    palette: UiPalette,
    lcx: LeftPanelContext<'_>,
) -> LeftPanelRequest {
    let mut req = LeftPanelRequest::default();

    egui::SidePanel::left("left_panel")
        .default_width(tokens::LEFT_PANEL_WIDTH)
        .width_range(tokens::LEFT_PANEL_MIN..=tokens::LEFT_PANEL_MAX)
        .resizable(true)
        .show_separator_line(false)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.add_space(tokens::SPACE_SM);
            egui::ScrollArea::vertical()
                .id_salt("left_panel_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    draw_navigator(ui, palette, &lcx, &mut req);
                    draw_film_roll(ui, palette, &lcx, &mut req);
                    draw_history(ui, palette, &lcx, &mut req);
                    draw_presets(ui, palette, &lcx, &mut req);
                });
        });

    req
}

fn draw_navigator(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lcx: &LeftPanelContext<'_>,
    req: &mut LeftPanelRequest,
) {
    let lang = lcx.ui_language;
    card(ui, palette, 2, |ui| {
        ui.set_width(ui.available_width());
        section_header(ui, palette, tr(lang, "Navigator", "ナビゲーター"));
        ui.add_space(tokens::SPACE_XS);

        let width = ui.available_width();
        let height = (width / tokens::PHI).clamp(80.0, 150.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, tokens::radius(tokens::RADIUS_SM), palette.workspace);
        if let Some(texture) = lcx.navigator_texture {
            let tex_size = texture.size_vec2();
            let scale = (rect.width() / tex_size.x).min(rect.height() / tex_size.y);
            let draw = egui::vec2(tex_size.x * scale, tex_size.y * scale);
            let image_rect = egui::Rect::from_center_size(rect.center(), draw);
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                tr(lang, "No image", "画像なし"),
                egui::FontId::proportional(tokens::TEXT_CAPTION),
                palette.text_subtle,
            );
        }
        ui.painter().rect_stroke(
            rect,
            tokens::radius(tokens::RADIUS_SM),
            egui::Stroke::new(1.0, palette.border),
            egui::StrokeKind::Inside,
        );

        ui.add_space(tokens::SPACE_SM);
        ui.horizontal(|ui| {
            if super::components::button(
                ui,
                palette,
                tr(lang, "Fit", "全体"),
                super::components::BtnKind::Secondary,
                true,
                egui::vec2(54.0, 26.0),
            ) {
                req.zoom_fit = true;
            }
            if super::components::button(
                ui,
                palette,
                "−",
                super::components::BtnKind::Secondary,
                true,
                egui::vec2(34.0, 26.0),
            ) {
                req.zoom_out = true;
            }
            if super::components::button(
                ui,
                palette,
                "+",
                super::components::BtnKind::Secondary,
                true,
                egui::vec2(34.0, 26.0),
            ) {
                req.zoom_in = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(&lcx.zoom_label)
                        .size(tokens::TEXT_CAPTION)
                        .monospace()
                        .color(palette.text_muted),
                );
            });
        });
    });
}

fn draw_film_roll(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lcx: &LeftPanelContext<'_>,
    req: &mut LeftPanelRequest,
) {
    let lang = lcx.ui_language;
    card(ui, palette, 2, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section_header(ui, palette, tr(lang, "Film Roll", "フィルムロール"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{}", lcx.loaded_files.len()))
                        .size(tokens::TEXT_CAPTION)
                        .monospace()
                        .color(palette.text_subtle),
                );
            });
        });
        if let Some(root) = lcx.source_root {
            ui.label(
                RichText::new(format_path_short(root, 32))
                    .size(tokens::TEXT_CAPTION)
                    .monospace()
                    .color(palette.text_subtle),
            );
        }
        ui.add_space(tokens::SPACE_XS);

        if lcx.loaded_files.is_empty() {
            ui.label(
                RichText::new(tr(
                    lang,
                    "No images loaded.",
                    "画像が読み込まれていません。",
                ))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
            );
        } else {
            egui::ScrollArea::vertical()
                .id_salt("left_film_roll")
                .max_height(190.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (index, path) in lcx.loaded_files.iter().enumerate() {
                        let selected = index == lcx.current_index;
                        let response = nav_row(ui, palette, selected, |ui| {
                            ui.horizontal(|ui| {
                                draw_roll_thumb(
                                    ui,
                                    palette,
                                    lcx.thumbnails.get(path),
                                    lcx.thumbnail_busy,
                                );
                                ui.add_space(tokens::SPACE_SM);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(short_file_name(path))
                                            .size(tokens::TEXT_LABEL)
                                            .color(if selected {
                                                palette.text
                                            } else {
                                                palette.text_muted
                                            }),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{}/{}",
                                            index + 1,
                                            lcx.loaded_files.len()
                                        ))
                                        .size(tokens::TEXT_CAPTION)
                                        .monospace()
                                        .color(palette.text_subtle),
                                    );
                                });
                            });
                        });
                        if response.clicked() {
                            req.navigate_index = Some(index);
                        }
                        ui.add_space(2.0);
                    }
                });
        }

        if let Some(folder) = lcx.watch_folder {
            ui.add_space(tokens::SPACE_SM);
            super::components::hline(ui, palette);
            ui.add_space(tokens::SPACE_XS);
            ui.label(
                RichText::new(tr(lang, "Watch Inbox", "監視フォルダ"))
                    .size(tokens::TEXT_CAPTION)
                    .strong()
                    .color(palette.text_muted),
            );
            ui.label(
                RichText::new(format_path_short(folder, 30))
                    .size(tokens::TEXT_CAPTION)
                    .monospace()
                    .color(palette.text_subtle),
            );
            let mut enabled = lcx.watch_enabled;
            if ui
                .checkbox(
                    &mut enabled,
                    tr(lang, "Auto-import new folders", "新規フォルダを自動読込"),
                )
                .changed()
            {
                req.set_watch_enabled = Some(enabled);
            }
            for job in lcx.watch_jobs {
                let is_current = lcx
                    .current_watch_job
                    .map(|path| path == job.folder)
                    .unwrap_or(false);
                let (status_text, status_color) = if lcx
                    .exporting_watch_job
                    .map(|path| path == job.folder)
                    .unwrap_or(false)
                {
                    (tr(lang, "Exporting", "書き出し中"), palette.warning)
                } else if lcx.queued_watch_jobs.contains(&job.folder) {
                    (tr(lang, "Queued", "待機中"), palette.text_muted)
                } else if job.exported {
                    (tr(lang, "Exported", "書き出し済み"), palette.success)
                } else if is_current {
                    (tr(lang, "Open", "編集中"), palette.accent)
                } else {
                    (tr(lang, "Pending", "未処理"), palette.text_muted)
                };
                let response = nav_row(ui, palette, is_current, |ui| {
                    ui.horizontal(|ui| {
                        status_dot(ui, status_color);
                        ui.add_space(tokens::SPACE_XS);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&job.display_name)
                                    .size(tokens::TEXT_LABEL)
                                    .color(palette.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} {} · {}",
                                    job.file_count,
                                    tr(lang, "images", "枚"),
                                    status_text
                                ))
                                .size(tokens::TEXT_CAPTION)
                                .color(palette.text_subtle),
                            );
                        });
                    });
                });
                if response.clicked() {
                    req.watch_job = Some(job.folder.clone());
                }
                ui.add_space(2.0);
            }
        }
    });
}

fn draw_history(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lcx: &LeftPanelContext<'_>,
    req: &mut LeftPanelRequest,
) {
    let lang = lcx.ui_language;
    card(ui, palette, 2, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section_header(ui, palette, tr(lang, "History", "履歴"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{}", lcx.undo_len))
                        .size(tokens::TEXT_CAPTION)
                        .monospace()
                        .color(palette.text_subtle),
                );
            });
        });
        ui.add_space(tokens::SPACE_XS);
        if lcx.undo_len == 0 {
            ui.label(
                RichText::new(tr(
                    lang,
                    "No steps to undo yet.",
                    "戻せる操作はまだありません。",
                ))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
            );
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("left_history")
            .max_height(150.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                // Newest first. Clicking restores to that snapshot.
                for step in (0..lcx.undo_len).rev() {
                    let response = nav_row(ui, palette, false, |ui| {
                        ui.label(
                            RichText::new(format!("{} {}", tr(lang, "Step", "ステップ"), step + 1))
                                .size(tokens::TEXT_LABEL)
                                .color(palette.text_muted),
                        );
                    });
                    if response.clicked() {
                        req.undo_to_index = Some(step);
                    }
                    ui.add_space(2.0);
                }
            });
    });
}

fn draw_presets(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lcx: &LeftPanelContext<'_>,
    req: &mut LeftPanelRequest,
) {
    let lang = lcx.ui_language;
    card(ui, palette, 2, |ui| {
        ui.set_width(ui.available_width());
        section_header(ui, palette, tr(lang, "Presets", "プリセット"));
        ui.add_space(tokens::SPACE_XS);
        for preset in RENDER_PRESETS {
            let selected = preset == lcx.current_render_preset;
            let response = nav_row(ui, palette, selected, |ui| {
                ui.label(
                    RichText::new(preset_label(lang, preset))
                        .size(tokens::TEXT_LABEL)
                        .color(if selected {
                            palette.text
                        } else {
                            palette.text_muted
                        }),
                );
            });
            if response.clicked() {
                req.set_render_preset = Some(preset);
            }
            ui.add_space(2.0);
        }
    });
}

fn draw_roll_thumb(
    ui: &mut egui::Ui,
    palette: UiPalette,
    texture: Option<&TextureHandle>,
    busy: bool,
) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(48.0, 34.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, tokens::radius(tokens::RADIUS_SM), palette.workspace);
    if let Some(texture) = texture {
        ui.painter().image(
            texture.id(),
            rect.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            if busy { "…" } else { "—" },
            egui::FontId::monospace(tokens::TEXT_CAPTION),
            palette.text_subtle,
        );
    }
}

fn preset_label(lang: UiLanguage, preset: RenderPreset) -> &'static str {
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

fn short_file_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    if name.chars().count() <= 22 {
        name
    } else {
        let mut compact: String = name.chars().take(19).collect();
        compact.push_str("...");
        compact
    }
}

fn format_path_short(path: &Path, max_chars: usize) -> String {
    let text = path.display().to_string();
    if text.chars().count() <= max_chars {
        return text;
    }
    let trimmed: String = text
        .chars()
        .rev()
        .take(max_chars.saturating_sub(1))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("…{trimmed}")
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
