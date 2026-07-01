//! Developer statistics window (Window → Statistics).
//!
//! A developer-facing performance dashboard. It answers three questions:
//!   1. How much work is currently stacked up? (live backlog)
//!   2. How long did the last operation take? (render-stage breakdown + GPU)
//!   3. How is render time trending? (recent history sparkline)
//!
//! It is display-only and follows the project rule "the UI stays thin":
//! every number shown here is produced by the backend / core, never measured
//! in the UI. Live values come from app state; per-stage render timings come
//! from `ConversionStageTimings` (`RenderSummary.timings`); GPU timings come
//! from `last_gpu_trace_snapshot()`.
//!
//! ============================================================================
//! BENCHMARK SECTION — SPEC FOR THE RESPONSIBLE ENGINEER (not implemented here)
//! ============================================================================
//! The "Benchmarks" section below is intentionally a placeholder. A separate
//! benchmarking task should feed this window with repeatable, controlled
//! measurements. What belongs here, and where each number should be produced:
//!
//!  • Per-stage benchmark (extend `core::pipeline::ConversionStageTimings`):
//!      decode_ms, demosaic_ms, proxy_build_ms, statistics_ms,
//!      gpu_upload_ms, gpu_shader_ms, gpu_readback_ms, encode_ms.
//!      Plus throughput in megapixels/second per stage.
//!  • Backend comparison (one repeatable input across backends):
//!      CPU vs D3D12 vs CUDA — total time and MP/s side by side.
//!  • Resolution curve: 540 / 720 / 1080 / 1440 / Original processing time.
//!  • Export: images/sec, mean + slowest image, peak host memory, peak VRAM.
//!  • Regression tracking: representative benchmark values per build/date,
//!      ingested from a CSV/JSON the bench run writes (add a loader later).
//!
//! Data contract: the bench run lives in `silverturn-core` / `silverturn-app`
//! and emits results as a new backend event variant (see
//! `crates/silverturn-app/src/backend.rs`). The UI only renders them.
//! ============================================================================

use std::collections::VecDeque;

use eframe::egui::{self, Color32, RichText};
use silverturn_core::last_gpu_trace_snapshot;

use super::components::{kv_table, section, sparkline, stacked_bar, stat_card};
use super::theme::{UiLanguage, UiPalette};
use super::tokens;
use crate::app::types::{PerfSample, RenderSummary};

pub struct StatsWindowContext<'a> {
    pub open: &'a mut bool,
    pub ui_language: UiLanguage,
    pub lifecycle_label: &'a str,
    pub render_busy: bool,
    pub thumbnail_busy: bool,
    pub export_busy: bool,
    pub export_queue_len: usize,
    pub processed_completed: usize,
    pub processed_total: usize,
    pub last_summary: Option<&'a RenderSummary>,
    pub perf_history: &'a VecDeque<PerfSample>,
}

/// Borrow-only view (everything except the window-open flag) so the helpers
/// can read the context while `open` is handed to `Window::open`.
struct StatsView<'a> {
    lifecycle_label: &'a str,
    render_busy: bool,
    thumbnail_busy: bool,
    export_busy: bool,
    export_queue_len: usize,
    processed_completed: usize,
    processed_total: usize,
    last_summary: Option<&'a RenderSummary>,
    perf_history: &'a VecDeque<PerfSample>,
}

pub fn draw_stats_window(ctx: &egui::Context, palette: UiPalette, scx: StatsWindowContext<'_>) {
    let StatsWindowContext {
        open,
        ui_language: lang,
        lifecycle_label,
        render_busy,
        thumbnail_busy,
        export_busy,
        export_queue_len,
        processed_completed,
        processed_total,
        last_summary,
        perf_history,
    } = scx;
    if !*open {
        return;
    }
    let view = StatsView {
        lifecycle_label,
        render_busy,
        thumbnail_busy,
        export_busy,
        export_queue_len,
        processed_completed,
        processed_total,
        last_summary,
        perf_history,
    };

    egui::Window::new(tr(lang, "Statistics", "統計"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .default_height(620.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("stats_window_scroll")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    draw_backlog(ui, palette, lang, &view);
                    draw_last_timing(ui, palette, lang, &view);
                    draw_gpu_timing(ui, palette, lang);
                    draw_history(ui, palette, lang, &view);
                    draw_benchmark_placeholder(ui, palette, lang);
                });
        });
}

