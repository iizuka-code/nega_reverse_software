//! All behaviour on [`SilverTurnUi`] — action handlers, backend I/O, undo,
//! watch folder polling, and the `impl App` loop.
//!
//! Layout of this file:
//! 1. Inherent helpers (`tr`, `palette`, request-id generation, status handling).
//! 2. Undo snapshot plumbing.
//! 3. Open / navigate / watch-folder management.
//! 4. Render + auto-crop requests.
//! 5. Export queue.
//! 6. WB sampling.
//! 7. Backend polling + event handlers.
//! 8. `build_config` / `build_recipe` / preview specs.
//! 9. `impl App for SilverTurnUi` — the per-frame update loop.

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, TextureHandle, TextureOptions};
use eframe::{App, Frame};
use rfd::FileDialog;
use silverturn_app::{
    BackendCommand, BackendEvent, BackendProgressStage, DiagnosticBitDepth, DiagnosticInputMode,
    DiagnosticLevel, DiagnosticRect, ImageId, InversionDiagnosticsRequest,
};
use silverturn_core::render::{
    EditRecipe, ExportColorMetadata, ExportResolution, ExportSpec, PreviewSpec, PreviewTileRequest,
    RollProfile,
};
use silverturn_core::{
    last_gpu_trace_snapshot, list_available_gpus, preferred_d3d12_gpu_config_from_devices,
    run_cuda_smoke_test, run_gpu_smoke_test, CloneOperation, CloneStrokeId, ContrastAdjust,
    ConversionConfig, CudaAdapterIdentity, EditingConfig, ExposureAdjust, GpuApiBackend,
    GpuDeviceInfo, GpuDeviceType, GpuMode, GpuSelectionConfig, GpuSmokeTestResult, HealOperation,
    ImageBuffer, OperationId, RegionInversionMode, RenderPreset, RetouchTool, WhiteBalanceAdjust,
};

use super::state::{
    ActiveCloneStroke, ProcessedPreviewCacheEntry, ProcessedPreviewCacheIdentity, SilverTurnUi,
    DEFAULT_CLONE_BRUSH_FEATHER, DEFAULT_CLONE_BRUSH_OPACITY, DEFAULT_CLONE_BRUSH_RADIUS,
    DEFAULT_CLONE_BRUSH_SPACING_RATIO, EDIT_RENDER_DEBOUNCE, MAX_CLONE_STROKE_SPACING_RATIO,
    MAX_EDIT_PROXY_DIM, MAX_PERF_HISTORY, MAX_PREVIEW_DIM, MAX_THUMBNAIL_DIM,
    MIN_CLONE_STROKE_SPACING_RATIO, ORIGINAL_RAW_PROCESSED_PREVIEW_CACHE_MAX_BYTES,
    PROCESSED_PREVIEW_CACHE_NEIGHBOR_RADIUS, UI_REPAINT_INTERVAL, WATCH_POLL_INTERVAL,
};
use super::types::{
    export_request_id, option_if_nonzero, render_summary_from, AppLifecycleState, CropEditKind,
    CropEditState, EditRevision, EditingControls, ExportBusyState, ExportRequest, PerfSample,
    PreviewCacheKey, PreviewJobId, PreviewSize, ProxyResolution, QueuedExportJob, RenderBusyKind,
    RenderBusyState, RenderSummary, SaveFormat, SelectedRetouchTarget, ToastMessage, ToastTone,
    UiActionKind, UndoSnapshot,
};
use crate::ui::components::paint_background;
use crate::ui::debug_window::{draw_debug_window, DebugWindowContext};
use crate::ui::inspector::{
    self, draw_inspector, CloneStrokeSelectionView, CropEditView, InspectorContext,
    RetouchOperationMove,
};
use crate::ui::left_panel::{draw_left_panel, LeftPanelContext, WatchJobView};
use crate::ui::menu_bar::{draw_menu_bar, MenuContext};
use crate::ui::preferences::{draw_preferences_window, PreferencesContext};
use crate::ui::preview::{
    draw_canvas_toolbar, draw_filmstrip, draw_preview, CanvasToolbarContext, CanvasToolbarRequest,
    CloneBrushOverlaySpec, CloneHandleKind, CloneOperationOverlaySpec, CropOverlaySpec,
    FilmstripContext, PreviewInteraction, PreviewSpec as UiPreviewSpec, RegionGuideSpec,
};
use crate::ui::stats_window::{draw_stats_window, StatsWindowContext};
use crate::ui::status_bar::{draw_status_bar, StatusBarContext};
use crate::ui::theme::{
    apply_ui_scale, configure_fonts, configure_visuals, UiLanguage, UiPalette, UiTheme,
};
use crate::ui::toast::{draw_toasts, LiveCard, ToastTone as UiToastTone};
use crate::ui::tokens;
use crate::util::color::WB_SAMPLE_RADIUS;
use crate::util::files::{
    baked_folder_output_dir, build_output_file_name_with_style, ordered_paths_around_current,
    path_modified_key, scan_supported_files, scan_watch_folder_jobs, short_display_name,
    suggested_output_dir_for, supported_open_extensions, BatchNameStyle,
};
use crate::util::image::{color_image_from_buffer, preview_image};
use crate::util::preview_math::preview_zoom_factor_from_steps;

// =============================================================================
// 1. Helpers
// =============================================================================

impl SilverTurnUi {
    fn poll_startup_environment(&mut self, ctx: &egui::Context) {
        if let Some(rx) = self.startup_init_rx.take() {
            match rx.try_recv() {
                Ok(result) => {
                    self.apply_startup_environment(
                        result.preferred_d3d12_config,
                        result.gpu_devices,
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.startup_init_rx = Some(rx);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.startup_status = self
                        .tr(
                            "Startup environment probe failed; CPU-safe defaults are active.",
                            "起動時の環境確認に失敗しました。CPU安全設定で起動します。",
                        )
                        .to_string();
                    self.status = self.startup_status.clone();
                    let _ = self
                        .backend
                        .submit(BackendCommand::ConfigureGpu { config: None });
                    self.transition_lifecycle(
                        AppLifecycleState::StartupPreparing,
                        "startup probe disconnected; CPU defaults configured",
                    );
                }
            }
        }

        if !self.startup_ready
            && self.startup_init_rx.is_none()
            && self.startup_started_at.elapsed() >= self.startup_min_duration
        {
            self.finish_startup_after_splash();
        }

        if !self.startup_ready {
            ctx.request_repaint_after(UI_REPAINT_INTERVAL);
        }
    }

    fn apply_startup_environment(
        &mut self,
        preferred_d3d12_config: Option<GpuSelectionConfig>,
        gpu_devices: Vec<GpuDeviceInfo>,
    ) {
        self.startup_status = self
            .tr(
                "High-performance GPU selected; configuring workers...",
                "高性能GPUを選択し、作業者へ設定しています...",
            )
            .to_string();
        self.gpu_devices = gpu_devices;
        let production_config =
            if self.gpu_backend == GpuApiBackend::Cuda && self.gpu_backend_user_pinned {
                preferred_cuda_processing_config_from_devices(
                    &self.gpu_devices,
                    self.selected_cuda_identity.as_ref(),
                )
                .or(preferred_d3d12_config)
            } else {
                preferred_d3d12_config
            };
        self.experimental_d3d12_processing = production_config.is_some();
        self.gpu_backend = production_config
            .as_ref()
            .map(|config| config.processing_backend)
            .unwrap_or(GpuApiBackend::D3d12);
        if let Some(identity) = production_config
            .as_ref()
            .and_then(|config| config.selected_cuda_identity.clone())
        {
            self.selected_cuda_identity = Some(identity);
        }

        let selected = production_config
            .as_ref()
            .and_then(|config| config.gpu_index)
            .and_then(|index| self.gpu_devices.iter().find(|device| device.index == index))
            .cloned();
        if let Err(err) = self.backend.submit(BackendCommand::ConfigureGpu {
            config: production_config,
        }) {
            self.startup_status = err.clone();
            self.status = err;
            return;
        }

        self.startup_status = if let Some(device) = selected {
            format!(
                "{} {}{}",
                self.tr("Selected startup GPU:", "起動時GPUを自動選択しました:"),
                device.name,
                format_gpu_memory_suffix(&device)
            )
        } else {
            self.tr(
                "No production GPU was selected; CPU-safe fallback is active.",
                "production GPUを選択できませんでした。CPU安全フォールバックで起動します。",
            )
            .to_string()
        };
        self.status = self.startup_status.clone();
    }

    fn finish_startup_after_splash(&mut self) {
        self.startup_ready = true;
        self.transition_lifecycle(AppLifecycleState::ReadyNoSession, "startup complete");
        if let Some(path) = self.pending_launch_arg.take() {
            let result = if path.is_dir() {
                self.open_folder_path(path)
            } else {
                self.open_single_path(path)
            };
            if let Err(err) = result {
                self.status = err;
            }
        } else {
            self.import_existing_watch_files_on_launch();
        }
    }

    fn draw_startup_splash(&mut self, ctx: &egui::Context) {
        let palette = self.palette();
        paint_background(ctx, palette);
        let progress = (self.startup_started_at.elapsed().as_secs_f32()
            / self.startup_min_duration.as_secs_f32())
        .clamp(0.0, 1.0);
        let selected_hint = preferred_d3d12_gpu_config_from_devices(&self.gpu_devices)
            .and_then(|config| config.gpu_index)
            .and_then(|index| self.gpu_devices.iter().find(|device| device.index == index))
            .map(|device| format!("{}{}", device.name, format_gpu_memory_suffix(device)))
            .unwrap_or_else(|| {
                self.tr("Checking GPU memory budget...", "GPUメモリ予算を確認中...")
                    .to_string()
            });

        // Gentle fade-in for the whole splash.
        let appear =
            ctx.animate_value_with_time(egui::Id::new("splash_appear"), 1.0, tokens::MOTION_SLOW);
        let build_label = if cfg!(feature = "raw") {
            self.tr("RAW Remake · LibRaw enabled", "RAWリメイク版 · LibRaw有効")
        } else {
            self.tr("Raster build · RAW disabled", "通常版 · RAW無効")
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let avail = ui.available_height();
                ui.add_space((avail / tokens::PHI - 120.0).max(tokens::SPACE_XXL));
                ui.vertical_centered(|ui| {
                    // A restrained film-frame motif behind the wordmark.
                    let (frame_rect, _) =
                        ui.allocate_exact_size(egui::vec2(360.0, 96.0), egui::Sense::hover());
                    let painter = ui.painter();
                    painter.rect_stroke(
                        frame_rect,
                        tokens::radius(tokens::RADIUS_LG),
                        egui::Stroke::new(1.0, palette.border_strong.gamma_multiply(appear)),
                        egui::StrokeKind::Inside,
                    );
                    for i in 0..6 {
                        let x = frame_rect.left() + 24.0 + i as f32 * 62.0;
                        for y in [frame_rect.top() + 9.0, frame_rect.bottom() - 9.0] {
                            painter.rect_filled(
                                egui::Rect::from_center_size(
                                    egui::pos2(x, y),
                                    egui::vec2(12.0, 6.0),
                                ),
                                egui::CornerRadius::same(2),
                                palette.panel_hover.gamma_multiply(appear),
                            );
                        }
                    }
                    painter.text(
                        frame_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "silverturn",
                        egui::FontId::proportional(tokens::TEXT_DISPLAY),
                        palette.text.gamma_multiply(appear),
                    );

                    ui.add_space(tokens::SPACE_MD);
                    ui.label(
                        egui::RichText::new(build_label)
                            .size(tokens::TEXT_CAPTION)
                            .color(palette.text_subtle.gamma_multiply(appear)),
                    );
                    ui.add_space(tokens::SPACE_XL);
                    ui.label(
                        egui::RichText::new(self.tr(
                            "Preparing the GPU-first film workspace",
                            "GPU優先のフィルム処理環境を準備中",
                        ))
                        .size(tokens::TEXT_BODY)
                        .color(palette.text_muted.gamma_multiply(appear)),
                    );
                    ui.add_space(tokens::SPACE_LG);
                    ui.add_sized([380.0, 4.0], egui::ProgressBar::new(progress));
                    ui.add_space(tokens::SPACE_MD);
                    ui.label(
                        egui::RichText::new(&self.startup_status)
                            .size(tokens::TEXT_CAPTION)
                            .color(palette.text.gamma_multiply(appear)),
                    );
                    ui.add_space(tokens::SPACE_XS);
                    ui.label(
                        egui::RichText::new(selected_hint)
                            .size(tokens::TEXT_CAPTION)
                            .color(palette.text_subtle.gamma_multiply(appear)),
                    );
                });
            });
    }

    fn begin_shutdown(&mut self) {
        if matches!(self.lifecycle_state, AppLifecycleState::ShuttingDown) {
            return;
        }
        self.transition_lifecycle(AppLifecycleState::ShuttingDown, "window close requested");
        self.status = self
            .tr(
                "SilverTurn is shutting down safely...",
                "SilverTurnを安全に終了しています...",
            )
            .to_string();
        if let Some(render_busy) = self.render_busy.take() {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
        }
        if let Some(processed_id) = self.processed_content_id.take() {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: processed_id,
            });
        }
        if let Some(export_busy) = self.export_busy.as_ref() {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: export_busy.request_id,
            });
        }
        self.export_queue.clear();
        self.thumbnail_busy = false;
        self.pending_edit_render_deadline = None;
        let _ = self.backend.submit(BackendCommand::ClearRenderCaches);
        self.source_image = None;
        self.source_texture = None;
        self.processed_image = None;
        self.processed_texture = None;
        self.source_thumbnail_textures.clear();
        self.processed_thumbnail_textures.clear();
        self.clear_processed_preview_cache_entries();
    }

    fn shutdown_can_finish(&self) -> bool {
        true
    }

    fn finish_shutdown(&mut self) {
        self.backend.shutdown_detached();
        self.status = self
            .tr("Shutdown complete.", "終了処理が完了しました。")
            .to_string();
    }

    fn draw_shutdown_screen(&mut self, ctx: &egui::Context) {
        let palette = self.palette();
        paint_background(ctx, palette);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                ui.with_layout(
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        ui.label(
                            egui::RichText::new(self.tr("Shutting down", "終了中"))
                                .size(30.0)
                                .strong()
                                .color(palette.text),
                        );
                        ui.add_space(12.0);
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(self.tr(
                                "Stopping queues, releasing preview caches, and dropping GPU resources.",
                                "キュー停止、プレビューキャッシュ解放、GPUリソース解放を行っています。",
                            ))
                            .size(13.0)
                            .color(palette.text_muted),
                        );
                    },
                );
            });
    }

    pub(crate) fn tr<'a>(&self, en: &'a str, ja: &'a str) -> &'a str {
        match self.ui_language {
            UiLanguage::English => en,
            UiLanguage::Japanese => ja,
        }
    }

    pub(crate) fn palette(&self) -> UiPalette {
        self.ui_theme.palette()
    }

    pub(crate) fn next_request_id(&mut self) -> u64 {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        request_id
    }

    fn next_preview_job_id(&mut self) -> PreviewJobId {
        let job_id = PreviewJobId::new(self.next_preview_job_id);
        self.next_preview_job_id = self.next_preview_job_id.saturating_add(1);
        job_id
    }

    pub(crate) fn transition_lifecycle(&mut self, next: AppLifecycleState, reason: &str) {
        if self.lifecycle_state == next {
            return;
        }
        eprintln!(
            "silverturn::app_state from={} to={} reason=\"{}\"",
            self.lifecycle_state.label(),
            next.label(),
            reason
        );
        self.lifecycle_state = next;
    }

    pub(crate) fn can_perform(&self, action: UiActionKind) -> bool {
        self.lifecycle_state.allows(action)
    }

    fn require_action(&mut self, action: UiActionKind, label: &str) -> Result<(), String> {
        if self.can_perform(action) {
            return Ok(());
        }
        let message = format!(
            "{} {} ({})",
            self.tr(
                "That operation is blocked while SilverTurn is busy:",
                "SilverTurnが処理中のため、この操作はできません:"
            ),
            label,
            self.lifecycle_state.label()
        );
        eprintln!(
            "silverturn::app_state violation state={} action={:?} label=\"{}\"",
            self.lifecycle_state.label(),
            action,
            label
        );
        Err(message)
    }

    fn set_error_state(&mut self, message: String) {
        self.status = message;
        self.transition_lifecycle(AppLifecycleState::Error, "operation error");
    }

    fn remember_current_edit_controls(&mut self) {
        if let Some(path) = self.input_path.clone() {
            self.per_image_controls.insert(path, self.controls);
        }
    }

    fn load_edit_controls_for_path(&mut self, path: &Path) {
        self.controls = self
            .per_image_controls
            .get(path)
            .copied()
            .unwrap_or_default();
    }

    fn store_current_edit_controls(&mut self) {
        if let Some(path) = self.input_path.clone() {
            self.per_image_controls.insert(path, self.controls);
        }
    }

    pub(crate) fn set_ui_language(&mut self, ui_language: UiLanguage) {
        if self.ui_language == ui_language {
            return;
        }

        self.push_current_undo_snapshot();
        self.ui_language = ui_language;
        self.save_ui_state();
        self.status = self
            .tr(
                "UI language switched to English.",
                "UIの表示言語を日本語に切り替えました。",
            )
            .into();
    }

    pub(crate) fn set_ui_theme(&mut self, ctx: &egui::Context, ui_theme: UiTheme) {
        if self.ui_theme == ui_theme {
            return;
        }

        self.push_current_undo_snapshot();
        self.ui_theme = ui_theme;
        configure_visuals(ctx, self.ui_theme);
        self.save_ui_state();
        self.status = self
            .tr("Theme switched.", "表示テーマを切り替えました。")
            .into();
    }

    fn sanitize_film_base_wb_sample(sample_rgb: [f32; 3]) -> Option<[f32; 3]> {
        const MIN_SAMPLE: f32 = 1.0e-6;
        let mut sample = [0.0; 3];
        for channel in 0..3 {
            if !sample_rgb[channel].is_finite() {
                return None;
            }
            sample[channel] = sample_rgb[channel].max(MIN_SAMPLE);
        }
        Some(sample)
    }

    pub(crate) fn set_proxy_resolution(&mut self, proxy_resolution: ProxyResolution) {
        if self.proxy_resolution == proxy_resolution {
            return;
        }
        if let Err(err) = self.require_action(UiActionKind::Navigate, "change proxy resolution") {
            self.status = err;
            return;
        }

        let should_reprocess = self.show_processed_preview
            || self.processed_batch_active
            || self.inversion_enabled
            || self.region_inversion_enabled;
        self.push_current_undo_snapshot();
        if let Some(render_busy) = self.render_busy.take() {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
        }
        if let Some(request_id) = self.processed_content_id.take() {
            let _ = self.backend.submit(BackendCommand::Cancel { request_id });
        }
        self.proxy_resolution = proxy_resolution;
        self.save_ui_state();
        self.loaded_content_id = self.next_request_id();
        self.thumbnail_busy = false;
        self.source_thumbnail_textures.clear();
        self.processed_thumbnail_textures.clear();
        self.clear_processed_preview_cache_entries();
        self.queued_load_path = None;
        self.pending_edit_render_deadline = None;
        self.rerender_after_busy = false;
        self.auto_crop_after_busy = false;
        self.show_processed_preview = should_reprocess;
        let _ = self.backend.submit(BackendCommand::ClearRenderCaches);
        self.configure_backend_proxy_cache();
        self.dirty = true;
        if self.input_path.is_some() {
            let result = if should_reprocess {
                self.processed_batch_active = true;
                self.transition_lifecycle(
                    AppLifecycleState::ProcessingLoadedSet,
                    "proxy resolution changed for processed set",
                );
                self.status = self
                    .tr(
                        "Proxy resolution changed. Rebuilding every processed proxy...",
                        "プロキシ解像度を変更しました。全ての処理後プロキシを再生成しています...",
                    )
                    .into();
                self.request_render_current()
            } else {
                self.input_path
                    .clone()
                    .map(|path| self.request_load_path(path))
                    .unwrap_or(Ok(()))
            };
            if let Err(err) = result {
                self.status = err;
                return;
            }
            if !should_reprocess {
                self.queue_thumbnail_refresh_for_loaded_set();
            }
        } else {
            self.queue_thumbnail_refresh_for_loaded_set();
        }
        self.status = format!(
            "{} {}",
            self.tr("Proxy resolution set to", "プロキシ解像度を設定しました:"),
            self.proxy_resolution_label()
        );
    }

    pub(crate) fn set_output_format_enabled(&mut self, format: SaveFormat, enabled: bool) {
        let mut next = self.save_formats;
        next.set_enabled(format, enabled);
        if next == self.save_formats {
            return;
        }

        self.push_current_undo_snapshot();
        self.save_formats = next;
        self.save_ui_state();
        self.status = format!(
            "{} {}",
            self.tr("Output format set to", "出力形式を設定しました:"),
            self.save_formats.label()
        );
    }

    pub(crate) fn set_export_resolution(&mut self, export_resolution: ExportResolution) {
        if self.export_resolution == export_resolution {
            return;
        }
        if let Err(err) = self.require_action(UiActionKind::Export, "change export resolution") {
            self.status = err;
            return;
        }

        self.push_current_undo_snapshot();
        self.export_resolution = export_resolution;
        self.save_ui_state();
        self.status = format!(
            "{} {}",
            self.tr("Export resolution set to", "書き出し解像度を設定しました:"),
            self.export_resolution_label()
        );
    }

    pub(crate) fn proxy_resolution_label(&self) -> String {
        match self.proxy_resolution {
            ProxyResolution::Auto => format!("Auto ({}p)", self.active_proxy_max_dim()),
            ProxyResolution::OriginalRaw => self
                .tr("No proxy (original RAW)", "作成しない(元RAW)")
                .to_string(),
            other => other.label().to_string(),
        }
    }

    pub(crate) fn export_resolution_label(&self) -> String {
        match self.export_resolution {
            ExportResolution::Low => self.tr("Low", "低").to_string(),
            ExportResolution::Medium => self.tr("Medium", "中").to_string(),
            ExportResolution::High => self.tr("High", "高").to_string(),
            ExportResolution::Original => self.tr("Highest", "最高").to_string(),
            ExportResolution::Custom { width, height } => format!("{}x{}", width, height),
        }
    }

    fn should_auto_refresh_processed(&self) -> bool {
        self.auto_refresh || self.processed_batch_active
    }

    pub(crate) fn current_file_label(&self) -> String {
        let label = self
            .input_path
            .as_ref()
            .map(|path| short_display_name(path))
            .unwrap_or_else(|| self.tr("No file loaded", "未読込").to_string());

        if self.loaded_files.len() > 1 {
            format!(
                "{}  ({}/{})",
                label,
                self.current_index + 1,
                self.loaded_files.len()
            )
        } else {
            label
        }
    }

    pub(crate) fn activity_label(&self) -> String {
        let mut notes = Vec::new();

        if let Some(render_busy) = &self.render_busy {
            notes.push(format!(
                "{} {}",
                self.tr("High load:", "高負荷:"),
                render_busy.label
            ));
        }
        if self.thumbnail_busy {
            notes.push(self.tr("Warming proxies", "プロキシ生成中").to_string());
        }
        if let Some(export_busy) = &self.export_busy {
            notes.push(format!(
                "{} {}",
                self.tr("High load:", "高負荷:"),
                export_busy.label
            ));
        }
        if self.gpu_self_test_running {
            notes.push(self.tr("GPU self-test", "GPUセルフテスト中").to_string());
        }
        if !self.export_queue.is_empty() {
            notes.push(format!(
                "{} {} {}",
                self.tr("Queued exports:", "待機中の書き出し:"),
                self.export_queue.len(),
                self.tr("job(s)", "件")
            ));
        }

        if notes.is_empty() {
            self.tr("Ready", "準備完了").into()
        } else {
            notes.join(" | ")
        }
    }

    pub(crate) fn activity_warning(&self) -> bool {
        self.render_busy.is_some() || self.export_busy.is_some() || self.gpu_self_test_running
    }

    pub(crate) fn busy(&self) -> bool {
        self.render_busy.is_some()
            || self.thumbnail_busy
            || self.export_busy.is_some()
            || self.gpu_self_test_running
    }

    pub(crate) fn request_continuation_repaint(&self, ctx: &egui::Context) {
        if let Some(delay) = continuation_repaint_delay(
            self.busy(),
            self.pending_edit_render_deadline,
            Instant::now(),
        ) {
            ctx.request_repaint_after(delay);
        }
        if self.watch_enabled {
            ctx.request_repaint_after(WATCH_POLL_INTERVAL);
        }
    }

    fn loaded_set_processing_modal_active(&self) -> bool {
        matches!(
            self.lifecycle_state,
            AppLifecycleState::ProcessingLoadedSet | AppLifecycleState::ApplyingCurrentEditToAll
        )
    }

    fn loaded_set_processing_progress(&self) -> (usize, usize, String) {
        let total = self.loaded_files.len().max(1);
        let completed = self.processed_preview_cache_match_count().min(total);
        let current = self
            .render_busy
            .as_ref()
            .map(|busy| busy.label.clone())
            .or_else(|| {
                self.input_path.as_ref().map(|path| {
                    format!(
                        "{} {}",
                        self.tr("Processing", "処理中"),
                        short_display_name(path)
                    )
                })
            })
            .unwrap_or_else(|| {
                self.tr("Processing loaded set", "読み込み済み画像を処理中")
                    .into()
            });
        (completed, total, current)
    }

    fn cancel_loaded_set_processing(&mut self) {
        if let Some(render_busy) = self.render_busy.take() {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
        }
        if let Some(request_id) = self.processed_content_id.take() {
            let _ = self.backend.submit(BackendCommand::Cancel { request_id });
        }
        self.thumbnail_busy = false;
        self.queued_load_path = None;
        self.rerender_after_busy = false;
        self.auto_crop_after_busy = false;
        self.pending_edit_render_deadline = None;
        self.processed_batch_active =
            self.processed_texture.is_some() || !self.processed_preview_cache.is_empty();
        let next_state = if self.processed_batch_active {
            AppLifecycleState::ProcessedReady
        } else if self.input_path.is_some() {
            AppLifecycleState::SourceReady
        } else {
            AppLifecycleState::ReadyNoSession
        };
        self.transition_lifecycle(next_state, "loaded-set processing cancelled");
        self.status = self
            .tr(
                "Inversion batch was cancelled.",
                "反転バッチ処理をキャンセルしました。",
            )
            .into();
    }

    fn schedule_current_edit_render(&mut self, ctx: &egui::Context) {
        self.pending_edit_render_deadline = Some(Instant::now() + EDIT_RENDER_DEBOUNCE);
        ctx.request_repaint_after(EDIT_RENDER_DEBOUNCE);
        self.status = self
            .tr(
                "Preview update queued with the latest edit.",
                "最新の編集内容でプレビュー更新を待機しています。",
            )
            .into();
    }

    fn dispatch_due_edit_render(&mut self, ctx: &egui::Context) {
        let Some(deadline) = self.pending_edit_render_deadline else {
            return;
        };
        let now = Instant::now();
        if now < deadline {
            ctx.request_repaint_after(deadline.saturating_duration_since(now));
            return;
        }
        if self.render_busy.is_some() {
            ctx.request_repaint_after(UI_REPAINT_INTERVAL);
            return;
        }
        if !self.can_perform(UiActionKind::EditCurrent) {
            self.pending_edit_render_deadline = None;
            return;
        }
        self.pending_edit_render_deadline = None;
        if let Err(err) = self.request_render_current() {
            self.status = err;
        }
    }

    pub(crate) fn gpu_summary_label(&self) -> String {
        format_gpu_summary(&self.gpu_devices)
    }

    pub(crate) fn gpu_self_test_label(&self) -> String {
        if self.gpu_self_test_running {
            return self
                .tr("D3D12 self-test is running.", "D3D12セルフテスト実行中。")
                .to_string();
        }

        let Some(result) = &self.gpu_self_test_result else {
            return self
                .tr(
                    "D3D12 self-test has not run in this session.",
                    "この起動中はまだD3D12セルフテスト未実行です。",
                )
                .to_string();
        };

        format_gpu_self_test_result(result)
    }

    pub(crate) fn gpu_trace_label(&self) -> String {
        let Some(trace) = last_gpu_trace_snapshot() else {
            return self
                .tr(
                    "No D3D12 device has been observed in this session.",
                    "この起動中はまだD3D12 deviceの実行記録がありません。",
                )
                .to_string();
        };

        let selected = trace
            .selected_adapter
            .as_ref()
            .map(|adapter| {
                format!(
                    "{} · luid {} · vendor 0x{:04X} · device 0x{:04X} · VRAM {} MB",
                    adapter.name,
                    adapter.luid_label(),
                    adapter.vendor_id,
                    adapter.device_id,
                    adapter.dedicated_video_memory_bytes / (1024 * 1024)
                )
            })
            .unwrap_or_else(|| "none".to_string());
        let actual = trace
            .actual_adapter
            .as_ref()
            .map(|adapter| {
                format!(
                    "{} · luid {} · vendor 0x{:04X} · device 0x{:04X} · VRAM {} MB",
                    adapter.name,
                    adapter.luid_label(),
                    adapter.vendor_id,
                    adapter.device_id,
                    adapter.dedicated_video_memory_bytes / (1024 * 1024)
                )
            })
            .unwrap_or_else(|| "none".to_string());
        let selected_cuda = trace
            .selected_cuda_adapter
            .as_ref()
            .map(|adapter| adapter.stable_label())
            .unwrap_or_else(|| "none".to_string());
        let actual_cuda = trace
            .actual_cuda_adapter
            .as_ref()
            .map(|adapter| adapter.stable_label())
            .unwrap_or_else(|| "none".to_string());
        let gpu_ms = trace
            .gpu_timestamp_ms
            .map(|ms| format!("{ms:.3} ms"))
            .unwrap_or_else(|| "n/a".to_string());
        let cuda_ms = trace
            .real_cuda_gpu_ms
            .map(|ms| format!("{ms:.3} ms"))
            .unwrap_or_else(|| "n/a".to_string());
        let upload_ms = trace
            .cpu_upload_ms
            .map(|ms| format!("{ms:.3} ms"))
            .unwrap_or_else(|| "n/a".to_string());
        let readback_ms = trace
            .cpu_readback_ms
            .map(|ms| format!("{ms:.3} ms"))
            .unwrap_or_else(|| "n/a".to_string());
        let fallback = trace
            .fallback_reason
            .as_deref()
            .unwrap_or(if trace.fallback_entered {
                "unknown"
            } else {
                "false"
            });
        let memory_before = match (
            trace.memory_budget_before_bytes,
            trace.memory_current_before_bytes,
            trace.memory_available_before_bytes,
        ) {
            (Some(budget), Some(current), Some(available)) => format!(
                "{} / {} / {} MB",
                current / (1024 * 1024),
                budget / (1024 * 1024),
                available / (1024 * 1024)
            ),
            _ => "n/a".to_string(),
        };
        let memory_after = match (
            trace.memory_budget_after_bytes,
            trace.memory_current_after_bytes,
            trace.memory_available_after_bytes,
        ) {
            (Some(budget), Some(current), Some(available)) => format!(
                "{} / {} / {} MB",
                current / (1024 * 1024),
                budget / (1024 * 1024),
                available / (1024 * 1024)
            ),
            _ => "n/a".to_string(),
        };
        let cuda_memory = match (
            trace.cuda_memory_free_before_bytes,
            trace.cuda_memory_total_before_bytes,
            trace.cuda_memory_free_after_bytes,
            trace.cuda_memory_total_after_bytes,
        ) {
            (Some(free_before), Some(total_before), Some(free_after), Some(total_after)) => {
                format!(
                    "before free/total={} / {} MB, after free/total={} / {} MB",
                    free_before / (1024 * 1024),
                    total_before / (1024 * 1024),
                    free_after / (1024 * 1024),
                    total_after / (1024 * 1024)
                )
            }
            _ => "n/a".to_string(),
        };
        let mismatch = trace
            .selected_adapter
            .as_ref()
            .zip(trace.actual_adapter.as_ref())
            .is_some_and(|(selected, actual)| !selected.matches_runtime_luid(actual));
        let adapter_warning = if mismatch {
            "\nWARNING: selected/actual D3D12 LUID mismatch"
        } else if trace
            .actual_adapter
            .as_ref()
            .is_some_and(|adapter| !adapter.name.to_ascii_lowercase().contains("nvidia"))
        {
            "\nWARNING: actual adapter is not NVIDIA"
        } else {
            ""
        };

        format!(
            "function: {}\nshader: {}\nrequested/backend: {} / processing={} export={} display={}\nmode/flags: {} display={} processing={} export={} gpu_index={:?} force={}\nselected D3D12: {}\nactual D3D12: {}\nselected CUDA: {}\nactual CUDA: {}\ngpu timestamp: {}\nCUDA event: {}\nupload/submit/readback: {} / {} / {}\nVRAM current/budget/free before: {}\nVRAM current/budget/free after: {}\nCUDA memory: {}\nfallback: {}{}",
            trace.function_name,
            trace.shader_name,
            empty_as_na(&trace.requested_backend),
            empty_as_na(&trace.processing_backend),
            empty_as_na(&trace.export_backend),
            empty_as_na(&trace.display_backend),
            empty_as_na(&trace.gpu_mode),
            trace.use_gpu_display,
            trace.use_gpu_processing,
            trace.use_gpu_export,
            trace.gpu_index,
            trace.force_gpu_name.as_deref().unwrap_or("none"),
            selected,
            actual,
            selected_cuda,
            actual_cuda,
            gpu_ms,
            cuda_ms,
            upload_ms,
            trace
                .cpu_submit_wait_ms
                .map(|ms| format!("{ms:.3} ms"))
                .unwrap_or_else(|| "n/a".to_string()),
            readback_ms,
            memory_before,
            memory_after,
            cuda_memory,
            fallback,
            adapter_warning
        )
    }

    pub(crate) fn gpu_trace_warning(&self) -> bool {
        last_gpu_trace_snapshot().is_some_and(|trace| {
            trace.fallback_entered
                || trace
                    .selected_adapter
                    .as_ref()
                    .zip(trace.actual_adapter.as_ref())
                    .is_some_and(|(selected, actual)| !selected.matches_runtime_luid(actual))
                || trace
                    .selected_cuda_adapter
                    .as_ref()
                    .zip(trace.actual_cuda_adapter.as_ref())
                    .is_some_and(|(selected, actual)| !selected.matches_runtime_identity(actual))
                || trace.actual_adapter.as_ref().is_some_and(|adapter| {
                    let name = adapter.name.to_ascii_lowercase();
                    !name.contains("nvidia") && !name.contains("rtx 3070")
                })
        })
    }

    pub(crate) fn refresh_gpu_devices(&mut self) {
        self.gpu_devices = list_available_gpus();
        self.status = format!(
            "{} {}",
            self.tr("GPU list refreshed:", "GPU一覧を更新しました:"),
            self.gpu_summary_label()
        );
    }

    pub(crate) fn request_gpu_self_test(&mut self) {
        if self.gpu_self_test_running {
            return;
        }

        let (tx, rx) = mpsc::channel();
        self.gpu_self_test_rx = Some(rx);
        self.gpu_self_test_running = true;
        self.gpu_self_test_result = None;
        let backend = self.gpu_backend;
        let config = self.gpu_self_test_config_for_selected_backend();
        self.status = match backend {
            GpuApiBackend::Cuda => self.tr(
                "Running CUDA self-test in the background.",
                "CUDAセルフテストをバックグラウンドで実行中です。",
            ),
            _ => self.tr(
                "Running D3D12 self-test in the background.",
                "D3D12セルフテストをバックグラウンドで実行中です。",
            ),
        }
        .to_string();

        thread::spawn(move || {
            let result = match backend {
                GpuApiBackend::Cuda => run_cuda_smoke_test(&config),
                _ => run_gpu_smoke_test(&config),
            };
            let _ = tx.send(result);
        });
    }

    pub(crate) fn set_experimental_d3d12_processing(&mut self, enabled: bool) {
        self.experimental_d3d12_processing = enabled;
        self.invalidate_processed_preview_cache();
        let config = enabled.then(|| self.gpu_config_for_selected_backend());
        if let Err(err) = self.backend.submit(BackendCommand::ConfigureGpu { config }) {
            self.status = err;
            return;
        }
        self.status = if enabled {
            match self.gpu_backend {
                GpuApiBackend::Cuda => self
                    .tr(
                        "CUDA processing enabled for connected RAW Bayer proxy, region-density inversion, neutral-density inversion, and display/output sRGB paths. Decode, statistics, UI texture upload, and encoding remain CPU-side.",
                        "接続済みのRAW Bayer proxy、領域指定反転、neutral-density反転、表示/書き出しsRGBでCUDA処理を有効にしました。decode、統計、UIテクスチャ転送、保存はCPU側に残ります。",
                    )
                    .to_string(),
                _ => self
                    .tr(
                        "D3D12 processing enabled for inversion preview/export.",
                        "D3D12処理を反転プレビュー/書き出しで有効にしました。",
                    )
                    .to_string(),
            }
        } else {
            self.tr(
                "GPU processing disabled. CPU reference path is active.",
                "GPU処理を無効にしました。CPU基準経路を使います。",
            )
            .to_string()
        };
        self.enqueue_toast(self.status.clone(), ToastTone::Info, Duration::from_secs(5));
    }

    pub(crate) fn set_gpu_backend(&mut self, backend: GpuApiBackend) {
        if !matches!(backend, GpuApiBackend::D3d12 | GpuApiBackend::Cuda) {
            return;
        }
        if self.gpu_backend == backend {
            return;
        }
        self.gpu_backend = backend;
        self.gpu_self_test_result = None;
        self.invalidate_processed_preview_cache();
        if self.experimental_d3d12_processing {
            let config = Some(self.gpu_config_for_selected_backend());
            if let Some(identity) = config
                .as_ref()
                .and_then(|config| config.selected_cuda_identity.clone())
            {
                self.selected_cuda_identity = Some(identity);
            }
            if let Err(err) = self.backend.submit(BackendCommand::ConfigureGpu { config }) {
                self.status = err;
                return;
            }
        }
        self.gpu_backend_user_pinned = true;
        self.save_ui_state();
        self.status = match backend {
            GpuApiBackend::Cuda => self.tr(
                "GPU backend set to CUDA processing. Region-density inversion, neutral-density inversion, RAW Bayer proxy, and display/output sRGB use CUDA where supported.",
                "GPU backendをCUDA処理に切り替えました。領域指定反転、neutral-density反転、RAW Bayer proxy、表示/書き出しsRGBは対応範囲でCUDAを使います。",
            ),
            _ => self.tr(
                "GPU backend set to D3D12 production.",
                "GPU backendをD3D12 productionに切り替えました。",
            ),
        }
        .to_string();
        self.enqueue_toast(self.status.clone(), ToastTone::Info, Duration::from_secs(5));
    }

    fn gpu_config_for_selected_backend(&self) -> GpuSelectionConfig {
        match self.gpu_backend {
            GpuApiBackend::Cuda => preferred_cuda_processing_config_from_devices(
                &self.gpu_devices,
                self.selected_cuda_identity.as_ref(),
            )
            .unwrap_or_else(|| self.d3d12_gpu_config()),
            _ => self.d3d12_gpu_config(),
        }
    }

    fn gpu_self_test_config_for_selected_backend(&self) -> GpuSelectionConfig {
        match self.gpu_backend {
            GpuApiBackend::Cuda => preferred_gpu_config_from_devices_with_cuda_identity(
                &self.gpu_devices,
                GpuApiBackend::Cuda,
                self.selected_cuda_identity.as_ref(),
            )
            .unwrap_or_else(|| GpuSelectionConfig {
                gpu_mode: GpuMode::Custom,
                processing_backend: GpuApiBackend::Cuda,
                export_backend: GpuApiBackend::Cuda,
                display_backend: GpuApiBackend::Cuda,
                ..GpuSelectionConfig::default()
            }),
            _ => self.d3d12_gpu_config(),
        }
    }

    fn d3d12_gpu_config(&self) -> GpuSelectionConfig {
        preferred_d3d12_gpu_config_from_devices(&self.gpu_devices).unwrap_or_else(|| {
            GpuSelectionConfig {
                gpu_mode: GpuMode::Custom,
                processing_backend: GpuApiBackend::D3d12,
                export_backend: GpuApiBackend::D3d12,
                display_backend: GpuApiBackend::D3d12,
                ..GpuSelectionConfig::default()
            }
        })
    }

    pub(crate) fn poll_gpu_self_test(&mut self) {
        let Some(rx) = self.gpu_self_test_rx.take() else {
            return;
        };

        match rx.try_recv() {
            Ok(result) => {
                let passed = result.passed;
                let summary = format_gpu_self_test_result(&result);
                self.gpu_self_test_result = Some(result);
                self.gpu_self_test_running = false;
                self.status = summary.clone();
                self.enqueue_toast(
                    summary,
                    if passed {
                        ToastTone::Success
                    } else {
                        ToastTone::Error
                    },
                    Duration::from_secs(5),
                );
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.gpu_self_test_rx = Some(rx);
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.gpu_self_test_running = false;
                self.status = self
                    .tr(
                        "D3D12 self-test worker stopped before returning a result.",
                        "D3D12セルフテストのワーカーが結果を返す前に停止しました。",
                    )
                    .to_string();
            }
        }
    }

    pub(crate) fn active_proxy_max_dim(&self) -> u32 {
        self.proxy_resolution.max_dim(self.loaded_files.len())
    }

    fn proxy_cache_limit_for_loaded_set(&self) -> usize {
        if self.proxy_resolution == ProxyResolution::OriginalRaw {
            return 2;
        }
        self.loaded_files.len().max(8).min(1024)
    }

    fn configure_backend_proxy_cache(&self) {
        let _ = self.backend.submit(BackendCommand::ConfigureProxyCache {
            max_entries: self.proxy_cache_limit_for_loaded_set(),
        });
    }

    fn infer_status_tone(&self, message: &str) -> ToastTone {
        let lowered = message.to_ascii_lowercase();
        if lowered.contains("failed")
            || lowered.contains("error")
            || lowered.contains("unsupported")
            || message.contains("できません")
            || message.contains("失敗")
            || message.contains("エラー")
        {
            ToastTone::Error
        } else if lowered.contains("cancel")
            || message.contains("待機")
            || message.contains("解析中")
            || message.contains("書き出し中")
            || message.contains("準備中")
        {
            ToastTone::Warning
        } else if lowered.contains("ready")
            || lowered.contains("exported")
            || message.contains("完了")
            || message.contains("書き出しました")
            || message.contains("適用")
        {
            ToastTone::Success
        } else {
            ToastTone::Info
        }
    }

    fn enqueue_toast(&mut self, text: impl Into<String>, tone: ToastTone, ttl: Duration) {
        let text = text.into();
        if text.is_empty() {
            return;
        }
        if self
            .toasts
            .back()
            .map(|toast| toast.text == text && toast.tone == tone)
            .unwrap_or(false)
        {
            return;
        }
        self.next_toast_id += 1;
        self.toasts.push_back(ToastMessage {
            text,
            tone,
            created_at: Instant::now(),
            ttl,
        });
        while self.toasts.len() > 6 {
            self.toasts.pop_front();
        }
    }

    pub(crate) fn sync_status_feedback(&mut self) {
        self.toasts
            .retain(|toast| toast.created_at.elapsed() < toast.ttl);

        if self.status.is_empty() || self.status == self.last_status_snapshot {
            return;
        }

        self.last_status_snapshot = self.status.clone();
        if self
            .status_history
            .front()
            .map(|entry| entry != &self.status)
            .unwrap_or(true)
        {
            self.status_history.push_front(self.status.clone());
            while self.status_history.len() > 18 {
                self.status_history.pop_back();
            }
        }

        let tone = self.infer_status_tone(&self.status);
        let busy_active = self.busy();
        if !busy_active || tone == ToastTone::Error {
            self.enqueue_toast(self.status.clone(), tone, Duration::from_secs(5));
        }
    }

    /// Record a finished render's stage timings into the developer Statistics
    /// ring buffer. Display-only history; the timings come from the backend.
    pub(crate) fn record_perf_sample(
        &mut self,
        summary: &RenderSummary,
        width: u32,
        height: u32,
        label: String,
    ) {
        self.perf_history.push_back(PerfSample {
            label,
            width,
            height,
            timings: summary.timings,
            recorded_at: Instant::now(),
        });
        while self.perf_history.len() > MAX_PERF_HISTORY {
            self.perf_history.pop_front();
        }
    }

    /// Apply a render look preset to the current image's density settings.
    pub(crate) fn apply_render_preset(&mut self, ctx: &egui::Context, preset: RenderPreset) {
        if self.controls.region_density.render_preset == preset {
            return;
        }
        self.push_current_undo_snapshot();
        let settings = preset.settings();
        let density = &mut self.controls.region_density;
        density.render_preset = preset;
        density.render_contrast = settings.render_contrast;
        density.render_saturation = settings.render_saturation;
        density.tone_curve_mode = settings.tone_curve_mode;
        density.gamut_mode = settings.gamut_mode;
        density.output_transfer = settings.output_transfer;
        self.store_current_edit_controls();
        self.dirty = true;
        self.status = format!(
            "{} {}",
            self.tr("Render preset:", "描画プリセット:"),
            preset.label()
        );
        if self.should_auto_refresh_processed() {
            self.invalidate_current_processed_preview_cache();
            self.schedule_current_edit_render(ctx);
        }
    }

    /// Restore the History panel to a given undo-stack index (drops entries
    /// above it). Reuses the standard undo-snapshot restore path.
    pub(crate) fn restore_history_to(
        &mut self,
        ctx: &egui::Context,
        index: usize,
    ) -> Result<(), String> {
        if index >= self.undo_stack.len() {
            return Ok(());
        }
        self.undo_stack.truncate(index + 1);
        let Some(snapshot) = self.undo_stack.pop() else {
            return Ok(());
        };
        self.redo_stack.clear();
        self.restore_undo_snapshot(ctx, snapshot)
    }

    /// Reconfigure fonts + UI scale from the current font config and persist.
    pub(crate) fn apply_font_config(&mut self, ctx: &egui::Context) {
        configure_fonts(ctx, &self.font_config);
        apply_ui_scale(ctx, self.font_config.clamped_scale());
        self.save_ui_state();
    }
}

