//! Preferences window: Appearance, GPU, Language.

use eframe::egui::{self, RichText};
use silverturn_core::{GpuApiBackend, GpuDeviceInfo, GpuDeviceType};

use crate::app::types::PreferencesTab;

use super::components::{button, hline, status_dot, BtnKind};
use super::theme::{FontConfig, UiLanguage, UiPalette, UiTheme};
use super::tokens;

#[derive(Default)]
pub struct PreferencesRequest {
    pub set_theme: Option<UiTheme>,
    pub set_language: Option<UiLanguage>,
    pub font_changed: bool,
    pub browse_font_file: bool,
    pub clear_font_file: bool,
    pub refresh_gpus: bool,
    pub run_gpu_self_test: bool,
    pub set_experimental_d3d12_processing: Option<bool>,
    pub set_gpu_backend: Option<GpuApiBackend>,
}

pub struct PreferencesContext<'a> {
    pub open: &'a mut bool,
    pub selected_tab: &'a mut PreferencesTab,
    pub ui_language: UiLanguage,
    pub ui_theme: UiTheme,
    pub font: &'a mut FontConfig,
    pub gpu_devices: &'a [GpuDeviceInfo],
    pub gpu_summary_label: &'a str,
    pub gpu_self_test_label: &'a str,
    pub gpu_trace_label: &'a str,
    pub gpu_trace_warning: bool,
    pub gpu_self_test_running: bool,
    pub experimental_d3d12_processing: bool,
    pub gpu_backend: GpuApiBackend,
    pub gpu_backend_user_pinned: bool,
}