fn draw_backlog(ui: &mut egui::Ui, palette: UiPalette, lang: UiLanguage, scx: &StatsView<'_>) {
    let active_workers = [scx.render_busy, scx.thumbnail_busy, scx.export_busy]
        .iter()
        .filter(|x| **x)
        .count();
    section(
        ui,
        palette,
        tr(lang, "Current backlog", "現在のスタック状況"),
        |ui| {
            ui.columns(2, |columns| {
                stat_card(
                    &mut columns[0],
                    palette,
                    tr(lang, "App state", "アプリ状態"),
                    scx.lifecycle_label,
                    "",
                );
                stat_card(
                    &mut columns[1],
                    palette,
                    tr(lang, "Active workers", "稼働ワーカー"),
                    &active_workers.to_string(),
                    tr(
                        lang,
                        "preview / proxy / export",
                        "プレビュー / プロキシ / 書き出し",
                    ),
                );
            });
            ui.add_space(tokens::SPACE_XS);
            ui.columns(2, |columns| {
                stat_card(
                    &mut columns[0],
                    palette,
                    tr(lang, "Export queue", "書き出し待機"),
                    &scx.export_queue_len.to_string(),
                    tr(lang, "jobs waiting", "件待機"),
                );
                stat_card(
                    &mut columns[1],
                    palette,
                    tr(lang, "Processed set", "処理済みセット"),
                    &format!("{}/{}", scx.processed_completed, scx.processed_total),
                    tr(lang, "cached / total", "キャッシュ / 全体"),
                );
            });
            if scx.processed_total > 0 {
                ui.add_space(tokens::SPACE_SM);
                ui.label(
                    RichText::new(tr(lang, "Processed progress", "処理進捗"))
                        .size(tokens::TEXT_CAPTION)
                        .color(palette.text_subtle),
                );
                let done = scx.processed_completed.min(scx.processed_total) as f32;
                let remaining =
                    (scx.processed_total - scx.processed_completed.min(scx.processed_total)) as f32;
                stacked_bar(
                    ui,
                    palette,
                    14.0,
                    &[(done, palette.success), (remaining, palette.panel_hover)],
                );
            }
        },
    );
}

fn draw_last_timing(ui: &mut egui::Ui, palette: UiPalette, lang: UiLanguage, scx: &StatsView<'_>) {
    section(
        ui,
        palette,
        tr(lang, "Last render timing", "直近のレンダー時間"),
        |ui| {
            let Some(summary) = scx.last_summary else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "No render recorded yet.",
                        "まだレンダー記録がありません。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                return;
            };
            let t = &summary.timings;
            let prep = ms(t.prep_ms);
            let inversion = ms(t.inversion_cap_ms);
            let expose = ms(t.auto_expose_ms);
            let wb = ms(t.white_balance_ms);
            let metrics = ms(t.metrics_ms);
            let other = ms(t.other_ms);
            let total = ms(t.total_ms);

            stacked_bar(
                ui,
                palette,
                18.0,
                &[
                    (prep, palette.accent),
                    (inversion, palette.success),
                    (expose, palette.warning),
                    (wb, Color32::from_rgb(150, 130, 220)),
                    (metrics, palette.text_subtle),
                    (other, palette.panel_hover),
                ],
            );
            ui.add_space(tokens::SPACE_SM);
            kv_table(
                ui,
                palette,
                &[
                    (tr(lang, "Prep", "前処理").into(), fmt_ms(prep)),
                    (tr(lang, "Inversion", "反転").into(), fmt_ms(inversion)),
                    (tr(lang, "Auto expose", "自動露出").into(), fmt_ms(expose)),
                    (tr(lang, "White balance", "WB").into(), fmt_ms(wb)),
                    (tr(lang, "Metrics", "統計").into(), fmt_ms(metrics)),
                    (tr(lang, "Other", "その他").into(), fmt_ms(other)),
                    (tr(lang, "Total", "合計").into(), fmt_ms(total)),
                ],
            );
        },
    );
}

fn draw_gpu_timing(ui: &mut egui::Ui, palette: UiPalette, lang: UiLanguage) {
    section(
        ui,
        palette,
        tr(lang, "GPU (last op)", "GPU（直近処理）"),
        |ui| {
            let Some(trace) = last_gpu_trace_snapshot() else {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "No GPU op observed this session.",
                        "この起動中のGPU実行記録はありません。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                return;
            };
            let opt_ms = |v: Option<f64>| {
                v.map(|x| format!("{x:.3} ms"))
                    .unwrap_or_else(|| "n/a".into())
            };
            let mb = |v: Option<u64>| {
                v.map(|x| format!("{} MB", x / (1024 * 1024)))
                    .unwrap_or_else(|| "n/a".into())
            };
            kv_table(
                ui,
                palette,
                &[
                    (
                        tr(lang, "CPU upload", "CPUアップロード").into(),
                        opt_ms(trace.cpu_upload_ms),
                    ),
                    (
                        tr(lang, "GPU timestamp", "GPUタイムスタンプ").into(),
                        opt_ms(trace.gpu_timestamp_ms),
                    ),
                    (
                        tr(lang, "CUDA event", "CUDAイベント").into(),
                        opt_ms(trace.real_cuda_gpu_ms),
                    ),
                    (
                        tr(lang, "Submit wait", "サブミット待ち").into(),
                        opt_ms(trace.cpu_submit_wait_ms),
                    ),
                    (
                        tr(lang, "CPU readback", "CPU読み戻し").into(),
                        opt_ms(trace.cpu_readback_ms),
                    ),
                    (
                        tr(lang, "VRAM before", "VRAM前").into(),
                        mb(trace.memory_current_before_bytes),
                    ),
                    (
                        tr(lang, "VRAM after", "VRAM後").into(),
                        mb(trace.memory_current_after_bytes),
                    ),
                ],
            );
        },
    );
}

