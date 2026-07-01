//! Top menu bar.
//!
//! Exposes a struct of requested actions the caller should execute after
//! drawing. This keeps the menu module free of `SilverTurnUi` knowledge —
//! it only needs a palette, language, and a few booleans describing what
//! the application can currently do.

use eframe::egui::{self, RichText};
use silverturn_core::render::ExportResolution;

use crate::app::types::{OutputFormats, PreferencesTab, ProxyResolution, SaveFormat};

use super::theme::{UiLanguage, UiPalette, UiTheme};
use super::tokens;

#[derive(Default)]
pub struct MenuRequest {
    pub open_image: bool,
    pub open_folder: bool,
    pub choose_watch: bool,
    pub choose_output: bool,
    pub export_current: bool,
    pub export_all: bool,
    pub render: bool,
    pub auto_crop: bool,
    pub manual_crop: bool,
    pub toggle_wb_picker: bool,
    pub undo: bool,
    pub redo: bool,
    pub prev_image: bool,
    pub next_image: bool,
    pub set_theme: Option<UiTheme>,
    pub set_language: Option<UiLanguage>,
    pub open_preferences: Option<PreferencesTab>,
    pub set_proxy_resolution: Option<ProxyResolution>,
    pub set_export_resolution: Option<ExportResolution>,
    pub set_output_format_enabled: Option<(SaveFormat, bool)>,
    pub set_watch_enabled: Option<bool>,
    pub refresh_gpus: bool,
    pub run_gpu_self_test: bool,
    pub set_experimental_d3d12_processing: Option<bool>,
    pub open_stats_window: bool,
    pub open_debug_window: bool,
}

pub struct MenuContext<'a> {
    pub ui_language: UiLanguage,
    pub file_label: &'a str,
    pub activity_label: &'a str,
    pub activity_warning: bool,
    pub busy: bool,
    pub render_ready: bool,
    pub export_ready: bool,
    pub has_loaded: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub has_preview: bool,
    pub has_watch_folder: bool,
    pub watch_enabled: bool,
    pub wb_active: bool,
    pub proxy_resolution: ProxyResolution,
    pub proxy_resolution_label: &'a str,
    pub export_resolution: ExportResolution,
    pub export_resolution_label: &'a str,
    pub output_formats: OutputFormats,
    pub output_formats_label: &'a str,
    pub watch_folder_label: &'a str,
    pub output_folder_label: &'a str,
    pub current_watch_job_active: bool,
    pub loaded_count: usize,
}

pub fn draw_menu_bar(
    ctx: &egui::Context,
    palette: UiPalette,
    menu_ctx: MenuContext<'_>,
) -> MenuRequest {
    let mut req = MenuRequest::default();

    egui::TopBottomPanel::top("menu_bar")
        .exact_height(tokens::MENU_BAR_HEIGHT)
        .show(ctx, |ui| {
            menu_chrome_frame(palette).show(ui, |ui| {
                ui.horizontal(|ui| {
                    draw_wordmark(ui, palette);
                    ui.separator();
                    draw_file_menu(ui, palette, &menu_ctx, &mut req);
                    draw_edit_menu(ui, palette, &menu_ctx, &mut req);
                    draw_window_menu(ui, palette, &menu_ctx, &mut req);
                    draw_help_menu(ui, palette, &menu_ctx);

                    // Centred file label.
                    let progress_width = 240.0;
                    let center_width = (ui.available_width() - progress_width).max(120.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(center_width, 22.0),
                        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                        |ui| {
                            ui.label(
                                RichText::new(menu_ctx.file_label)
                                    .size(13.0)
                                    .strong()
                                    .color(palette.text),
                            );
                        },
                    );

                    // Right-aligned activity/progress indicator.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if menu_ctx.busy {
                            ui.spinner();
                        }
                        let color = if menu_ctx.activity_warning {
                            palette.warning
                        } else {
                            palette.text_muted
                        };
                        egui::Frame {
                            fill: if menu_ctx.activity_warning {
                                palette.warning.gamma_multiply(0.12)
                            } else {
                                palette.panel_alt
                            },
                            stroke: egui::Stroke::new(
                                1.0,
                                if menu_ctx.activity_warning {
                                    palette.warning.gamma_multiply(0.65)
                                } else {
                                    palette.border
                                },
                            ),
                            corner_radius: egui::CornerRadius::same(8),
                            inner_margin: egui::Margin::symmetric(8, 3),
                            ..Default::default()
                        }
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(menu_ctx.activity_label)
                                    .size(12.0)
                                    .color(color),
                            );
                        });
                    });
                });
            });
        });

    req
}