pub fn draw_preferences_window(
    ctx: &egui::Context,
    palette: UiPalette,
    pcx: PreferencesContext<'_>,
) -> PreferencesRequest {
    let mut req = PreferencesRequest::default();
    if !*pcx.open {
        return req;
    }

    let PreferencesContext {
        open,
        selected_tab,
        ui_language,
        ui_theme,
        font,
        gpu_devices,
        gpu_summary_label,
        gpu_self_test_label,
        gpu_trace_label,
        gpu_trace_warning,
        gpu_self_test_running,
        experimental_d3d12_processing,
        gpu_backend,
        gpu_backend_user_pinned,
    } = pcx;

    let gpu = GpuView {
        ui_language,
        gpu_devices,
        gpu_summary_label,
        gpu_self_test_label,
        gpu_trace_label,
        gpu_trace_warning,
        gpu_self_test_running,
        experimental_d3d12_processing,
        gpu_backend,
        gpu_backend_user_pinned,
    };

    egui::Window::new(tr(ui_language, "Preferences", "環境設定"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(580.0)
        .default_height(520.0)
        .show(ctx, |ui| {
            ui.set_min_width(520.0);
            ui.horizontal_top(|ui| {
                draw_tab_nav(ui, palette, ui_language, selected_tab);
                ui.add_space(tokens::SPACE_MD);
                ui.separator();
                ui.add_space(tokens::SPACE_MD);
                ui.vertical(|ui| match *selected_tab {
                    PreferencesTab::Appearance => {
                        draw_appearance_tab(ui, palette, ui_language, ui_theme, font, &mut req)
                    }
                    PreferencesTab::Gpu => draw_gpu_tab(ui, palette, &gpu, &mut req),
                    PreferencesTab::Language => {
                        draw_language_tab(ui, palette, ui_language, &mut req)
                    }
                });
            });
        });

    req
}

fn draw_tab_nav(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    selected: &mut PreferencesTab,
) {
    ui.vertical(|ui| {
        ui.set_width(128.0);
        ui.add_space(2.0);
        for (tab, label) in [
            (PreferencesTab::Appearance, tr(lang, "Appearance", "外観")),
            (PreferencesTab::Gpu, tr(lang, "GPU", "GPU")),
            (PreferencesTab::Language, tr(lang, "Language", "言語")),
        ] {
            let active = *selected == tab;
            let kind = if active {
                BtnKind::Primary
            } else {
                BtnKind::Ghost
            };
            if button(ui, palette, label, kind, true, egui::vec2(128.0, 34.0)) {
                *selected = tab;
            }
            ui.add_space(tokens::SPACE_XS);
        }
    });
}

fn draw_appearance_tab(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    ui_theme: UiTheme,
    font: &mut FontConfig,
    req: &mut PreferencesRequest,
) {
    let font_before = font.clone();
    heading(ui, palette, tr(lang, "Appearance", "外観"));
    ui.label(
        RichText::new(tr(
            lang,
            "Theme, fonts, and UI scale. Fonts can also be changed later by editing the saved UI-state file.",
            "テーマ・フォント・UIスケール。フォントは保存設定ファイルを直接編集しても変更できます。",
        ))
        .size(tokens::TEXT_CAPTION)
        .color(palette.text_muted),
    );
    ui.add_space(tokens::SPACE_MD);

    ui.label(
        RichText::new(tr(lang, "Theme", "テーマ"))
            .strong()
            .color(palette.text_muted),
    );
    let mut theme = ui_theme;
    ui.horizontal(|ui| {
        ui.radio_value(&mut theme, UiTheme::Dark, UiTheme::Dark.label(lang));
        ui.radio_value(&mut theme, UiTheme::Light, UiTheme::Light.label(lang));
    });
    if theme != ui_theme {
        req.set_theme = Some(theme);
    }

    ui.add_space(tokens::SPACE_MD);
    ui.label(
        RichText::new(tr(lang, "UI scale", "UIスケール"))
            .strong()
            .color(palette.text_muted),
    );
    let mut scale = font.clamped_scale();
    if ui
        .add(
            egui::Slider::new(&mut scale, FontConfig::MIN_SCALE..=FontConfig::MAX_SCALE)
                .text("×")
                .step_by(0.05),
        )
        .changed()
    {
        font.ui_scale = scale;
    }

    ui.add_space(tokens::SPACE_MD);
    ui.label(
        RichText::new(tr(lang, "Latin / numeric fonts", "ラテン・数字フォント"))
            .strong()
            .color(palette.text_muted),
    );
    ui.label(
        RichText::new(tr(
            lang,
            "Comma-separated family names, in preference order.",
            "優先順にカンマ区切りで指定します。",
        ))
        .size(tokens::TEXT_CAPTION)
        .color(palette.text_subtle),
    );
    let mut latin = font.latin_families.join(", ");
    if ui
        .add(egui::TextEdit::singleline(&mut latin).desired_width(f32::INFINITY))
        .changed()
    {
        font.latin_families = split_families(&latin);
    }

    ui.add_space(tokens::SPACE_SM);
    ui.label(
        RichText::new(tr(lang, "Japanese fonts", "日本語フォント"))
            .strong()
            .color(palette.text_muted),
    );
    let mut jp = font.jp_families.join(", ");
    if ui
        .add(egui::TextEdit::singleline(&mut jp).desired_width(f32::INFINITY))
        .changed()
    {
        font.jp_families = split_families(&jp);
    }

    ui.add_space(tokens::SPACE_SM);
    ui.label(
        RichText::new(tr(lang, "Custom font file", "カスタムフォントファイル"))
            .strong()
            .color(palette.text_muted),
    );
    ui.horizontal(|ui| {
        let current = font
            .custom_font_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| tr(lang, "Not set", "未設定").to_string());
        ui.label(
            RichText::new(current)
                .size(tokens::TEXT_CAPTION)
                .monospace()
                .color(palette.text_subtle),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(
                ui,
                palette,
                tr(lang, "Clear", "解除"),
                BtnKind::Ghost,
                font.custom_font_path.is_some(),
                egui::vec2(60.0, 26.0),
            ) {
                req.clear_font_file = true;
            }
            if button(
                ui,
                palette,
                tr(lang, "Browse…", "選択…"),
                BtnKind::Secondary,
                true,
                egui::vec2(76.0, 26.0),
            ) {
                req.browse_font_file = true;
            }
        });
    });

    ui.add_space(tokens::SPACE_SM);
    ui.label(
        RichText::new(tr(lang, "Restore defaults", "既定に戻す"))
            .size(tokens::TEXT_CAPTION)
            .color(palette.text_subtle),
    );
    if button(
        ui,
        palette,
        tr(lang, "Reset fonts", "フォントを初期化"),
        BtnKind::Ghost,
        true,
        egui::vec2(140.0, 28.0),
    ) {
        let scale = font.ui_scale;
        *font = FontConfig::default();
        font.ui_scale = scale;
    }

    if *font != font_before {
        req.font_changed = true;
    }
}