// =============================================================================
// 2. Undo snapshots
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn capture_undo_snapshot(&self) -> UndoSnapshot {
        UndoSnapshot {
            input_path: self.input_path.clone(),
            loaded_files: self.loaded_files.clone(),
            current_index: self.current_index,
            source_root: self.source_root.clone(),
            current_watch_job: self.current_watch_job.clone(),
            watch_folder: self.watch_folder.clone(),
            watch_enabled: self.watch_enabled,
            controls: self.controls,
            per_image_controls: undo_per_image_controls_snapshot(
                self.input_path.as_deref(),
                self.controls,
                &self.per_image_controls,
            ),
            per_image_clone_operations: self.per_image_clone_operations.clone(),
            per_image_heal_operations: self.per_image_heal_operations.clone(),
            per_image_edit_revisions: self.per_image_edit_revisions.clone(),
            retouch_tool: self.retouch_tool,
            shared_crop_rect: self.shared_crop_rect,
            image_region_rect: self.image_region_rect,
            unexposed_region_rect: self.unexposed_region_rect,
            film_base_rgb_sample: self.film_base_rgb_sample,
            thumbnail_scroll_x: self.thumbnail_scroll_x,
            preview_zoom_steps: self.preview_zoom_steps,
            preview_zoom_target_steps: self.preview_zoom_target_steps,
            preview_pan: [self.preview_pan.x, self.preview_pan.y],
            preview_pan_target: [self.preview_pan_target.x, self.preview_pan_target.y],
            auto_refresh: self.auto_refresh,
            export_display_gamma: self.export_display_gamma,
            export_resolution: self.export_resolution,
            save_formats: self.save_formats,
            proxy_resolution: self.proxy_resolution,
            output_dir: self.output_dir.clone(),
            wb_picker_active: self.wb_picker_active,
            film_base_picker_active: self.film_base_picker_active,
            inversion_enabled: self.inversion_enabled,
            region_inversion_enabled: self.region_inversion_enabled,
            processed_batch_active: self.processed_batch_active,
            ui_language: self.ui_language,
            ui_theme: self.ui_theme,
        }
    }

    pub(crate) fn push_undo_snapshot(&mut self, snapshot: UndoSnapshot) {
        if self.restoring_undo {
            return;
        }
        if self.undo_stack.last() == Some(&snapshot) {
            return;
        }
        self.undo_stack.push(snapshot);
        self.redo_stack.clear();
        self.trim_undo_stack();
    }

    fn push_undo_snapshot_without_clearing_redo(&mut self, snapshot: UndoSnapshot) {
        if self.undo_stack.last() == Some(&snapshot) {
            return;
        }
        self.undo_stack.push(snapshot);
        self.trim_undo_stack();
    }

    fn trim_undo_stack(&mut self) {
        const MAX_UNDO_STEPS: usize = 96;
        if self.undo_stack.len() > MAX_UNDO_STEPS {
            let overflow = self.undo_stack.len() - MAX_UNDO_STEPS;
            self.undo_stack.drain(0..overflow);
        }
    }

    pub(crate) fn push_current_undo_snapshot(&mut self) {
        let snapshot = self.capture_undo_snapshot();
        self.push_undo_snapshot(snapshot);
    }

    pub(crate) fn restore_undo_snapshot(
        &mut self,
        ctx: &egui::Context,
        snapshot: UndoSnapshot,
    ) -> Result<(), String> {
        self.restoring_undo = true;

        if let Some(render_busy) = &self.render_busy {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
        }

        self.crop_edit = None;
        self.pending_controls_undo = None;
        self.pending_clone_operation_undo = None;
        self.clone_operation_edit_active = false;
        self.active_clone_stroke = None;
        self.pending_edit_render_deadline = None;
        self.watch_folder = snapshot.watch_folder.clone();
        self.watch_enabled = snapshot.watch_enabled && snapshot.watch_folder.is_some();
        self.ui_language = snapshot.ui_language;
        self.ui_theme = snapshot.ui_theme;
        configure_visuals(ctx, self.ui_theme);
        self.save_ui_state();

        self.loaded_content_id = self.next_request_id();
        self.processed_content_id = None;
        self.thumbnail_busy = false;
        self.processed_thumbnail_textures.clear();
        self.clear_processed_preview_cache_entries();
        self.loaded_files = snapshot.loaded_files;
        let (restored_input_path, restored_current_index) = reconcile_undo_loaded_selection(
            &self.loaded_files,
            snapshot.input_path.clone(),
            snapshot.current_index,
        );
        self.current_index = restored_current_index;
        self.rebuild_image_store_from_loaded_files();
        self.source_root = snapshot.source_root;
        self.current_watch_job = snapshot.current_watch_job;
        self.input_path = restored_input_path;
        self.per_image_controls = snapshot.per_image_controls;
        self.per_image_controls
            .retain(|path, _| self.loaded_files.iter().any(|loaded| loaded == path));
        self.per_image_clone_operations = snapshot.per_image_clone_operations;
        let loaded_image_ids = self.loaded_image_ids();
        self.per_image_clone_operations
            .retain(|image_id, _| loaded_image_ids.iter().any(|loaded| loaded == image_id));
        self.per_image_heal_operations = snapshot.per_image_heal_operations;
        self.per_image_heal_operations
            .retain(|image_id, _| loaded_image_ids.iter().any(|loaded| loaded == image_id));
        self.per_image_edit_revisions = snapshot.per_image_edit_revisions;
        self.per_image_edit_revisions
            .retain(|image_id, _| loaded_image_ids.iter().any(|loaded| loaded == image_id));
        if let Some(image_id) = self.current_image_id() {
            self.bump_edit_revision_for_image(image_id);
        }
        self.retouch_tool = snapshot.retouch_tool;
        self.sync_next_clone_ids_from_operations();
        self.controls = self
            .input_path
            .as_ref()
            .and_then(|path| self.per_image_controls.get(path).copied())
            .unwrap_or(snapshot.controls);
        if let Some(path) = self.input_path.clone() {
            self.per_image_controls.insert(path, self.controls);
        }
        self.shared_crop_rect = snapshot.shared_crop_rect;
        self.image_region_rect = snapshot.image_region_rect;
        self.unexposed_region_rect = snapshot.unexposed_region_rect;
        self.film_base_rgb_sample = snapshot.film_base_rgb_sample;
        self.thumbnail_scroll_x = snapshot.thumbnail_scroll_x;
        self.preview_zoom_steps = snapshot.preview_zoom_steps;
        self.preview_zoom_target_steps = snapshot.preview_zoom_target_steps;
        self.preview_pan = egui::vec2(snapshot.preview_pan[0], snapshot.preview_pan[1]);
        self.preview_pan_target = egui::vec2(
            snapshot.preview_pan_target[0],
            snapshot.preview_pan_target[1],
        );
        self.auto_refresh = snapshot.auto_refresh;
        self.export_display_gamma = snapshot.export_display_gamma;
        self.export_resolution = snapshot.export_resolution;
        self.save_formats = snapshot.save_formats;
        self.proxy_resolution = snapshot.proxy_resolution;
        self.output_dir = snapshot.output_dir;
        self.wb_picker_active = snapshot.wb_picker_active;
        self.film_base_picker_active = snapshot.film_base_picker_active;
        self.clone_brush_active = false;
        self.clone_source_point = None;
        self.selected_retouch_target = None;
        self.selected_clone_operation_id = None;
        self.inversion_enabled = snapshot.inversion_enabled;
        self.region_inversion_enabled = snapshot.region_inversion_enabled;
        self.processed_batch_active = snapshot.processed_batch_active;
        self.last_watch_poll = Instant::now();
        self.refresh_watch_snapshot();

        self.source_image = None;
        self.source_texture = None;
        self.processed_image = None;
        self.processed_texture = None;
        self.source_thumbnail_textures
            .retain(|path, _| self.loaded_files.iter().any(|loaded| loaded == path));
        self.processed_thumbnail_textures.clear();
        // Undo restores edit state only. Processed surfaces are intentionally
        // discarded, and the source preview is reloaded as the visible truth so
        // stale processed textures/cache entries cannot leak back after Ctrl+Z.
        self.show_processed_preview = false;
        self.last_summary = None;
        self.dirty = true;
        self.queued_load_path = None;
        self.render_busy = None;
        self.auto_crop_after_busy = false;
        self.rerender_after_busy = false;

        self.restoring_undo = false;

        if let Some(path) = self.input_path.clone() {
            let result = self.request_load_path(path);
            if result.is_ok() {
                self.queue_thumbnail_refresh_for_loaded_set();
            }
            result
        } else {
            self.status = self
                .tr(
                    "Undo restored the previous state.",
                    "1つ前の状態に戻しました。",
                )
                .into();
            Ok(())
        }
    }

    pub(crate) fn undo_last_action(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let Some(snapshot) = self.undo_stack.pop() else {
            return Err(self
                .tr(
                    "There is nothing left to undo.",
                    "これ以上戻せる操作がありません。",
                )
                .to_string());
        };

        self.redo_stack.push(self.capture_undo_snapshot());
        self.restore_undo_snapshot(ctx, snapshot)
    }

    pub(crate) fn redo_last_action(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let Some(snapshot) = self.redo_stack.pop() else {
            return Err(self
                .tr(
                    "There is nothing left to redo.",
                    "これ以上やり直せる操作がありません。",
                )
                .to_string());
        };

        self.push_undo_snapshot_without_clearing_redo(self.capture_undo_snapshot());
        let result = self.restore_undo_snapshot(ctx, snapshot);
        if result.is_ok() {
            self.status = self
                .tr("Redone one step.", "1つ先の状態へやり直しました。")
                .into();
        }
        result
    }
}