fn menu_chrome_frame(palette: UiPalette) -> egui::Frame {
    egui::Frame {
        fill: palette.chrome,
        stroke: egui::Stroke::new(1.0, palette.border.gamma_multiply(0.55)),
        inner_margin: egui::Margin::symmetric(8, 4),
        corner_radius: egui::CornerRadius::ZERO,
        shadow: egui::epaint::Shadow::NONE,
        ..Default::default()
    }
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}

fn draw_wordmark(ui: &mut egui::Ui, palette: UiPalette) {
    ui.add_space(4.0);
    let (mark, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    ui.painter().rect_filled(mark, 3.0, palette.panel_alt);
    ui.painter().rect_stroke(
        mark,
        3.0,
        egui::Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );
    ui.painter().rect_filled(
        egui::Rect::from_min_size(mark.left_top(), egui::vec2(3.0, mark.height())),
        3.0,
        palette.accent,
    );
    ui.add_space(3.0);
    ui.label(
        RichText::new("SilverTurn")
            .size(15.0)
            .strong()
            .color(palette.text),
    );
    ui.add_space(4.0);
}

fn draw_file_menu(
    ui: &mut egui::Ui,
    _palette: UiPalette,
    ctx: &MenuContext<'_>,
    req: &mut MenuRequest,
) {
    ui.menu_button(tr(ctx.ui_language, "File", "ファイル"), |ui| {
        if ui
            .button(tr(ctx.ui_language, "Open Image…", "画像を開く…"))
            .clicked()
        {
            req.open_image = true;
            ui.close_menu();
        }
        if ui
            .button(tr(ctx.ui_language, "Open Folder…", "フォルダを開く…"))
            .clicked()
        {
            req.open_folder = true;
            ui.close_menu();
        }
        ui.separator();
        ui.menu_button(
            tr(ctx.ui_language, "Watch Folder", "監視フォルダを設定する"),
            |ui| {
                if ui
                    .button(tr(ctx.ui_language, "Choose Watch Folder…", "選択…"))
                    .clicked()
                {
                    req.choose_watch = true;
                    ui.close_menu();
                }
                ui.separator();
                ui.small(
                    RichText::new(format!(
                        "{}: {}",
                        tr(ctx.ui_language, "Current", "現在の監視フォルダ"),
                        ctx.watch_folder_label
                    ))
                    .color(_palette.text_muted),
                );
            },
        );
        ui.menu_button(
            tr(ctx.ui_language, "Output Folder", "出力フォルダを設定する"),
            |ui| {
                if ui
                    .button(tr(ctx.ui_language, "Choose Output Folder…", "選択…"))
                    .clicked()
                {
                    req.choose_output = true;
                    ui.close_menu();
                }
                ui.separator();
                ui.small(
                    RichText::new(format!(
                        "{}: {}",
                        tr(ctx.ui_language, "Current", "現在の出力フォルダ"),
                        ctx.output_folder_label
                    ))
                    .color(_palette.text_muted),
                );
            },
        );
        ui.separator();
        if ui
            .add_enabled(
                ctx.export_ready,
                egui::Button::new(tr(
                    ctx.ui_language,
                    "Export Current",
                    "現在の画像を書き出し",
                )),
            )
            .clicked()
        {
            req.export_current = true;
            ui.close_menu();
        }
        let export_all_label = if ctx.loaded_count > 1 {
            if ctx.current_watch_job_active {
                tr(ctx.ui_language, "Export Folder", "フォルダを書き出し")
            } else {
                tr(
                    ctx.ui_language,
                    "Export All Loaded",
                    "読み込み済みを一括書き出し",
                )
            }
        } else {
            tr(ctx.ui_language, "Export Loaded", "読み込み済みを書き出し")
        };
        if ui
            .add_enabled(
                ctx.export_ready && ctx.has_loaded,
                egui::Button::new(export_all_label),
            )
            .clicked()
        {
            req.export_all = true;
            ui.close_menu();
        }
    });
}

fn draw_edit_menu(
    ui: &mut egui::Ui,
    _palette: UiPalette,
    ctx: &MenuContext<'_>,
    req: &mut MenuRequest,
) {
    ui.menu_button(tr(ctx.ui_language, "Edit", "編集"), |ui| {
        if ui
            .button(format!(
                "{}    Ctrl+Z",
                tr(ctx.ui_language, "Undo", "元に戻す")
            ))
            .clicked()
        {
            req.undo = true;
            ui.close_menu();
        }
        if ui
            .button(format!(
                "{}    Ctrl+Y",
                tr(ctx.ui_language, "Redo", "やり直す")
            ))
            .clicked()
        {
            req.redo = true;
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(
                ctx.render_ready,
                egui::Button::new(tr(
                    ctx.ui_language,
                    "Render Preview",
                    "プレビューをレンダー",
                )),
            )
            .clicked()
        {
            req.render = true;
            ui.close_menu();
        }
        ui.menu_button(
            format!(
                "{}  {}",
                tr(ctx.ui_language, "Output File Format", "出力ファイル形式"),
                ctx.output_formats_label
            ),
            |ui| {
                for format in SaveFormat::OPTIONS {
                    let mut enabled = ctx.output_formats.is_enabled(format);
                    if ui.checkbox(&mut enabled, format.label()).changed() {
                        req.set_output_format_enabled = Some((format, enabled));
                    }
                }
                ui.small(
                    RichText::new(tr(
                        ctx.ui_language,
                        "At least one format stays enabled.",
                        "最低1つは有効のままになります。",
                    ))
                    .color(_palette.text_muted),
                );
            },
        );
        ui.menu_button(
            format!(
                "{}  {}",
                tr(ctx.ui_language, "Export Resolution", "書き出し解像度"),
                ctx.export_resolution_label
            ),
            |ui| {
                for option in ExportResolution::OPTIONS {
                    let option_label = match option {
                        ExportResolution::Low => tr(
                            ctx.ui_language,
                            "Low (current preview size)",
                            "低（現状サイズ）",
                        ),
                        ExportResolution::Medium => {
                            tr(ctx.ui_language, "Medium (half dimensions)", "中（1/2寸法）")
                        }
                        ExportResolution::High => tr(
                            ctx.ui_language,
                            "High (about 1/2 pixels)",
                            "高（約1/2データ量）",
                        ),
                        ExportResolution::Original => tr(
                            ctx.ui_language,
                            "Highest (original RAW size)",
                            "最高（元RAWサイズ）",
                        ),
                        ExportResolution::Custom { .. } => {
                            tr(ctx.ui_language, "Custom", "カスタム")
                        }
                    };
                    if ui
                        .selectable_label(option == ctx.export_resolution, option_label)
                        .clicked()
                    {
                        req.set_export_resolution = Some(option);
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.small(
                    RichText::new(tr(
                        ctx.ui_language,
                        "Low keeps the current fast preview-sized output.",
                        "低は現在の高速なプレビューサイズで書き出します。",
                    ))
                    .color(_palette.text_muted),
                );
            },
        );
        ui.menu_button(
            format!(
                "{}  {}",
                tr(ctx.ui_language, "Proxy Resolution", "プロキシ解像度"),
                ctx.proxy_resolution_label
            ),
            |ui| {
                for option in ProxyResolution::OPTIONS {
                    let option_label = match option {
                        ProxyResolution::OriginalRaw => tr(
                            ctx.ui_language,
                            "No proxy (original RAW)",
                            "作成しない(元RAW)",
                        ),
                        _ => option.label(),
                    };
                    if ui
                        .selectable_label(option == ctx.proxy_resolution, option_label)
                        .clicked()
                    {
                        req.set_proxy_resolution = Some(option);
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.small(
                    RichText::new(tr(
                        ctx.ui_language,
                        "Auto balances loaded count and CPU parallelism.",
                        "Auto は枚数とCPU並列数から軽さを優先して選びます。",
                    ))
                    .color(_palette.text_muted),
                );
            },
        );
        if ui
            .button(tr(ctx.ui_language, "Preferences…", "環境設定…"))
            .clicked()
        {
            req.open_preferences = Some(PreferencesTab::Appearance);
            ui.close_menu();
        }
        if ui
            .add_enabled(
                ctx.has_loaded,
                egui::Button::new(tr(ctx.ui_language, "Auto Crop…", "自動クリップ…")),
            )
            .clicked()
        {
            req.auto_crop = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(
                ctx.has_loaded,
                egui::Button::new(tr(ctx.ui_language, "Manual Crop…", "手動クリップ…")),
            )
            .clicked()
        {
            req.manual_crop = true;
            ui.close_menu();
        }
        let wb_label = if ctx.wb_active {
            tr(
                ctx.ui_language,
                "Cancel WB Eyedropper",
                "WBスポイトをキャンセル",
            )
        } else {
            tr(ctx.ui_language, "WB Eyedropper", "WBスポイト")
        };
        if ui
            .add_enabled(ctx.has_preview, egui::Button::new(wb_label))
            .clicked()
        {
            req.toggle_wb_picker = true;
            ui.close_menu();
        }
        ui.separator();
        ui.small(
            RichText::new(tr(
                ctx.ui_language,
                "Color and RAW processing remain backend-owned.",
                "色とRAW処理はバックエンド側で実行します。",
            ))
            .color(_palette.text_muted),
        );
    });
}

fn draw_window_menu(
    ui: &mut egui::Ui,
    _palette: UiPalette,
    ctx: &MenuContext<'_>,
    req: &mut MenuRequest,
) {
    ui.menu_button(tr(ctx.ui_language, "Window", "ウィンドウ"), |ui| {
        if ui
            .add_enabled(
                ctx.can_prev,
                egui::Button::new(format!("◀  {}", tr(ctx.ui_language, "Previous", "前へ"))),
            )
            .clicked()
        {
            req.prev_image = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(
                ctx.can_next,
                egui::Button::new(format!("▶  {}", tr(ctx.ui_language, "Next", "次へ"))),
            )
            .clicked()
        {
            req.next_image = true;
            ui.close_menu();
        }
        if ctx.has_watch_folder {
            ui.separator();
            let mut enabled = ctx.watch_enabled;
            if ui
                .checkbox(
                    &mut enabled,
                    tr(
                        ctx.ui_language,
                        "Auto-import new files",
                        "新規画像を自動読込",
                    ),
                )
                .changed()
            {
                req.set_watch_enabled = Some(enabled);
            }
        }
        ui.separator();
        if ui
            .button(tr(ctx.ui_language, "Statistics…", "統計…"))
            .clicked()
        {
            req.open_stats_window = true;
            ui.close_menu();
        }
        if ui
            .button(tr(ctx.ui_language, "Developer Diagnostics…", "開発者診断…"))
            .clicked()
        {
            req.open_debug_window = true;
            ui.close_menu();
        }
    });
}

fn draw_help_menu(ui: &mut egui::Ui, palette: UiPalette, ctx: &MenuContext<'_>) {
    ui.menu_button(tr(ctx.ui_language, "Help", "ヘルプ"), |ui| {
        ui.small(
            RichText::new(tr(ctx.ui_language, "Shortcuts", "ショートカット"))
                .color(palette.text_muted),
        );
        ui.separator();
        ui.small(tr(
            ctx.ui_language,
            "←  →  Previous / next image",
            "左右キー  画像の前後移動",
        ));
        ui.small(tr(
            ctx.ui_language,
            "↑  ↓  Zoom in / out",
            "上下キー  ズーム",
        ));
        ui.small(tr(ctx.ui_language, "Ctrl + Z  Undo", "Ctrl + Z  元に戻す"));
        ui.separator();
        ui.small(
            RichText::new(tr(
                ctx.ui_language,
                "Preview uses backend-generated proxies.",
                "プレビューはバックエンド生成のプロキシを使用。",
            ))
            .color(palette.text_muted),
        );
        ui.small(
            RichText::new(tr(
                ctx.ui_language,
                "Export replays the full source.",
                "書き出しは元データを再適用します。",
            ))
            .color(palette.text_muted),
        );
    });
}
