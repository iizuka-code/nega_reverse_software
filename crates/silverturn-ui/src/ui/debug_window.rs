//! Developer diagnostics window (Window → Developer Diagnostics).
//!
//! This is where the dense negative-conversion report and the GPU runtime
//! proof live, kept out of the main editing inspector. It is display-only:
//! every value comes from the backend's `NeutralNegativeReport` / GPU trace
//! (see `crate::app::types::RenderSummary` and `last_gpu_trace_snapshot`).

use eframe::egui::{self, RichText};

use super::components::{kv_table, section};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;
use crate::app::types::{NeutralNegativeSummary, RenderSummary};

pub struct DebugWindowContext<'a> {
    pub open: &'a mut bool,
    pub ui_language: UiLanguage,
    pub last_summary: Option<&'a RenderSummary>,
    pub gpu_summary_label: &'a str,
    pub gpu_self_test_label: &'a str,
    pub gpu_trace_label: &'a str,
    pub gpu_trace_warning: bool,
}

pub fn draw_debug_window(ctx: &egui::Context, palette: UiPalette, dcx: DebugWindowContext<'_>) {
    let DebugWindowContext {
        open,
        ui_language: lang,
        last_summary,
        gpu_summary_label,
        gpu_self_test_label,
        gpu_trace_label,
        gpu_trace_warning,
    } = dcx;
    if !*open {
        return;
    }

    egui::Window::new(tr(lang, "Developer Diagnostics", "開発者診断"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .default_height(640.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("debug_window_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "Diagnostics and GPU runtime proof. Display-only; values come from the backend.",
                            "診断とGPU実行証跡。表示専用で、値はバックエンドから取得します。",
                        ))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                    );
                    ui.add_space(tokens::SPACE_SM);

                    match last_summary.and_then(|s| s.neutral_negative.as_ref()) {
                        Some(neutral) => draw_neutral_report(ui, palette, lang, neutral),
                        None => {
                            section(ui, palette, tr(lang, "Negative conversion", "ネガ変換診断"), |ui| {
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "No conversion has been run yet.",
                                        "まだ変換が実行されていません。",
                                    ))
                                    .size(tokens::TEXT_CAPTION)
                                    .color(palette.text_muted),
                                );
                            });
                        }
                    }

                    draw_gpu_section(
                        ui,
                        palette,
                        lang,
                        gpu_summary_label,
                        gpu_self_test_label,
                        gpu_trace_label,
                        gpu_trace_warning,
                    );
                });
        });
}