// =============================================================================
// 3. Open / navigate / watch folder
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn begin_loaded_content_session(&mut self) {
        self.transition_lifecycle(AppLifecycleState::ImportingSources, "new import session");
        self.loaded_content_id = self.next_request_id();
        self.processed_content_id = None;
        self.thumbnail_busy = false;
        self.image_store.clear();
        self.source_thumbnail_textures.clear();
        self.processed_thumbnail_textures.clear();
        self.clear_processed_preview_cache_entries();
        self.per_image_controls.clear();
        self.per_image_clone_operations.clear();
        self.per_image_heal_operations.clear();
        self.per_image_edit_revisions.clear();
        self.retouch_tool = RetouchTool::Clone;
        self.clone_brush_active = false;
        self.clone_source_point = None;
        self.selected_clone_operation_id = None;
        self.selected_retouch_target = None;
        self.clone_brush_radius = DEFAULT_CLONE_BRUSH_RADIUS;
        self.clone_brush_feather = DEFAULT_CLONE_BRUSH_FEATHER;
        self.clone_brush_opacity = DEFAULT_CLONE_BRUSH_OPACITY;
        self.clone_brush_spacing_ratio = DEFAULT_CLONE_BRUSH_SPACING_RATIO;
        self.active_clone_stroke = None;
        self.next_clone_operation_id = 1;
        self.next_clone_stroke_id = 1;
        self.thumbnail_scroll_x = 0.0;
        self.shared_crop_rect = None;
        self.image_region_rect = None;
        self.unexposed_region_rect = None;
        self.film_base_rgb_sample = None;
        self.crop_undo_stack.clear();
        self.crop_edit = None;
        self.pending_controls_undo = None;
        self.pending_clone_operation_undo = None;
        self.clone_operation_edit_active = false;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.film_base_picker_active = false;
        self.inversion_enabled = false;
        self.region_inversion_enabled = false;
        self.processed_batch_active = false;
        self.show_processed_preview = false;
        self.reset_preview_view();
    }

    fn rebuild_image_store_from_loaded_files(&mut self) {
        self.image_store.replace_paths(self.loaded_files.clone());
        if self.image_store.is_empty() {
            self.current_index = 0;
            return;
        }
        self.current_index = self
            .current_index
            .min(self.image_store.len().saturating_sub(1));
        self.image_store.select_index(self.current_index);
    }

    fn select_image_store_current_index(&mut self) {
        if self.image_store.select_index(self.current_index).is_none() {
            self.rebuild_image_store_from_loaded_files();
        }
    }

    fn select_image_store_path(&mut self, path: &Path) {
        if self.image_store.select_path(path).is_none() && !self.loaded_files.is_empty() {
            self.rebuild_image_store_from_loaded_files();
            self.image_store.select_path(path);
        }
    }

    fn current_image_id(&self) -> Option<ImageId> {
        self.image_store.selected_id()
    }

    fn edit_revision_for_image(&self, image_id: ImageId) -> EditRevision {
        self.per_image_edit_revisions
            .get(&image_id)
            .copied()
            .unwrap_or_default()
    }

    fn bump_edit_revision_for_image(&mut self, image_id: ImageId) -> EditRevision {
        let next = self.edit_revision_for_image(image_id).next();
        self.per_image_edit_revisions.insert(image_id, next);
        next
    }

    fn bump_current_edit_revision(&mut self) -> Option<EditRevision> {
        let image_id = self.current_image_id()?;
        Some(self.bump_edit_revision_for_image(image_id))
    }

    fn preview_size_for_processed_cache(&self) -> PreviewSize {
        let preview_spec = self.preview_spec();
        if self.proxy_resolution == ProxyResolution::OriginalRaw {
            PreviewSize::Full
        } else {
            PreviewSize::Fit {
                max_proxy_dim: preview_spec.max_proxy_dim,
                max_preview_dim: preview_spec.max_preview_dim,
            }
        }
    }

    fn processed_preview_cache_key_for_image(&self, image_id: ImageId) -> PreviewCacheKey {
        PreviewCacheKey {
            image_id,
            edit_revision: self.edit_revision_for_image(image_id),
            preview_size: self.preview_size_for_processed_cache(),
        }
    }

    fn processed_preview_cache_key_for_path(&self, path: &Path) -> Option<PreviewCacheKey> {
        let image_id = self.image_id_for_path(path)?;
        Some(self.processed_preview_cache_key_for_image(image_id))
    }

    fn image_id_for_path(&self, path: &Path) -> Option<ImageId> {
        self.image_store.id_for_path(path)
    }

    fn loaded_image_ids(&self) -> Vec<ImageId> {
        self.image_store.iter().map(|record| record.id).collect()
    }

    fn update_source_thumbnail_texture(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        thumbnail: &ImageBuffer,
    ) {
        let texture = self.upload_texture_from_preview(ctx, thumbnail, "source-thumb");
        self.source_thumbnail_textures
            .insert(path.to_path_buf(), texture);
    }

    fn update_processed_thumbnail_texture(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        thumbnail: &ImageBuffer,
    ) {
        let texture = self.upload_texture_from_preview(ctx, thumbnail, "processed-thumb");
        self.processed_thumbnail_textures
            .insert(path.to_path_buf(), texture);
    }

    fn invalidate_processed_preview_cache(&mut self) {
        if let Some(request_id) = self.processed_content_id.take() {
            let _ = self.backend.submit(BackendCommand::Cancel { request_id });
        }
        let _ = self.bump_current_edit_revision();
        self.clear_processed_preview_cache_entries();
        self.dirty = true;
    }

    fn invalidate_current_processed_preview_cache(&mut self) {
        if let Some(image_id) = self.current_image_id() {
            self.bump_edit_revision_for_image(image_id);
            self.remove_processed_preview_cache_entries_for_image(image_id);
        }
        self.dirty = true;
    }

    fn clear_processed_preview_cache_entries(&mut self) {
        self.processed_preview_cache.clear();
        self.processed_preview_cache_lru_order.clear();
        self.processed_preview_cache_current_bytes = 0;
    }

    fn remove_processed_preview_cache_entry(
        &mut self,
        key: PreviewCacheKey,
    ) -> Option<ProcessedPreviewCacheEntry> {
        let removed = self.processed_preview_cache.remove(&key)?;
        self.processed_preview_cache_current_bytes = self
            .processed_preview_cache_current_bytes
            .saturating_sub(removed.estimated_bytes);
        self.processed_preview_cache_lru_order
            .retain(|cached_key| *cached_key != key);
        Some(removed)
    }

    fn remove_processed_preview_cache_entries_for_image(&mut self, image_id: ImageId) {
        let keys: Vec<PreviewCacheKey> = self
            .processed_preview_cache
            .keys()
            .copied()
            .filter(|key| key.image_id == image_id)
            .collect();
        for key in keys {
            let _ = self.remove_processed_preview_cache_entry(key);
        }
    }

    fn touch_processed_preview_cache_lru(&mut self, key: PreviewCacheKey) {
        self.processed_preview_cache_lru_order
            .retain(|cached_key| *cached_key != key);
        self.processed_preview_cache_lru_order.push_back(key);
    }

    fn effective_processed_preview_cache_max_bytes(&self) -> usize {
        if self.proxy_resolution == ProxyResolution::OriginalRaw {
            self.processed_preview_cache_max_bytes
                .min(ORIGINAL_RAW_PROCESSED_PREVIEW_CACHE_MAX_BYTES)
        } else {
            self.processed_preview_cache_max_bytes
        }
    }

    fn protected_processed_preview_cache_image_ids(&self) -> std::collections::HashSet<ImageId> {
        protected_loaded_set_cache_paths(
            &self.loaded_files,
            self.current_index,
            PROCESSED_PREVIEW_CACHE_NEIGHBOR_RADIUS,
        )
        .into_iter()
        .filter_map(|path| self.image_id_for_path(&path))
        .collect()
    }

    fn enforce_processed_preview_cache_limit(&mut self) {
        let max_bytes = self.effective_processed_preview_cache_max_bytes();
        if self.processed_preview_cache_current_bytes <= max_bytes {
            return;
        }

        let protected_image_ids = self.protected_processed_preview_cache_image_ids();
        self.evict_processed_preview_cache_entries(max_bytes, &protected_image_ids);

        if self.processed_preview_cache_current_bytes <= max_bytes {
            return;
        }

        let current_only: std::collections::HashSet<ImageId> =
            self.current_image_id().into_iter().collect();
        self.evict_processed_preview_cache_entries(max_bytes, &current_only);
    }

    fn evict_processed_preview_cache_entries(
        &mut self,
        max_bytes: usize,
        protected_image_ids: &std::collections::HashSet<ImageId>,
    ) {
        let mut rotations = 0usize;
        let rotation_limit = self
            .processed_preview_cache_lru_order
            .len()
            .saturating_mul(2);

        while self.processed_preview_cache_current_bytes > max_bytes && rotations <= rotation_limit
        {
            let Some(candidate) = self.processed_preview_cache_lru_order.pop_front() else {
                break;
            };
            if !self.processed_preview_cache.contains_key(&candidate) {
                continue;
            }
            if protected_image_ids.contains(&candidate.image_id) {
                self.processed_preview_cache_lru_order.push_back(candidate);
                rotations += 1;
                continue;
            }
            self.remove_processed_preview_cache_entry(candidate);
            rotations = 0;
        }
    }

    fn current_processed_preview_cache_identity(&self) -> ProcessedPreviewCacheIdentity {
        let recipe = self.build_recipe();
        let roll_profile = self.current_roll_profile();
        let preview_spec = self.preview_spec();
        processed_preview_cache_identity(
            self.loaded_content_id,
            &recipe,
            &roll_profile,
            &preview_spec,
            self.proxy_resolution,
        )
    }

    fn processed_preview_cache_entry_matches_current(
        &self,
        entry: &ProcessedPreviewCacheEntry,
    ) -> bool {
        entry.matches_identity(self.current_processed_preview_cache_identity())
    }

    fn current_render_preview_key_matches(&self, path: &Path) -> bool {
        let Some(render_busy) = &self.render_busy else {
            return false;
        };
        preview_result_matches_expected_key(
            render_busy.preview_cache_key,
            self.processed_preview_cache_key_for_path(path),
        )
    }

    fn processed_preview_cache_match_count(&self) -> usize {
        let identity = self.current_processed_preview_cache_identity();
        self.loaded_files
            .iter()
            .filter(|path| {
                let Some(key) = self.processed_preview_cache_key_for_path(path) else {
                    return false;
                };
                self.processed_preview_cache
                    .get(&key)
                    .map_or(false, |entry| entry.matches_identity(identity))
            })
            .count()
    }

    fn store_processed_preview_cache(
        &mut self,
        path: PathBuf,
        working_image: Arc<ImageBuffer>,
        texture: TextureHandle,
        summary: RenderSummary,
    ) {
        let Some(key) = self.processed_preview_cache_key_for_path(&path) else {
            return;
        };
        let identity = self.current_processed_preview_cache_identity();
        let estimated_bytes = estimate_processed_preview_cache_entry_bytes(&working_image);
        if let Some(old_entry) = self.processed_preview_cache.insert(
            key,
            ProcessedPreviewCacheEntry {
                key,
                loaded_content_id: identity.loaded_content_id,
                recipe_hash: identity.recipe_hash,
                roll_profile_hash: identity.roll_profile_hash,
                preview_spec_hash: identity.preview_spec_hash,
                proxy_resolution: identity.proxy_resolution,
                estimated_bytes,
                working_image,
                texture,
                summary,
            },
        ) {
            self.processed_preview_cache_current_bytes = self
                .processed_preview_cache_current_bytes
                .saturating_sub(old_entry.estimated_bytes);
        }
        self.processed_preview_cache_current_bytes = self
            .processed_preview_cache_current_bytes
            .saturating_add(estimated_bytes);
        self.touch_processed_preview_cache_lru(key);
        self.enforce_processed_preview_cache_limit();
    }

    fn show_cached_processed_preview(&mut self, path: &Path) -> bool {
        let Some(key) = self.processed_preview_cache_key_for_path(path) else {
            return false;
        };
        let Some(entry) = self.processed_preview_cache.get(&key).cloned() else {
            return false;
        };
        debug_assert_eq!(entry.key, key);
        if !self.processed_preview_cache_entry_matches_current(&entry) {
            return false;
        }
        self.touch_processed_preview_cache_lru(key);
        self.input_path = Some(path.to_path_buf());
        self.source_image = None;
        self.source_texture = None;
        self.processed_image = Some(entry.working_image);
        self.processed_texture = Some(entry.texture);
        self.show_processed_preview = true;
        self.last_summary = Some(entry.summary);
        self.render_busy = None;
        self.rerender_after_busy = false;
        self.dirty = false;
        self.status = format!(
            "{} {}",
            self.tr(
                "Processed preview restored from memory:",
                "処理済みプレビューをメモリから表示:"
            ),
            short_display_name(path)
        );
        true
    }

    fn queue_thumbnail_batch(&mut self, paths: Vec<PathBuf>) {
        let paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| !self.source_thumbnail_textures.contains_key(path))
            .collect();
        if paths.is_empty() {
            self.thumbnail_busy = false;
            return;
        }
        self.configure_backend_proxy_cache();
        let thumbnail_spec = self.preview_spec();
        self.thumbnail_busy = true;
        let _ = self.backend.submit(BackendCommand::PrefetchNeighbors {
            content_id: self.loaded_content_id,
            paths,
            roll_profile: self.current_roll_profile(),
            recipe: self.build_recipe(),
            preview_spec: thumbnail_spec,
            tile_request: self.preview_tile_request(),
            thumbnail_max_dim: MAX_THUMBNAIL_DIM,
        });
    }

    pub(crate) fn queue_thumbnail_refresh_for_loaded_set(&mut self) {
        self.configure_backend_proxy_cache();
        self.queue_thumbnail_batch(ordered_paths_around_current(
            &self.loaded_files,
            self.current_index,
        ));
    }

    fn queue_thumbnail_warmup(&mut self) {
        self.configure_backend_proxy_cache();
        self.queue_thumbnail_refresh_for_loaded_set();
    }

    fn queue_processed_refresh_for_loaded_set(&mut self) {
        if self.loaded_files.is_empty() || !self.processed_batch_active {
            return;
        }

        if let Some(request_id) = self.processed_content_id.take() {
            let _ = self.backend.submit(BackendCommand::Cancel { request_id });
        }
        let content_id = self.next_request_id();
        self.processed_content_id = Some(content_id);
        self.configure_backend_proxy_cache();
        self.thumbnail_busy = true;
        let identity = self.current_processed_preview_cache_identity();
        let paths: Vec<PathBuf> =
            ordered_paths_around_current(&self.loaded_files, self.current_index)
                .into_iter()
                .filter(|path| {
                    let Some(cache_key) = self.processed_preview_cache_key_for_path(path) else {
                        return true;
                    };
                    let processed_preview_ready = self
                        .processed_preview_cache
                        .get(&cache_key)
                        .map_or(false, |entry| entry.matches_identity(identity));
                    !processed_preview_ready
                        || !self.processed_thumbnail_textures.contains_key(path)
                })
                .collect();
        if paths.is_empty() {
            self.thumbnail_busy = false;
            self.processed_content_id = None;
            self.transition_lifecycle(
                AppLifecycleState::ProcessedReady,
                "processed cache already complete",
            );
            return;
        }
        if !matches!(
            self.lifecycle_state,
            AppLifecycleState::ApplyingCurrentEditToAll
        ) {
            self.transition_lifecycle(
                AppLifecycleState::ProcessingLoadedSet,
                "processed loaded-set refresh",
            );
        }
        let result = self.backend.submit(BackendCommand::PrefetchProcessed {
            content_id,
            paths,
            roll_profile: self.current_roll_profile(),
            recipe: self.build_recipe(),
            preview_spec: self.preview_spec(),
            tile_request: self.preview_tile_request(),
            thumbnail_max_dim: MAX_THUMBNAIL_DIM,
        });
        if let Err(err) = result {
            self.thumbnail_busy = false;
            self.status = err;
        }
    }

    pub(crate) fn open_dialog(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::Open, "open image") {
            self.status = err;
            return;
        }
        let path = FileDialog::new()
            .add_filter(
                self.tr("Supported images", "対応画像"),
                supported_open_extensions(),
            )
            .pick_file();

        if let Some(path) = path {
            if let Err(err) = self.open_single_path(path) {
                self.status = err;
            }
        }
    }

    pub(crate) fn open_folder_dialog(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::Open, "open folder") {
            self.status = err;
            return;
        }
        let path = FileDialog::new().pick_folder();

        if let Some(path) = path {
            if let Err(err) = self.open_folder_path(path) {
                self.status = err;
            }
        }
    }

    pub(crate) fn choose_watch_folder_dialog(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::Open, "watch folder") {
            self.status = err;
            return;
        }
        let mut dialog = FileDialog::new();
        if let Some(path) = &self.watch_folder {
            dialog = dialog.set_directory(path);
        }

        if let Some(path) = dialog.pick_folder() {
            if let Err(err) = self.set_watch_folder(Some(path), true) {
                self.status = err;
            }
        }
    }

    pub(crate) fn set_watch_folder(
        &mut self,
        folder: Option<PathBuf>,
        import_existing: bool,
    ) -> Result<(), String> {
        self.require_action(UiActionKind::Open, "watch folder")?;
        self.push_current_undo_snapshot();
        self.watch_folder = folder;
        self.watch_enabled = self.watch_folder.is_some();
        self.last_watch_poll = Instant::now();
        self.refresh_watch_snapshot();
        self.save_ui_state();

        if import_existing {
            let _ = self.select_latest_pending_watch_job(None);
        }

        if let Some(path) = &self.watch_folder {
            self.status = format!(
                "{} {}",
                self.tr("Watch folder set to", "監視フォルダを設定しました:"),
                path.display()
            );
        }

        Ok(())
    }

    pub(crate) fn refresh_watch_snapshot(&mut self) {
        let jobs = self
            .watch_folder
            .as_ref()
            .and_then(|folder| scan_watch_folder_jobs(folder, self.output_dir.as_deref()).ok())
            .unwrap_or_default();
        self.watch_known_files = jobs.iter().map(|job| job.folder.clone()).collect();
        self.watch_jobs = jobs;
        if let Some(current) = &self.current_watch_job {
            if !self.watch_jobs.iter().any(|job| &job.folder == current) {
                self.current_watch_job = None;
            }
        }
    }

    pub(crate) fn import_existing_watch_files_on_launch(&mut self) {
        if !self.watch_enabled {
            return;
        }
        self.refresh_watch_snapshot();
        if self.output_dir.is_some() && self.input_path.is_none() {
            let _ = self.select_oldest_pending_watch_job(None);
        }
    }

    fn load_folder_files(
        &mut self,
        folder: PathBuf,
        files: Vec<PathBuf>,
        update_output_dir: bool,
        watched_job: bool,
    ) -> Result<(), String> {
        self.begin_loaded_content_session();
        self.loaded_files = files;
        self.current_index = 0;
        self.rebuild_image_store_from_loaded_files();
        self.source_root = Some(folder.clone());
        self.current_watch_job = watched_job.then_some(folder.clone());
        self.last_watch_poll = Instant::now();
        if update_output_dir && !(self.watch_enabled && self.output_dir.is_some()) {
            self.output_dir = Some(suggested_output_dir_for(&folder));
        }
        self.controls = EditingControls::default();
        self.per_image_controls.clear();
        self.dirty = true;

        if let Some(first) = self.loaded_files.first().cloned() {
            self.request_load_path(first)?;
            self.queue_thumbnail_refresh_for_loaded_set();
            self.status = format!(
                "{} {} {} ({})",
                if watched_job {
                    self.tr("Opened watch job", "監視フォルダ案件を開きました:")
                } else {
                    self.tr("Loaded", "読み込みました:")
                },
                self.loaded_files.len(),
                self.tr("image(s)", "枚"),
                folder.display()
            );
        } else {
            self.input_path = None;
            self.source_image = None;
            self.source_texture = None;
            self.processed_image = None;
            self.processed_texture = None;
            self.show_processed_preview = false;
            self.last_summary = None;
            self.status = format!(
                "{} {}",
                self.tr(
                    "No supported image files found in",
                    "対応画像が見つかりませんでした:"
                ),
                folder.display()
            );
            self.transition_lifecycle(AppLifecycleState::ReadyNoSession, "import found no files");
        }

        if update_output_dir {
            self.refresh_watch_snapshot();
        }

        Ok(())
    }

    pub(crate) fn select_watch_job(&mut self, folder: PathBuf) -> Result<(), String> {
        self.require_action(UiActionKind::Open, "select watch job")?;
        let files = scan_supported_files(&folder)?;
        self.load_folder_files(folder, files, false, true)
    }

    pub(crate) fn select_oldest_pending_watch_job(
        &mut self,
        exclude: Option<&Path>,
    ) -> Result<(), String> {
        let Some(folder) = self.oldest_pending_watch_job(exclude) else {
            return Ok(());
        };
        self.select_watch_job(folder)
    }

    pub(crate) fn select_latest_pending_watch_job(
        &mut self,
        exclude: Option<&Path>,
    ) -> Result<(), String> {
        let Some(folder) = self.latest_pending_watch_job(exclude) else {
            return Ok(());
        };
        self.select_watch_job(folder)
    }

    fn oldest_pending_watch_job(&self, exclude: Option<&Path>) -> Option<PathBuf> {
        self.watch_jobs
            .iter()
            .find(|job| {
                !job.exported
                    && exclude
                        .map(|path| path != job.folder.as_path())
                        .unwrap_or(true)
                    && !self.watch_job_is_export_scheduled(job.folder.as_path())
            })
            .map(|job| job.folder.clone())
    }

    fn latest_pending_watch_job(&self, exclude: Option<&Path>) -> Option<PathBuf> {
        self.watch_jobs
            .iter()
            .filter(|job| {
                !job.exported
                    && exclude
                        .map(|path| path != job.folder.as_path())
                        .unwrap_or(true)
                    && !self.watch_job_is_export_scheduled(job.folder.as_path())
            })
            .max_by_key(|job| path_modified_key(&job.folder))
            .map(|job| job.folder.clone())
    }

    fn watch_job_is_export_scheduled(&self, folder: &Path) -> bool {
        self.export_busy
            .as_ref()
            .and_then(|busy| busy.watch_job.as_ref())
            .map(|path| path.as_path() == folder)
            .unwrap_or(false)
            || self
                .export_queue
                .iter()
                .filter_map(|job| job.watch_job.as_ref())
                .any(|path| path.as_path() == folder)
    }

    pub(crate) fn update_watch_enabled(&mut self, enabled: bool) {
        if let Err(err) = self.require_action(UiActionKind::Open, "toggle watch folder") {
            self.status = err;
            return;
        }
        self.push_current_undo_snapshot();
        self.watch_enabled = enabled && self.watch_folder.is_some();
        self.last_watch_poll = Instant::now();
        self.refresh_watch_snapshot();
        self.save_ui_state();
        self.status = if self.watch_enabled {
            self.watch_folder
                .as_ref()
                .map(|folder| format!("{} {}", self.tr("Watching", "監視中"), folder.display()))
                .unwrap_or_else(|| {
                    self.tr("Watching enabled.", "監視を有効にしました。")
                        .into()
                })
        } else {
            self.tr("Auto-import paused.", "自動読込を停止しました。")
                .into()
        };
        if self.watch_enabled && self.output_dir.is_some() && self.input_path.is_none() {
            let _ = self.select_oldest_pending_watch_job(None);
        }
    }

    pub(crate) fn open_single_path(&mut self, path: PathBuf) -> Result<(), String> {
        self.require_action(UiActionKind::Open, "open image")?;
        self.push_current_undo_snapshot();
        self.begin_loaded_content_session();
        self.current_watch_job = None;
        self.loaded_files = vec![path.clone()];
        self.current_index = 0;
        self.rebuild_image_store_from_loaded_files();
        self.source_root = path.parent().map(Path::to_path_buf);
        self.last_watch_poll = Instant::now();
        if !(self.watch_enabled && self.output_dir.is_some()) {
            self.output_dir = Some(suggested_output_dir_for(&path));
        }
        self.controls = EditingControls::default();
        self.per_image_controls.insert(path.clone(), self.controls);
        self.dirty = true;
        self.refresh_watch_snapshot();
        self.request_load_path(path)
    }

    pub(crate) fn open_folder_path(&mut self, folder: PathBuf) -> Result<(), String> {
        self.require_action(UiActionKind::Open, "open folder")?;
        self.push_current_undo_snapshot();
        let files = scan_supported_files(&folder)?;
        self.load_folder_files(folder, files, true, false)
    }

    pub(crate) fn navigate_relative(&mut self, delta: isize) -> Result<(), String> {
        self.require_action(UiActionKind::Navigate, "navigate")?;
        if self.loaded_files.is_empty() {
            return Err(self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string());
        }

        let max_index = self.loaded_files.len() as isize - 1;
        let next_index = (self.current_index as isize + delta).clamp(0, max_index) as usize;
        if next_index == self.current_index {
            return Ok(());
        }

        self.push_current_undo_snapshot();
        self.remember_current_edit_controls();
        self.current_index = next_index;
        self.select_image_store_current_index();
        self.open_current_index()
    }

    pub(crate) fn navigate_to_index(&mut self, index: usize) -> Result<(), String> {
        self.require_action(UiActionKind::Navigate, "navigate")?;
        if index >= self.loaded_files.len() {
            return Err(self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string());
        }
        if index == self.current_index {
            return Ok(());
        }

        self.push_current_undo_snapshot();
        self.remember_current_edit_controls();
        self.current_index = index;
        self.select_image_store_current_index();
        self.open_current_index()
    }

    fn open_current_index(&mut self) -> Result<(), String> {
        let path = self
            .loaded_files
            .get(self.current_index)
            .cloned()
            .ok_or_else(|| {
                self.tr("No image loaded.", "画像が読み込まれていません。")
                    .to_string()
            })?;
        self.load_edit_controls_for_path(&path);
        if self.processed_batch_active && self.show_cached_processed_preview(&path) {
            return Ok(());
        }
        self.request_load_path(path)?;
        if self.processed_batch_active {
            self.rerender_after_busy = true;
        }
        self.queue_thumbnail_warmup();
        Ok(())
    }

    fn prepare_preview_switch(&mut self) {
        // Keep the current completed preview visible until the requested source
        // or processed preview is ready. This avoids blank/low-res flashes when
        // RAW proxy generation is slower than UI navigation.
        self.dirty = true;
    }

    pub(crate) fn reset_preview_view(&mut self) {
        self.preview_zoom_steps = 0.0;
        self.preview_zoom_target_steps = 0.0;
        self.preview_pan = egui::Vec2::ZERO;
        self.preview_pan_target = egui::Vec2::ZERO;
    }

    pub(crate) fn preview_zoom_factor(&self) -> f32 {
        preview_zoom_factor_from_steps(self.preview_zoom_steps)
    }

    pub(crate) fn apply_preview_zoom_delta(&mut self, delta_steps: f32) {
        self.preview_zoom_target_steps = crate::util::preview_math::clamp_preview_zoom_steps(
            self.preview_zoom_target_steps + delta_steps,
        );
    }

    pub(crate) fn set_preview_zoom_target_steps(&mut self, zoom_steps: f32) {
        self.preview_zoom_target_steps =
            crate::util::preview_math::clamp_preview_zoom_steps(zoom_steps);
    }

    pub(crate) fn advance_preview_animation(&mut self, ctx: &egui::Context) {
        let zoom_delta = self.preview_zoom_target_steps - self.preview_zoom_steps;
        if zoom_delta.abs() > 0.001 {
            self.preview_zoom_steps += zoom_delta * 0.24;
            if zoom_delta.abs() <= 0.015 {
                self.preview_zoom_steps = self.preview_zoom_target_steps;
            } else {
                ctx.request_repaint_after(UI_REPAINT_INTERVAL);
            }
        }

        let pan_delta = self.preview_pan_target - self.preview_pan;
        if pan_delta.length_sq() > 0.01 {
            self.preview_pan += pan_delta * 0.24;
            if pan_delta.length_sq() <= 0.64 {
                self.preview_pan = self.preview_pan_target;
            } else {
                ctx.request_repaint_after(UI_REPAINT_INTERVAL);
            }
        }
    }

    pub(crate) fn poll_watch_folder(&mut self) {
        if !self.watch_enabled {
            return;
        }
        let Some(folder) = self.watch_folder.clone() else {
            return;
        };

        let Ok(jobs) = scan_watch_folder_jobs(&folder, self.output_dir.as_deref()) else {
            return;
        };

        let new_jobs: Vec<PathBuf> = jobs
            .iter()
            .filter(|job| !self.watch_known_files.contains(&job.folder))
            .map(|job| job.folder.clone())
            .collect();
        self.watch_known_files = jobs.iter().map(|job| job.folder.clone()).collect();
        self.watch_jobs = jobs;

        if new_jobs.is_empty() {
            return;
        }

        self.status = format!(
            "{} {} {} {}",
            self.tr("Detected", "検出しました:"),
            new_jobs.len(),
            self.tr("new folder(s) in", "件の新規フォルダ"),
            folder.display()
        );
        if self.output_dir.is_some() && self.input_path.is_none() {
            let _ = self.select_oldest_pending_watch_job(None);
        }
    }

    pub(crate) fn pick_output_dir(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::Open, "choose output folder") {
            self.status = err;
            return;
        }
        let mut dialog = FileDialog::new();
        if let Some(path) = &self.output_dir {
            dialog = dialog.set_directory(path);
        }
        if let Some(path) = dialog.pick_folder() {
            self.push_current_undo_snapshot();
            self.output_dir = Some(path.clone());
            self.refresh_watch_snapshot();
            self.status = format!(
                "{} {}",
                self.tr("Output folder set to", "出力フォルダを設定しました:"),
                path.display()
            );
        }
    }
}

// =============================================================================
// 4. Render + auto-crop
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn request_load_path(&mut self, path: PathBuf) -> Result<(), String> {
        if !matches!(
            self.lifecycle_state,
            AppLifecycleState::ImportingSources
                | AppLifecycleState::BuildingAllSourceProxies
                | AppLifecycleState::SourceReady
                | AppLifecycleState::ProcessedReady
                | AppLifecycleState::ReadyNoSession
        ) {
            self.require_action(UiActionKind::Navigate, "load source preview")?;
        }
        self.input_path = Some(path.clone());
        self.select_image_store_path(&path);
        self.wb_picker_active = false;
        self.active_clone_stroke = None;
        self.selected_retouch_target = None;
        self.selected_clone_operation_id = None;

        if let Some(render_busy) = &self.render_busy {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
            self.prepare_preview_switch();
            self.queued_load_path = Some(path.clone());
            self.status = format!(
                "{} {}",
                self.tr(
                    "High load in progress. Queued",
                    "高負荷処理中のため待機に入れました:"
                ),
                short_display_name(&path)
            );
            return Ok(());
        }
        self.prepare_preview_switch();
        let request_id = self.next_request_id();
        self.configure_backend_proxy_cache();
        self.render_busy = Some(RenderBusyState {
            request_id,
            label: format!(
                "{} {}",
                self.tr("Preparing source preview", "ソースプレビュー準備中"),
                short_display_name(&path)
            ),
            kind: RenderBusyKind::SourcePreview,
            preview_job_id: None,
            preview_cache_key: None,
        });
        self.backend
            .submit(BackendCommand::OpenSourcePreview {
                request_id,
                path: path.clone(),
                preview_spec: self.preview_spec(),
                tile_request: self.preview_tile_request(),
            })
            .map_err(|_| {
                self.tr(
                    "Processing backend is not available.",
                    "処理バックエンドが利用できません。",
                )
                .to_string()
            })?;
        self.status = format!(
            "{} {}",
            self.tr("Preparing source preview", "ソースプレビュー準備中"),
            short_display_name(&path)
        );
        if !self.thumbnail_busy {
            self.transition_lifecycle(
                AppLifecycleState::ImportingSources,
                "source preview requested",
            );
        }
        Ok(())
    }

    pub(crate) fn request_render_current(&mut self) -> Result<(), String> {
        if !matches!(
            self.lifecycle_state,
            AppLifecycleState::ProcessingLoadedSet | AppLifecycleState::ApplyingCurrentEditToAll
        ) {
            self.require_action(UiActionKind::EditCurrent, "render current preview")?;
            self.transition_lifecycle(
                AppLifecycleState::EditingCurrentImage,
                "current edit render requested",
            );
        }
        let input_path = self.input_path.clone().ok_or_else(|| {
            self.tr("No image loaded.", "画像が読み込まれていません。")
                .to_string()
        })?;

        if let Some(render_busy) = &self.render_busy {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
            self.rerender_after_busy = true;
            self.status = self
                .tr(
                    "High load in progress. Preview update queued with the latest adjustments.",
                    "高負荷処理中のため、最新の調整内容でプレビュー更新を待機に入れました。",
                )
                .into();
            return Ok(());
        }

        let request_id = self.next_request_id();
        let preview_job_id = self.next_preview_job_id();
        let preview_cache_key = self
            .current_image_id()
            .map(|image_id| self.processed_preview_cache_key_for_image(image_id));
        self.configure_backend_proxy_cache();
        self.render_busy = Some(RenderBusyState {
            request_id,
            label: self
                .tr("Processing preview", "処理後プレビューを生成中")
                .into(),
            kind: RenderBusyKind::ProcessedPreview,
            preview_job_id: Some(preview_job_id),
            preview_cache_key,
        });
        self.backend
            .submit(BackendCommand::OpenAsset {
                request_id,
                path: input_path,
                roll_profile: self.current_roll_profile(),
                recipe: self.build_recipe(),
                preview_spec: self.preview_spec(),
                tile_request: self.preview_tile_request(),
            })
            .map_err(|_| {
                self.tr(
                    "Processing backend is not available.",
                    "処理バックエンドが利用できません。",
                )
                .to_string()
            })?;
        self.status = self
            .tr(
                "Processing preview after explicit request",
                "明示操作により処理後プレビューを生成中",
            )
            .into();
        Ok(())
    }

    pub(crate) fn request_apply_current_edit_to_all(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::ApplyAll, "apply current edit to all")?;
        if self.loaded_files.is_empty() {
            return Err(self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string());
        }
        if !self.processed_batch_active {
            return Err(self
                .tr(
                    "Run inversion first, then apply edits to all processed previews.",
                    "先に反転を実行してから、編集を全画像へ適用してください。",
                )
                .to_string());
        }

        self.push_current_undo_snapshot();
        self.store_current_edit_controls();
        for path in &self.loaded_files {
            self.per_image_controls.insert(path.clone(), self.controls);
        }
        self.invalidate_processed_preview_cache();
        self.processed_batch_active = true;
        self.transition_lifecycle(
            AppLifecycleState::ApplyingCurrentEditToAll,
            "apply current edit to all requested",
        );
        self.status = self
            .tr(
                "Applying current edit to all loaded images...",
                "現在の編集を読み込み済み全画像へ適用しています...",
            )
            .into();
        self.queue_processed_refresh_for_loaded_set();
        Ok(())
    }

    pub(crate) fn request_auto_crop_loaded(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::SelectRegion, "auto crop")?;
        if self.loaded_files.is_empty() {
            return Err(self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string());
        }

        if let Some(render_busy) = &self.render_busy {
            let _ = self.backend.submit(BackendCommand::Cancel {
                request_id: render_busy.request_id,
            });
            self.auto_crop_after_busy = true;
            self.status = self
                .tr(
                    "High load in progress. Auto crop queued with the latest images.",
                    "高負荷処理中のため、自動クリップを待機に入れました。",
                )
                .into();
            return Ok(());
        }

        let request_id = self.next_request_id();
        let mut recipe = self.build_recipe();
        recipe.crop_rect = None;
        self.configure_backend_proxy_cache();
        self.render_busy = Some(RenderBusyState {
            request_id,
            label: self
                .tr("Analyzing auto crop", "自動クリップを解析中")
                .into(),
            kind: RenderBusyKind::AutoCropAnalysis,
            preview_job_id: None,
            preview_cache_key: None,
        });
        self.backend
            .submit(BackendCommand::AutoCropBatch {
                request_id,
                paths: self.loaded_files.clone(),
                roll_profile: self.current_roll_profile(),
                recipe,
                preview_spec: self.preview_spec(),
            })
            .map_err(|_| {
                self.tr(
                    "Processing backend is not available.",
                    "処理バックエンドが利用できません。",
                )
                .to_string()
            })?;
        self.status = self
            .tr(
                "High load: analyzing auto crop",
                "高負荷処理中: 自動クリップを解析中",
            )
            .into();
        Ok(())
    }

    fn start_crop_edit(&mut self, crop_rect: [f32; 4], kind: CropEditKind) -> Result<(), String> {
        if self.source_texture.is_none() && self.processed_texture.is_none() {
            return Err(self
                .tr(
                    "Preview is not ready yet.",
                    "プレビューがまだ準備できていません。",
                )
                .to_string());
        }
        self.wb_picker_active = false;
        self.film_base_picker_active = false;
        self.crop_edit = Some(CropEditState { crop_rect, kind });
        self.status = match kind {
            CropEditKind::Auto => self
                .tr(
                    "Auto crop is ready. Drag the yellow edges, then apply.",
                    "自動クリップ候補を表示しました。黄色い線をドラッグして調整し、適用してください。",
                )
                .into(),
            CropEditKind::Manual => self
                .tr(
                    "Manual crop is active. Drag the yellow edges, then apply.",
                    "手動クリップ中です。黄色い線をドラッグして調整し、適用してください。",
                )
                .into(),
            CropEditKind::ImageRegion => self
                .tr(
                    "Image region is active. Drag the yellow edges around the photographed area, then apply.",
                    "像領域を指定中です。写真が写っている範囲を黄色い線で囲み、適用してください。",
                )
                .into(),
            CropEditKind::BaseRegion => self
                .tr(
                    "Diagnostic base region is active. Drag around the unexposed film base.",
                    "診断用ベース領域を指定中です。未露光フィルムベース部分を黄色い線で囲んでください。",
                )
                .into(),
        };
        Ok(())
    }

    pub(crate) fn request_manual_crop_confirmation(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::SelectRegion, "manual crop")?;
        if self.render_busy.is_some() {
            return Err(self
                .tr(
                    "Wait for the current image operation before editing crop.",
                    "現在の画像処理が終わってからクリップを調整してください。",
                )
                .to_string());
        }
        let crop_rect = self.shared_crop_rect.unwrap_or([0.0, 0.0, 1.0, 1.0]);
        self.start_crop_edit(crop_rect, CropEditKind::Manual)
    }

    pub(crate) fn request_image_region_edit(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::SelectRegion, "image region")?;
        let rect = self.image_region_rect.unwrap_or([0.12, 0.12, 0.76, 0.76]);
        self.push_current_undo_snapshot();
        self.start_crop_edit(rect, CropEditKind::ImageRegion)
    }

    pub(crate) fn request_unexposed_region_edit(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::SelectRegion, "base region")?;
        let rect = self
            .unexposed_region_rect
            .unwrap_or([0.02, 0.02, 0.18, 0.18]);
        self.push_current_undo_snapshot();
        self.start_crop_edit(rect, CropEditKind::BaseRegion)
    }

    fn update_crop_edit(&mut self, crop_rect: [f32; 4]) {
        if let Some(crop_edit) = &mut self.crop_edit {
            crop_edit.crop_rect = crop_rect;
            match crop_edit.kind {
                CropEditKind::ImageRegion => {
                    self.image_region_rect = Some(crop_rect);
                    self.dirty = true;
                }
                CropEditKind::BaseRegion => {
                    self.unexposed_region_rect = Some(crop_rect);
                    self.dirty = true;
                }
                CropEditKind::Auto | CropEditKind::Manual => {}
            }
        }
    }

    fn cancel_crop_edit(&mut self) {
        self.crop_edit = None;
        self.status = self
            .tr("Crop edit cancelled.", "クリップ調整をキャンセルしました。")
            .into();
    }

    fn apply_crop_edit(&mut self) -> Result<(), String> {
        let Some(crop_edit) = self.crop_edit.take() else {
            return Ok(());
        };
        match crop_edit.kind {
            CropEditKind::Auto | CropEditKind::Manual => {
                self.push_current_undo_snapshot();
                self.apply_shared_crop_and_render(Some(crop_edit.crop_rect))
            }
            CropEditKind::ImageRegion => {
                self.image_region_rect = Some(crop_edit.crop_rect);
                self.dirty = true;
                self.transition_lifecycle(
                    AppLifecycleState::WaitingForRegionAndBaseSelection,
                    "image region selected",
                );
                self.status = self
                    .tr(
                        "Image region is set. Press Run D -> P Inversion when the base is ready.",
                        "像領域を設定しました。ベース取得後にD→P反転を実行してください。",
                    )
                    .into();
                Ok(())
            }
            CropEditKind::BaseRegion => {
                self.unexposed_region_rect = Some(crop_edit.crop_rect);
                self.dirty = true;
                self.transition_lifecycle(
                    AppLifecycleState::WaitingForRegionAndBaseSelection,
                    "film-base region selected",
                );
                self.status = self
                    .tr(
                        "Diagnostic base region is set. Press Run D -> P Inversion to process the loaded set.",
                        "診断ベース領域を設定しました。D→P反転を押すと読み込み済み全画像を処理します。",
                    )
                    .into();
                Ok(())
            }
        }
    }

    pub(crate) fn apply_shared_crop_and_render(
        &mut self,
        crop_rect: Option<[f32; 4]>,
    ) -> Result<(), String> {
        if self.shared_crop_rect == crop_rect {
            self.status = self
                .tr(
                    "Crop is already using that trim.",
                    "すでに同じクリップが適用されています。",
                )
                .into();
            return Ok(());
        }

        self.crop_undo_stack.push(self.shared_crop_rect);
        self.shared_crop_rect = crop_rect;
        self.dirty = true;
        self.invalidate_processed_preview_cache();
        self.request_render_current()
    }

    pub(crate) fn request_crop_and_invert(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::Process, "crop and invert loaded set")?;
        if self.shared_crop_rect.is_none() {
            return Err(self
                .tr(
                    "Set a crop first, then run crop + invert.",
                    "先にクロップ範囲を指定してから、クロップして反転を実行してください。",
                )
                .to_string());
        }
        if self.inversion_enabled {
            self.status = self
                .tr(
                    "Neutral negative inversion is already enabled.",
                    "ネガ反転はすでに有効です。",
                )
                .into();
            return Ok(());
        }

        self.push_current_undo_snapshot();
        self.inversion_enabled = true;
        self.region_inversion_enabled = false;
        self.dirty = true;
        self.invalidate_processed_preview_cache();
        self.processed_batch_active = true;
        self.transition_lifecycle(
            AppLifecycleState::ProcessingLoadedSet,
            "neutral inversion requested",
        );
        self.status = self
            .tr(
                "Crop is locked; neutral negative inversion is running.",
                "クロップを基準にしてネガ反転を開始します。",
            )
            .into();
        self.request_render_current()
    }

    pub(crate) fn request_region_color_invert(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::Process, "density inversion loaded set")?;
        let mode = RegionInversionMode::Density;
        if let Err(error) = validate_region_color_invert_inputs(
            self.image_region_rect,
            self.film_base_rgb_sample,
            self.unexposed_region_rect,
            mode,
        ) {
            return Err(match error {
                RegionColorInvertValidationError::MissingImageRegion => self
                    .tr(
                        "Select an image region first.",
                        "像領域を指定してください。",
                    )
                    .to_string(),
                RegionColorInvertValidationError::MissingFilmBase => self
                    .tr(
                        "Sample WB or set a diagnostic base region first.",
                        "WB取得、または診断ベース領域の指定を先に行ってください。",
                    )
                    .to_string(),
            });
        }

        self.push_current_undo_snapshot();
        self.controls.region_density.inversion_mode = mode;
        self.inversion_enabled = false;
        self.region_inversion_enabled = true;
        self.dirty = true;
        self.invalidate_processed_preview_cache();
        self.processed_batch_active = true;
        self.transition_lifecycle(
            AppLifecycleState::ProcessingLoadedSet,
            "region inversion requested",
        );
        self.status = format!(
            "{} {}",
            self.tr("Region diagnostic mode:", "領域診断モード:"),
            mode.label()
        );
        self.request_render_current()
    }

    pub(crate) fn request_simple_color_invert(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::Process, "simple inversion")?;
        if self.region_inversion_enabled
            && self.controls.region_density.inversion_mode == RegionInversionMode::Simple
        {
            self.push_current_undo_snapshot();
            self.region_inversion_enabled = false;
            self.dirty = true;
            self.invalidate_processed_preview_cache();
            self.status = self
                .tr("Simple transform was disabled.", "単純変換を解除しました。")
                .into();
            return self.request_render_current();
        }

        self.push_current_undo_snapshot();
        if self.image_region_rect.is_none() {
            self.image_region_rect = Some([0.0, 0.0, 1.0, 1.0]);
        }
        self.inversion_enabled = false;
        self.region_inversion_enabled = true;
        self.controls.region_density.inversion_mode = RegionInversionMode::Simple;
        self.dirty = true;
        self.invalidate_processed_preview_cache();
        self.processed_batch_active = true;
        self.transition_lifecycle(
            AppLifecycleState::ProcessingLoadedSet,
            "simple inversion requested",
        );
        self.status = self
            .tr(
                "Simple inversion transform is running for render diagnostics.",
                "描画切り分け用の単純変換を実行します。",
            )
            .into();
        self.request_render_current()
    }

    pub(crate) fn request_export_inversion_diagnostics(&mut self) -> Result<(), String> {
        let input_path = self.input_path.clone().ok_or_else(|| {
            self.tr("No image loaded.", "画像が読み込まれていません。")
                .to_string()
        })?;
        let image_region = self.image_region_rect.ok_or_else(|| {
            self.tr(
                "Select an image region first.",
                "像領域を指定してください。",
            )
            .to_string()
        })?;
        let base_region = self.unexposed_region_rect.ok_or_else(|| {
            self.tr(
                "Set a diagnostic base region first.",
                "診断ベース領域を指定してください。",
            )
            .to_string()
        })?;
        let output_root = self.output_root()?;

        let source = silverturn_app::load_image(&input_path).map_err(|err| {
            format!(
                "{} {}",
                self.tr(
                    "Failed to inspect source image for diagnostics:",
                    "診断用の元画像確認に失敗しました:"
                ),
                err
            )
        })?;
        let output_dir = unique_diagnostics_dir(&output_root, &input_path);
        let request = InversionDiagnosticsRequest {
            input: Some(input_path.clone()),
            output: Some(output_dir.clone()),
            base_area: Some(normalized_rect_to_diagnostic_rect(
                base_region,
                source.width(),
                source.height(),
            )),
            image_area: Some(normalized_rect_to_diagnostic_rect(
                image_region,
                source.width(),
                source.height(),
            )),
            crop: None,
            input_mode: Some(DiagnosticInputMode::RgbLinear),
            cfa_pattern: None,
            channel_order: Default::default(),
            try_all_channel_orders: false,
            black_level: DiagnosticLevel::Auto,
            white_level: DiagnosticLevel::Auto,
            bit_depth: DiagnosticBitDepth::Auto,
            epsilon: 1.0e-6,
            black_percentile: self.controls.region_density.density_black_percentile,
            white_percentile: self.controls.region_density.density_white_percentile,
            exclude_areas: Vec::new(),
            exclude_mask: None,
            save_float_arrays: true,
            zip: true,
            overwrite: false,
            legacy_compare: false,
            legacy_k: 1.0,
            render_preset: Some(
                self.controls
                    .region_density
                    .render_preset
                    .label()
                    .to_string(),
            ),
            render_contrast: Some(self.controls.region_density.render_contrast),
            render_saturation: Some(self.controls.region_density.render_saturation),
            tone_curve: Some(
                self.controls
                    .region_density
                    .tone_curve_mode
                    .label()
                    .to_string(),
            ),
            gamut_mode: Some(self.controls.region_density.gamut_mode.label().to_string()),
            wb_density_policy: Some(
                self.controls
                    .region_density
                    .wb_density_policy
                    .label()
                    .to_string(),
            ),
            noise_preset: Some(
                self.controls
                    .region_density
                    .noise_preset
                    .label()
                    .to_string(),
            ),
            luma_denoise_strength: Some(self.controls.region_density.luma_denoise_strength),
            chroma_denoise_strength: Some(self.controls.region_density.chroma_denoise_strength),
            denoise_radius: Some(self.controls.region_density.denoise_radius),
            denoise_spatial_sigma: Some(self.controls.region_density.denoise_spatial_sigma),
            denoise_range_sigma: Some(self.controls.region_density.denoise_range_sigma),
            edge_protection: Some(self.controls.region_density.edge_protection),
            gpu_mode: None,
            use_gpu_display: None,
            use_gpu_processing: None,
            use_gpu_export: None,
            processing_backend: None,
            export_backend: None,
            display_backend: None,
            gpu_index: None,
            prefer_high_performance_gpu: None,
            force_gpu_name: None,
            compare_cpu_gpu: true,
            gpu_dump_intermediates: false,
            gpu_benchmark: false,
            tile_size: None,
            tile_halo: None,
            config: None,
        };

        self.status = self
            .tr(
                "Writing inversion diagnostics...",
                "反転診断一式を書き出しています...",
            )
            .into();
        silverturn_app::run_inversion_diagnostics(request).map_err(|err| {
            format!(
                "{} {}",
                self.tr(
                    "Failed to write inversion diagnostics:",
                    "反転診断の書き出しに失敗しました:"
                ),
                err
            )
        })?;
        self.status = format!(
            "{} {}",
            self.tr(
                "Inversion diagnostics written:",
                "反転診断を書き出しました:"
            ),
            output_dir.display()
        );
        Ok(())
    }

    fn upload_texture_from_preview(
        &mut self,
        ctx: &egui::Context,
        preview: &ImageBuffer,
        name_prefix: &str,
    ) -> TextureHandle {
        let color_image = color_image_from_buffer(preview);
        let name = format!("{}-{}", name_prefix, self.texture_revision);
        self.texture_revision += 1;
        ctx.load_texture(name, color_image, TextureOptions::LINEAR)
    }
}