fn draw_language_tab(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    req: &mut PreferencesRequest,
) {
    heading(ui, palette, tr(lang, "Language", "言語"));
    ui.label(
        RichText::new(tr(
            lang,
            "Language used by menus, panels, and status messages.",
            "メニュー・パネル・ステータス表示の言語。",
        ))
        .color(palette.text_muted),
    );
    ui.add_space(tokens::SPACE_MD);

    let mut language = lang;
    ui.radio_value(
        &mut language,
        UiLanguage::Japanese,
        UiLanguage::Japanese.label(),
    );
    ui.radio_value(
        &mut language,
        UiLanguage::English,
        UiLanguage::English.label(),
    );
    if language != lang {
        req.set_language = Some(language);
    }
}

struct GpuView<'a> {
    ui_language: UiLanguage,
    gpu_devices: &'a [GpuDeviceInfo],
    gpu_summary_label: &'a str,
    gpu_self_test_label: &'a str,
    gpu_trace_label: &'a str,
    gpu_trace_warning: bool,
    gpu_self_test_running: bool,
    experimental_d3d12_processing: bool,
    gpu_backend: GpuApiBackend,
    gpu_backend_user_pinned: bool,
}

fn draw_gpu_tab(
    ui: &mut egui::Ui,
    palette: UiPalette,
    pcx: &GpuView<'_>,
    req: &mut PreferencesRequest,
) {
    heading(
        ui,
        palette,
        tr(pcx.ui_language, "GPU Processing", "GPU処理"),
    );
    ui.horizontal(|ui| {
        status_dot(
            ui,
            if pcx.experimental_d3d12_processing {
                palette.success
            } else {
                palette.warning
            },
        );
        ui.label(
            RichText::new(if pcx.experimental_d3d12_processing {
                tr(
                    pcx.ui_language,
                    "GPU preview/export acceleration is ON.",
                    "GPUによるプレビュー/書き出し高速化はONです。",
                )
            } else {
                tr(
                    pcx.ui_language,
                    "GPU preview/export acceleration is OFF.",
                    "GPUによるプレビュー/書き出し高速化はOFFです。",
                )
            })
            .strong()
            .color(palette.text),
        );
    });
    ui.add_space(tokens::SPACE_SM);

    let mut enabled = pcx.experimental_d3d12_processing;
    if ui
        .checkbox(
            &mut enabled,
            tr(
                pcx.ui_language,
                "Use GPU for negative inversion preview/export",
                "ネガ反転のプレビュー/書き出しでGPUを使う",
            ),
        )
        .changed()
    {
        req.set_experimental_d3d12_processing = Some(enabled);
    }

    ui.add_space(tokens::SPACE_SM);
    ui.label(
        RichText::new(tr(pcx.ui_language, "Backend", "バックエンド"))
            .strong()
            .color(palette.text_muted),
    );
    ui.horizontal_wrapped(|ui| {
        backend_radio(
            ui,
            pcx,
            req,
            GpuApiBackend::D3d12,
            tr(pcx.ui_language, "D3D12 production", "D3D12 production"),
        );
        backend_radio(
            ui,
            pcx,
            req,
            GpuApiBackend::Cuda,
            tr(pcx.ui_language, "CUDA processing", "CUDA処理"),
        );
    });
    summary_line(
        ui,
        palette,
        match pcx.gpu_backend {
            GpuApiBackend::Cuda => tr(
                pcx.ui_language,
                "CUDA runs the connected RAW Bayer proxy, region-density and neutral-density inversion, and display/output sRGB. Decode, statistics, texture upload, and encoding stay on the CPU.",
                "CUDAは接続済みのRAW Bayer proxy、領域指定/neutral-density反転、表示/書き出しsRGBを実行します。decode、統計、テクスチャ転送、保存はCPU側です。",
            ),
            _ => tr(
                pcx.ui_language,
                "D3D12 is the active production path for RTX preview/export acceleration.",
                "RTXのプレビュー/書き出し高速化ではD3D12がproduction経路です。",
            ),
        },
    );
    summary_line(
        ui,
        palette,
        if pcx.gpu_backend_user_pinned {
            tr(
                pcx.ui_language,
                "GPU backend was explicitly selected and is pinned across restarts.",
                "GPUバックエンドは明示選択済みで、再起動後も固定されます。",
            )
        } else {
            tr(
                pcx.ui_language,
                "GPU backend is automatic; startup prefers the safest high-performance D3D12 adapter.",
                "GPUバックエンドは自動です。起動時は安全な高性能D3D12 adapterを優先します。",
            )
        },
    );

    ui.add_space(tokens::SPACE_SM);
    summary_line(ui, palette, pcx.gpu_summary_label);
    summary_line(ui, palette, pcx.gpu_self_test_label);
    ui.add_space(tokens::SPACE_XS);
    ui.label(
        RichText::new(tr(
            pcx.ui_language,
            "Last GPU runtime proof",
            "直近のGPU実行証明",
        ))
        .strong()
        .color(palette.text_muted),
    );
    ui.add(
        egui::Label::new(
            RichText::new(pcx.gpu_trace_label)
                .size(tokens::TEXT_NUMBER)
                .monospace()
                .color(if pcx.gpu_trace_warning {
                    palette.danger
                } else {
                    palette.text_muted
                }),
        )
        .wrap(),
    );

    ui.add_space(tokens::SPACE_MD);
    ui.horizontal(|ui| {
        if button(
            ui,
            palette,
            tr(pcx.ui_language, "Refresh GPU List", "GPU一覧を更新"),
            BtnKind::Secondary,
            true,
            egui::vec2(150.0, 28.0),
        ) {
            req.refresh_gpus = true;
        }
        let self_test_label = if pcx.gpu_backend == GpuApiBackend::Cuda {
            tr(pcx.ui_language, "Run CUDA Self-Test", "CUDAセルフテスト")
        } else {
            tr(pcx.ui_language, "Run D3D12 Self-Test", "D3D12セルフテスト")
        };
        if button(
            ui,
            palette,
            self_test_label,
            BtnKind::Secondary,
            !pcx.gpu_self_test_running,
            egui::vec2(170.0, 28.0),
        ) {
            req.run_gpu_self_test = true;
        }
        if pcx.gpu_self_test_running {
            ui.spinner();
        }
    });

    ui.add_space(tokens::SPACE_MD);
    hline(ui, palette);
    ui.add_space(tokens::SPACE_SM);
    ui.label(
        RichText::new(tr(
            pcx.ui_language,
            "Detected devices",
            "検出されたデバイス",
        ))
        .strong()
        .color(palette.text_muted),
    );
    ui.add_space(tokens::SPACE_XS);
    egui::ScrollArea::vertical()
        .id_salt("preferences_gpu_devices")
        .max_height(140.0)
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            for device in pcx.gpu_devices {
                device_row(ui, palette, device);
            }
        });
}