fn draw_history(ui: &mut egui::Ui, palette: UiPalette, lang: UiLanguage, scx: &StatsView<'_>) {
    section(
        ui,
        palette,
        tr(lang, "Render time history", "レンダー時間の推移"),
        |ui| {
            if scx.perf_history.len() < 2 {
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Run a few renders to build history.",
                        "数回レンダーすると推移が表示されます。",
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_muted),
                );
                return;
            }
            let values: Vec<f32> = scx
                .perf_history
                .iter()
                .map(|sample| ms(sample.timings.total_ms))
                .collect();
            sparkline(ui, palette, &values, 56.0);
            ui.add_space(tokens::SPACE_XS);
            let last = values.last().copied().unwrap_or(0.0);
            let avg = values.iter().sum::<f32>() / values.len() as f32;
            let max = values.iter().cloned().fold(0.0_f32, f32::max);
            kv_table(
                ui,
                palette,
                &[
                    (tr(lang, "Samples", "件数").into(), values.len().to_string()),
                    (tr(lang, "Latest total", "直近合計").into(), fmt_ms(last)),
                    (tr(lang, "Average", "平均").into(), fmt_ms(avg)),
                    (tr(lang, "Slowest", "最遅").into(), fmt_ms(max)),
                ],
            );
            ui.add_space(tokens::SPACE_SM);
            ui.label(
                RichText::new(tr(lang, "Recent renders", "直近のレンダー"))
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_subtle),
            );
            for sample in scx.perf_history.iter().rev().take(6) {
                ui.label(
                    RichText::new(format!(
                        "{} · {}×{} · {} · {}s",
                        sample.label,
                        sample.width,
                        sample.height,
                        fmt_ms(ms(sample.timings.total_ms)),
                        sample.recorded_at.elapsed().as_secs()
                    ))
                    .size(tokens::TEXT_CAPTION)
                    .monospace()
                    .color(palette.text_muted),
                );
            }
        },
    );
}

fn draw_benchmark_placeholder(ui: &mut egui::Ui, palette: UiPalette, lang: UiLanguage) {
    section(
        ui,
        palette,
        tr(lang, "Benchmarks (planned)", "ベンチマーク（予定）"),
        |ui| {
            ui.label(
                RichText::new(tr(
                    lang,
                    "Reserved for repeatable benchmark runs. A separate task feeds this section.",
                    "再現可能なベンチマーク用の領域です。計測は別タスクで追加されます。",
                ))
                .size(tokens::TEXT_CAPTION)
                .color(palette.text_muted),
            );
            ui.add_space(tokens::SPACE_XS);
            for line in [
            tr(lang, "• Per-stage: decode / demosaic / proxy / upload / shader / readback / encode (ms + MP/s)", "• ステージ別: decode / demosaic / proxy / upload / shader / readback / encode（ms と MP/s）"),
            tr(lang, "• Backend comparison: CPU vs D3D12 vs CUDA (total + MP/s)", "• バックエンド比較: CPU vs D3D12 vs CUDA（合計と MP/s）"),
            tr(lang, "• Resolution curve: 540 / 720 / 1080 / 1440 / Original", "• 解像度別: 540 / 720 / 1080 / 1440 / Original"),
            tr(lang, "• Export: images/sec, mean + slowest, peak host & VRAM", "• 書き出し: images/sec、平均・最遅、ピークメモリ・VRAM"),
            tr(lang, "• Regression: representative values per build/date", "• 回帰追跡: ビルド/日付ごとの代表値"),
        ] {
            ui.label(
                RichText::new(line)
                    .size(tokens::TEXT_CAPTION)
                    .color(palette.text_subtle),
            );
        }
        },
    );
}

fn ms(duration: std::time::Duration) -> f32 {
    duration.as_secs_f32() * 1000.0
}

fn fmt_ms(value: f32) -> String {
    format!("{value:.2} ms")
}

fn tr(language: UiLanguage, en: &'static str, ja: &'static str) -> &'static str {
    match language {
        UiLanguage::English => en,
        UiLanguage::Japanese => ja,
    }
}