// =============================================================================
// 5. Export queue
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn request_export_current(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::Export, "export current")?;
        self.store_current_edit_controls();
        let input_path = self.input_path.clone().ok_or_else(|| {
            self.tr("No image loaded.", "画像が読み込まれていません。")
                .to_string()
        })?;
        let output_root = self.output_root()?;
        let (output_dir, name_style) = if let Some(folder) = &self.current_watch_job {
            let baked_dir = baked_folder_output_dir(&output_root, folder);
            self.ensure_output_directory(&baked_dir)?;
            (baked_dir, BatchNameStyle::SourceStem)
        } else if self.loaded_files.len() == 1 {
            self.ensure_output_directory(&output_root)?;
            (output_root, BatchNameStyle::BakedSingle)
        } else {
            self.ensure_output_directory(&output_root)?;
            (output_root, BatchNameStyle::Positive)
        };
        let formats = self.save_formats.enabled_formats();
        for format in formats {
            let request_id = self.next_request_id();
            let output_name = build_output_file_name_with_style(&input_path, format, name_style);
            let controls =
                export_controls_for_path(&self.per_image_controls, &input_path, self.controls);
            self.queue_export_job(QueuedExportJob {
                request: ExportRequest::ExportBatch {
                    request_id,
                    files: vec![input_path.clone()],
                    output_dir: output_dir.clone(),
                    config: build_config_from_controls(controls),
                    flip_horizontal: controls.flip_horizontal,
                    crop_rect: self.shared_crop_rect,
                    clone_operations: self.clone_operations_for_path(&input_path),
                    heal_operations: self.heal_operations_for_path(&input_path),
                    format,
                    export_display_gamma: self.export_display_gamma,
                    export_resolution: self.export_resolution,
                    name_style,
                },
                label: format!("{} {}", self.tr("Exporting", "書き出し中"), output_name),
                progress: Some((0, 1, String::new())),
                watch_job: None,
            })?;
        }
        Ok(())
    }

    pub(crate) fn request_export_loaded(&mut self) -> Result<(), String> {
        self.require_action(UiActionKind::Export, "export loaded set")?;
        self.store_current_edit_controls();
        if self.loaded_files.is_empty() {
            return Err(self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string());
        }

        let output_root = self.output_root()?;
        let total = self.loaded_files.len();
        let active_watch_job = self.current_watch_job.clone();
        let (output_dir, name_style, export_label) = if let Some(folder) = &active_watch_job {
            let baked_dir = baked_folder_output_dir(&output_root, folder);
            self.ensure_output_directory(&baked_dir)?;
            (
                baked_dir,
                BatchNameStyle::SourceStem,
                format!(
                    "{} {}",
                    self.tr("Exporting folder", "フォルダを書き出し中"),
                    short_display_name(folder)
                ),
            )
        } else {
            self.ensure_output_directory(&output_root)?;
            (
                output_root.clone(),
                BatchNameStyle::Positive,
                format!(
                    "{} {} {}",
                    self.tr("Exporting", "書き出し中"),
                    total,
                    self.tr("image(s)", "枚")
                ),
            )
        };
        let formats = self.save_formats.enabled_formats();
        let loaded_image_ids = self.loaded_image_ids();
        for format in formats {
            if loaded_export_controls_match_current(
                &self.loaded_files,
                &self.per_image_controls,
                self.controls,
            ) && loaded_export_clone_operations_are_empty(
                &loaded_image_ids,
                &self.per_image_clone_operations,
            ) && loaded_export_heal_operations_are_empty(
                &loaded_image_ids,
                &self.per_image_heal_operations,
            ) {
                let request_id = self.next_request_id();
                self.queue_export_job(QueuedExportJob {
                    request: ExportRequest::ExportBatch {
                        request_id,
                        files: self.loaded_files.clone(),
                        output_dir: output_dir.clone(),
                        config: self.build_config(),
                        flip_horizontal: self.controls.flip_horizontal,
                        crop_rect: self.shared_crop_rect,
                        clone_operations: Vec::new(),
                        heal_operations: Vec::new(),
                        format,
                        export_display_gamma: self.export_display_gamma,
                        export_resolution: self.export_resolution,
                        name_style,
                    },
                    label: format!("{} [{}]", export_label, format.label()),
                    progress: Some((0, total, String::new())),
                    watch_job: active_watch_job.clone(),
                })?;
            } else {
                for file in self.loaded_files.clone() {
                    let request_id = self.next_request_id();
                    let controls =
                        export_controls_for_path(&self.per_image_controls, &file, self.controls);
                    self.queue_export_job(QueuedExportJob {
                        request: ExportRequest::ExportBatch {
                            request_id,
                            files: vec![file.clone()],
                            output_dir: output_dir.clone(),
                            config: build_config_from_controls(controls),
                            flip_horizontal: controls.flip_horizontal,
                            crop_rect: self.shared_crop_rect,
                            clone_operations: self.clone_operations_for_path(&file),
                            heal_operations: self.heal_operations_for_path(&file),
                            format,
                            export_display_gamma: self.export_display_gamma,
                            export_resolution: self.export_resolution,
                            name_style,
                        },
                        label: format!(
                            "{} {} [{}]",
                            self.tr("Exporting", "書き出し中"),
                            short_display_name(&file),
                            format.label()
                        ),
                        progress: Some((0, 1, String::new())),
                        watch_job: active_watch_job.clone(),
                    })?;
                }
            }
        }
        if active_watch_job.is_some() {
            let _ = self.select_oldest_pending_watch_job(None);
        }
        Ok(())
    }

    fn queue_export_job(&mut self, job: QueuedExportJob) -> Result<(), String> {
        let queued_label = job.label.clone();
        self.export_queue.push_back(job);
        if self.export_busy.is_none() {
            self.start_next_export_job()?;
        } else {
            self.status = format!(
                "{} {}",
                self.tr("Queued export:", "書き出しを待機列に追加:"),
                queued_label
            );
        }
        Ok(())
    }

    fn start_next_export_job(&mut self) -> Result<(), String> {
        if self.export_busy.is_some() {
            return Ok(());
        }
        let Some(job) = self.export_queue.pop_front() else {
            return Ok(());
        };
        let request_id = export_request_id(&job.request);
        let label = job.label.clone();
        let progress = job.progress.clone();
        let watch_job = job.watch_job.clone();
        let backend_command = match &job.request {
            ExportRequest::ExportBatch {
                request_id,
                files,
                output_dir,
                config,
                flip_horizontal,
                crop_rect,
                clone_operations,
                heal_operations,
                format,
                export_display_gamma,
                export_resolution,
                name_style,
            } => BackendCommand::QueueExport {
                request_id: *request_id,
                files: files.clone(),
                output_dir: output_dir.clone(),
                roll_profile: self.current_roll_profile(),
                recipe: recipe_from_config(
                    config,
                    *flip_horizontal,
                    *crop_rect,
                    clone_operations,
                    heal_operations,
                ),
                export_spec: ExportSpec {
                    color_metadata: ExportColorMetadata::SidecarJson,
                    resolution: *export_resolution,
                    ..ExportSpec::from_display_gamma(*export_display_gamma)
                },
                format: format.to_backend(),
                name_style: name_style.to_backend(),
            },
        };
        self.backend.submit(backend_command).map_err(|_| {
            self.tr(
                "Processing backend is not available.",
                "処理バックエンドが利用できません。",
            )
            .to_string()
        })?;
        self.export_busy = Some(ExportBusyState {
            request_id,
            label: label.clone(),
            progress,
            watch_job,
        });
        self.transition_lifecycle(AppLifecycleState::Exporting, "export job started");
        self.status = format!("{} {}", self.tr("High load:", "高負荷処理中:"), label);
        Ok(())
    }

    pub(crate) fn output_root(&self) -> Result<PathBuf, String> {
        self.output_dir.clone().ok_or_else(|| {
            self.tr(
                "Choose an output folder first.",
                "先に出力フォルダを選択してください。",
            )
            .to_string()
        })
    }

    fn ensure_output_directory(&self, output_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(output_dir).map_err(|err| {
            format!(
                "{} {}: {}",
                self.tr(
                    "Failed to create output folder",
                    "出力フォルダを作成できませんでした"
                ),
                output_dir.display(),
                err
            )
        })
    }
}

// =============================================================================
// 6. WB sampling
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn request_white_balance_sample(
        &mut self,
        normalized_x: f32,
        normalized_y: f32,
    ) -> Result<(), String> {
        self.require_action(UiActionKind::SelectRegion, "sample WB")?;
        let input_path = self.input_path.clone().ok_or_else(|| {
            self.tr(
                "Open an image before sampling white balance.",
                "WBスポイトの前に画像を読み込んでください。",
            )
            .to_string()
        })?;

        if self.render_busy.is_some() {
            return Err(self
                .tr(
                    "Wait for the current image operation to finish before sampling WB.",
                    "現在の画像処理が終わってからWBを取得してください。",
                )
                .to_string());
        }

        let scale = self.build_config().tuning.wb_adjust_axis_scale;
        let request_id = self.next_request_id();
        self.render_busy = Some(RenderBusyState {
            request_id,
            label: self
                .tr("Sampling WB from original source", "元ソースからWBを取得中")
                .into(),
            kind: RenderBusyKind::WhiteBalanceSample,
            preview_job_id: None,
            preview_cache_key: None,
        });
        let mut sample_recipe = self.build_recipe();
        // WB sampling must come from the source-derived image, not from an already
        // inverted/tone-adjusted preview. Keep geometry so preview coordinates stay
        // meaningful, but remove tone controls from the sample path.
        sample_recipe.exposure_ev = 0.0;
        sample_recipe.temp = 0.0;
        sample_recipe.tint = 0.0;
        sample_recipe.contrast = 0.0;
        self.backend
            .submit(BackendCommand::SampleWhiteBalance {
                request_id,
                path: input_path,
                roll_profile: RollProfile::passthrough_preview(),
                recipe: sample_recipe,
                export_spec: ExportSpec::from_display_gamma(self.export_display_gamma),
                normalized_x,
                normalized_y,
                radius: WB_SAMPLE_RADIUS,
                axis_scale: scale,
            })
            .map_err(|_| {
                self.render_busy = None;
                self.tr(
                    "Processing backend is not available.",
                    "処理バックエンドが利用できません。",
                )
                .to_string()
            })?;

        self.status = self
            .tr(
                "High load: sampling WB from original source",
                "高負荷処理中: 元ソースからWBを取得中",
            )
            .into();
        Ok(())
    }

    fn finish_white_balance_sample(
        &mut self,
        sample_rgb: [f32; 3],
        delta_temp: f32,
        delta_tint: f32,
    ) -> Result<(), String> {
        self.render_busy = None;
        self.push_current_undo_snapshot();
        // The picker in the density panel samples the unexposed film base. Applying
        // the same sample as an edit-layer Temp/Tint delta double-corrects the base
        // normalization and can push negatives toward blue/cyan.
        self.wb_picker_active = false;
        self.film_base_rgb_sample = Self::sanitize_film_base_wb_sample(sample_rgb);
        self.unexposed_region_rect = None;
        self.dirty = true;
        self.invalidate_processed_preview_cache();
        let should_rerender_processed =
            self.show_processed_preview || self.region_inversion_enabled;
        if should_rerender_processed {
            self.transition_lifecycle(
                AppLifecycleState::ProcessingLoadedSet,
                "film-base WB resampled; processed set refresh requested",
            );
        } else {
            self.transition_lifecycle(
                AppLifecycleState::WaitingForRegionAndBaseSelection,
                "film-base WB sampled",
            );
        }
        self.status = format!(
            "{} {} Temp {:+.2}, Tint {:+.2}. {}",
            self.tr("Sampled film-base WB.", "フィルムベースWBを取得しました。"),
            self.tr(
                "Edit WB unchanged; suggested delta:",
                "編集WBは変更しません。推定差分:"
            ),
            delta_temp,
            delta_tint,
            self.tr(
                "Press Run D -> P Inversion to process.",
                "D→P反転を押すと処理を開始します。"
            )
        );
        if should_rerender_processed {
            self.processed_batch_active = true;
            self.request_render_current()?;
        }
        Ok(())
    }

    pub(crate) fn toggle_wb_picker(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::SelectRegion, "toggle WB picker") {
            self.status = err;
            return;
        }
        self.push_current_undo_snapshot();
        self.wb_picker_active = !self.wb_picker_active;
        if self.wb_picker_active {
            self.film_base_picker_active = false;
            self.clone_brush_active = false;
            self.clone_source_point = None;
        }
        self.status = if self.wb_picker_active {
            self.tr(
                "Click the unexposed film-base area once to sample WB from the original source.",
                "未露光部分を一度クリックして、元ソースからWBを取得してください。",
            )
            .into()
        } else {
            self.tr(
                "WB eyedropper cancelled.",
                "WBスポイトをキャンセルしました。",
            )
            .into()
        };
    }

    pub(crate) fn toggle_clone_brush(&mut self) {
        if let Err(err) = self.require_action(UiActionKind::EditCurrent, "toggle clone brush") {
            self.status = err;
            return;
        }
        self.clone_brush_active = !self.clone_brush_active;
        if self.clone_brush_active {
            self.wb_picker_active = false;
            self.film_base_picker_active = false;
        } else {
            self.clone_source_point = None;
            self.active_clone_stroke = None;
        }
        self.status = if self.clone_brush_active {
            self.tr(
                "Retouch brush: choose Clone or Heal, click a clean source point, then click dust spots.",
                "補修ブラシ: 複製またはヒールを選び、きれいな補修元をクリックしてから埃の場所をクリックしてください。",
            )
            .into()
        } else {
            self.tr("Retouch brush cancelled.", "補修ブラシを終了しました。")
                .into()
        };
    }

    fn reset_clone_source_point(&mut self) {
        self.clone_source_point = None;
        self.active_clone_stroke = None;
        self.status = self
            .tr(
                "Retouch source cleared. Click a new clean source point.",
                "補修元を解除しました。新しいきれいな補修元をクリックしてください。",
            )
            .into();
    }

    fn clear_current_clone_operations(&mut self) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        if self
            .per_image_clone_operations
            .get(&image_id)
            .map_or(true, Vec::is_empty)
            && self
                .per_image_heal_operations
                .get(&image_id)
                .map_or(true, Vec::is_empty)
        {
            return;
        }
        self.push_current_undo_snapshot();
        self.per_image_clone_operations.remove(&image_id);
        self.per_image_heal_operations.remove(&image_id);
        self.selected_clone_operation_id = None;
        self.selected_retouch_target = None;
        self.active_clone_stroke = None;
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        if self.show_processed_preview {
            let _ = self.request_render_current();
        }
        self.status = self
            .tr(
                "Clone operations cleared for the current image.",
                "現在の画像の複製ブラシ操作を消去しました。",
            )
            .into();
    }

    fn select_clone_operation(&mut self, operation_id: OperationId) {
        if self
            .current_clone_operations()
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.status = format!(
                "{} #{}",
                self.tr("Selected clone operation", "複製操作を選択しました"),
                operation_id.0
            );
        } else if self
            .current_heal_operations()
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.status = format!(
                "{} #{}",
                self.tr("Selected heal operation", "ヒール操作を選択しました"),
                operation_id.0
            );
        }
    }

    fn select_clone_stroke(&mut self, stroke_id: CloneStrokeId) {
        let operations = self.current_clone_operations();
        let count = clone_operations_for_stroke(&operations, stroke_id).len();
        if count > 0 {
            self.selected_clone_operation_id = None;
            self.selected_retouch_target = Some(SelectedRetouchTarget::Stroke(stroke_id));
            self.status = format!(
                "{} #{} ({} {})",
                self.tr("Selected clone stroke", "複製ストロークを選択しました"),
                stroke_id.get(),
                count,
                self.tr("stamps", "点")
            );
        }
    }

    fn delete_selected_clone_operation(&mut self) {
        let Some(operation_id) = self.selected_clone_operation_id else {
            return;
        };
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operations) = self.per_image_clone_operations.get(&image_id) else {
            self.selected_clone_operation_id = None;
            self.selected_retouch_target = None;
            return;
        };
        if !operations
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = None;
            self.selected_retouch_target = None;
            return;
        }

        self.push_current_undo_snapshot();
        let mut remove_path_entry = false;
        if let Some(operations) = self.per_image_clone_operations.get_mut(&image_id) {
            operations.retain(|operation| operation.id != operation_id);
            if operations.is_empty() {
                remove_path_entry = true;
            }
        }
        if remove_path_entry {
            self.per_image_clone_operations.remove(&image_id);
        }
        self.selected_clone_operation_id = None;
        self.selected_retouch_target = None;
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        if self.show_processed_preview {
            let _ = self.request_render_current();
        }
        self.status = self
            .tr(
                "Selected clone operation deleted.",
                "選択中の複製操作を削除しました。",
            )
            .into();
    }

    fn delete_selected_heal_operation(&mut self) {
        let Some(operation_id) = self.selected_clone_operation_id else {
            return;
        };
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operations) = self.per_image_heal_operations.get(&image_id) else {
            self.selected_clone_operation_id = None;
            self.selected_retouch_target = None;
            return;
        };
        if !operations
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = None;
            self.selected_retouch_target = None;
            return;
        }

        self.push_current_undo_snapshot();
        let mut remove_path_entry = false;
        if let Some(operations) = self.per_image_heal_operations.get_mut(&image_id) {
            operations.retain(|operation| operation.id != operation_id);
            if operations.is_empty() {
                remove_path_entry = true;
            }
        }
        if remove_path_entry {
            self.per_image_heal_operations.remove(&image_id);
        }
        self.selected_clone_operation_id = None;
        self.selected_retouch_target = None;
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        self.show_processed_preview = true;
        if self.show_processed_preview {
            let _ = self.request_render_current();
        }
        self.status = self
            .tr(
                "Selected heal operation deleted.",
                "選択中のヒール操作を削除しました。",
            )
            .into();
    }

    fn delete_retouch_operation(&mut self, operation_id: OperationId) {
        if self
            .current_clone_operations()
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.delete_selected_clone_operation();
        } else if self
            .current_heal_operations()
            .iter()
            .any(|operation| operation.id == operation_id)
        {
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.delete_selected_heal_operation();
        }
    }

    fn set_retouch_operation_enabled(&mut self, operation_id: OperationId, enabled: bool) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let clone_changed = self
            .per_image_clone_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation.id == operation_id)
            })
            .is_some_and(|operation| operation.enabled != enabled);
        let heal_changed = self
            .per_image_heal_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation.id == operation_id)
            })
            .is_some_and(|operation| operation.enabled != enabled);
        if !clone_changed && !heal_changed {
            return;
        }

        self.push_current_undo_snapshot();
        if clone_changed {
            if let Some(operation) =
                self.per_image_clone_operations
                    .get_mut(&image_id)
                    .and_then(|operations| {
                        operations
                            .iter_mut()
                            .find(|operation| operation.id == operation_id)
                    })
            {
                operation.enabled = enabled;
            }
        } else if let Some(operation) =
            self.per_image_heal_operations
                .get_mut(&image_id)
                .and_then(|operations| {
                    operations
                        .iter_mut()
                        .find(|operation| operation.id == operation_id)
                })
        {
            operation.enabled = enabled;
        }
        self.selected_clone_operation_id = Some(operation_id);
        self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
        self.mark_clone_operations_changed();
        if let Err(err) = self.request_render_current() {
            self.status = err;
        } else {
            self.status = if enabled {
                self.tr("Retouch operation enabled.", "補修操作を表示しました。")
            } else {
                self.tr("Retouch operation hidden.", "補修操作を非表示にしました。")
            }
            .into();
        }
    }

    fn move_retouch_operation(
        &mut self,
        operation_id: OperationId,
        direction: RetouchOperationMove,
    ) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        if let Some(index) = self
            .per_image_clone_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .position(|operation| operation.id == operation_id)
            })
        {
            let Some(target_index) = retouch_move_target(
                index,
                self.per_image_clone_operations[&image_id].len(),
                direction,
            ) else {
                return;
            };
            self.push_current_undo_snapshot();
            if let Some(operations) = self.per_image_clone_operations.get_mut(&image_id) {
                operations.swap(index, target_index);
            }
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.mark_clone_operations_changed();
            if let Err(err) = self.request_render_current() {
                self.status = err;
            }
            return;
        }
        if let Some(index) = self
            .per_image_heal_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .position(|operation| operation.id == operation_id)
            })
        {
            let Some(target_index) = retouch_move_target(
                index,
                self.per_image_heal_operations[&image_id].len(),
                direction,
            ) else {
                return;
            };
            self.push_current_undo_snapshot();
            if let Some(operations) = self.per_image_heal_operations.get_mut(&image_id) {
                operations.swap(index, target_index);
            }
            self.selected_clone_operation_id = Some(operation_id);
            self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(operation_id));
            self.mark_clone_operations_changed();
            if let Err(err) = self.request_render_current() {
                self.status = err;
            }
        }
    }

    fn delete_selected_clone_stroke(&mut self) {
        let Some(SelectedRetouchTarget::Stroke(stroke_id)) = self.selected_retouch_target else {
            return;
        };
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operations) = self.per_image_clone_operations.get(&image_id) else {
            self.selected_retouch_target = None;
            return;
        };
        if !contains_clone_stroke(operations, stroke_id) {
            self.selected_retouch_target = None;
            return;
        }

        self.push_current_undo_snapshot();
        let mut removed_count = 0usize;
        let mut remove_path_entry = false;
        if let Some(operations) = self.per_image_clone_operations.get_mut(&image_id) {
            removed_count = remove_clone_stroke(operations, stroke_id).len();
            if operations.is_empty() {
                remove_path_entry = true;
            }
        }
        if remove_path_entry {
            self.per_image_clone_operations.remove(&image_id);
        }
        self.selected_clone_operation_id = None;
        self.selected_retouch_target = None;
        self.mark_clone_operations_changed();
        if let Err(err) = self.request_render_current() {
            self.status = err;
        } else {
            self.status = format!(
                "{} #{} ({} {})",
                self.tr("Deleted clone stroke", "複製ストロークを削除しました"),
                stroke_id.get(),
                removed_count,
                self.tr("stamps", "点")
            );
        }
    }

    fn update_selected_clone_operation(&mut self, updated: CloneOperation) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operation_id) = self.selected_clone_operation_id else {
            return;
        };
        if updated.id != operation_id {
            return;
        }
        let updated = updated.normalized();
        let Some(operations) = self.per_image_clone_operations.get_mut(&image_id) else {
            return;
        };
        if !replace_clone_operation(operations, updated) {
            return;
        }
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        self.show_processed_preview = true;
        if let Err(err) = self.request_render_current() {
            self.status = err;
        }
    }

    fn update_selected_heal_operation(&mut self, updated: HealOperation) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operation_id) = self.selected_clone_operation_id else {
            return;
        };
        if updated.id != operation_id {
            return;
        }
        let updated = updated.normalized();
        let Some(operations) = self.per_image_heal_operations.get_mut(&image_id) else {
            return;
        };
        if !replace_heal_operation(operations, updated) {
            return;
        }
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        self.show_processed_preview = true;
        if let Err(err) = self.request_render_current() {
            self.status = err;
        }
    }

    fn update_selected_clone_stroke(
        &mut self,
        stroke_id: CloneStrokeId,
        radius: f32,
        feather: f32,
        opacity: f32,
    ) {
        if self.selected_retouch_target != Some(SelectedRetouchTarget::Stroke(stroke_id)) {
            return;
        }
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        let Some(operations) = self.per_image_clone_operations.get_mut(&image_id) else {
            return;
        };
        let updated_count = update_clone_stroke(operations, stroke_id, |operation| {
            operation.radius = radius.clamp(0.0005, 0.5);
            operation.feather = feather.clamp(0.0, 1.0);
            operation.opacity = opacity.clamp(0.0, 1.0);
        });
        if updated_count == 0 {
            self.selected_retouch_target = None;
            return;
        }
        self.mark_clone_operations_changed();
        if let Err(err) = self.request_render_current() {
            self.status = err;
        }
    }

    fn move_clone_operation_handle(
        &mut self,
        operation_id: OperationId,
        handle: CloneHandleKind,
        point: (f32, f32),
        checkpoint_undo: bool,
    ) {
        let Some(image_id) = self.current_image_id() else {
            return;
        };
        if !matches!(
            self.selected_retouch_target,
            Some(SelectedRetouchTarget::Operation(id)) if id == operation_id
        ) {
            return;
        }
        if self.selected_clone_operation_id != Some(operation_id) {
            self.select_clone_operation(operation_id);
        }
        if let Some(operation) = self
            .per_image_clone_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation.id == operation_id)
            })
            .cloned()
        {
            if checkpoint_undo {
                self.push_current_undo_snapshot();
            }
            let mut updated = operation;
            match handle {
                CloneHandleKind::Source => {
                    updated.source_x = point.0.clamp(0.0, 1.0);
                    updated.source_y = point.1.clamp(0.0, 1.0);
                    self.clone_source_point = Some((updated.source_x, updated.source_y));
                }
                CloneHandleKind::Target => {
                    updated.target_x = point.0.clamp(0.0, 1.0);
                    updated.target_y = point.1.clamp(0.0, 1.0);
                }
            }
            self.update_selected_clone_operation(updated);
            return;
        }
        let Some(operation) = self
            .per_image_heal_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation.id == operation_id)
            })
            .cloned()
        else {
            return;
        };
        if checkpoint_undo {
            self.push_current_undo_snapshot();
        }
        let mut updated = operation;
        match handle {
            CloneHandleKind::Source => {
                updated.source_x = point.0.clamp(0.0, 1.0);
                updated.source_y = point.1.clamp(0.0, 1.0);
                self.clone_source_point = Some((updated.source_x, updated.source_y));
            }
            CloneHandleKind::Target => {
                updated.target_x = point.0.clamp(0.0, 1.0);
                updated.target_y = point.1.clamp(0.0, 1.0);
            }
        }
        self.update_selected_heal_operation(updated);
    }

    fn next_clone_operation_id(&mut self) -> OperationId {
        let id = OperationId(self.next_clone_operation_id);
        self.next_clone_operation_id = self.next_clone_operation_id.saturating_add(1);
        id
    }

    fn next_clone_stroke_id(&mut self) -> CloneStrokeId {
        let id = CloneStrokeId::new(self.next_clone_stroke_id);
        self.next_clone_stroke_id = self.next_clone_stroke_id.saturating_add(1);
        id
    }

    fn active_clone_spacing(&self) -> f32 {
        (self.clone_brush_radius
            * self.clone_brush_spacing_ratio.clamp(
                MIN_CLONE_STROKE_SPACING_RATIO,
                MAX_CLONE_STROKE_SPACING_RATIO,
            ))
        .max(0.001)
    }

    fn make_clone_operation(
        &mut self,
        target: (f32, f32),
        source: (f32, f32),
        stroke_id: Option<CloneStrokeId>,
        stroke_index: Option<u32>,
    ) -> CloneOperation {
        CloneOperation {
            id: self.next_clone_operation_id(),
            enabled: true,
            image_id: self.image_store.selected_id().map(|id| id.as_u64()),
            stroke_id,
            stroke_index,
            target_x: target.0,
            target_y: target.1,
            source_x: source.0,
            source_y: source.1,
            radius: self.clone_brush_radius,
            feather: self.clone_brush_feather,
            opacity: self.clone_brush_opacity,
            algorithm_version: 1,
        }
        .normalized()
    }

    fn make_heal_operation(
        &mut self,
        target: (f32, f32),
        source: (f32, f32),
        stroke_id: Option<CloneStrokeId>,
        stroke_index: Option<u32>,
    ) -> HealOperation {
        HealOperation {
            id: self.next_clone_operation_id(),
            enabled: true,
            image_id: self.image_store.selected_id().map(|id| id.as_u64()),
            stroke_id,
            stroke_index,
            target_x: target.0,
            target_y: target.1,
            source_x: source.0,
            source_y: source.1,
            radius: self.clone_brush_radius,
            feather: self.clone_brush_feather,
            opacity: self.clone_brush_opacity,
            algorithm_version: 1,
        }
        .normalized()
    }

    fn push_clone_operation_for_path(
        &mut self,
        path: &Path,
        operation: CloneOperation,
    ) -> OperationId {
        let id = operation.id;
        let Some(image_id) = self.image_id_for_path(path) else {
            return id;
        };
        self.per_image_clone_operations
            .entry(image_id)
            .or_default()
            .push(operation);
        self.selected_clone_operation_id = Some(id);
        self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(id));
        id
    }

    fn push_heal_operation_for_path(
        &mut self,
        path: &Path,
        operation: HealOperation,
    ) -> OperationId {
        let id = operation.id;
        let Some(image_id) = self.image_id_for_path(path) else {
            return id;
        };
        self.per_image_heal_operations
            .entry(image_id)
            .or_default()
            .push(operation);
        self.selected_clone_operation_id = Some(id);
        self.selected_retouch_target = Some(SelectedRetouchTarget::Operation(id));
        id
    }

    fn mark_clone_operations_changed(&mut self) {
        self.invalidate_current_processed_preview_cache();
        self.dirty = true;
        self.show_processed_preview = true;
    }

    fn sync_next_clone_ids_from_operations(&mut self) {
        let mut max_operation_id = self.next_clone_operation_id.saturating_sub(1);
        let mut max_stroke_id = self.next_clone_stroke_id.saturating_sub(1);
        for operation in self
            .per_image_clone_operations
            .values()
            .flat_map(|operations| operations.iter())
        {
            max_operation_id = max_operation_id.max(operation.id.0);
            if let Some(stroke_id) = operation.stroke_id {
                max_stroke_id = max_stroke_id.max(stroke_id.get());
            }
        }
        for operation in self
            .per_image_heal_operations
            .values()
            .flat_map(|operations| operations.iter())
        {
            max_operation_id = max_operation_id.max(operation.id.0);
            if let Some(stroke_id) = operation.stroke_id {
                max_stroke_id = max_stroke_id.max(stroke_id.get());
            }
        }
        self.next_clone_operation_id = max_operation_id.saturating_add(1).max(1);
        self.next_clone_stroke_id = max_stroke_id.saturating_add(1).max(1);
    }

    fn handle_clone_brush_click(&mut self, normalized_x: f32, normalized_y: f32) {
        if !self.clone_brush_active {
            return;
        }
        self.active_clone_stroke = None;
        let point = (normalized_x.clamp(0.0, 1.0), normalized_y.clamp(0.0, 1.0));
        let Some(path) = self.input_path.clone() else {
            self.status = self
                .tr("No image loaded.", "画像が読み込まれていません。")
                .to_string();
            return;
        };

        let Some((source_x, source_y)) = self.clone_source_point else {
            self.clone_source_point = Some(point);
            self.status = self
                .tr(
                    "Retouch source set. Click a dust spot to apply the selected retouch tool.",
                    "補修元を設定しました。埃の場所をクリックすると選択中の補修ツールを適用します。",
                )
                .into();
            return;
        };

        self.push_current_undo_snapshot();
        match self.retouch_tool {
            RetouchTool::Clone => {
                let operation = self.make_clone_operation(point, (source_x, source_y), None, None);
                self.push_clone_operation_for_path(&path, operation);
            }
            RetouchTool::Heal => {
                let operation = self.make_heal_operation(point, (source_x, source_y), None, None);
                self.push_heal_operation_for_path(&path, operation);
            }
        }
        self.mark_clone_operations_changed();
        if let Err(err) = self.request_render_current() {
            self.status = err;
        }
    }

    fn handle_clone_stroke_drag(
        &mut self,
        normalized_x: f32,
        normalized_y: f32,
        drag_started: bool,
        drag_finished: bool,
    ) {
        if !self.clone_brush_active {
            self.active_clone_stroke = None;
            return;
        }
        let target = (normalized_x.clamp(0.0, 1.0), normalized_y.clamp(0.0, 1.0));
        let Some(path) = self.input_path.clone() else {
            self.active_clone_stroke = None;
            return;
        };
        let Some(source_point) = self.clone_source_point else {
            if drag_started {
                self.clone_source_point = Some(target);
                self.status = self
                    .tr(
                        "Retouch source set. Drag or click dust spots to apply the selected retouch tool.",
                        "補修元を設定しました。ドラッグまたはクリックで埃の場所へ選択中の補修ツールを適用します。",
                    )
                    .into();
            }
            self.active_clone_stroke = None;
            return;
        };

        let mut active = if drag_started || self.active_clone_stroke.is_none() {
            self.push_current_undo_snapshot();
            let stroke_id = self.next_clone_stroke_id();
            let source_offset = (source_point.0 - target.0, source_point.1 - target.1);
            let operation_id = match self.retouch_tool {
                RetouchTool::Clone => {
                    let operation =
                        self.make_clone_operation(target, source_point, Some(stroke_id), Some(0));
                    self.push_clone_operation_for_path(&path, operation)
                }
                RetouchTool::Heal => {
                    let operation =
                        self.make_heal_operation(target, source_point, Some(stroke_id), Some(0));
                    self.push_heal_operation_for_path(&path, operation)
                }
            };
            ActiveCloneStroke {
                stroke_id,
                source_offset,
                last_stamp_target: target,
                next_stroke_index: 1,
                created_operation_ids: vec![operation_id],
            }
        } else {
            self.active_clone_stroke.take().unwrap()
        };

        let spacing = self.active_clone_spacing();
        let sampled_targets = sample_clone_stamp_targets(active.last_stamp_target, target, spacing);
        for sampled_target in sampled_targets {
            let sampled_source = (
                sampled_target.0 + active.source_offset.0,
                sampled_target.1 + active.source_offset.1,
            );
            active.last_stamp_target = sampled_target;
            if !normalized_point_in_bounds(sampled_source) {
                active.next_stroke_index = active.next_stroke_index.saturating_add(1);
                continue;
            }
            let stroke_index = active.next_stroke_index;
            active.next_stroke_index = active.next_stroke_index.saturating_add(1);
            let operation_id = match self.retouch_tool {
                RetouchTool::Clone => {
                    let operation = self.make_clone_operation(
                        sampled_target,
                        sampled_source,
                        Some(active.stroke_id),
                        Some(stroke_index),
                    );
                    self.push_clone_operation_for_path(&path, operation)
                }
                RetouchTool::Heal => {
                    let operation = self.make_heal_operation(
                        sampled_target,
                        sampled_source,
                        Some(active.stroke_id),
                        Some(stroke_index),
                    );
                    self.push_heal_operation_for_path(&path, operation)
                }
            };
            active.created_operation_ids.push(operation_id);
        }

        let created_count = active.created_operation_ids.len();
        if created_count > 0 {
            self.mark_clone_operations_changed();
        }
        if drag_finished {
            self.active_clone_stroke = None;
            if created_count > 0 {
                self.status = format!(
                    "{} {}",
                    self.tr("Clone stroke stamps", "複製ストロークのスタンプ数"),
                    created_count
                );
                if let Err(err) = self.request_render_current() {
                    self.status = err;
                }
            }
        } else {
            self.active_clone_stroke = Some(active);
        }
    }
}