fn heading(ui: &mut egui::Ui, palette: UiPalette, text: &str) {
    ui.label(
        RichText::new(text)
            .size(tokens::TEXT_PANEL_TITLE)
            .strong()
            .color(palette.text),
    );
    ui.add_space(tokens::SPACE_XS);
}

fn summary_line(ui: &mut egui::Ui, palette: UiPalette, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
        )
        .wrap(),
    );
}

fn backend_radio(
    ui: &mut egui::Ui,
    pcx: &GpuView<'_>,
    req: &mut PreferencesRequest,
    backend: GpuApiBackend,
    label: &str,
) {
    let mut selected = pcx.gpu_backend;
    if ui.radio_value(&mut selected, backend, label).changed() {
        req.set_gpu_backend = Some(selected);
    }
}

fn device_row(ui: &mut egui::Ui, palette: UiPalette, device: &GpuDeviceInfo) {
    let device_color = if matches!(
        device.api_backend,
        GpuApiBackend::D3d12 | GpuApiBackend::Cuda
    ) && device.is_discrete
    {
        palette.success
    } else if device.device_type == GpuDeviceType::Cpu {
        palette.text_subtle
    } else {
        palette.text_muted
    };
    ui.horizontal(|ui| {
        status_dot(ui, device_color);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!(
                    "[{}] {} · {} · {}",
                    device.index,
                    device.name,
                    device.api_backend.label(),
                    device.device_type.label()
                ))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
            );
            if let (Some(low), Some(high), Some(vendor), Some(device_id)) = (
                device.adapter_luid_low,
                device.adapter_luid_high,
                device.vendor_id,
                device.device_id,
            ) {
                ui.label(
                    RichText::new(format!(
                        "luid {:08X}:{:08X} · vendor 0x{:04X} · device 0x{:04X} · VRAM {} MB",
                        high as u32,
                        low,
                        vendor,
                        device_id,
                        device.dedicated_video_memory_bytes.unwrap_or(0) / (1024 * 1024)
                    ))
                    .size(tokens::TEXT_NUMBER)
                    .monospace()
                    .color(palette.text_subtle),
                );
            }
        });
    });
}

fn split_families(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