fn draw_neutral_report(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    n: &NeutralNegativeSummary,
) {
    section(
        ui,
        palette,
        tr(lang, "Negative conversion", "ネガ変換診断"),
        |ui| {
            let mut rows: Vec<(String, String)> = Vec::new();
            if let Some(mode) = n.processing_mode.as_deref() {
                rows.push((tr(lang, "Mode", "モード").into(), mode.into()));
            }
            rows.push((tr(lang, "Base RGB", "ベースRGB").into(), rgb(n.base_rgb)));
            rows.push((
                tr(lang, "Method", "推定").into(),
                format!("{:?} ({:.0}%)", n.method, n.confidence * 100.0),
            ));
            rows.push((
                tr(lang, "Neutral samples", "中間候補").into(),
                n.neutral_candidate_count.to_string(),
            ));
            rows.push((
                tr(lang, "Ratio RG/BG", "比率 RG/BG").into(),
                format!("{:.3} / {:.3}", n.base_ratio_rg, n.base_ratio_bg),
            ));
            rows.push((
                tr(lang, "Base Y / mask", "ベースY / マスク").into(),
                format!("{:.3} / {:.0}%", n.base_luminance, n.mask_strength * 100.0),
            ));
            rows.push((
                tr(lang, "Midtone gains", "中間ゲイン").into(),
                rgb(n.midtone_gains),
            ));
            if let Some(black) = n.black_rgb {
                rows.push((
                    tr(lang, "Black RGB", "黒レベル").into(),
                    format!(
                        "{} ({})",
                        rgb(black),
                        n.black_rgb_source.as_deref().unwrap_or("-")
                    ),
                ));
            }
            if let Some(stage) = n.input_color_stage.as_deref() {
                rows.push((tr(lang, "Density input", "濃度入力").into(), stage.into()));
            }
            kv_table(ui, palette, &rows);
        },
    );

    section(
        ui,
        palette,
        tr(lang, "Density / percentiles", "濃度・パーセンタイル"),
        |ui| {
            let mut rows: Vec<(String, String)> = Vec::new();
            if let (Some(b), Some(w), Some(r)) = (n.density_black, n.density_white, n.density_range)
            {
                rows.push((
                    tr(lang, "D black/white/range", "D 黒/白/幅").into(),
                    format!("{b:.3} / {w:.3} / {r:.3}"),
                ));
            }
            if let Some(g) = n.density_gains {
                rows.push((
                    tr(lang, "Density gains", "濃度ゲイン").into(),
                    format!(
                        "{}  chroma {:.2}x",
                        rgb(g),
                        n.chroma_density_gain.unwrap_or(1.0)
                    ),
                ));
            }
            if let Some(g) = n.neutral_gains {
                rows.push((tr(lang, "Neutral gains", "中立補正").into(), rgb(g)));
            }
            if let Some(v) = n.transmittance_percentiles {
                rows.push((
                    "T min/p1/p99/max".into(),
                    format!("{:.3} {:.3} {:.3} {:.3}", v[0], v[1], v[2], v[3]),
                ));
            }
            if let Some(v) = n.density_percentiles {
                rows.push((
                    "D min/p1/p99/max".into(),
                    format!("{:.3} {:.3} {:.3} {:.3}", v[0], v[1], v[2], v[3]),
                ));
            }
            if let Some(v) = n.density_luma_log10_p5_p50_p95 {
                rows.push((
                    "D10 Y p5/p50/p95".into(),
                    format!("{:.3} {:.3} {:.3}", v[0], v[1], v[2]),
                ));
            }
            if let (Some(t), Some(d)) = (
                n.transmittance_percentiles_per_channel,
                n.density_log10_percentiles_per_channel,
            ) {
                rows.push((
                    "T p1/p99 RGB".into(),
                    format!(
                        "{:.2}/{:.2} {:.2}/{:.2} {:.2}/{:.2}",
                        t[0][1], t[0][2], t[1][1], t[1][2], t[2][1], t[2][2]
                    ),
                ));
                rows.push((
                    "D10 p1/p99 RGB".into(),
                    format!(
                        "{:.2}/{:.2} {:.2}/{:.2} {:.2}/{:.2}",
                        d[0][1], d[0][2], d[1][1], d[1][2], d[2][1], d[2][2]
                    ),
                ));
            }
            kv_table(ui, palette, &rows);
        },
    );

    section(
        ui,
        palette,
        tr(lang, "Levels / clipping", "レベル・クリップ"),
        |ui| {
            let mut rows: Vec<(String, String)> = Vec::new();
            if let (Some(im), Some(inv), Some(scale)) =
                (n.image_mean_luma, n.inv_roi_mean_luma, n.exposure_scale)
            {
                rows.push((
                    tr(lang, "Image/inv Y, scale", "像/反転Y, 倍率").into(),
                    format!("{im:.3} / {inv:.3} / {scale:.2}"),
                ));
            }
            if let (Some(w), Some(b)) = (n.white_clip_percent, n.black_clip_percent) {
                rows.push((
                    tr(lang, "White/black clip", "白飛び/黒つぶれ").into(),
                    format!("{w:.2}% / {b:.2}%"),
                ));
            }
            if let (Some(t), Some(d), Some(s)) = (
                n.t_greater_than_one_rate,
                n.density_negative_rate,
                n.negative_or_zero_signal_rate,
            ) {
                rows.push((
                    "T>1 / D<0 / sig≤0".into(),
                    format!("{t:.2}% / {d:.2}% / {s:.2}%"),
                ));
            }
            if let Some(median) = n.base_density_median {
                rows.push((
                    tr(
                        lang,
                        "Base D median / ROI overlap",
                        "ベースD中央値 / 重なり",
                    )
                    .into(),
                    format!(
                        "{}  {:.1}%",
                        rgb(median),
                        n.base_image_overlap_percent.unwrap_or(0.0)
                    ),
                ));
            }
            if let Some(model) = n.base_model_type.as_deref() {
                rows.push((
                    tr(lang, "Base model", "ベースモデル").into(),
                    format!("{model} ({:.2})", n.base_confidence.unwrap_or(0.0)),
                ));
            }
            if n.input_bit_depth.is_some() || n.internal_data_type.is_some() {
                rows.push((
                    tr(lang, "Input bits / internal", "入力bit / 内部").into(),
                    format!(
                        "{} / {}",
                        n.input_bit_depth
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "-".into()),
                        n.internal_data_type.as_deref().unwrap_or("f32 linear RGB")
                    ),
                ));
            }
            kv_table(ui, palette, &rows);
            if !n.warnings.is_empty() {
                ui.add_space(tokens::SPACE_XS);
                for warning in &n.warnings {
                    ui.horizontal(|ui| {
                        super::components::status_dot(ui, palette.warning);
                        ui.add_space(tokens::SPACE_XS);
                        ui.label(
                            RichText::new(warning)
                                .size(tokens::TEXT_CAPTION)
                                .color(palette.warning),
                        );
                    });
                }
            }
        },
    );

    section(
        ui,
        palette,
        tr(lang, "Anchors / luma", "アンカー・輝度"),
        |ui| {
            let f = |v: Option<f32>| v.map(|x| format!("{x:.3}")).unwrap_or_else(|| "—".into());
            kv_table(
                ui,
                palette,
                &[
                    (
                        tr(lang, "Black Y / target avg", "黒基準Y / 目標平均").into(),
                        format!("{} / {}", f(n.upper_luma), f(n.target_positive_mean_luma)),
                    ),
                    (
                        tr(lang, "Anchor pos / span", "基準位置 / 幅").into(),
                        format!("{} / {}", f(n.negative_mean_position), f(n.luma_range)),
                    ),
                    (
                        tr(lang, "Estimated / final black", "推定黒 / 最終黒").into(),
                        format!("{} / {}", f(n.estimated_lower_luma), f(n.final_lower_luma)),
                    ),
                    (tr(lang, "ROI guard", "像ガード").into(), f(n.roi_low_guard)),
                ],
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_gpu_section(
    ui: &mut egui::Ui,
    palette: UiPalette,
    lang: UiLanguage,
    gpu_summary_label: &str,
    gpu_self_test_label: &str,
    gpu_trace_label: &str,
    gpu_trace_warning: bool,
) {
    section(
        ui,
        palette,
        tr(lang, "GPU runtime proof", "GPU実行証跡"),
        |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(gpu_summary_label)
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                )
                .wrap(),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(gpu_self_test_label)
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_muted),
                )
                .wrap(),
            );
            ui.add_space(tokens::SPACE_XS);
            ui.add(
                egui::Label::new(
                    RichText::new(gpu_trace_label)
                        .size(tokens::TEXT_NUMBER)
                        .monospace()
                        .color(if gpu_trace_warning {
                            palette.danger
                        } else {
                            palette.text_muted
                        }),
                )
                .wrap(),
            );
        },
    );
}

fn rgb(v: [f32; 3]) -> String {
    format!("{:.3}, {:.3}, {:.3}", v[0], v[1], v[2])
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