// =============================================================================
// 7. Backend polling + events
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn poll_workers(&mut self, ctx: &egui::Context) {
        for event in self.backend.poll() {
            match event {
                BackendEvent::Progress { .. } => self.handle_backend_progress(event),
                BackendEvent::PreviewReady { .. }
                | BackendEvent::AutoCropReady { .. }
                | BackendEvent::WhiteBalanceSampled { .. }
                | BackendEvent::Failed { .. } => {
                    self.handle_render_response(ctx, event);
                }
                BackendEvent::ThumbnailReady { .. }
                | BackendEvent::ProcessedThumbnailReady { .. }
                | BackendEvent::ProcessedPreviewReady { .. }
                | BackendEvent::ThumbnailsFinished { .. } => {
                    self.handle_thumbnail_response(ctx, event);
                }
                BackendEvent::ExportProgress { .. } | BackendEvent::ExportFinished { .. } => {
                    self.handle_export_response(event);
                }
                BackendEvent::GpuConfigured { .. } => {}
            }
        }
    }

    fn handle_backend_progress(&mut self, event: BackendEvent) {
        let BackendEvent::Progress {
            request_id,
            stage,
            message,
        } = event
        else {
            return;
        };

        if !self.matches_render_request(request_id) {
            return;
        }

        if stage == BackendProgressStage::Cancelled {
            return;
        }

        let progress_label = match stage {
            BackendProgressStage::InspectingSource => {
                self.tr("Inspecting source", "ソースを確認中").to_string()
            }
            BackendProgressStage::DecodingProxy => {
                self.tr("Preparing proxy", "プロキシ準備中").to_string()
            }
            BackendProgressStage::DecodingSourcePreview => self
                .tr("Preparing source preview", "ソースプレビュー準備中")
                .to_string(),
            BackendProgressStage::RenderingPreview => self
                .tr("Rendering proxy preview", "プロキシプレビューをレンダー中")
                .to_string(),
            BackendProgressStage::ProcessingPreview => self
                .tr("Processing preview", "処理後プレビューを生成中")
                .to_string(),
            BackendProgressStage::RenderingTiles => self
                .tr("Composing preview tiles", "プレビュータイルを合成中")
                .to_string(),
            BackendProgressStage::GeneratingThumbnails => self
                .tr("Warming proxy cache", "プロキシキャッシュ生成中")
                .to_string(),
            BackendProgressStage::AnalyzingAutoCrop => self
                .tr("Analyzing auto crop", "自動クリップを解析中")
                .to_string(),
            BackendProgressStage::SamplingWhiteBalance => self
                .tr("Sampling WB from source", "元ソースからWBを取得中")
                .to_string(),
            BackendProgressStage::Cancelled => String::new(),
        };

        if let Some(render_busy) = &mut self.render_busy {
            if !progress_label.is_empty() {
                render_busy.label = progress_label;
            }
        }
        self.status = message;
    }

    fn handle_render_response(&mut self, ctx: &egui::Context, response: BackendEvent) {
        match response {
            BackendEvent::PreviewReady {
                request_id,
                path,
                working_image,
                display_image,
                statistics,
                timings,
                ..
            } => {
                if !self.matches_render_request(request_id) {
                    return;
                }
                let render_kind = self
                    .render_busy
                    .as_ref()
                    .map(|busy| busy.kind.clone())
                    .unwrap_or(RenderBusyKind::MainPreview);
                let thumbnail = preview_image(&display_image, MAX_THUMBNAIL_DIM);
                match render_kind {
                    RenderBusyKind::SourcePreview => {
                        self.update_source_thumbnail_texture(ctx, &path, &thumbnail);
                    }
                    RenderBusyKind::MainPreview | RenderBusyKind::ProcessedPreview => {
                        self.update_processed_thumbnail_texture(ctx, &path, &thumbnail);
                    }
                    RenderBusyKind::AutoCropAnalysis | RenderBusyKind::WhiteBalanceSample => {}
                }
                if self
                    .queued_load_path
                    .as_ref()
                    .map(|queued| queued != &path)
                    .unwrap_or(false)
                {
                    self.render_busy = None;
                    self.run_deferred_render_work();
                    return;
                }

                let summary = render_summary_from(
                    working_image.width(),
                    working_image.height(),
                    timings,
                    statistics.metrics.clone(),
                    statistics.neutral_negative_report,
                );
                match render_kind {
                    RenderBusyKind::SourcePreview => {
                        self.input_path = Some(path.clone());
                        self.source_image = Some(working_image);
                        self.source_texture =
                            Some(self.upload_texture_from_preview(ctx, &display_image, "source"));
                        self.show_processed_preview = false;
                        self.last_summary = None;
                        self.render_busy = None;
                        self.dirty = false;
                        self.status = format!(
                            "{} {} {} {} ms",
                            self.tr("Source ready:", "ソース表示準備完了:"),
                            short_display_name(&path),
                            self.tr("decoded in", "デコード完了"),
                            summary.timings.total_ms.as_millis()
                        );
                        eprintln!(
                            "silverturn::pipeline event=sourceDisplayed path=\"{}\" detail=\"source preview\"",
                            path.display()
                        );
                        if matches!(
                            self.lifecycle_state,
                            AppLifecycleState::ProcessingLoadedSet
                                | AppLifecycleState::ApplyingCurrentEditToAll
                                | AppLifecycleState::Exporting
                        ) {
                            // Navigation is allowed during long jobs so the UI can show
                            // cached/source thumbnails, but a source-preview completion must
                            // not collapse the active job state.
                        } else {
                            self.transition_lifecycle(
                                AppLifecycleState::SourceReady,
                                "source preview ready",
                            );
                        }
                        self.run_deferred_render_work();
                    }
                    RenderBusyKind::MainPreview | RenderBusyKind::ProcessedPreview => {
                        if !self.current_render_preview_key_matches(&path) {
                            let stale_job_id = self
                                .render_busy
                                .as_ref()
                                .and_then(|state| state.preview_job_id)
                                .map(PreviewJobId::get);
                            self.render_busy = None;
                            self.status = self
                                .tr(
                                    "Stale processed preview result ignored.",
                                    "古い処理後プレビュー結果を破棄しました。",
                                )
                                .into();
                            if let Some(job_id) = stale_job_id {
                                self.status.push_str(&format!(" job={job_id}"));
                            }
                            self.run_deferred_render_work();
                            return;
                        }
                        self.input_path = Some(path.clone());
                        let processed_texture =
                            self.upload_texture_from_preview(ctx, &display_image, "processed");
                        self.processed_image = Some(working_image.clone());
                        self.processed_texture = Some(processed_texture.clone());
                        self.source_image = None;
                        self.source_texture = None;
                        self.show_processed_preview = true;
                        self.last_summary = Some(summary.clone());
                        self.record_perf_sample(
                            &summary,
                            working_image.width(),
                            working_image.height(),
                            short_display_name(&path),
                        );
                        self.store_processed_preview_cache(
                            path.clone(),
                            working_image,
                            processed_texture,
                            summary.clone(),
                        );
                        self.render_busy = None;
                        self.dirty = false;
                        let gpu_status = production_gpu_status_label(
                            &summary,
                            self.ui_language,
                            self.gpu_backend,
                        );
                        let gpu_detail = production_gpu_detail(&summary);
                        self.status = format!(
                            "{} {} {} {} ms",
                            self.tr("Processed:", "処理完了:"),
                            short_display_name(&path),
                            self.tr("rendered in", "レンダー完了"),
                            summary.timings.total_ms.as_millis()
                        );
                        if let Some(gpu_status) = gpu_status {
                            self.status.push_str(" · ");
                            self.status.push_str(gpu_status);
                        }
                        eprintln!(
                            "silverturn::pipeline event=processedDisplayed path=\"{}\" detail=\"processed preview\" gpu_detail=\"{}\"",
                            path.display(),
                            gpu_detail.as_deref().unwrap_or("none")
                        );
                        let should_queue_processed_batch = self.queued_load_path.is_none()
                            && !self.auto_crop_after_busy
                            && !self.rerender_after_busy
                            && matches!(
                                self.lifecycle_state,
                                AppLifecycleState::ProcessingLoadedSet
                                    | AppLifecycleState::ApplyingCurrentEditToAll
                            );
                        self.processed_batch_active = true;
                        if should_queue_processed_batch {
                            self.queue_processed_refresh_for_loaded_set();
                        } else {
                            self.transition_lifecycle(
                                AppLifecycleState::ProcessedReady,
                                "current processed preview ready",
                            );
                        }
                        self.run_deferred_render_work();
                    }
                    RenderBusyKind::AutoCropAnalysis => {}
                    RenderBusyKind::WhiteBalanceSample => {}
                }
            }
            BackendEvent::AutoCropReady {
                request_id,
                crop_rect,
                analyzed,
            } => {
                if !self.matches_render_request(request_id) {
                    return;
                }

                self.render_busy = None;
                if let Some(crop_rect) = crop_rect {
                    if let Err(err) = self.start_crop_edit(crop_rect, CropEditKind::Auto) {
                        self.status = err;
                    } else {
                        self.status = format!(
                            "{} {} {} {}",
                            self.tr("Auto crop analyzed", "自動クリップ候補を解析しました:"),
                            analyzed,
                            self.tr("image(s) analyzed.", "枚を解析。"),
                            self.tr(
                                "Drag the yellow crop edges, then apply.",
                                "黄色い線をドラッグしてから適用してください。"
                            )
                        );
                    }
                } else {
                    self.status = self
                        .tr(
                            "Auto crop did not find a shared trim around the frame.",
                            "共通で切れる周辺領域は見つかりませんでした。",
                        )
                        .into();
                    self.run_deferred_render_work();
                }
            }
            BackendEvent::WhiteBalanceSampled {
                request_id,
                sample_rgb,
                delta_temp,
                delta_tint,
            } => {
                if !self.matches_render_request(request_id) {
                    return;
                }

                if let Err(err) =
                    self.finish_white_balance_sample(sample_rgb, delta_temp, delta_tint)
                {
                    self.status = err;
                }
            }
            BackendEvent::Failed {
                request_id,
                message,
            } => {
                if !self.matches_render_request(request_id) {
                    return;
                }

                self.render_busy = None;
                if !message.contains("request cancelled") {
                    self.set_error_state(message);
                }
                self.run_deferred_render_work();
            }
            _ => {}
        }
    }

    fn handle_thumbnail_response(&mut self, ctx: &egui::Context, response: BackendEvent) {
        match response {
            BackendEvent::ThumbnailReady {
                content_id,
                path,
                thumbnail,
            } => {
                // Backend batch results are accepted only for the active loaded
                // content generation. Old thumbnail work may finish later and
                // must be ignored instead of repainting stale state.
                if content_id != self.loaded_content_id {
                    return;
                }
                self.update_source_thumbnail_texture(ctx, &path, &thumbnail);
            }
            BackendEvent::ProcessedThumbnailReady {
                content_id,
                path,
                thumbnail,
            } => {
                // Processed thumbnails are tied to the active processed batch,
                // not just to the path. This prevents old processed thumbnails
                // from mixing into a restored source view or a new recipe.
                if Some(content_id) != self.processed_content_id {
                    return;
                }
                self.update_processed_thumbnail_texture(ctx, &path, &thumbnail);
            }
            BackendEvent::ProcessedPreviewReady {
                content_id,
                path,
                working_image,
                display_image,
                statistics,
                timings,
                thumbnail: _,
            } => {
                // A path match is not enough for processed previews. The
                // content id guard rejects late backend results from cancelled
                // or superseded processed batches before cache insertion.
                if Some(content_id) != self.processed_content_id {
                    return;
                }
                if self.processed_preview_cache_key_for_path(&path).is_none() {
                    return;
                }
                let summary = render_summary_from(
                    working_image.width(),
                    working_image.height(),
                    timings,
                    statistics.metrics.clone(),
                    statistics.neutral_negative_report,
                );
                self.record_perf_sample(
                    &summary,
                    working_image.width(),
                    working_image.height(),
                    short_display_name(&path),
                );
                let texture = self.upload_texture_from_preview(ctx, &display_image, "processed");
                self.store_processed_preview_cache(
                    path.clone(),
                    working_image.clone(),
                    texture.clone(),
                    summary.clone(),
                );
                if self.input_path.as_deref() == Some(path.as_path()) && self.show_processed_preview
                {
                    self.processed_image = Some(working_image);
                    self.processed_texture = Some(texture);
                    self.last_summary = Some(summary.clone());
                    self.source_image = None;
                    self.source_texture = None;
                    self.dirty = false;
                }
                eprintln!(
                    "silverturn::pipeline event=processedPrefetchReady path=\"{}\" detail=\"processed preview cached\" gpu_detail=\"{}\"",
                    path.display(),
                    production_gpu_detail(&summary).as_deref().unwrap_or("none")
                );
            }
            BackendEvent::ThumbnailsFinished { content_id } => {
                if content_id != self.loaded_content_id
                    && Some(content_id) != self.processed_content_id
                {
                    return;
                }
                if Some(content_id) == self.processed_content_id {
                    self.processed_content_id = None;
                    self.transition_lifecycle(
                        AppLifecycleState::ProcessedReady,
                        "processed loaded set ready",
                    );
                } else if content_id == self.loaded_content_id {
                    if !matches!(
                        self.lifecycle_state,
                        AppLifecycleState::ProcessingLoadedSet
                            | AppLifecycleState::ApplyingCurrentEditToAll
                            | AppLifecycleState::Exporting
                    ) {
                        self.transition_lifecycle(
                            AppLifecycleState::SourceReady,
                            "all source proxies ready",
                        );
                    }
                }
                self.thumbnail_busy = false;
            }
            _ => {}
        }
    }

    fn handle_export_response(&mut self, response: BackendEvent) {
        match response {
            BackendEvent::ExportProgress {
                request_id,
                completed,
                total,
                current,
                gpu_status,
            } => {
                if !self.matches_export_request(request_id) {
                    return;
                }
                if let Some(export_busy) = &mut self.export_busy {
                    export_busy.progress = Some((completed, total, current.clone()));
                }
                self.status = format!(
                    "{} {}/{} - {}",
                    self.tr("High load: exporting", "高負荷処理中: 書き出し"),
                    completed,
                    total,
                    current
                );
                if let Some(gpu_status) = gpu_status {
                    self.status.push_str(" · ");
                    self.status.push_str(&gpu_status);
                }
            }
            BackendEvent::ExportFinished {
                request_id,
                exported,
                total,
                output_dir,
                first_error,
                cancelled,
            } => {
                if !self.matches_export_request(request_id) {
                    return;
                }

                let watch_job = self
                    .export_busy
                    .as_ref()
                    .and_then(|busy| busy.watch_job.clone());
                self.export_busy = None;
                if watch_job.is_some() {
                    self.refresh_watch_snapshot();
                }
                let finished_status = if cancelled {
                    format!(
                        "{} {}/{} {}",
                        self.tr("Export cancelled after", "書き出しを中断しました:"),
                        exported,
                        total,
                        output_dir.display()
                    )
                } else if let Some(error) = first_error {
                    format!(
                        "{} {}/{} {} {}. {} {}",
                        self.tr("Exported", "書き出しました:"),
                        exported,
                        total,
                        self.tr("image(s) to", "枚 ->"),
                        output_dir.display(),
                        self.tr("First error:", "最初のエラー:"),
                        error
                    )
                } else {
                    format!(
                        "{} {} {} {}",
                        self.tr("Exported", "書き出しました:"),
                        exported,
                        self.tr("image(s) to", "枚 ->"),
                        output_dir.display()
                    )
                };
                if let Err(err) = self.start_next_export_job() {
                    self.status = err;
                } else if self.export_busy.is_none() {
                    self.status = finished_status;
                    let next_state = if self.processed_batch_active {
                        AppLifecycleState::ProcessedReady
                    } else if self.input_path.is_some() {
                        AppLifecycleState::SourceReady
                    } else {
                        AppLifecycleState::ReadyNoSession
                    };
                    self.transition_lifecycle(next_state, "export queue finished");
                }
            }
            _ => {}
        }
    }

    fn run_deferred_render_work(&mut self) {
        if self.render_busy.is_some() {
            return;
        }

        if let Some(path) = self.queued_load_path.take() {
            let _ = self.request_load_path(path);
            return;
        }

        if self.auto_crop_after_busy {
            self.auto_crop_after_busy = false;
            let _ = self.request_auto_crop_loaded();
            return;
        }

        if self.rerender_after_busy {
            self.rerender_after_busy = false;
            let _ = self.request_render_current();
        }
    }

    fn matches_render_request(&self, request_id: u64) -> bool {
        self.render_busy
            .as_ref()
            .map(|busy| busy.request_id == request_id)
            .unwrap_or(false)
    }

    fn matches_export_request(&self, request_id: u64) -> bool {
        self.export_busy
            .as_ref()
            .map(|busy| busy.request_id == request_id)
            .unwrap_or(false)
    }
}

// =============================================================================
// 8. Recipe / config builders
// =============================================================================

impl SilverTurnUi {
    pub(crate) fn build_config(&self) -> ConversionConfig {
        build_config_from_controls(self.controls)
    }

    fn current_clone_operations(&self) -> Vec<CloneOperation> {
        self.current_image_id()
            .map(|image_id| self.clone_operations_for_image_id(image_id))
            .unwrap_or_default()
    }

    fn current_heal_operations(&self) -> Vec<HealOperation> {
        self.current_image_id()
            .map(|image_id| self.heal_operations_for_image_id(image_id))
            .unwrap_or_default()
    }

    fn current_retouch_operation_list_items(&self) -> Vec<inspector::RetouchOperationListItem> {
        let selected_operation_id = match self.selected_retouch_target {
            Some(SelectedRetouchTarget::Operation(id)) => Some(id),
            _ => self.selected_clone_operation_id,
        };
        let clone_operations = self.current_clone_operations();
        let heal_operations = self.current_heal_operations();
        let mut items = Vec::with_capacity(clone_operations.len() + heal_operations.len());
        let clone_len = clone_operations.len();
        for (index, operation) in clone_operations.iter().enumerate() {
            items.push(inspector::RetouchOperationListItem {
                id: operation.id,
                tool: RetouchTool::Clone,
                enabled: operation.enabled,
                selected: selected_operation_id == Some(operation.id),
                stroke_id: operation.stroke_id,
                radius: operation.radius,
                opacity: operation.opacity,
                can_move_up: index > 0,
                can_move_down: index + 1 < clone_len,
            });
        }
        let heal_len = heal_operations.len();
        for (index, operation) in heal_operations.iter().enumerate() {
            items.push(inspector::RetouchOperationListItem {
                id: operation.id,
                tool: RetouchTool::Heal,
                enabled: operation.enabled,
                selected: selected_operation_id == Some(operation.id),
                stroke_id: operation.stroke_id,
                radius: operation.radius,
                opacity: operation.opacity,
                can_move_up: index > 0,
                can_move_down: index + 1 < heal_len,
            });
        }
        items
    }

    fn current_selected_clone_operation(&self) -> Option<CloneOperation> {
        let selected_id = match self.selected_retouch_target {
            Some(SelectedRetouchTarget::Operation(id)) => id,
            _ => return None,
        };
        self.current_clone_operations()
            .into_iter()
            .find(|operation| operation.id == selected_id)
    }

    fn current_selected_heal_operation(&self) -> Option<HealOperation> {
        let selected_id = match self.selected_retouch_target {
            Some(SelectedRetouchTarget::Operation(id)) => id,
            _ => return None,
        };
        self.current_heal_operations()
            .into_iter()
            .find(|operation| operation.id == selected_id)
    }

    fn current_selected_clone_stroke(&self) -> Option<CloneStrokeSelectionView> {
        let stroke_id = match self.selected_retouch_target {
            Some(SelectedRetouchTarget::Stroke(stroke_id)) => stroke_id,
            _ => return None,
        };
        clone_stroke_selection_view(&self.current_clone_operations(), stroke_id)
    }

    fn clone_operations_for_path(&self, path: &Path) -> Vec<CloneOperation> {
        self.image_id_for_path(path)
            .map(|image_id| self.clone_operations_for_image_id(image_id))
            .unwrap_or_default()
    }

    fn heal_operations_for_path(&self, path: &Path) -> Vec<HealOperation> {
        self.image_id_for_path(path)
            .map(|image_id| self.heal_operations_for_image_id(image_id))
            .unwrap_or_default()
    }

    fn clone_operations_for_image_id(&self, image_id: ImageId) -> Vec<CloneOperation> {
        self.per_image_clone_operations
            .get(&image_id)
            .cloned()
            .unwrap_or_default()
    }

    fn heal_operations_for_image_id(&self, image_id: ImageId) -> Vec<HealOperation> {
        self.per_image_heal_operations
            .get(&image_id)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn build_recipe(&self) -> EditRecipe {
        EditRecipe {
            flip_horizontal: self.controls.flip_horizontal,
            rotation_quarter_turns: 0,
            crop_rect: self.shared_crop_rect,
            exposure_ev: self.controls.exposure_ev,
            temp: self.controls.temp,
            tint: self.controls.tint,
            contrast: self.controls.contrast,
            color_mix_matrix: silverturn_core::render::identity_color_mix_matrix(),
            clone_operations: self.current_clone_operations(),
            heal_operations: self.current_heal_operations(),
        }
    }

    pub(crate) fn current_roll_profile(&self) -> RollProfile {
        if self.region_inversion_enabled {
            if !self
                .controls
                .region_density
                .inversion_mode
                .requires_film_base()
            {
                return RollProfile::region_color_negative(
                    self.image_region_rect.unwrap_or([0.0, 0.0, 1.0, 1.0]),
                    [1.0, 1.0, 1.0],
                )
                .with_region_density(self.controls.region_density);
            }
            if let (Some(image_region), Some(base_rgb)) =
                (self.image_region_rect, self.film_base_rgb_sample)
            {
                RollProfile::region_color_negative(image_region, base_rgb)
                    .with_region_density(self.controls.region_density)
            } else if let (Some(image_region), Some(unexposed_region)) =
                (self.image_region_rect, self.unexposed_region_rect)
            {
                RollProfile::region_color_negative_from_unexposed(image_region, unexposed_region)
                    .with_region_density(self.controls.region_density)
            } else {
                RollProfile::passthrough_preview()
            }
        } else if self.inversion_enabled {
            RollProfile::neutral_density_default()
        } else {
            RollProfile::passthrough_preview()
        }
    }

    pub(crate) fn preview_spec(&self) -> PreviewSpec {
        let max_dim = self.active_proxy_max_dim();
        let max_proxy_dim = if self.proxy_resolution == ProxyResolution::OriginalRaw {
            max_dim
        } else {
            max_dim.min(MAX_EDIT_PROXY_DIM)
        };
        PreviewSpec {
            max_proxy_dim,
            max_preview_dim: max_dim.min(MAX_PREVIEW_DIM),
            tile_size: 256,
            display_gamma: true,
        }
    }

    pub(crate) fn preview_tile_request(&self) -> PreviewTileRequest {
        // TODO(viewport-tiles): feed visible viewport tiles into the backend once the UI has a
        // stable preview-to-image mapping. Full-frame is correct but underuses tile priority.
        PreviewTileRequest::full_frame()
    }
}

pub(crate) fn recipe_from_config(
    config: &ConversionConfig,
    flip_horizontal: bool,
    crop_rect: Option<[f32; 4]>,
    clone_operations: &[CloneOperation],
    heal_operations: &[HealOperation],
) -> EditRecipe {
    EditRecipe {
        flip_horizontal,
        rotation_quarter_turns: 0,
        crop_rect,
        exposure_ev: config
            .editing
            .exposure
            .map(|value| value.ev)
            .unwrap_or_default(),
        temp: config
            .editing
            .white_balance
            .map(|value| value.temp)
            .unwrap_or_default(),
        tint: config
            .editing
            .white_balance
            .map(|value| value.tint)
            .unwrap_or_default(),
        contrast: config
            .editing
            .contrast
            .map(|value| value.amount)
            .unwrap_or_default(),
        color_mix_matrix: silverturn_core::render::identity_color_mix_matrix(),
        clone_operations: clone_operations.to_vec(),
        heal_operations: heal_operations.to_vec(),
    }
}

fn build_config_from_controls(controls: EditingControls) -> ConversionConfig {
    ConversionConfig {
        editing: EditingConfig {
            exposure: option_if_nonzero(controls.exposure_ev).map(|ev| ExposureAdjust { ev }),
            white_balance: if controls.temp != 0.0 || controls.tint != 0.0 {
                Some(WhiteBalanceAdjust {
                    temp: controls.temp,
                    tint: controls.tint,
                })
            } else {
                None
            },
            contrast: option_if_nonzero(controls.contrast).map(|amount| ContrastAdjust { amount }),
            ..EditingConfig::default()
        },
        ..ConversionConfig::default()
    }
}

pub(crate) fn render_controls_ready(input_path: Option<&Path>) -> bool {
    input_path.is_some()
}

pub(crate) fn export_controls_ready(output_dir: Option<&Path>, input_path: Option<&Path>) -> bool {
    output_dir.is_some() && render_controls_ready(input_path)
}

fn normalized_rect_to_diagnostic_rect(rect: [f32; 4], width: u32, height: u32) -> DiagnosticRect {
    let image_w = width.max(1);
    let image_h = height.max(1);
    let x0 = rect[0].clamp(0.0, 1.0);
    let y0 = rect[1].clamp(0.0, 1.0);
    let x1 = (rect[0] + rect[2]).clamp(0.0, 1.0).max(x0);
    let y1 = (rect[1] + rect[3]).clamp(0.0, 1.0).max(y0);

    let x = ((x0 * image_w as f32).floor() as u32).min(image_w.saturating_sub(1));
    let y = ((y0 * image_h as f32).floor() as u32).min(image_h.saturating_sub(1));
    let right = ((x1 * image_w as f32).ceil() as u32)
        .max(x + 1)
        .min(image_w);
    let bottom = ((y1 * image_h as f32).ceil() as u32)
        .max(y + 1)
        .min(image_h);
    DiagnosticRect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}

fn unique_diagnostics_dir(output_root: &Path, input_path: &Path) -> PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("image");
    let base = output_root.join(format!("{stem}_inversion_diagnostics"));
    if !base.exists() {
        return base;
    }
    for idx in 2..1000 {
        let candidate = output_root.join(format!("{stem}_inversion_diagnostics_{idx:03}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    output_root.join(format!("{stem}_inversion_diagnostics_next"))
}

fn processed_preview_cache_identity(
    loaded_content_id: u64,
    recipe: &EditRecipe,
    roll_profile: &RollProfile,
    preview_spec: &PreviewSpec,
    proxy_resolution: ProxyResolution,
) -> ProcessedPreviewCacheIdentity {
    ProcessedPreviewCacheIdentity {
        loaded_content_id,
        recipe_hash: processed_preview_recipe_hash(recipe),
        roll_profile_hash: processed_preview_roll_profile_hash(roll_profile),
        preview_spec_hash: processed_preview_spec_hash(preview_spec),
        proxy_resolution,
    }
}

fn processed_preview_recipe_hash(recipe: &EditRecipe) -> u64 {
    recipe.stable_hash()
}

fn processed_preview_roll_profile_hash(roll_profile: &RollProfile) -> u64 {
    roll_profile.stable_hash()
}

fn processed_preview_spec_hash(preview_spec: &PreviewSpec) -> u64 {
    let mut hasher = DefaultHasher::new();
    preview_spec.max_proxy_dim.hash(&mut hasher);
    preview_spec.max_preview_dim.hash(&mut hasher);
    preview_spec.tile_size.hash(&mut hasher);
    preview_spec.display_gamma.hash(&mut hasher);
    hasher.finish()
}

fn estimate_processed_preview_cache_entry_bytes(working_image: &ImageBuffer) -> usize {
    let working_bytes = working_image
        .data()
        .len()
        .saturating_mul(std::mem::size_of::<f32>());
    let texture_bytes = (working_image.width() as usize)
        .saturating_mul(working_image.height() as usize)
        .saturating_mul(4);
    working_bytes.saturating_add(texture_bytes)
}

fn preview_result_matches_expected_key(
    expected: Option<PreviewCacheKey>,
    actual: Option<PreviewCacheKey>,
) -> bool {
    match expected {
        Some(expected) => actual == Some(expected),
        None => true,
    }
}

fn protected_loaded_set_cache_paths(
    loaded_files: &[PathBuf],
    current_index: usize,
    neighbor_radius: usize,
) -> std::collections::HashSet<PathBuf> {
    if loaded_files.is_empty() {
        return std::collections::HashSet::new();
    }
    let current = current_index.min(loaded_files.len().saturating_sub(1));
    let start = current.saturating_sub(neighbor_radius);
    let end = current
        .saturating_add(neighbor_radius)
        .min(loaded_files.len().saturating_sub(1));
    loaded_files[start..=end].iter().cloned().collect()
}

// =============================================================================
// 9. impl App — the per-frame update loop
// =============================================================================

impl App for SilverTurnUi {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut Frame) {
        if matches!(self.lifecycle_state, AppLifecycleState::ShuttingDown) {
            if self.shutdown_can_finish() {
                self.finish_shutdown();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.poll_workers(ctx);
                self.draw_shutdown_screen(ctx);
                ctx.request_repaint_after(UI_REPAINT_INTERVAL);
            }
            return;
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.begin_shutdown();
            self.finish_shutdown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        self.poll_startup_environment(ctx);
        if !self.startup_ready {
            self.draw_startup_splash(ctx);
            return;
        }

        // 1. Drain backend events before drawing.
        self.poll_workers(ctx);
        self.poll_gpu_self_test();
        if self.watch_enabled && self.last_watch_poll.elapsed() >= WATCH_POLL_INTERVAL {
            self.last_watch_poll = Instant::now();
            self.poll_watch_folder();
        }
        self.request_continuation_repaint(ctx);
        self.advance_preview_animation(ctx);

        // 2. Read shortcuts up front.
        let (
            left_pressed,
            right_pressed,
            up_pressed,
            down_pressed,
            enter_pressed,
            undo_pressed,
            redo_pressed,
        ) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
                input.modifiers.command
                    && input.key_pressed(egui::Key::Z)
                    && !input.modifiers.shift,
                input.modifiers.command
                    && (input.key_pressed(egui::Key::Y)
                        || (input.key_pressed(egui::Key::Z) && input.modifiers.shift)),
            )
        });
        if up_pressed {
            self.push_current_undo_snapshot();
            self.apply_preview_zoom_delta(0.8);
        }
        if down_pressed {
            self.push_current_undo_snapshot();
            self.apply_preview_zoom_delta(-0.8);
        }
        if undo_pressed {
            if let Err(err) = self.undo_last_action(ctx) {
                self.status = err;
            }
        }
        if redo_pressed {
            if let Err(err) = self.redo_last_action(ctx) {
                self.status = err;
            }
        }

        // 3. Compute display snapshot before drawing — no calls into `self`
        //    during the draw closures, to avoid borrow issues.
        let palette = self.palette();
        self.sync_status_feedback();
        paint_background(ctx, palette);

        let file_label = self.current_file_label();
        let proxy_resolution_label = self.proxy_resolution_label();
        let export_resolution_label = self.export_resolution_label();
        let output_formats_label = self.save_formats.label();
        let no_folder_label = self.tr("Not set", "未設定").to_string();
        let watch_folder_label = self
            .watch_folder
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| no_folder_label.clone());
        let output_folder_label = self
            .output_dir
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| no_folder_label.clone());
        let activity_label = self.activity_label();
        let activity_warning = self.activity_warning();
        let gpu_summary_label = self.gpu_summary_label();
        let gpu_self_test_label = self.gpu_self_test_label();
        let busy = self.busy();
        let render_ready = self.can_perform(UiActionKind::EditCurrent)
            && render_controls_ready(self.input_path.as_deref());
        let export_ready = self.can_perform(UiActionKind::Export)
            && export_controls_ready(self.output_dir.as_deref(), self.input_path.as_deref());
        let can_navigate = self.can_perform(UiActionKind::Navigate);
        let has_loaded_for_actions = !self.loaded_files.is_empty()
            && (self.can_perform(UiActionKind::SelectRegion)
                || self.can_perform(UiActionKind::Process)
                || self.can_perform(UiActionKind::EditCurrent));
        let visible_preview_available = self.source_texture.is_some()
            || self.processed_texture.is_some()
            || select_visible_thumbnail(
                self.show_processed_preview,
                self.input_path.as_deref(),
                &self.source_thumbnail_textures,
                &self.processed_thumbnail_textures,
            )
            .is_some();

        // 4. Top menu bar.
        let menu_req = draw_menu_bar(
            ctx,
            palette,
            MenuContext {
                ui_language: self.ui_language,
                file_label: &file_label,
                activity_label: &activity_label,
                activity_warning,
                busy,
                render_ready,
                export_ready,
                has_loaded: has_loaded_for_actions,
                can_prev: can_navigate && self.current_index > 0,
                can_next: can_navigate && self.current_index + 1 < self.loaded_files.len(),
                has_preview: visible_preview_available,
                has_watch_folder: self.watch_folder.is_some(),
                watch_enabled: self.watch_enabled,
                wb_active: self.wb_picker_active,
                proxy_resolution: self.proxy_resolution,
                proxy_resolution_label: &proxy_resolution_label,
                export_resolution: self.export_resolution,
                export_resolution_label: &export_resolution_label,
                output_formats: self.save_formats,
                output_formats_label: &output_formats_label,
                watch_folder_label: &watch_folder_label,
                output_folder_label: &output_folder_label,
                current_watch_job_active: self.current_watch_job.is_some(),
                loaded_count: self.loaded_files.len(),
            },
        );
        if let Some(tab) = menu_req.open_preferences {
            self.preferences_open = true;
            self.preferences_tab = tab;
        }

        // 5. Status bar (bottom).
        draw_status_bar(
            ctx,
            palette,
            StatusBarContext {
                ui_language: self.ui_language,
                status: &self.status,
                file_label: &file_label,
                activity_label: &activity_label,
                activity_warning,
                busy,
                dirty: self.dirty,
                zoom_factor: self.preview_zoom_factor(),
            },
        );

        // 6. Inspector (right).
        let exporting_watch_job = self
            .export_busy
            .as_ref()
            .and_then(|busy| busy.watch_job.clone());
        let queued_watch_jobs: std::collections::HashSet<PathBuf> = self
            .export_queue
            .iter()
            .filter_map(|job| job.watch_job.clone())
            .collect();
        let queued_export_labels: Vec<String> = self
            .export_queue
            .iter()
            .take(4)
            .map(|job| job.label.clone())
            .collect();
        let queued_export_extra = self
            .export_queue
            .len()
            .saturating_sub(queued_export_labels.len());
        let export_busy_label = self.export_busy.as_ref().map(|busy| busy.label.clone());
        let export_busy_progress = self
            .export_busy
            .as_ref()
            .and_then(|busy| busy.progress.clone());
        let watch_job_views: Vec<WatchJobView> = self
            .watch_jobs
            .iter()
            .map(|job| WatchJobView {
                folder: job.folder.clone(),
                display_name: job.display_name.clone(),
                file_count: job.files.len(),
                exported: job.exported,
            })
            .collect();

        // The inspector mutates editing controls directly; take a copy for
        // change detection.
        let mut inspector_controls = inspector_controls_from(&self.controls);
        let mut auto_refresh = self.auto_refresh;
        let mut clone_brush_radius = self.clone_brush_radius;
        let mut clone_brush_feather = self.clone_brush_feather;
        let mut clone_brush_opacity = self.clone_brush_opacity;
        let mut clone_brush_spacing_ratio = self.clone_brush_spacing_ratio;
        let render_busy_label = self.render_busy.as_ref().map(|busy| busy.label.clone());
        let loaded_files = self.loaded_files.clone();
        let current_clone_operations = self.current_clone_operations();
        let current_heal_operations = self.current_heal_operations();
        let current_clone_operation_count = current_clone_operations.len();
        let current_heal_operation_count = current_heal_operations.len();
        let selected_clone_operation = self.current_selected_clone_operation();
        let selected_heal_operation = self.current_selected_heal_operation();
        let selected_clone_stroke = self.current_selected_clone_stroke();
        let retouch_operation_list_items = self.current_retouch_operation_list_items();
        let thumbnails = visible_thumbnail_textures(
            self.show_processed_preview,
            &self.source_thumbnail_textures,
            &self.processed_thumbnail_textures,
        );
        let crop_edit_view = self.crop_edit.map(|edit| CropEditView {
            kind: edit.kind,
            rect: edit.crop_rect,
        });
        let zoom_label = format!("{:.0}%", self.preview_zoom_factor() * 100.0);
        let showing_processed = self.show_processed_preview && self.processed_texture.is_some();

        // 6. Left panel: Navigator / Film Roll / History / Presets.
        let navigator_texture = if self.show_processed_preview {
            self.processed_texture
                .as_ref()
                .or(self.source_texture.as_ref())
        } else {
            self.source_texture
                .as_ref()
                .or(self.processed_texture.as_ref())
        }
        .or_else(|| {
            self.input_path
                .as_ref()
                .and_then(|path| thumbnails.get(path))
        });
        let left_req = draw_left_panel(
            ctx,
            palette,
            LeftPanelContext {
                ui_language: self.ui_language,
                loaded_files: &loaded_files,
                current_index: self.current_index,
                source_root: self.source_root.as_deref(),
                thumbnails: &thumbnails,
                navigator_texture,
                thumbnail_busy: self.thumbnail_busy,
                zoom_label: zoom_label.clone(),
                undo_len: self.undo_stack.len(),
                current_render_preset: self.controls.region_density.render_preset,
                watch_folder: self.watch_folder.as_deref(),
                watch_enabled: self.watch_enabled,
                watch_jobs: &watch_job_views,
                current_watch_job: self.current_watch_job.as_deref(),
                exporting_watch_job: exporting_watch_job.as_deref(),
                queued_watch_jobs: &queued_watch_jobs,
            },
        );

        // 7. Right develop panel.
        let inspector_req = draw_inspector(
            ctx,
            palette,
            InspectorContext {
                ui_language: self.ui_language,
                controls: &mut inspector_controls,
                auto_refresh: &mut auto_refresh,
                shared_crop_rect: self.shared_crop_rect,
                image_region_rect: self.image_region_rect,
                unexposed_region_rect: self.unexposed_region_rect,
                film_base_rgb_sample: self.film_base_rgb_sample,
                crop_edit: crop_edit_view,
                inversion_enabled: self.inversion_enabled,
                region_inversion_enabled: self.region_inversion_enabled,
                has_source_preview: self.source_texture.is_some(),
                has_processed_preview: self.processed_texture.is_some(),
                showing_processed_preview: showing_processed,
                can_apply_to_all: self.can_perform(UiActionKind::ApplyAll)
                    && self.loaded_files.len() > 1
                    && self.processed_batch_active,
                has_loaded: has_loaded_for_actions,
                render_busy_label: render_busy_label.as_deref(),
                thumbnail_busy: self.thumbnail_busy,
                export_busy_label: export_busy_label.as_deref(),
                export_busy_progress: export_busy_progress
                    .as_ref()
                    .map(|(completed, total, current)| (*completed, *total, current.as_str())),
                queued_export_labels: &queued_export_labels,
                queued_export_extra,
                gpu_self_test_running: self.gpu_self_test_running,
                experimental_d3d12_processing: self.experimental_d3d12_processing,
                dirty: self.dirty,
                wb_active: self.wb_picker_active,
                clone_brush_active: self.clone_brush_active,
                retouch_tool: self.retouch_tool,
                clone_source_point: self.clone_source_point,
                clone_brush_radius: &mut clone_brush_radius,
                clone_brush_feather: &mut clone_brush_feather,
                clone_brush_opacity: &mut clone_brush_opacity,
                clone_brush_spacing_ratio: &mut clone_brush_spacing_ratio,
                clone_operation_count: current_clone_operation_count,
                heal_operation_count: current_heal_operation_count,
                retouch_operations: &retouch_operation_list_items,
                selected_clone_operation,
                selected_heal_operation,
                selected_clone_stroke,
            },
        );
        self.clone_brush_radius = clone_brush_radius.clamp(0.003, 0.12);
        self.clone_brush_feather = clone_brush_feather.clamp(0.0, 1.0);
        self.clone_brush_opacity = clone_brush_opacity.clamp(0.05, 1.0);
        self.clone_brush_spacing_ratio = clone_brush_spacing_ratio.clamp(
            MIN_CLONE_STROKE_SPACING_RATIO,
            MAX_CLONE_STROKE_SPACING_RATIO,
        );
        if let Some(tab) = inspector_req.open_preferences {
            self.preferences_open = true;
            self.preferences_tab = tab;
        }
        if inspector_req.open_debug_window {
            self.debug_window_open = true;
        }
        if inspector_req.open_stats_window {
            self.stats_window_open = true;
        }

        // 8. Centre canvas: toolbar + preview + filmstrip.
        let mut wb_sample_request: Option<(f32, f32)> = None;
        let mut filmstrip_index_requested: Option<usize> = None;
        let mut toolbar_req = CanvasToolbarRequest::default();
        let mut clone_overlay_operations: Vec<CloneOperationOverlaySpec> = current_clone_operations
            .iter()
            .map(|operation| CloneOperationOverlaySpec {
                id: operation.id.0,
                tool: RetouchTool::Clone,
                enabled: operation.enabled,
                stroke_id: operation.stroke_id.map(|id| id.get()),
                target: (operation.target_x, operation.target_y),
                source: (operation.source_x, operation.source_y),
                radius: operation.radius,
                feather: operation.feather,
                opacity: operation.opacity,
            })
            .collect();
        clone_overlay_operations.extend(current_heal_operations.iter().map(|operation| {
            CloneOperationOverlaySpec {
                id: operation.id.0,
                tool: RetouchTool::Heal,
                enabled: operation.enabled,
                stroke_id: operation.stroke_id.map(|id| id.get()),
                target: (operation.target_x, operation.target_y),
                source: (operation.source_x, operation.source_y),
                radius: operation.radius,
                feather: operation.feather,
                opacity: operation.opacity,
            }
        }));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                toolbar_req = draw_canvas_toolbar(
                    ui,
                    palette,
                    CanvasToolbarContext {
                        ui_language: self.ui_language,
                        file_label: &file_label,
                        showing_processed,
                        has_source: self.source_texture.is_some(),
                        has_processed: self.processed_texture.is_some(),
                        wb_active: self.wb_picker_active,
                        clone_brush_active: self.clone_brush_active,
                        has_loaded: has_loaded_for_actions,
                        zoom_label: zoom_label.clone(),
                    },
                );
                ui.add_space(6.0);
                let filmstrip_height = if loaded_files.len() > 1 { 104.0 } else { 0.0 };
                let preview_height = (ui.available_height() - filmstrip_height).max(260.0);
                let fallback_texture = self
                    .input_path
                    .as_ref()
                    .and_then(|path| thumbnails.get(path));
                let preview_texture = if self.show_processed_preview {
                    self.processed_texture
                        .as_ref()
                        .or(self.source_texture.as_ref())
                        .or(fallback_texture)
                } else {
                    self.source_texture
                        .as_ref()
                        .or(self.processed_texture.as_ref())
                        .or(fallback_texture)
                };
                let preview_title =
                    if self.show_processed_preview && self.processed_texture.is_some() {
                        self.tr("Processed Preview", "処理後プレビュー")
                    } else if self.source_texture.is_some() {
                        self.tr("Source Preview", "処理前ソース")
                    } else {
                        self.tr("Loading Preview", "読み込み中プレビュー")
                    };
                let mut region_guides = Vec::new();
                if let Some(rect) = self.image_region_rect {
                    region_guides.push(RegionGuideSpec {
                        rect,
                        label: self.tr("Image", "像領域"),
                        color: egui::Color32::from_rgb(96, 214, 140),
                    });
                }
                if let Some(rect) = self.unexposed_region_rect {
                    region_guides.push(RegionGuideSpec {
                        rect,
                        label: self.tr("Base", "ベース"),
                        color: egui::Color32::from_rgb(96, 172, 240),
                    });
                }
                let crop_overlay = self.crop_edit.as_ref().map(|crop_edit| {
                    let hint = match crop_edit.kind {
                        CropEditKind::Auto => self.tr(
                            "Drag yellow crop edges. Apply updates every loaded image.",
                            "黄色い線をドラッグ。適用すると読み込み済み全画像に反映します。",
                        ),
                        CropEditKind::Manual => self.tr(
                            "Drag yellow crop edges. Apply when the frame looks right.",
                            "黄色い線をドラッグ。位置が決まったら適用します。",
                        ),
                        CropEditKind::ImageRegion => self.tr(
                            "Drag around the photographed image area. Changes apply automatically.",
                            "写真が写っている像領域を囲みます。変更は自動適用されます。",
                        ),
                        CropEditKind::BaseRegion => self.tr(
                            "Drag around the unexposed film base. Changes apply automatically.",
                            "未露光フィルムベース部分を囲みます。変更は自動適用されます。",
                        ),
                    };
                    CropOverlaySpec {
                        crop_rect: crop_edit.crop_rect,
                        hint,
                    }
                });
                let interaction = ui
                    .allocate_ui(egui::vec2(ui.available_width(), preview_height), |ui| {
                        draw_preview(
                            ui,
                            palette,
                            UiPreviewSpec {
                                title: preview_title,
                                texture: preview_texture,
                                busy_note: self.render_busy.as_ref().map(|b| b.label.as_str()),
                                click_note: if self.clone_brush_active {
                                    if self.clone_source_point.is_some() {
                                        match self.retouch_tool {
                                            RetouchTool::Clone => self.tr(
                                                "Click: clone target",
                                                "クリックで複製先を指定",
                                            ),
                                            RetouchTool::Heal => self.tr(
                                                "Click: heal target",
                                                "クリックでヒール先を指定",
                                            ),
                                        }
                                    } else {
                                        self.tr("Click: retouch source", "クリックで補修元を指定")
                                    }
                                } else {
                                    self.tr("Click: source WB", "クリックで元ソースWB")
                                },
                                empty_note: self
                                    .tr("No preview yet.", "まだプレビューがありません。"),
                                click_to_sample: (self.wb_picker_active || self.clone_brush_active)
                                    && preview_texture.is_some(),
                                zoom_label: format!(
                                    "{} {:.0}%",
                                    self.tr("Zoom", "ズーム"),
                                    self.preview_zoom_factor() * 100.0
                                ),
                                zoom_target_steps: self.preview_zoom_target_steps,
                                zoom_factor: self.preview_zoom_factor(),
                                pan: self.preview_pan,
                                pan_target: self.preview_pan_target,
                                region_guides: &region_guides,
                                crop_overlay,
                                clone_overlay: Some(CloneBrushOverlaySpec {
                                    active: self.clone_brush_active,
                                    source_point: self.clone_source_point,
                                    brush_radius: self.clone_brush_radius,
                                    selected_operation_id: self
                                        .selected_clone_operation_id
                                        .map(|id| id.0),
                                    selected_stroke_id: match self.selected_retouch_target {
                                        Some(SelectedRetouchTarget::Stroke(stroke_id)) => {
                                            Some(stroke_id.get())
                                        }
                                        _ => None,
                                    },
                                    operations: &clone_overlay_operations,
                                }),
                            },
                        )
                    })
                    .inner;
                apply_preview_interaction(self, interaction, &mut wb_sample_request);
                if loaded_files.len() > 1 {
                    ui.add_space(8.0);
                    filmstrip_index_requested = draw_filmstrip(
                        ui,
                        palette,
                        FilmstripContext {
                            loaded_files: &loaded_files,
                            current_index: self.current_index,
                            thumbnails: &thumbnails,
                            thumbnail_busy: self.thumbnail_busy,
                            thumbnail_scroll_x: &mut self.thumbnail_scroll_x,
                        },
                    );
                }
            });

        let gpu_devices_for_preferences = self.gpu_devices.clone();
        let gpu_trace_label = self.gpu_trace_label();
        let gpu_trace_warning = self.gpu_trace_warning();
        let mut preferences_open = self.preferences_open;
        let mut preferences_tab = self.preferences_tab;
        let preferences_req = draw_preferences_window(
            ctx,
            palette,
            PreferencesContext {
                open: &mut preferences_open,
                selected_tab: &mut preferences_tab,
                ui_language: self.ui_language,
                ui_theme: self.ui_theme,
                font: &mut self.font_config,
                gpu_devices: &gpu_devices_for_preferences,
                gpu_summary_label: &gpu_summary_label,
                gpu_self_test_label: &gpu_self_test_label,
                gpu_trace_label: &gpu_trace_label,
                gpu_trace_warning,
                gpu_self_test_running: self.gpu_self_test_running,
                experimental_d3d12_processing: self.experimental_d3d12_processing,
                gpu_backend: self.gpu_backend,
                gpu_backend_user_pinned: self.gpu_backend_user_pinned,
            },
        );
        self.preferences_open = preferences_open;
        self.preferences_tab = preferences_tab;
        if preferences_req.font_changed {
            self.apply_font_config(ctx);
        }
        if preferences_req.browse_font_file {
            if let Some(path) = FileDialog::new()
                .add_filter("Font", &["ttf", "ttc", "otf"])
                .pick_file()
            {
                self.font_config.custom_font_path = Some(path);
                self.apply_font_config(ctx);
            }
        }
        if preferences_req.clear_font_file {
            self.font_config.custom_font_path = None;
            self.apply_font_config(ctx);
        }

        // 8b. Developer windows (Window menu / inspector footer).
        if menu_req.open_debug_window {
            self.debug_window_open = true;
        }
        if menu_req.open_stats_window {
            self.stats_window_open = true;
        }
        {
            let lifecycle_label = self.lifecycle_state.label();
            let mut debug_open = self.debug_window_open;
            draw_debug_window(
                ctx,
                palette,
                DebugWindowContext {
                    open: &mut debug_open,
                    ui_language: self.ui_language,
                    last_summary: self.last_summary.as_ref(),
                    gpu_summary_label: &gpu_summary_label,
                    gpu_self_test_label: &gpu_self_test_label,
                    gpu_trace_label: &gpu_trace_label,
                    gpu_trace_warning,
                },
            );
            self.debug_window_open = debug_open;

            let processed_completed = self.processed_preview_cache_match_count();
            let processed_total = self.loaded_files.len();
            let mut stats_open = self.stats_window_open;
            draw_stats_window(
                ctx,
                palette,
                StatsWindowContext {
                    open: &mut stats_open,
                    ui_language: self.ui_language,
                    lifecycle_label,
                    render_busy: self.render_busy.is_some(),
                    thumbnail_busy: self.thumbnail_busy,
                    export_busy: self.export_busy.is_some(),
                    export_queue_len: self.export_queue.len(),
                    processed_completed,
                    processed_total,
                    last_summary: self.last_summary.as_ref(),
                    perf_history: &self.perf_history,
                },
            );
            self.stats_window_open = stats_open;
        }

        // 9. Toast overlay.
        render_status_toasts(self, ctx, palette);
        let processing_modal_active = self.loaded_set_processing_modal_active();
        let cancel_processing_requested = if processing_modal_active {
            draw_loaded_set_processing_modal(self, ctx, palette)
        } else {
            false
        };

        // 10. Apply inspector edits BEFORE dispatching other requests, so
        //     render_requested checks the latest state.
        let mut render_requested = false;
        if processing_modal_active && cancel_processing_requested {
            self.cancel_loaded_set_processing();
            ctx.request_repaint();
            self.sync_status_feedback();
            self.request_continuation_repaint(ctx);
            return;
        }
        if inspector_req.controls_edit_started && self.pending_controls_undo.is_none() {
            self.pending_controls_undo = Some(self.capture_undo_snapshot());
        }
        if inspector_req.controls_changed && !self.can_perform(UiActionKind::EditCurrent) {
            self.status = format!(
                "{} ({})",
                self.tr(
                    "Edit changes are blocked until the current operation finishes.",
                    "現在の処理が終わるまで編集変更はできません。"
                ),
                self.lifecycle_state.label()
            );
        } else if inspector_req.controls_changed {
            let undo_snapshot = self.pending_controls_undo.take().or_else(|| {
                inspector_req
                    .controls_snapshot_before
                    .map(|before| snapshot_with_controls(&self.capture_undo_snapshot(), before))
            });
            if let Some(snapshot) = undo_snapshot {
                self.push_undo_snapshot(snapshot);
            }
            let new_controls = editing_controls_from(&inspector_controls);
            self.controls = new_controls;
            self.store_current_edit_controls();
            self.dirty = true;
            if self.should_auto_refresh_processed() {
                self.invalidate_current_processed_preview_cache();
                self.schedule_current_edit_render(ctx);
            }
        }
        if inspector_req.controls_edit_finished {
            self.pending_controls_undo = None;
        }
        if inspector_req.clone_operation_edit_started
            && self.pending_clone_operation_undo.is_none()
            && !self.clone_operation_edit_active
        {
            self.pending_clone_operation_undo = Some(self.capture_undo_snapshot());
            self.clone_operation_edit_active = true;
        }
        if let Some(updated_operation) = inspector_req.selected_clone_operation_update {
            if !self.can_perform(UiActionKind::EditCurrent) {
                self.status = format!(
                    "{} ({})",
                    self.tr(
                        "Clone operation edits are blocked until the current operation finishes.",
                        "現在の処理が終わるまで複製操作の編集はできません。"
                    ),
                    self.lifecycle_state.label()
                );
            } else {
                if let Some(snapshot) = self.pending_clone_operation_undo.take() {
                    self.push_undo_snapshot(snapshot);
                } else if !self.clone_operation_edit_active {
                    self.push_current_undo_snapshot();
                    self.clone_operation_edit_active = true;
                }
                self.update_selected_clone_operation(updated_operation);
            }
        }
        if let Some(updated_operation) = inspector_req.selected_heal_operation_update {
            if !self.can_perform(UiActionKind::EditCurrent) {
                self.status = format!(
                    "{} ({})",
                    self.tr(
                        "Heal operation edits are blocked until the current operation finishes.",
                        "現在の処理が終わるまでヒール操作の編集はできません。"
                    ),
                    self.lifecycle_state.label()
                );
            } else {
                if let Some(snapshot) = self.pending_clone_operation_undo.take() {
                    self.push_undo_snapshot(snapshot);
                } else if !self.clone_operation_edit_active {
                    self.push_current_undo_snapshot();
                    self.clone_operation_edit_active = true;
                }
                self.update_selected_heal_operation(updated_operation);
            }
        }
        if inspector_req.clone_operation_edit_finished {
            self.pending_clone_operation_undo = None;
            self.clone_operation_edit_active = false;
        }
        if inspector_req.clone_stroke_edit_started
            && self.pending_clone_operation_undo.is_none()
            && !self.clone_operation_edit_active
        {
            self.pending_clone_operation_undo = Some(self.capture_undo_snapshot());
            self.clone_operation_edit_active = true;
        }
        if let Some(update) = inspector_req.selected_clone_stroke_update {
            if !self.can_perform(UiActionKind::EditCurrent) {
                self.status = format!(
                    "{} ({})",
                    self.tr(
                        "Clone stroke edits are blocked until the current operation finishes.",
                        "現在の処理が終わるまで複製ストロークの編集はできません。"
                    ),
                    self.lifecycle_state.label()
                );
            } else {
                if let Some(snapshot) = self.pending_clone_operation_undo.take() {
                    self.push_undo_snapshot(snapshot);
                } else if !self.clone_operation_edit_active {
                    self.push_current_undo_snapshot();
                    self.clone_operation_edit_active = true;
                }
                self.update_selected_clone_stroke(
                    update.stroke_id,
                    update.radius,
                    update.feather,
                    update.opacity,
                );
            }
        }
        if inspector_req.clone_stroke_edit_finished {
            self.pending_clone_operation_undo = None;
            self.clone_operation_edit_active = false;
        }
        if let Some(value) = inspector_req.set_auto_refresh {
            self.push_current_undo_snapshot();
            self.auto_refresh = value;
        }
        if let Some(theme) = menu_req.set_theme.or(preferences_req.set_theme) {
            self.set_ui_theme(ctx, theme);
        }
        if let Some(language) = menu_req.set_language.or(preferences_req.set_language) {
            self.set_ui_language(language);
        }
        if let Some(proxy_resolution) = menu_req.set_proxy_resolution {
            self.set_proxy_resolution(proxy_resolution);
        }
        if let Some(export_resolution) = menu_req.set_export_resolution {
            self.set_export_resolution(export_resolution);
        }
        if let Some((format, enabled)) = menu_req.set_output_format_enabled {
            self.set_output_format_enabled(format, enabled);
        }
        if let Some(enabled) = menu_req
            .set_experimental_d3d12_processing
            .or(inspector_req.set_experimental_d3d12_processing)
            .or(preferences_req.set_experimental_d3d12_processing)
        {
            let should_rerender_after_gpu_change =
                self.show_processed_preview && self.input_path.is_some();
            self.set_experimental_d3d12_processing(enabled);
            render_requested |= should_rerender_after_gpu_change;
        }
        if let Some(backend) = preferences_req.set_gpu_backend {
            let should_rerender_after_gpu_change =
                self.show_processed_preview && self.input_path.is_some();
            self.set_gpu_backend(backend);
            render_requested |= should_rerender_after_gpu_change;
        }

        // 11. Dispatch menu + inspector requests.
        let mut open_image_requested = menu_req.open_image;
        let mut open_folder_requested = menu_req.open_folder;
        let mut choose_watch_requested = menu_req.choose_watch;
        let mut choose_output_requested = menu_req.choose_output;
        let mut auto_crop_requested = menu_req.auto_crop || inspector_req.auto_crop;
        let mut manual_crop_requested = menu_req.manual_crop || inspector_req.manual_crop;
        let crop_and_invert_requested = inspector_req.crop_and_invert;
        let image_region_requested = inspector_req.edit_image_region;
        let unexposed_region_requested = inspector_req.edit_unexposed_region;
        let color_invert_requested = inspector_req.color_invert;
        let simple_color_invert_requested = inspector_req.simple_color_invert;
        let apply_to_all_requested = inspector_req.apply_to_all;
        let show_source_requested = inspector_req.show_source_preview || toolbar_req.show_source;
        let show_processed_requested =
            inspector_req.show_processed_preview || toolbar_req.show_processed;
        let export_diagnostics_requested = inspector_req.export_inversion_diagnostics;
        let refresh_gpus_requested = menu_req.refresh_gpus || preferences_req.refresh_gpus;
        let run_gpu_self_test_requested =
            menu_req.run_gpu_self_test || preferences_req.run_gpu_self_test;
        let zoom_fit_requested = toolbar_req.zoom_fit || left_req.zoom_fit;
        let zoom_in_requested = toolbar_req.zoom_in || left_req.zoom_in;
        let zoom_out_requested = toolbar_req.zoom_out || left_req.zoom_out;
        let set_render_preset_requested = left_req.set_render_preset;
        let history_index_requested = left_req.undo_to_index;
        let crop_apply_requested =
            inspector_req.crop_apply || (enter_pressed && self.crop_edit.is_some());
        let crop_cancel_requested = inspector_req.crop_cancel;
        let mut export_current_requested = menu_req.export_current;
        let mut export_all_requested = menu_req.export_all;
        let mut prev_requested = menu_req.prev_image || left_pressed;
        let mut next_requested = menu_req.next_image || right_pressed;
        render_requested |= menu_req.render;
        let wb_toggle_requested =
            menu_req.toggle_wb_picker || inspector_req.toggle_wb_picker || toolbar_req.toggle_wb;
        let clone_toggle_requested =
            inspector_req.toggle_clone_brush || toolbar_req.toggle_clone_brush;
        let undo_requested = menu_req.undo;
        let redo_requested = menu_req.redo;
        let navigate_index_requested = filmstrip_index_requested.or(left_req.navigate_index);
        let watch_job_requested = left_req.watch_job;
        let set_watch_enabled_requested = menu_req.set_watch_enabled.or(left_req.set_watch_enabled);

        // Absorb modifiers now so nothing double-fires.
        let _ = (
            &mut open_image_requested,
            &mut open_folder_requested,
            &mut choose_watch_requested,
            &mut choose_output_requested,
            &mut auto_crop_requested,
            &mut manual_crop_requested,
            &mut export_current_requested,
            &mut export_all_requested,
            &mut prev_requested,
            &mut next_requested,
        );

        if undo_requested {
            if let Err(err) = self.undo_last_action(ctx) {
                self.status = err;
            }
        }
        if redo_requested {
            if let Err(err) = self.redo_last_action(ctx) {
                self.status = err;
            }
        }
        if wb_toggle_requested {
            self.toggle_wb_picker();
        }
        if clone_toggle_requested {
            self.toggle_clone_brush();
        }
        if let Some(tool) = inspector_req.set_retouch_tool {
            self.retouch_tool = tool;
            self.active_clone_stroke = None;
        }
        if inspector_req.reset_clone_source {
            self.reset_clone_source_point();
        }
        if inspector_req.clear_clone_operations {
            self.clear_current_clone_operations();
        }
        if let Some(operation_id) = inspector_req.select_retouch_operation {
            self.select_clone_operation(operation_id);
        }
        if let Some((operation_id, enabled)) = inspector_req.toggle_retouch_operation_enabled {
            self.set_retouch_operation_enabled(operation_id, enabled);
        }
        if let Some((operation_id, direction)) = inspector_req.move_retouch_operation {
            self.move_retouch_operation(operation_id, direction);
        }
        if let Some(operation_id) = inspector_req.delete_retouch_operation {
            self.delete_retouch_operation(operation_id);
        }
        if inspector_req.delete_selected_clone_operation {
            self.delete_selected_clone_operation();
        }
        if inspector_req.delete_selected_heal_operation {
            self.delete_selected_heal_operation();
        }
        if inspector_req.delete_selected_clone_stroke {
            self.delete_selected_clone_stroke();
        }
        if refresh_gpus_requested {
            self.refresh_gpu_devices();
        }
        if run_gpu_self_test_requested {
            self.request_gpu_self_test();
        }
        if show_source_requested {
            self.show_processed_preview = false;
        }
        if show_processed_requested {
            if self.processed_texture.is_some() {
                self.show_processed_preview = true;
            } else if let Some(path) = self.input_path.clone() {
                if !self.show_cached_processed_preview(&path) {
                    if let Err(err) = self.request_render_current() {
                        self.status = err;
                    }
                }
            }
        }
        if zoom_fit_requested {
            self.push_current_undo_snapshot();
            self.reset_preview_view();
        }
        if zoom_in_requested {
            self.push_current_undo_snapshot();
            self.apply_preview_zoom_delta(0.8);
        }
        if zoom_out_requested {
            self.push_current_undo_snapshot();
            self.apply_preview_zoom_delta(-0.8);
        }
        if let Some(preset) = set_render_preset_requested {
            self.apply_render_preset(ctx, preset);
        }
        if let Some(index) = history_index_requested {
            if let Err(err) = self.restore_history_to(ctx, index) {
                self.status = err;
            }
        }
        if open_image_requested {
            self.open_dialog();
        }
        if open_folder_requested {
            self.open_folder_dialog();
        }
        if choose_watch_requested {
            self.choose_watch_folder_dialog();
        }
        if choose_output_requested {
            self.pick_output_dir();
        }
        if let Some(value) = set_watch_enabled_requested {
            self.update_watch_enabled(value);
        }
        if prev_requested {
            if let Err(err) = self.navigate_relative(-1) {
                self.status = err;
            }
        }
        if next_requested {
            if let Err(err) = self.navigate_relative(1) {
                self.status = err;
            }
        }
        if let Some(folder) = watch_job_requested {
            if let Err(err) = self.select_watch_job(folder) {
                self.status = err;
            }
        }
        if let Some(index) = navigate_index_requested {
            if let Err(err) = self.navigate_to_index(index) {
                self.status = err;
            }
        }
        if render_requested {
            if let Err(err) = self.request_render_current() {
                self.status = err;
            }
        }
        if auto_crop_requested {
            if let Err(err) = self.request_auto_crop_loaded() {
                self.status = err;
            }
        }
        if manual_crop_requested {
            if let Err(err) = self.request_manual_crop_confirmation() {
                self.status = err;
            }
        }
        if crop_cancel_requested {
            self.cancel_crop_edit();
        }
        if crop_apply_requested {
            if let Err(err) = self.apply_crop_edit() {
                self.status = err;
            }
        }
        if image_region_requested {
            if let Err(err) = self.request_image_region_edit() {
                self.status = err;
            }
        }
        if unexposed_region_requested {
            if let Err(err) = self.request_unexposed_region_edit() {
                self.status = err;
            }
        }
        if crop_and_invert_requested {
            if let Err(err) = self.request_crop_and_invert() {
                self.status = err;
            }
        }
        if color_invert_requested {
            if let Err(err) = self.request_region_color_invert() {
                self.status = err;
            }
        }
        if simple_color_invert_requested {
            if let Err(err) = self.request_simple_color_invert() {
                self.status = err;
            }
        }
        if apply_to_all_requested {
            if let Err(err) = self.request_apply_current_edit_to_all() {
                self.status = err;
            }
        }
        if export_diagnostics_requested {
            if let Err(err) = self.request_export_inversion_diagnostics() {
                self.status = err;
            }
        }
        if let Some((normalized_x, normalized_y)) = wb_sample_request {
            let result = self.request_white_balance_sample(normalized_x, normalized_y);
            if let Err(err) = result {
                self.status = err;
            }
        }
        if export_current_requested {
            if let Err(err) = self.request_export_current() {
                self.status = err;
            }
        }
        if export_all_requested {
            if let Err(err) = self.request_export_loaded() {
                self.status = err;
            }
        }
        self.dispatch_due_edit_render(ctx);
        self.sync_status_feedback();
        self.request_continuation_repaint(ctx);
    }
}

// =============================================================================
// Helpers private to `update()`
// =============================================================================

fn continuation_repaint_delay(
    busy: bool,
    pending_edit_render_deadline: Option<Instant>,
    now: Instant,
) -> Option<Duration> {
    if busy {
        Some(UI_REPAINT_INTERVAL)
    } else {
        pending_edit_render_deadline.map(|deadline| deadline.saturating_duration_since(now))
    }
}

fn select_visible_thumbnail<'a, T>(
    show_processed: bool,
    path: Option<&Path>,
    source_thumbnails: &'a std::collections::HashMap<PathBuf, T>,
    processed_thumbnails: &'a std::collections::HashMap<PathBuf, T>,
) -> Option<&'a T> {
    let path = path?;
    if show_processed {
        processed_thumbnails
            .get(path)
            .or_else(|| source_thumbnails.get(path))
    } else {
        source_thumbnails.get(path)
    }
}

fn visible_thumbnail_textures(
    show_processed: bool,
    source_thumbnails: &std::collections::HashMap<PathBuf, TextureHandle>,
    processed_thumbnails: &std::collections::HashMap<PathBuf, TextureHandle>,
) -> std::collections::HashMap<PathBuf, TextureHandle> {
    if !show_processed {
        return source_thumbnails.clone();
    }

    let mut visible = source_thumbnails.clone();
    visible.extend(
        processed_thumbnails
            .iter()
            .map(|(path, texture)| (path.clone(), texture.clone())),
    );
    visible
}

fn apply_preview_interaction(
    app: &mut SilverTurnUi,
    interaction: PreviewInteraction,
    wb_sample_request: &mut Option<(f32, f32)>,
) {
    if let Some(drag) = interaction.clone_handle_drag {
        app.move_clone_operation_handle(
            OperationId(drag.operation_id),
            drag.handle,
            drag.point,
            drag.drag_started,
        );
        return;
    }
    if let Some(operation_id) = interaction.clone_operation_selected {
        app.select_clone_operation(OperationId(operation_id));
        return;
    }
    if let Some(stroke_id) = interaction.clone_stroke_selected {
        app.select_clone_stroke(CloneStrokeId::new(stroke_id));
        return;
    }
    if let Some(drag) = interaction.clone_stroke_drag {
        app.handle_clone_stroke_drag(
            drag.point.0,
            drag.point.1,
            drag.drag_started,
            drag.drag_finished,
        );
        return;
    }
    if interaction.checkpoint_undo {
        app.push_current_undo_snapshot();
    }
    if let Some(zoom_target_steps) = interaction.zoom_target_steps {
        app.set_preview_zoom_target_steps(zoom_target_steps);
    }
    if let Some(pan) = interaction.pan {
        app.preview_pan = pan;
    }
    if let Some(pan_target) = interaction.pan_target {
        app.preview_pan_target = pan_target;
    }
    if let Some(crop_rect) = interaction.crop_changed {
        app.update_crop_edit(crop_rect);
    }
    if interaction.crop_cancel {
        app.cancel_crop_edit();
    }
    if interaction.crop_apply {
        if let Err(err) = app.apply_crop_edit() {
            app.status = err;
        }
    }
    if let Some((x, y)) = interaction.click {
        if app.clone_brush_active {
            app.handle_clone_brush_click(x, y);
        } else {
            *wb_sample_request = Some((x, y));
        }
    }
}

fn render_status_toasts(app: &mut SilverTurnUi, ctx: &egui::Context, palette: UiPalette) {
    let mut live_cards: Vec<(UiToastTone, String, String, bool)> = Vec::new();
    if let Some(render_busy) = &app.render_busy {
        live_cards.push((
            UiToastTone::Warning,
            match app.ui_language {
                UiLanguage::English => "Preview Worker".into(),
                UiLanguage::Japanese => "プレビュー処理".into(),
            },
            render_busy.label.clone(),
            true,
        ));
    }
    if app.thumbnail_busy {
        live_cards.push((
            UiToastTone::Info,
            match app.ui_language {
                UiLanguage::English => "Proxy Warmup".into(),
                UiLanguage::Japanese => "プロキシ生成".into(),
            },
            match app.ui_language {
                UiLanguage::English => "Generating in-memory proxies".into(),
                UiLanguage::Japanese => "切り替え用プロキシをメモリに生成中".into(),
            },
            true,
        ));
    }
    if let Some(export_busy) = &app.export_busy {
        let body = if let Some((completed, total, current)) = &export_busy.progress {
            format!("{}/{}  {}", completed, total, current)
        } else {
            export_busy.label.clone()
        };
        live_cards.push((
            UiToastTone::Warning,
            match app.ui_language {
                UiLanguage::English => "Export Queue".into(),
                UiLanguage::Japanese => "書き出し".into(),
            },
            body,
            true,
        ));
    }
    if app.gpu_self_test_running {
        live_cards.push((
            UiToastTone::Info,
            match app.ui_language {
                UiLanguage::English => "GPU Diagnostics".into(),
                UiLanguage::Japanese => "GPU診断".into(),
            },
            match app.ui_language {
                UiLanguage::English => "Running D3D12 self-test".into(),
                UiLanguage::Japanese => "D3D12セルフテスト中".into(),
            },
            true,
        ));
    }

    // Convert app-domain toasts to UI-domain toasts (they are structurally
    // identical but their enum namespaces differ).
    let ui_toasts: Vec<crate::ui::toast::ToastMessage> = app
        .toasts
        .iter()
        .map(|t| crate::ui::toast::ToastMessage {
            text: t.text.clone(),
            tone: map_tone(t.tone),
            created_at: t.created_at,
        })
        .collect();

    let live_refs: Vec<LiveCard<'_>> = live_cards
        .iter()
        .map(|(tone, title, body, spinner)| LiveCard {
            tone: *tone,
            title: title.as_str(),
            body: body.as_str(),
            show_spinner: *spinner,
        })
        .collect();

    draw_toasts(ctx, palette, app.ui_language, &ui_toasts, &live_refs);
}

fn draw_loaded_set_processing_modal(
    app: &SilverTurnUi,
    ctx: &egui::Context,
    palette: UiPalette,
) -> bool {
    let (completed, total, current) = app.loaded_set_processing_progress();
    let progress = (completed as f32 / total.max(1) as f32).clamp(0.0, 1.0);

    let mut cancel_requested = false;
    egui::Window::new("loaded_set_processing_modal")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .frame(
            egui::Frame::new()
                .fill(palette.panel)
                .stroke(egui::Stroke::new(2.0, palette.text))
                .inner_margin(egui::Margin::same(20)),
        )
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(520.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(app.tr("Inverting photos", "写真を反転中"))
                        .size(28.0)
                        .strong()
                        .color(palette.text),
                );
                ui.add_space(36.0);
                ui.add(egui::Spinner::new().size(46.0));
            });
            ui.add_space(28.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_width(ui.available_width())
                    .show_percentage(),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(format!(
                    "{}%{}  ({}/{})",
                    (progress * 100.0).round() as u32,
                    app.tr(" complete", "完了"),
                    completed,
                    total
                ))
                .size(14.0)
                .color(palette.text),
            );
            ui.label(
                egui::RichText::new(current)
                    .size(12.0)
                    .color(palette.text_muted),
            );
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(app.tr("Cancel", "キャンセル"))
                    .on_hover_text(app.tr(
                        "Cancel after the current safe processing point.",
                        "安全な処理境界でキャンセルします。",
                    ))
                    .clicked()
                {
                    cancel_requested = true;
                }
            });
        });
    cancel_requested
}

fn map_tone(tone: ToastTone) -> UiToastTone {
    match tone {
        ToastTone::Info => UiToastTone::Info,
        ToastTone::Success => UiToastTone::Success,
        ToastTone::Warning => UiToastTone::Warning,
        ToastTone::Error => UiToastTone::Error,
    }
}

fn inspector_controls_from(controls: &EditingControls) -> inspector::EditingControls {
    inspector::EditingControls {
        exposure_ev: controls.exposure_ev,
        temp: controls.temp,
        tint: controls.tint,
        contrast: controls.contrast,
        flip_horizontal: controls.flip_horizontal,
        region_density: controls.region_density,
    }
}

fn editing_controls_from(controls: &inspector::EditingControls) -> EditingControls {
    EditingControls {
        exposure_ev: controls.exposure_ev,
        temp: controls.temp,
        tint: controls.tint,
        contrast: controls.contrast,
        flip_horizontal: controls.flip_horizontal,
        region_density: controls.region_density,
    }
}

fn snapshot_with_controls(
    snapshot: &UndoSnapshot,
    controls: inspector::EditingControls,
) -> UndoSnapshot {
    let mut cloned = snapshot.clone();
    let controls = EditingControls {
        exposure_ev: controls.exposure_ev,
        temp: controls.temp,
        tint: controls.tint,
        contrast: controls.contrast,
        flip_horizontal: controls.flip_horizontal,
        region_density: controls.region_density,
    };
    cloned.controls = controls;
    if let Some(path) = cloned.input_path.clone() {
        cloned.per_image_controls.insert(path, controls);
    }
    cloned
}

fn undo_per_image_controls_snapshot(
    current_path: Option<&Path>,
    controls: EditingControls,
    per_image_controls: &std::collections::HashMap<PathBuf, EditingControls>,
) -> std::collections::HashMap<PathBuf, EditingControls> {
    let mut snapshot = per_image_controls.clone();
    if let Some(path) = current_path {
        snapshot.insert(path.to_path_buf(), controls);
    }
    snapshot
}

fn export_controls_for_path(
    per_image_controls: &HashMap<PathBuf, EditingControls>,
    path: &Path,
    fallback_controls: EditingControls,
) -> EditingControls {
    per_image_controls
        .get(path)
        .copied()
        .unwrap_or(fallback_controls)
}

fn loaded_export_controls_match_current(
    loaded_files: &[PathBuf],
    per_image_controls: &HashMap<PathBuf, EditingControls>,
    current_controls: EditingControls,
) -> bool {
    loaded_files.iter().all(|path| {
        export_controls_for_path(per_image_controls, path, current_controls) == current_controls
    })
}

fn loaded_export_clone_operations_are_empty(
    loaded_image_ids: &[ImageId],
    per_image_clone_operations: &HashMap<ImageId, Vec<CloneOperation>>,
) -> bool {
    loaded_image_ids.iter().all(|image_id| {
        per_image_clone_operations
            .get(image_id)
            .map_or(true, Vec::is_empty)
    })
}

fn loaded_export_heal_operations_are_empty(
    loaded_image_ids: &[ImageId],
    per_image_heal_operations: &HashMap<ImageId, Vec<HealOperation>>,
) -> bool {
    loaded_image_ids.iter().all(|image_id| {
        per_image_heal_operations
            .get(image_id)
            .map_or(true, Vec::is_empty)
    })
}

fn retouch_move_target(index: usize, len: usize, direction: RetouchOperationMove) -> Option<usize> {
    match direction {
        RetouchOperationMove::Up => index.checked_sub(1),
        RetouchOperationMove::Down => (index + 1 < len).then_some(index + 1),
    }
}

fn clone_operations_for_stroke(
    operations: &[CloneOperation],
    stroke_id: CloneStrokeId,
) -> Vec<&CloneOperation> {
    operations
        .iter()
        .filter(|operation| operation.stroke_id == Some(stroke_id))
        .collect()
}

#[cfg(test)]
fn clone_operation_ids_for_stroke(
    operations: &[CloneOperation],
    stroke_id: CloneStrokeId,
) -> Vec<OperationId> {
    clone_operations_for_stroke(operations, stroke_id)
        .into_iter()
        .map(|operation| operation.id)
        .collect()
}

fn contains_clone_stroke(operations: &[CloneOperation], stroke_id: CloneStrokeId) -> bool {
    operations
        .iter()
        .any(|operation| operation.stroke_id == Some(stroke_id))
}

fn remove_clone_stroke(
    operations: &mut Vec<CloneOperation>,
    stroke_id: CloneStrokeId,
) -> Vec<CloneOperation> {
    let mut removed = Vec::new();
    let mut index = 0usize;
    while index < operations.len() {
        if operations[index].stroke_id == Some(stroke_id) {
            removed.push(operations.remove(index));
        } else {
            index += 1;
        }
    }
    removed
}

fn update_clone_stroke<F>(
    operations: &mut [CloneOperation],
    stroke_id: CloneStrokeId,
    mut update: F,
) -> usize
where
    F: FnMut(&mut CloneOperation),
{
    let mut updated_count = 0usize;
    for operation in operations
        .iter_mut()
        .filter(|operation| operation.stroke_id == Some(stroke_id))
    {
        update(operation);
        *operation = operation.clone().normalized();
        updated_count += 1;
    }
    updated_count
}

fn clone_stroke_selection_view(
    operations: &[CloneOperation],
    stroke_id: CloneStrokeId,
) -> Option<CloneStrokeSelectionView> {
    let matching = clone_operations_for_stroke(operations, stroke_id);
    if matching.is_empty() {
        return None;
    }
    let stamp_count = matching.len();
    let radius = matching
        .iter()
        .map(|operation| operation.radius)
        .sum::<f32>()
        / stamp_count as f32;
    let feather = matching
        .iter()
        .map(|operation| operation.feather)
        .sum::<f32>()
        / stamp_count as f32;
    let opacity = matching
        .iter()
        .map(|operation| operation.opacity)
        .sum::<f32>()
        / stamp_count as f32;
    Some(CloneStrokeSelectionView {
        stroke_id,
        stamp_count,
        radius,
        feather,
        opacity,
        radius_mixed: matching
            .iter()
            .any(|operation| !same_f32(operation.radius, radius)),
        feather_mixed: matching
            .iter()
            .any(|operation| !same_f32(operation.feather, feather)),
        opacity_mixed: matching
            .iter()
            .any(|operation| !same_f32(operation.opacity, opacity)),
    })
}

fn same_f32(left: f32, right: f32) -> bool {
    (left - right).abs() <= 1.0e-6
}

fn replace_clone_operation(operations: &mut [CloneOperation], updated: CloneOperation) -> bool {
    if let Some(operation) = operations
        .iter_mut()
        .find(|operation| operation.id == updated.id)
    {
        *operation = updated.normalized();
        true
    } else {
        false
    }
}

fn replace_heal_operation(operations: &mut [HealOperation], updated: HealOperation) -> bool {
    if let Some(operation) = operations
        .iter_mut()
        .find(|operation| operation.id == updated.id)
    {
        *operation = updated.normalized();
        true
    } else {
        false
    }
}

fn sample_clone_stamp_targets(
    last_target: (f32, f32),
    current_target: (f32, f32),
    spacing: f32,
) -> Vec<(f32, f32)> {
    let spacing = spacing.max(0.001);
    let dx = current_target.0 - last_target.0;
    let dy = current_target.1 - last_target.1;
    let distance = (dx * dx + dy * dy).sqrt();
    if distance < spacing {
        return Vec::new();
    }

    let count = (distance / spacing).floor() as u32;
    (1..=count)
        .map(|step| {
            let t = (spacing * step as f32 / distance).min(1.0);
            (
                (last_target.0 + dx * t).clamp(0.0, 1.0),
                (last_target.1 + dy * t).clamp(0.0, 1.0),
            )
        })
        .collect()
}

fn normalized_point_in_bounds(point: (f32, f32)) -> bool {
    (0.0..=1.0).contains(&point.0) && (0.0..=1.0).contains(&point.1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegionColorInvertValidationError {
    MissingImageRegion,
    MissingFilmBase,
}

fn validate_region_color_invert_inputs(
    image_region_rect: Option<[f32; 4]>,
    film_base_rgb_sample: Option<[f32; 3]>,
    unexposed_region_rect: Option<[f32; 4]>,
    mode: RegionInversionMode,
) -> Result<(), RegionColorInvertValidationError> {
    if image_region_rect.is_none() {
        return Err(RegionColorInvertValidationError::MissingImageRegion);
    }
    if mode.requires_film_base()
        && film_base_rgb_sample.is_none()
        && unexposed_region_rect.is_none()
    {
        return Err(RegionColorInvertValidationError::MissingFilmBase);
    }
    Ok(())
}

fn reconcile_undo_loaded_selection(
    loaded_files: &[PathBuf],
    input_path: Option<PathBuf>,
    current_index: usize,
) -> (Option<PathBuf>, usize) {
    if loaded_files.is_empty() {
        return (None, 0);
    }

    if let Some(input_path) = input_path {
        if let Some(index) = loaded_files.iter().position(|path| path == &input_path) {
            return (Some(input_path), index);
        }
    }

    let index = current_index.min(loaded_files.len() - 1);
    (Some(loaded_files[index].clone()), index)
}

fn format_gpu_summary(devices: &[GpuDeviceInfo]) -> String {
    let native_devices: Vec<&GpuDeviceInfo> = devices
        .iter()
        .filter(|device| device.api_backend != GpuApiBackend::Cpu)
        .collect();

    if native_devices.is_empty() {
        return "GPU: CPU reference only; no D3D12 adapter detected.".to_string();
    }

    let preferred = native_devices
        .iter()
        .copied()
        .find(|device| {
            device.device_type == GpuDeviceType::Discrete
                || device.name.to_ascii_lowercase().contains("nvidia")
        })
        .or_else(|| native_devices.first().copied())
        .expect("native_devices is not empty");

    let memory = match (preferred.memory_available_mb, preferred.memory_total_mb) {
        (Some(available), Some(total)) => format!(" · {} / {} MB free", available, total),
        (Some(available), None) => format!(" · {} MB free", available),
        (None, Some(total)) => format!(" · {} MB", total),
        (None, None) => String::new(),
    };
    format!(
        "GPU: {} {} · {} · {}{}",
        native_devices.len(),
        if native_devices.len() == 1 {
            "adapter"
        } else {
            "adapters"
        },
        preferred.api_backend.label(),
        preferred.name,
        memory
    )
}

fn format_gpu_memory_suffix(device: &GpuDeviceInfo) -> String {
    match (device.memory_available_mb, device.memory_total_mb) {
        (Some(available), Some(total)) => format!(" · {} / {} MB free", available, total),
        (Some(available), None) => format!(" · {} MB free", available),
        (None, Some(total)) => format!(" · {} MB", total),
        (None, None) => String::new(),
    }
}

fn empty_as_na(value: &str) -> &str {
    if value.is_empty() {
        "n/a"
    } else {
        value
    }
}

fn preferred_gpu_config_from_devices_with_cuda_identity(
    devices: &[GpuDeviceInfo],
    backend: GpuApiBackend,
    preferred_cuda_identity: Option<&CudaAdapterIdentity>,
) -> Option<GpuSelectionConfig> {
    let device = preferred_device_from_devices(devices, backend, preferred_cuda_identity)?;

    Some(GpuSelectionConfig {
        gpu_mode: GpuMode::Custom,
        processing_backend: backend,
        export_backend: backend,
        display_backend: backend,
        gpu_index: Some(device.index),
        selected_d3d12_identity: device.d3d12_identity(),
        selected_cuda_identity: device.cuda_identity(),
        force_gpu_name: Some(device.name.clone()),
        prefer_high_performance_gpu: true,
        ..GpuSelectionConfig::default()
    })
}

fn preferred_device_from_devices<'a>(
    devices: &'a [GpuDeviceInfo],
    backend: GpuApiBackend,
    preferred_cuda_identity: Option<&CudaAdapterIdentity>,
) -> Option<&'a GpuDeviceInfo> {
    if backend == GpuApiBackend::Cuda {
        if let Some(preferred) = preferred_cuda_identity {
            if let Some(device) = devices.iter().find(|device| {
                device.api_backend == GpuApiBackend::Cuda
                    && device
                        .cuda_identity()
                        .as_ref()
                        .is_some_and(|identity| preferred.matches_runtime_identity(identity))
            }) {
                return Some(device);
            }
            if let Some(device) = devices.iter().find(|device| {
                device.api_backend == GpuApiBackend::Cuda
                    && device
                        .cuda_identity()
                        .as_ref()
                        .is_some_and(|identity| preferred.matches_stable_identity(identity))
            }) {
                return Some(device);
            }
        }
    }

    devices
        .iter()
        .filter(|device| device.api_backend == backend)
        .max_by_key(|device| {
            (
                u8::from(device.is_discrete),
                u8::from(device.device_type == GpuDeviceType::Discrete),
                device.memory_available_mb.unwrap_or(0),
                device.memory_total_mb.unwrap_or(0),
                usize::MAX.saturating_sub(device.index),
            )
        })
}

fn preferred_cuda_processing_config_from_devices(
    devices: &[GpuDeviceInfo],
    preferred_cuda_identity: Option<&CudaAdapterIdentity>,
) -> Option<GpuSelectionConfig> {
    let cuda_device =
        preferred_device_from_devices(devices, GpuApiBackend::Cuda, preferred_cuda_identity)?;
    let d3d12_config = preferred_d3d12_gpu_config_from_devices(devices);

    Some(GpuSelectionConfig {
        gpu_mode: GpuMode::Custom,
        processing_backend: GpuApiBackend::Cuda,
        export_backend: GpuApiBackend::Cuda,
        display_backend: GpuApiBackend::Cuda,
        gpu_index: Some(cuda_device.index),
        selected_d3d12_identity: d3d12_config
            .as_ref()
            .and_then(|config| config.selected_d3d12_identity.clone()),
        selected_cuda_identity: cuda_device.cuda_identity(),
        force_gpu_name: Some(cuda_device.name.clone()),
        prefer_high_performance_gpu: true,
        ..GpuSelectionConfig::default()
    })
}

fn format_gpu_self_test_result(result: &GpuSmokeTestResult) -> String {
    let backend = result.backend.to_ascii_uppercase();
    if let Some(reason) = &result.skipped_reason {
        return format!("{backend} self-test skipped: {reason}");
    }
    if let Some(error) = &result.error {
        return format!("{backend} self-test failed: {error}");
    }

    let verdict = if result.passed { "passed" } else { "failed" };
    format!(
        "{backend} self-test {verdict}: {} · max {:.8} · p99 {:.8} · {} ms",
        result.adapter_name, result.max_abs_error, result.p99_abs_error, result.elapsed_ms
    )
}

fn production_gpu_detail(summary: &RenderSummary) -> Option<String> {
    production_gpu_detail_from_warnings(&summary.neutral_negative.as_ref()?.warnings)
}

fn production_gpu_detail_from_warnings(warnings: &[String]) -> Option<String> {
    warnings
        .iter()
        .find(|warning| {
            let warning = warning.to_ascii_lowercase();
            warning.contains("production")
                && (warning.contains("cuda")
                    || warning.contains("d3d12")
                    || warning.contains("gpu"))
        })
        .cloned()
}

fn production_gpu_status_label(
    summary: &RenderSummary,
    language: crate::ui::theme::UiLanguage,
    selected_backend: GpuApiBackend,
) -> Option<&'static str> {
    let detail = production_gpu_detail(summary)?;
    let detail = detail.to_ascii_lowercase();
    if detail.contains("fallback") || detail.contains("unavailable") || detail.contains("failed") {
        return Some(match language {
            crate::ui::theme::UiLanguage::English => "GPU fallback",
            crate::ui::theme::UiLanguage::Japanese => "GPU fallback",
        });
    }
    if detail.contains("cuda") {
        return Some(match language {
            crate::ui::theme::UiLanguage::English => "CUDA production active",
            crate::ui::theme::UiLanguage::Japanese => "CUDA production使用中",
        });
    }
    if detail.contains("d3d12") {
        return Some(match language {
            crate::ui::theme::UiLanguage::English => {
                if selected_backend == GpuApiBackend::Cuda {
                    "D3D12 fallback active"
                } else {
                    "D3D12 production active"
                }
            }
            crate::ui::theme::UiLanguage::Japanese => {
                if selected_backend == GpuApiBackend::Cuda {
                    "D3D12 fallback使用中"
                } else {
                    "D3D12 production使用中"
                }
            }
        });
    }
    Some(match language {
        crate::ui::theme::UiLanguage::English => "GPU active",
        crate::ui::theme::UiLanguage::Japanese => "GPU使用中",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::color::{WB_CONTROL_MAX, WB_CONTROL_MIN};
    use silverturn_core::render::EditRecipe;

    #[test]
    fn render_controls_ready_tracks_loaded_input_path() {
        assert!(!render_controls_ready(None));
        assert!(render_controls_ready(Some(Path::new("scan.dng"))));
    }

    #[test]
    fn export_controls_ready_requires_output_and_loaded_input() {
        let output_dir = Path::new("out");
        let input_path = Path::new("scan.dng");

        assert!(!export_controls_ready(None, Some(input_path)));
        assert!(!export_controls_ready(Some(output_dir), None));
        assert!(export_controls_ready(Some(output_dir), Some(input_path)));
    }

    #[test]
    fn recipe_from_config_preserves_shared_crop_rect() {
        let recipe = recipe_from_config(
            &ConversionConfig::default(),
            true,
            Some([0.0, 0.12, 1.0, 0.76]),
            &[],
            &[],
        );

        assert!(recipe.flip_horizontal);
        assert_eq!(recipe.crop_rect, Some([0.0, 0.12, 1.0, 0.76]));
        let _: EditRecipe = recipe;
    }

    #[test]
    fn recipe_from_config_preserves_clone_operations() {
        let clone = CloneOperation {
            id: OperationId(11),
            enabled: true,
            image_id: Some(3),
            stroke_id: None,
            stroke_index: None,
            target_x: 0.6,
            target_y: 0.5,
            source_x: 0.2,
            source_y: 0.5,
            radius: 0.04,
            feather: 0.45,
            opacity: 0.8,
            algorithm_version: 1,
        };

        let recipe = recipe_from_config(
            &ConversionConfig::default(),
            false,
            None,
            &[clone.clone()],
            &[],
        );

        assert_eq!(recipe.clone_operations, vec![clone]);
    }

    #[test]
    fn retouch_recipe_from_config_preserves_heal_operations() {
        let heal = HealOperation {
            id: OperationId(12),
            enabled: true,
            image_id: Some(3),
            stroke_id: None,
            stroke_index: None,
            target_x: 0.6,
            target_y: 0.5,
            source_x: 0.2,
            source_y: 0.5,
            radius: 0.04,
            feather: 0.45,
            opacity: 0.8,
            algorithm_version: 1,
        };

        let recipe = recipe_from_config(
            &ConversionConfig::default(),
            false,
            None,
            &[],
            &[heal.clone()],
        );

        assert_eq!(recipe.heal_operations, vec![heal]);
    }

    #[test]
    fn loaded_export_clone_operations_require_per_file_export() {
        let first = ImageId::new(1);
        let second = ImageId::new(2);
        let mut operations = HashMap::new();
        assert!(loaded_export_clone_operations_are_empty(
            &[first, second],
            &operations
        ));

        operations.insert(
            second,
            vec![CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.25,
                source_y: 0.25,
                radius: 0.04,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            }],
        );

        assert!(!loaded_export_clone_operations_are_empty(
            &[first, second],
            &operations
        ));
    }

    #[test]
    fn loaded_export_heal_operations_require_per_file_export() {
        let first = ImageId::new(1);
        let second = ImageId::new(2);
        let mut operations = HashMap::new();
        assert!(loaded_export_heal_operations_are_empty(
            &[first, second],
            &operations
        ));

        operations.insert(
            second,
            vec![HealOperation {
                id: OperationId(12),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.2,
                source_y: 0.2,
                radius: 0.04,
                feather: 0.4,
                opacity: 1.0,
                algorithm_version: 1,
            }],
        );

        assert!(!loaded_export_heal_operations_are_empty(
            &[first, second],
            &operations
        ));
    }

    fn clone_test_operation(
        id: u64,
        stroke_id: Option<CloneStrokeId>,
        radius: f32,
    ) -> CloneOperation {
        CloneOperation {
            id: OperationId(id),
            enabled: true,
            image_id: None,
            stroke_id,
            stroke_index: stroke_id.map(|_| id as u32),
            target_x: 0.5,
            target_y: 0.5,
            source_x: 0.25,
            source_y: 0.25,
            radius,
            feather: 0.5,
            opacity: 1.0,
            algorithm_version: 1,
        }
    }

    #[test]
    fn clone_operations_for_stroke_returns_only_matching_operations() {
        let stroke = CloneStrokeId::new(7);
        let other = CloneStrokeId::new(8);
        let operations = vec![
            clone_test_operation(1, Some(stroke), 0.03),
            clone_test_operation(2, None, 0.03),
            clone_test_operation(3, Some(other), 0.03),
            clone_test_operation(4, Some(stroke), 0.04),
        ];

        assert_eq!(
            clone_operation_ids_for_stroke(&operations, stroke),
            vec![OperationId(1), OperationId(4)]
        );
        assert!(clone_operation_ids_for_stroke(&operations, CloneStrokeId::new(99)).is_empty());
    }

    #[test]
    fn remove_clone_stroke_removes_all_matching_and_preserves_other_order() {
        let stroke = CloneStrokeId::new(7);
        let other = CloneStrokeId::new(8);
        let mut operations = vec![
            clone_test_operation(1, Some(stroke), 0.03),
            clone_test_operation(2, None, 0.03),
            clone_test_operation(3, Some(other), 0.03),
            clone_test_operation(4, Some(stroke), 0.04),
        ];

        let removed = remove_clone_stroke(&mut operations, stroke);

        assert_eq!(
            removed
                .iter()
                .map(|operation| operation.id)
                .collect::<Vec<_>>(),
            vec![OperationId(1), OperationId(4)]
        );
        assert_eq!(
            operations
                .iter()
                .map(|operation| operation.id)
                .collect::<Vec<_>>(),
            vec![OperationId(2), OperationId(3)]
        );
    }

    #[test]
    fn update_clone_stroke_updates_only_matching_operations() {
        let stroke = CloneStrokeId::new(7);
        let mut operations = vec![
            clone_test_operation(1, Some(stroke), 0.03),
            clone_test_operation(2, None, 0.03),
            clone_test_operation(3, Some(stroke), 0.04),
        ];

        let updated = update_clone_stroke(&mut operations, stroke, |operation| {
            operation.radius = 0.08;
            operation.opacity = 0.25;
        });

        assert_eq!(updated, 2);
        assert_eq!(operations[0].radius, 0.08);
        assert_eq!(operations[0].opacity, 0.25);
        assert_eq!(operations[1].radius, 0.03);
        assert_eq!(operations[1].opacity, 1.0);
        assert_eq!(operations[2].radius, 0.08);
        assert_eq!(
            operations
                .iter()
                .map(|operation| operation.id)
                .collect::<Vec<_>>(),
            vec![OperationId(1), OperationId(2), OperationId(3)]
        );
    }

    #[test]
    fn clone_stroke_selection_view_reports_mixed_values() {
        let stroke = CloneStrokeId::new(7);
        let operations = vec![
            clone_test_operation(1, Some(stroke), 0.03),
            clone_test_operation(2, Some(stroke), 0.05),
        ];

        let view = clone_stroke_selection_view(&operations, stroke).unwrap();

        assert_eq!(view.stamp_count, 2);
        assert!(view.radius_mixed);
        assert!((view.radius - 0.04).abs() < 1.0e-6);
        assert!(!view.feather_mixed);
        assert!(clone_stroke_selection_view(&operations, CloneStrokeId::new(99)).is_none());
    }

    #[test]
    fn replace_clone_operation_updates_matching_id_and_normalizes_values() {
        let mut operations = vec![
            CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.25,
                target_y: 0.25,
                source_x: 0.1,
                source_y: 0.1,
                radius: 0.03,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            },
            CloneOperation {
                id: OperationId(2),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.75,
                target_y: 0.75,
                source_x: 0.2,
                source_y: 0.2,
                radius: 0.04,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            },
        ];
        let updated = CloneOperation {
            id: OperationId(2),
            enabled: true,
            image_id: None,
            stroke_id: None,
            stroke_index: None,
            target_x: 2.0,
            target_y: -1.0,
            source_x: 0.4,
            source_y: 0.4,
            radius: 2.0,
            feather: 1.5,
            opacity: -0.5,
            algorithm_version: 1,
        };

        assert!(replace_clone_operation(&mut operations, updated));

        assert_eq!(operations[0].target_x, 0.25);
        assert_eq!(operations[1].target_x, 1.0);
        assert_eq!(operations[1].target_y, 0.0);
        assert_eq!(operations[1].radius, 0.5);
        assert_eq!(operations[1].feather, 1.0);
        assert_eq!(operations[1].opacity, 0.0);
    }

    #[test]
    fn replace_clone_operation_returns_false_for_missing_id() {
        let mut operations = vec![CloneOperation {
            id: OperationId(1),
            enabled: true,
            image_id: None,
            stroke_id: None,
            stroke_index: None,
            target_x: 0.25,
            target_y: 0.25,
            source_x: 0.1,
            source_y: 0.1,
            radius: 0.03,
            feather: 0.5,
            opacity: 1.0,
            algorithm_version: 1,
        }];

        assert!(!replace_clone_operation(
            &mut operations,
            CloneOperation {
                id: OperationId(99),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.5,
                source_y: 0.5,
                radius: 0.05,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            }
        ));
        assert_eq!(operations[0].target_x, 0.25);
    }

    #[test]
    fn retouch_move_target_respects_operation_bounds() {
        assert_eq!(retouch_move_target(1, 3, RetouchOperationMove::Up), Some(0));
        assert_eq!(
            retouch_move_target(1, 3, RetouchOperationMove::Down),
            Some(2)
        );
        assert_eq!(retouch_move_target(0, 3, RetouchOperationMove::Up), None);
        assert_eq!(retouch_move_target(2, 3, RetouchOperationMove::Down), None);
    }

    #[test]
    fn sample_clone_stamp_targets_returns_empty_below_spacing() {
        let samples = sample_clone_stamp_targets((0.1, 0.1), (0.14, 0.1), 0.05);

        assert!(samples.is_empty());
    }

    #[test]
    fn sample_clone_stamp_targets_returns_ordered_points() {
        let samples = sample_clone_stamp_targets((0.0, 0.25), (0.5, 0.25), 0.125);

        assert_eq!(samples.len(), 4);
        assert!((samples[0].0 - 0.125).abs() < 1.0e-6);
        assert!((samples[1].0 - 0.25).abs() < 1.0e-6);
        assert!((samples[2].0 - 0.375).abs() < 1.0e-6);
        assert!((samples[3].0 - 0.5).abs() < 1.0e-6);
        assert!(samples.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[test]
    fn clone_stroke_source_offset_is_preserved_for_sampled_targets() {
        let source_offset = (-0.2, 0.1);
        let samples = sample_clone_stamp_targets((0.25, 0.5), (0.75, 0.5), 0.25);
        let sources: Vec<(f32, f32)> = samples
            .iter()
            .map(|target| (target.0 + source_offset.0, target.1 + source_offset.1))
            .collect();

        assert_eq!(samples.len(), 2);
        for (target, source) in samples.iter().zip(sources.iter()) {
            assert!((source.0 - target.0 - source_offset.0).abs() < 1.0e-6);
            assert!((source.1 - target.1 - source_offset.1).abs() < 1.0e-6);
        }
    }

    #[test]
    fn wb_bounds_match_ui_constants() {
        assert_eq!(WB_CONTROL_MIN, -10.0);
        assert_eq!(WB_CONTROL_MAX, 10.0);
    }

    #[test]
    fn continuation_repaint_delay_tracks_busy_and_pending_edit_render() {
        let now = Instant::now();

        assert_eq!(
            continuation_repaint_delay(true, Some(now + Duration::from_secs(1)), now),
            Some(UI_REPAINT_INTERVAL)
        );
        assert_eq!(
            continuation_repaint_delay(false, Some(now + Duration::from_millis(50)), now),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            continuation_repaint_delay(false, Some(now - Duration::from_millis(1)), now),
            Some(Duration::ZERO)
        );
        assert_eq!(continuation_repaint_delay(false, None, now), None);
    }

    #[test]
    fn undo_per_image_controls_snapshot_stores_current_path_controls() {
        let current_path = PathBuf::from("scan_002.rw2");
        let other_path = PathBuf::from("scan_001.rw2");
        let current_controls = EditingControls {
            exposure_ev: 0.5,
            temp: 1.0,
            ..EditingControls::default()
        };
        let other_controls = EditingControls {
            exposure_ev: -0.25,
            tint: 0.4,
            ..EditingControls::default()
        };
        let mut per_image = std::collections::HashMap::new();
        per_image.insert(other_path.clone(), other_controls);

        let snapshot = undo_per_image_controls_snapshot(
            Some(current_path.as_path()),
            current_controls,
            &per_image,
        );

        assert_eq!(snapshot.get(&current_path), Some(&current_controls));
        assert_eq!(snapshot.get(&other_path), Some(&other_controls));
    }

    #[test]
    fn export_controls_for_path_uses_current_controls_for_missing_per_image_state() {
        let path = PathBuf::from("scan_001.rw2");
        let fallback = EditingControls {
            exposure_ev: 0.75,
            temp: 0.25,
            ..EditingControls::default()
        };
        let explicit = EditingControls {
            exposure_ev: -0.5,
            contrast: 0.2,
            ..EditingControls::default()
        };
        let mut per_image = HashMap::new();

        assert_eq!(
            export_controls_for_path(&per_image, &path, fallback),
            fallback
        );

        per_image.insert(path.clone(), explicit);
        assert_eq!(
            export_controls_for_path(&per_image, &path, fallback),
            explicit
        );
    }

    #[test]
    fn loaded_export_controls_match_current_treats_missing_paths_as_current() {
        let loaded = vec![PathBuf::from("scan_001.rw2"), PathBuf::from("scan_002.rw2")];
        let current = EditingControls {
            exposure_ev: 0.5,
            ..EditingControls::default()
        };
        let different = EditingControls {
            exposure_ev: -0.5,
            ..EditingControls::default()
        };
        let mut per_image = HashMap::new();

        assert!(loaded_export_controls_match_current(
            &loaded, &per_image, current
        ));

        per_image.insert(loaded[0].clone(), current);
        assert!(loaded_export_controls_match_current(
            &loaded, &per_image, current
        ));

        per_image.insert(loaded[1].clone(), different);
        assert!(!loaded_export_controls_match_current(
            &loaded, &per_image, current
        ));
    }

    #[test]
    fn region_color_invert_validation_rejects_missing_inputs_before_state_changes() {
        assert_eq!(
            validate_region_color_invert_inputs(None, None, None, RegionInversionMode::Density),
            Err(RegionColorInvertValidationError::MissingImageRegion)
        );
        assert_eq!(
            validate_region_color_invert_inputs(
                Some([0.1, 0.1, 0.8, 0.8]),
                None,
                None,
                RegionInversionMode::Density
            ),
            Err(RegionColorInvertValidationError::MissingFilmBase)
        );
        assert_eq!(
            validate_region_color_invert_inputs(
                Some([0.1, 0.1, 0.8, 0.8]),
                Some([0.9, 0.75, 0.6]),
                None,
                RegionInversionMode::Density
            ),
            Ok(())
        );
        assert_eq!(
            validate_region_color_invert_inputs(
                Some([0.1, 0.1, 0.8, 0.8]),
                None,
                None,
                RegionInversionMode::RawNormalized
            ),
            Ok(())
        );
    }

    #[test]
    fn reconcile_undo_loaded_selection_keeps_input_path_and_index_consistent() {
        let loaded = vec![
            PathBuf::from("scan_001.rw2"),
            PathBuf::from("scan_002.rw2"),
            PathBuf::from("scan_003.rw2"),
        ];

        let (path, index) =
            reconcile_undo_loaded_selection(&loaded, Some(PathBuf::from("scan_003.rw2")), 0);
        assert_eq!(path, Some(PathBuf::from("scan_003.rw2")));
        assert_eq!(index, 2);

        let (path, index) =
            reconcile_undo_loaded_selection(&loaded, Some(PathBuf::from("missing.rw2")), 99);
        assert_eq!(path, Some(PathBuf::from("scan_003.rw2")));
        assert_eq!(index, 2);

        let (path, index) = reconcile_undo_loaded_selection(&[], Some(PathBuf::from("x.rw2")), 9);
        assert_eq!(path, None);
        assert_eq!(index, 0);
    }

    #[test]
    fn visible_thumbnail_selection_keeps_source_and_processed_separate() {
        let source_path = PathBuf::from("scan_001.rw2");
        let processed_path = PathBuf::from("scan_002.rw2");
        let mut source = std::collections::HashMap::new();
        source.insert(source_path.clone(), "source-1");
        source.insert(processed_path.clone(), "source-2");
        let mut processed = std::collections::HashMap::new();
        processed.insert(processed_path.clone(), "processed-2");

        assert_eq!(
            select_visible_thumbnail(false, Some(source_path.as_path()), &source, &processed),
            Some(&"source-1")
        );
        assert_eq!(
            select_visible_thumbnail(false, Some(processed_path.as_path()), &source, &processed),
            Some(&"source-2")
        );
        assert_eq!(
            select_visible_thumbnail(true, Some(processed_path.as_path()), &source, &processed),
            Some(&"processed-2")
        );
        assert_eq!(
            select_visible_thumbnail(true, Some(source_path.as_path()), &source, &processed),
            Some(&"source-1")
        );
    }

    #[test]
    fn processed_thumbnail_fallback_is_display_only_and_keeps_maps_separate() {
        let source_path = PathBuf::from("scan_001.rw2");
        let processed_path = PathBuf::from("scan_002.rw2");
        let mut source = std::collections::HashMap::new();
        source.insert(source_path.clone(), "source-1");
        source.insert(processed_path.clone(), "source-2");
        let mut processed = std::collections::HashMap::new();
        processed.insert(processed_path.clone(), "processed-2");

        let fallback =
            select_visible_thumbnail(true, Some(source_path.as_path()), &source, &processed);

        assert_eq!(fallback, Some(&"source-1"));
        assert!(!processed.contains_key(&source_path));
        assert_eq!(source.get(&processed_path), Some(&"source-2"));
        assert_eq!(processed.get(&processed_path), Some(&"processed-2"));
    }

    #[test]
    fn processed_preview_spec_hash_changes_with_preview_contract() {
        let base = PreviewSpec {
            max_proxy_dim: 720,
            max_preview_dim: 720,
            tile_size: 256,
            display_gamma: true,
        };
        let proxy_changed = PreviewSpec {
            max_proxy_dim: 1080,
            ..base
        };
        let display_changed = PreviewSpec {
            display_gamma: false,
            ..base
        };

        assert_ne!(
            processed_preview_spec_hash(&base),
            processed_preview_spec_hash(&proxy_changed)
        );
        assert_ne!(
            processed_preview_spec_hash(&base),
            processed_preview_spec_hash(&display_changed)
        );
    }

    #[test]
    fn processed_preview_cache_identity_tracks_render_inputs() {
        let recipe = EditRecipe::default();
        let mut warmer_recipe = recipe.clone();
        warmer_recipe.temp = 0.2;
        let roll_profile = RollProfile::passthrough_preview();
        let roll_profile_with_base =
            RollProfile::region_color_negative([0.0, 0.0, 1.0, 1.0], [0.8, 0.7, 0.6]);
        let preview_spec = PreviewSpec {
            max_proxy_dim: 720,
            max_preview_dim: 720,
            tile_size: 256,
            display_gamma: true,
        };
        let larger_preview_spec = PreviewSpec {
            max_proxy_dim: 1080,
            max_preview_dim: 1080,
            ..preview_spec
        };

        let base = processed_preview_cache_identity(
            10,
            &recipe,
            &roll_profile,
            &preview_spec,
            ProxyResolution::P720,
        );

        assert_ne!(
            base,
            processed_preview_cache_identity(
                11,
                &recipe,
                &roll_profile,
                &preview_spec,
                ProxyResolution::P720
            )
        );
        assert_ne!(
            base,
            processed_preview_cache_identity(
                10,
                &warmer_recipe,
                &roll_profile,
                &preview_spec,
                ProxyResolution::P720
            )
        );
        assert_ne!(
            base,
            processed_preview_cache_identity(
                10,
                &recipe,
                &roll_profile_with_base,
                &preview_spec,
                ProxyResolution::P720
            )
        );
        assert_ne!(
            base,
            processed_preview_cache_identity(
                10,
                &recipe,
                &roll_profile,
                &larger_preview_spec,
                ProxyResolution::P720
            )
        );
        assert_ne!(
            base,
            processed_preview_cache_identity(
                10,
                &recipe,
                &roll_profile,
                &preview_spec,
                ProxyResolution::P1080
            )
        );
    }

    #[test]
    fn processed_preview_cache_entry_estimate_counts_working_and_texture_bytes() {
        let image = ImageBuffer::new(10, 5);

        assert_eq!(
            estimate_processed_preview_cache_entry_bytes(&image),
            10 * 5 * 3 * std::mem::size_of::<f32>() + 10 * 5 * 4
        );
    }

    #[test]
    fn preview_result_key_accepts_only_matching_generation() {
        let image = ImageId::new(1);
        let expected = PreviewCacheKey {
            image_id: image,
            edit_revision: EditRevision::new(2),
            preview_size: PreviewSize::Fit {
                max_proxy_dim: 720,
                max_preview_dim: 720,
            },
        };

        assert!(preview_result_matches_expected_key(
            Some(expected),
            Some(expected)
        ));
        assert!(preview_result_matches_expected_key(None, None));
        assert!(preview_result_matches_expected_key(None, Some(expected)));
        assert!(!preview_result_matches_expected_key(Some(expected), None));
        assert!(!preview_result_matches_expected_key(
            Some(expected),
            Some(PreviewCacheKey {
                edit_revision: EditRevision::new(3),
                ..expected
            })
        ));
        assert!(!preview_result_matches_expected_key(
            Some(expected),
            Some(PreviewCacheKey {
                image_id: ImageId::new(2),
                ..expected
            })
        ));
        assert!(!preview_result_matches_expected_key(
            Some(expected),
            Some(PreviewCacheKey {
                preview_size: PreviewSize::Full,
                ..expected
            })
        ));
    }

    #[test]
    fn protected_loaded_set_cache_paths_keeps_current_neighbors_only() {
        let loaded = vec![
            PathBuf::from("scan_001.rw2"),
            PathBuf::from("scan_002.rw2"),
            PathBuf::from("scan_003.rw2"),
            PathBuf::from("scan_004.rw2"),
            PathBuf::from("scan_005.rw2"),
        ];

        let protected = protected_loaded_set_cache_paths(&loaded, 2, 1);

        assert!(!protected.contains(&loaded[0]));
        assert!(protected.contains(&loaded[1]));
        assert!(protected.contains(&loaded[2]));
        assert!(protected.contains(&loaded[3]));
        assert!(!protected.contains(&loaded[4]));
    }

    #[test]
    fn protected_loaded_set_cache_paths_clamps_out_of_range_index() {
        let loaded = vec![PathBuf::from("scan_001.rw2"), PathBuf::from("scan_002.rw2")];

        let protected = protected_loaded_set_cache_paths(&loaded, 99, 1);

        assert!(protected.contains(&loaded[0]));
        assert!(protected.contains(&loaded[1]));
    }

    #[test]
    fn gpu_summary_prefers_discrete_adapter() {
        let devices = vec![
            GpuDeviceInfo {
                index: 0,
                name: "CPU reference backend".to_string(),
                vendor: "SilverTurn".to_string(),
                device_type: GpuDeviceType::Cpu,
                api_backend: GpuApiBackend::Cpu,
                is_integrated: false,
                is_discrete: false,
                memory_total_mb: None,
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: None,
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
            GpuDeviceInfo {
                index: 1,
                name: "Integrated GPU".to_string(),
                vendor: "Vendor".to_string(),
                device_type: GpuDeviceType::Integrated,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: true,
                is_discrete: false,
                memory_total_mb: Some(512),
                memory_available_mb: Some(256),
                adapter_luid_low: Some(41),
                adapter_luid_high: Some(4),
                vendor_id: Some(0x8086),
                device_id: Some(0x1234),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(512 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
            GpuDeviceInfo {
                index: 2,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7000),
                adapter_luid_low: Some(42),
                adapter_luid_high: Some(4),
                vendor_id: Some(0x10DE),
                device_id: Some(0x24DD),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(8018 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
        ];

        let label = format_gpu_summary(&devices);

        assert!(label.contains("2 adapters"));
        assert!(label.contains("RTX 3070"));
    }

    #[test]
    fn startup_prefers_d3d12_even_when_cuda_is_available() {
        let devices = vec![
            GpuDeviceInfo {
                index: 1,
                name: "NVIDIA CUDA RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7600),
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: Some(0x10DE),
                device_id: Some(0x249D),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(8018 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
            GpuDeviceInfo {
                index: 2,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7200),
                adapter_luid_low: Some(0x184FD),
                adapter_luid_high: Some(0),
                vendor_id: Some(0x10DE),
                device_id: Some(0x249D),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(8018 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
        ];

        let config = preferred_d3d12_gpu_config_from_devices(&devices)
            .expect("D3D12 config should be selected for production startup");

        assert_eq!(config.processing_backend, GpuApiBackend::D3d12);
        assert_eq!(config.export_backend, GpuApiBackend::D3d12);
        assert_eq!(config.display_backend, GpuApiBackend::D3d12);
        assert_eq!(config.gpu_index, Some(2));
    }

    #[test]
    fn persisted_cuda_identity_overrides_cuda_ranking() {
        let devices = vec![
            GpuDeviceInfo {
                index: 4,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8191),
                memory_available_mb: Some(7000),
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(8588886016),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
            GpuDeviceInfo {
                index: 5,
                name: "NVIDIA GeForce RTX 5090".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(24576),
                memory_available_mb: Some(24000),
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(24576 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(1),
                cuda_uuid: Some("cuda-rtx-5090".to_string()),
                cuda_luid: Some("00000000:00022222".to_string()),
                cuda_device_node_mask: Some(1),
            },
        ];
        let pinned = CudaAdapterIdentity {
            name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
            ordinal: 0,
            uuid: Some("cuda-rtx-3070".to_string()),
            luid: Some("00000000:00018EA1".to_string()),
            device_node_mask: Some(1),
            total_memory_bytes: Some(8588886016),
        };

        let config = preferred_cuda_processing_config_from_devices(&devices, Some(&pinned))
            .expect("pinned CUDA adapter should be resolved");

        assert_eq!(config.processing_backend, GpuApiBackend::Cuda);
        assert_eq!(config.display_backend, GpuApiBackend::Cuda);
        assert_eq!(config.gpu_index, Some(4));
        assert_eq!(config.selected_cuda_identity, Some(pinned));
    }

    #[test]
    fn gpu_self_test_result_label_includes_failure_reason() {
        let result = GpuSmokeTestResult {
            backend: "d3d12".to_string(),
            adapter_name: String::new(),
            adapter_vendor: String::new(),
            input_len: 0,
            mean_abs_error: 0.0,
            max_abs_error: 0.0,
            p99_abs_error: 0.0,
            passed: false,
            elapsed_ms: 0,
            skipped_reason: Some("no adapter".to_string()),
            error: None,
        };

        assert!(format_gpu_self_test_result(&result).contains("no adapter"));
    }

    #[test]
    fn production_gpu_detail_detects_cuda_and_fallback_warnings_case_insensitively() {
        let warnings = vec![
            "CUDA production full density pipeline used on NVIDIA GeForce RTX 3070 Laptop GPU"
                .to_string(),
        ];
        assert!(production_gpu_detail_from_warnings(&warnings)
            .unwrap()
            .contains("CUDA production"));

        let warnings = vec![
            "cuda full density pipeline failed and CPU reference path was used: launch failed"
                .to_string(),
        ];
        assert!(production_gpu_detail_from_warnings(&warnings).is_none());

        let warnings = vec![
            "cuda production full density pipeline failed and CPU fallback used: launch failed"
                .to_string(),
        ];
        assert!(production_gpu_detail_from_warnings(&warnings)
            .unwrap()
            .contains("fallback"));
    }
}
