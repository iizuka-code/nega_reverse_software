use silverturn_core::pipeline::ConversionStageTimings;
use silverturn_core::render::{
    EditRecipe, ExportReplayResult, ExportSpec, PreviewSpec, PreviewTileRequest, RenderEngine,
    RenderSourceProvider, RenderStatistics, RollProfile, SourceAsset,
};
use silverturn_core::{
    log_gpu_config_snapshot, preferred_d3d12_gpu_config, GpuSelectionConfig, ImageBuffer,
    SilverTurnError,
};
use silverturn_io::{
    decode_export_source, decode_proxy, decode_proxy_with_gpu, decode_source, inspect_source,
};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::{write_export_result, ExportImageFormat};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendSaveFormat {
    Tiff,
    Png,
    Jpeg,
}

impl BackendSaveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Tiff => "tiff",
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendNameStyle {
    Positive,
    SourceStem,
    BakedSingle,
}

#[derive(Debug, Clone, Default)]
pub struct BackendSnapshot {
    pub busy: bool,
    pub preview_busy: bool,
    pub export_busy: bool,
    pub queued_exports: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendProgressStage {
    InspectingSource,
    DecodingProxy,
    DecodingSourcePreview,
    RenderingPreview,
    ProcessingPreview,
    RenderingTiles,
    GeneratingThumbnails,
    AnalyzingAutoCrop,
    SamplingWhiteBalance,
    Cancelled,
}

#[derive(Debug, Clone)]
pub enum BackendCommand {
    ConfigureGpu {
        config: Option<GpuSelectionConfig>,
    },
    ConfigureProxyCache {
        max_entries: usize,
    },
    ClearRenderCaches,
    OpenAsset {
        request_id: u64,
        path: PathBuf,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    },
    OpenSourcePreview {
        request_id: u64,
        path: PathBuf,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    },
    RenderPreview {
        request_id: u64,
        asset: SourceAsset,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    },
    PrefetchNeighbors {
        content_id: u64,
        paths: Vec<PathBuf>,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
        thumbnail_max_dim: u32,
    },
    PrefetchProcessed {
        content_id: u64,
        paths: Vec<PathBuf>,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
        thumbnail_max_dim: u32,
    },
    AutoCropBatch {
        request_id: u64,
        paths: Vec<PathBuf>,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        preview_spec: PreviewSpec,
    },
    SampleWhiteBalance {
        request_id: u64,
        path: PathBuf,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        export_spec: ExportSpec,
        normalized_x: f32,
        normalized_y: f32,
        radius: u32,
        axis_scale: f32,
    },
    Cancel {
        request_id: u64,
    },
    QueueExport {
        request_id: u64,
        files: Vec<PathBuf>,
        output_dir: PathBuf,
        roll_profile: RollProfile,
        recipe: EditRecipe,
        export_spec: ExportSpec,
        format: BackendSaveFormat,
        name_style: BackendNameStyle,
    },
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum BackendEvent {
    PreviewReady {
        request_id: u64,
        path: PathBuf,
        asset: SourceAsset,
        working_image: Arc<ImageBuffer>,
        display_image: ImageBuffer,
        statistics: RenderStatistics,
        timings: ConversionStageTimings,
    },
    ThumbnailReady {
        content_id: u64,
        path: PathBuf,
        thumbnail: ImageBuffer,
    },
    ProcessedThumbnailReady {
        content_id: u64,
        path: PathBuf,
        thumbnail: ImageBuffer,
    },
    ProcessedPreviewReady {
        content_id: u64,
        path: PathBuf,
        working_image: Arc<ImageBuffer>,
        display_image: ImageBuffer,
        statistics: RenderStatistics,
        timings: ConversionStageTimings,
        thumbnail: ImageBuffer,
    },
    GpuConfigured {
        worker: String,
        config: Option<GpuSelectionConfig>,
    },
    ThumbnailsFinished {
        content_id: u64,
    },
    AutoCropReady {
        request_id: u64,
        crop_rect: Option<[f32; 4]>,
        analyzed: usize,
    },
    WhiteBalanceSampled {
        request_id: u64,
        sample_rgb: [f32; 3],
        delta_temp: f32,
        delta_tint: f32,
    },
    Progress {
        request_id: u64,
        stage: BackendProgressStage,
        message: String,
    },
    ExportProgress {
        request_id: u64,
        completed: usize,
        total: usize,
        current: String,
        gpu_status: Option<String>,
    },
    ExportFinished {
        request_id: u64,
        exported: usize,
        total: usize,
        output_dir: PathBuf,
        first_error: Option<String>,
        cancelled: bool,
    },
    Failed {
        request_id: u64,
        message: String,
    },
}

pub struct ProcessingBackend {
    preview_tx: Sender<BackendCommand>,
    export_tx: Sender<BackendCommand>,
    event_rx: Receiver<BackendEvent>,
    snapshot: Arc<Mutex<BackendSnapshot>>,
    preview_join: Option<JoinHandle<()>>,
    export_join: Option<JoinHandle<()>>,
}

impl ProcessingBackend {
    pub fn new() -> Self {
        let (preview_tx, preview_rx) = mpsc::channel();
        let (export_tx, export_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(BackendSnapshot::default()));
        let preview_snapshot = snapshot.clone();
        let preview_event_tx = event_tx.clone();
        let initial_gpu_config = default_gpu_processing_config();
        let preview_initial_gpu_config = initial_gpu_config.clone();

        let preview_join = thread::spawn(move || {
            let provider = IoRenderSourceProvider;
            let mut engine = RenderEngine::new(provider);
            log_gpu_config_snapshot(
                "preview_worker::initial_config",
                preview_initial_gpu_config.as_ref(),
            );
            engine.set_gpu_selection_config(preview_initial_gpu_config.clone());
            let _ = preview_event_tx.send(BackendEvent::GpuConfigured {
                worker: "preview".to_string(),
                config: preview_initial_gpu_config,
            });
            worker_loop(preview_rx, preview_event_tx, preview_snapshot, &mut engine);
        });

        let export_snapshot = snapshot.clone();
        let export_initial_gpu_config = initial_gpu_config;
        let export_join = thread::spawn(move || {
            let provider = IoRenderSourceProvider;
            let mut engine = RenderEngine::new(provider);
            log_gpu_config_snapshot(
                "export_worker::initial_config",
                export_initial_gpu_config.as_ref(),
            );
            engine.set_gpu_selection_config(export_initial_gpu_config.clone());
            let _ = event_tx.send(BackendEvent::GpuConfigured {
                worker: "export".to_string(),
                config: export_initial_gpu_config,
            });
            export_worker_loop(export_rx, event_tx, export_snapshot, &mut engine);
        });

        Self {
            preview_tx,
            export_tx,
            event_rx,
            snapshot,
            preview_join: Some(preview_join),
            export_join: Some(export_join),
        }
    }

    pub fn submit(&self, command: BackendCommand) -> Result<(), String> {
        match command {
            BackendCommand::ConfigureGpu { .. }
            | BackendCommand::ClearRenderCaches
            | BackendCommand::Shutdown => {
                let preview_result = self.preview_tx.send(command.clone());
                let export_result = self.export_tx.send(command);
                if preview_result.is_err() && export_result.is_err() {
                    Err("processing backend is not available".to_string())
                } else {
                    Ok(())
                }
            }
            BackendCommand::QueueExport { .. } => {
                if let Ok(mut snapshot) = self.snapshot.lock() {
                    snapshot.queued_exports += 1;
                }
                self.export_tx
                    .send(command)
                    .map_err(|_| "processing backend is not available".to_string())
            }
            BackendCommand::Cancel { .. } => {
                let preview_result = self.preview_tx.send(command.clone());
                let export_result = self.export_tx.send(command);
                if preview_result.is_err() && export_result.is_err() {
                    Err("processing backend is not available".to_string())
                } else {
                    Ok(())
                }
            }
            other => self
                .preview_tx
                .send(other)
                .map_err(|_| "processing backend is not available".to_string()),
        }
    }

    pub fn poll(&self) -> Vec<BackendEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.event_rx.try_recv() {
            events.push(event);
        }
        events
    }

    pub fn snapshot(&self) -> BackendSnapshot {
        self.snapshot
            .lock()
            .map(|snapshot| snapshot.clone())
            .unwrap_or_default()
    }

    pub fn shutdown(&mut self) {
        let _ = self.submit(BackendCommand::Shutdown);
        if let Some(handle) = self.preview_join.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.export_join.take() {
            let _ = handle.join();
        }
        if let Ok(mut snapshot) = self.snapshot.lock() {
            *snapshot = BackendSnapshot::default();
        }
    }

    pub fn shutdown_detached(&mut self) {
        let _ = self.submit(BackendCommand::Shutdown);
        let _ = self.preview_join.take();
        let _ = self.export_join.take();
        if let Ok(mut snapshot) = self.snapshot.lock() {
            *snapshot = BackendSnapshot::default();
        }
    }
}

impl Drop for ProcessingBackend {
    fn drop(&mut self) {
        if self.preview_join.is_some() || self.export_join.is_some() {
            self.shutdown();
        }
    }
}

impl Default for ProcessingBackend {
    fn default() -> Self {
        Self::new()
    }
}

pub fn render_export_image(
    input_path: &Path,
    roll_profile: &RollProfile,
    recipe: &EditRecipe,
    export_spec: ExportSpec,
) -> Result<ExportReplayResult, SilverTurnError> {
    let provider = IoRenderSourceProvider;
    let mut engine = RenderEngine::new(provider);
    engine.set_gpu_selection_config(default_gpu_processing_config());
    let asset = engine.inspect_source(input_path)?;
    engine.export_replay(&asset, roll_profile, recipe, export_spec)
}

pub(crate) fn default_gpu_processing_config() -> Option<GpuSelectionConfig> {
    preferred_d3d12_gpu_config()
}

pub(crate) struct IoRenderSourceProvider;

impl RenderSourceProvider for IoRenderSourceProvider {
    fn inspect_source(&self, path: &Path) -> Result<SourceAsset, SilverTurnError> {
        inspect_source(path)
    }

    fn decode_source(&self, asset: &SourceAsset) -> Result<ImageBuffer, SilverTurnError> {
        decode_source(asset)
    }

    fn decode_export_source(
        &self,
        asset: &SourceAsset,
        export_spec: &ExportSpec,
    ) -> Result<ImageBuffer, SilverTurnError> {
        decode_export_source(asset, export_spec)
    }

    fn decode_proxy(
        &self,
        asset: &SourceAsset,
        preview_spec: &PreviewSpec,
    ) -> Result<ImageBuffer, SilverTurnError> {
        decode_proxy(asset, preview_spec)
    }

    fn decode_proxy_with_gpu(
        &self,
        asset: &SourceAsset,
        preview_spec: &PreviewSpec,
        gpu_config: Option<&GpuSelectionConfig>,
    ) -> Result<ImageBuffer, SilverTurnError> {
        decode_proxy_with_gpu(asset, preview_spec, gpu_config)
    }
}

fn worker_loop(
    command_rx: Receiver<BackendCommand>,
    event_tx: Sender<BackendEvent>,
    snapshot: Arc<Mutex<BackendSnapshot>>,
    engine: &mut RenderEngine<IoRenderSourceProvider>,
) {
    let mut pending = VecDeque::new();
    let mut cancelled_requests = HashSet::new();

    loop {
        let command = match next_preview_command(&command_rx, &mut pending) {
            Some(command) => command,
            None => break,
        };

        set_preview_busy(&snapshot, true);

        match command {
            BackendCommand::ConfigureGpu { config } => {
                log_gpu_config_snapshot("preview_worker::ConfigureGpu", config.as_ref());
                engine.set_gpu_selection_config(config.clone());
                let _ = event_tx.send(BackendEvent::GpuConfigured {
                    worker: "preview".to_string(),
                    config,
                });
                set_preview_busy(&snapshot, false);
                continue;
            }
            BackendCommand::ConfigureProxyCache { max_entries } => {
                engine.set_proxy_cache_limit(max_entries);
                set_preview_busy(&snapshot, false);
                continue;
            }
            BackendCommand::ClearRenderCaches => {
                engine.clear_render_caches();
                set_preview_busy(&snapshot, false);
                continue;
            }
            BackendCommand::Shutdown => {
                engine.clear_render_caches();
                set_preview_busy(&snapshot, false);
                break;
            }
            BackendCommand::Cancel { request_id } => {
                cancelled_requests.insert(request_id);
                let _ = event_tx.send(BackendEvent::Progress {
                    request_id,
                    stage: BackendProgressStage::Cancelled,
                    message: "cancelled".to_string(),
                });
                set_preview_busy(&snapshot, false);
                continue;
            }
            BackendCommand::OpenAsset {
                request_id,
                path,
                roll_profile,
                recipe,
                preview_spec,
                tile_request,
            } => {
                emit_progress(
                    &event_tx,
                    request_id,
                    BackendProgressStage::InspectingSource,
                    format!("Inspecting {}", short_display_name(&path)),
                );
                log_pipeline_event("processRequested", &path, "backend OpenAsset");
                log_pipeline_event("processStarted", &path, "processed preview render");
                let result = engine.inspect_source(&path).and_then(|asset| {
                    if request_was_cancelled(&mut cancelled_requests, request_id) {
                        return Err(cancelled_error());
                    }
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    emit_progress(
                        &event_tx,
                        request_id,
                        BackendProgressStage::ProcessingPreview,
                        format!("Processing {}", short_display_name(&path)),
                    );
                    emit_progress(
                        &event_tx,
                        request_id,
                        BackendProgressStage::RenderingTiles,
                        format!("Composing tiles for {}", short_display_name(&path)),
                    );
                    let preview = {
                        let mut cancel_check = || {
                            drain_control_commands(
                                &command_rx,
                                &mut pending,
                                &mut cancelled_requests,
                                &event_tx,
                            );
                            cancelled_requests.contains(&request_id)
                        };
                        engine.render_preview_with_tiles_cancellable(
                            &asset,
                            &roll_profile,
                            &recipe,
                            preview_spec,
                            tile_request,
                            Some(&mut cancel_check),
                        )
                    };
                    if preview.is_ok() {
                        emit_progress(
                            &event_tx,
                            request_id,
                            BackendProgressStage::RenderingPreview,
                            format!("Rendering {}", short_display_name(&path)),
                        );
                    }
                    preview.map(|preview| (asset, preview))
                });
                if let Ok((_, preview)) = &result {
                    log_pipeline_event("processFinished", &path, "processed preview ready");
                    log_render_timings("processedPreviewTiming", &path, &preview.timings, None);
                }
                let release_revision = result.as_ref().ok().map(|(asset, _)| asset.revision_key);
                if request_was_cancelled(&mut cancelled_requests, request_id) {
                    if let Some(source_revision) = release_revision {
                        engine.release_render_caches_for_source(source_revision);
                    }
                    set_preview_busy(&snapshot, false);
                    continue;
                }
                send_preview_result(&event_tx, request_id, path, result);
                if let Some(source_revision) = release_revision {
                    engine.release_render_caches_for_source(source_revision);
                }
            }
            BackendCommand::OpenSourcePreview {
                request_id,
                path,
                preview_spec,
                tile_request,
            } => {
                emit_progress(
                    &event_tx,
                    request_id,
                    BackendProgressStage::InspectingSource,
                    format!("Inspecting {}", short_display_name(&path)),
                );
                log_pipeline_event("importQueued", &path, "source preview");
                let result = engine.inspect_source(&path).and_then(|asset| {
                    log_pipeline_event("metadataLoaded", &path, "source asset inspected");
                    if request_was_cancelled(&mut cancelled_requests, request_id) {
                        return Err(cancelled_error());
                    }
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    emit_progress(
                        &event_tx,
                        request_id,
                        BackendProgressStage::DecodingSourcePreview,
                        format!("Preparing source preview for {}", short_display_name(&path)),
                    );
                    log_pipeline_event("sourceDecodeStarted", &path, "source preview decode");
                    let preview =
                        engine.render_source_preview_with_tiles(&asset, preview_spec, tile_request);
                    if let Ok(preview) = &preview {
                        log_pipeline_event("sourceDecodeFinished", &path, "source preview decode");
                        log_pipeline_event("sourcePreviewCreated", &path, "source preview");
                        log_render_timings("sourcePreviewTiming", &path, &preview.timings, None);
                    }
                    preview.map(|preview| (asset, preview))
                });
                if request_was_cancelled(&mut cancelled_requests, request_id) {
                    set_preview_busy(&snapshot, false);
                    continue;
                }
                send_preview_result(&event_tx, request_id, path, result);
            }
            BackendCommand::RenderPreview {
                request_id,
                asset,
                roll_profile,
                recipe,
                preview_spec,
                tile_request,
            } => {
                let path = asset.path.clone();
                emit_progress(
                    &event_tx,
                    request_id,
                    BackendProgressStage::ProcessingPreview,
                    format!("Processing {}", short_display_name(&path)),
                );
                log_pipeline_event("processRequested", &path, "backend RenderPreview");
                log_pipeline_event("processStarted", &path, "processed preview render");
                if request_was_cancelled(&mut cancelled_requests, request_id) {
                    send_preview_result(&event_tx, request_id, path, Err(cancelled_error()));
                    set_preview_busy(&snapshot, false);
                    continue;
                }
                emit_progress(
                    &event_tx,
                    request_id,
                    BackendProgressStage::RenderingTiles,
                    format!("Composing tiles for {}", short_display_name(&path)),
                );
                let result = {
                    let mut cancel_check = || {
                        drain_control_commands(
                            &command_rx,
                            &mut pending,
                            &mut cancelled_requests,
                            &event_tx,
                        );
                        cancelled_requests.contains(&request_id)
                    };
                    engine
                        .render_preview_with_tiles_cancellable(
                            &asset,
                            &roll_profile,
                            &recipe,
                            preview_spec,
                            tile_request,
                            Some(&mut cancel_check),
                        )
                        .map(|preview| (asset, preview))
                };
                if let Ok((_, preview)) = &result {
                    log_pipeline_event("processFinished", &path, "processed preview ready");
                    log_render_timings("processedPreviewTiming", &path, &preview.timings, None);
                }
                let release_revision = result.as_ref().ok().map(|(asset, _)| asset.revision_key);
                if request_was_cancelled(&mut cancelled_requests, request_id) {
                    if let Some(source_revision) = release_revision {
                        engine.release_render_caches_for_source(source_revision);
                    }
                    set_preview_busy(&snapshot, false);
                    continue;
                }
                send_preview_result(&event_tx, request_id, path, result);
                if let Some(source_revision) = release_revision {
                    engine.release_render_caches_for_source(source_revision);
                }
            }
            BackendCommand::PrefetchNeighbors {
                content_id,
                paths,
                roll_profile,
                recipe,
                preview_spec,
                tile_request,
                thumbnail_max_dim,
            } => {
                let mut remaining: VecDeque<PathBuf> = paths.into();
                while let Some(path) = remaining.pop_front() {
                    emit_progress(
                        &event_tx,
                        content_id,
                        BackendProgressStage::GeneratingThumbnails,
                        format!("Warming proxy for {}", short_display_name(&path)),
                    );
                    match command_rx.try_recv() {
                        Ok(next_command) => {
                            if let BackendCommand::Cancel { request_id } = next_command {
                                cancelled_requests.insert(request_id);
                                let _ = event_tx.send(BackendEvent::Progress {
                                    request_id,
                                    stage: BackendProgressStage::Cancelled,
                                    message: "cancelled".to_string(),
                                });
                            } else {
                                if !remaining.is_empty() {
                                    enqueue_pending_preview_command(
                                        &mut pending,
                                        BackendCommand::PrefetchNeighbors {
                                            content_id,
                                            paths: remaining.into_iter().collect(),
                                            roll_profile: roll_profile.clone(),
                                            recipe,
                                            preview_spec,
                                            tile_request: tile_request.clone(),
                                            thumbnail_max_dim,
                                        },
                                    );
                                }
                                enqueue_pending_preview_command(&mut pending, next_command);
                                break;
                            }
                        }
                        Err(TryRecvError::Empty) => {}
                        Err(TryRecvError::Disconnected) => return,
                    }
                    if cancelled_requests.remove(&content_id) {
                        let _ = event_tx.send(BackendEvent::Progress {
                            request_id: content_id,
                            stage: BackendProgressStage::Cancelled,
                            message: "thumbnail prefetch cancelled".to_string(),
                        });
                        break;
                    }

                    log_pipeline_event("importQueued", &path, "prefetch source preview");
                    let prefetch_result = engine.inspect_source(&path).and_then(|asset| {
                        log_pipeline_event("metadataLoaded", &path, "prefetch source asset");
                        log_pipeline_event("sourceDecodeStarted", &path, "prefetch source preview");
                        let preview = engine.render_source_preview_with_tiles(
                            &asset,
                            preview_spec,
                            tile_request.clone(),
                        );
                        if let Ok(preview) = &preview {
                            log_pipeline_event(
                                "sourceDecodeFinished",
                                &path,
                                "prefetch source preview",
                            );
                            log_pipeline_event(
                                "sourcePreviewCreated",
                                &path,
                                "prefetch source preview",
                            );
                            log_render_timings(
                                "sourcePrefetchTiming",
                                &path,
                                &preview.timings,
                                None,
                            );
                        }
                        preview
                    });
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    if cancelled_requests.remove(&content_id) {
                        let _ = event_tx.send(BackendEvent::Progress {
                            request_id: content_id,
                            stage: BackendProgressStage::Cancelled,
                            message: "thumbnail prefetch cancelled".to_string(),
                        });
                        break;
                    }
                    match prefetch_result {
                        Ok(preview) => {
                            let thumbnail =
                                preview.display_image.downsample_to_max(thumbnail_max_dim);
                            let _ = event_tx.send(BackendEvent::ThumbnailReady {
                                content_id,
                                path,
                                thumbnail,
                            });
                        }
                        Err(error) => {
                            let _ = event_tx.send(BackendEvent::Failed {
                                request_id: content_id,
                                message: error.to_string(),
                            });
                        }
                    }

                    if remaining.is_empty() {
                        let _ = event_tx.send(BackendEvent::ThumbnailsFinished { content_id });
                    }
                }
            }
            BackendCommand::PrefetchProcessed {
                content_id,
                paths,
                roll_profile,
                recipe,
                preview_spec,
                tile_request,
                thumbnail_max_dim,
            } => {
                let mut remaining: VecDeque<PathBuf> = paths.into();
                while let Some(path) = remaining.pop_front() {
                    emit_progress(
                        &event_tx,
                        content_id,
                        BackendProgressStage::ProcessingPreview,
                        format!("Processing {}", short_display_name(&path)),
                    );
                    match command_rx.try_recv() {
                        Ok(next_command) => {
                            if let BackendCommand::Cancel { request_id } = next_command {
                                cancelled_requests.insert(request_id);
                                let _ = event_tx.send(BackendEvent::Progress {
                                    request_id,
                                    stage: BackendProgressStage::Cancelled,
                                    message: "cancelled".to_string(),
                                });
                            } else {
                                if !remaining.is_empty() {
                                    enqueue_pending_preview_command(
                                        &mut pending,
                                        BackendCommand::PrefetchProcessed {
                                            content_id,
                                            paths: remaining.into_iter().collect(),
                                            roll_profile: roll_profile.clone(),
                                            recipe,
                                            preview_spec,
                                            tile_request: tile_request.clone(),
                                            thumbnail_max_dim,
                                        },
                                    );
                                }
                                enqueue_pending_preview_command(&mut pending, next_command);
                                break;
                            }
                        }
                        Err(TryRecvError::Empty) => {}
                        Err(TryRecvError::Disconnected) => return,
                    }
                    if cancelled_requests.remove(&content_id) {
                        let _ = event_tx.send(BackendEvent::Progress {
                            request_id: content_id,
                            stage: BackendProgressStage::Cancelled,
                            message: "processed prefetch cancelled".to_string(),
                        });
                        break;
                    }

                    let processed_result = engine.inspect_source(&path).and_then(|asset| {
                        let source_revision = asset.revision_key;
                        log_pipeline_event("processRequested", &path, "batch processed prefetch");
                        log_pipeline_event("processStarted", &path, "batch processed prefetch");
                        let preview = {
                            let mut cancel_check = || {
                                drain_control_commands(
                                    &command_rx,
                                    &mut pending,
                                    &mut cancelled_requests,
                                    &event_tx,
                                );
                                cancelled_requests.contains(&content_id)
                            };
                            engine.render_preview_with_tiles_cancellable(
                                &asset,
                                &roll_profile,
                                &recipe,
                                preview_spec,
                                tile_request.clone(),
                                Some(&mut cancel_check),
                            )
                        };
                        if let Ok(preview) = &preview {
                            log_pipeline_event(
                                "processFinished",
                                &path,
                                "batch processed prefetch",
                            );
                            log_render_timings(
                                "processedPrefetchTiming",
                                &path,
                                &preview.timings,
                                None,
                            );
                        }
                        preview.map(|preview| (source_revision, preview))
                    });
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    if cancelled_requests.remove(&content_id) {
                        if let Ok((source_revision, _)) = &processed_result {
                            engine.release_render_caches_for_source(*source_revision);
                        }
                        let _ = event_tx.send(BackendEvent::Progress {
                            request_id: content_id,
                            stage: BackendProgressStage::Cancelled,
                            message: "processed prefetch cancelled".to_string(),
                        });
                        break;
                    }
                    match processed_result {
                        Ok((source_revision, preview)) => {
                            let thumbnail =
                                preview.display_image.downsample_to_max(thumbnail_max_dim);
                            let _ = event_tx.send(BackendEvent::ProcessedPreviewReady {
                                content_id,
                                path: path.clone(),
                                working_image: preview.working_image.clone(),
                                display_image: preview.display_image,
                                statistics: preview.statistics,
                                timings: preview.timings,
                                thumbnail: thumbnail.clone(),
                            });
                            let _ = event_tx.send(BackendEvent::ProcessedThumbnailReady {
                                content_id,
                                path,
                                thumbnail,
                            });
                            engine.release_render_caches_for_source(source_revision);
                        }
                        Err(error) => {
                            let _ = event_tx.send(BackendEvent::Failed {
                                request_id: content_id,
                                message: error.to_string(),
                            });
                        }
                    }

                    if remaining.is_empty() {
                        let _ = event_tx.send(BackendEvent::ThumbnailsFinished { content_id });
                    }
                }
            }
            BackendCommand::AutoCropBatch {
                request_id,
                paths,
                roll_profile,
                mut recipe,
                preview_spec,
            } => {
                recipe.crop_rect = None;
                let mut estimates = Vec::new();
                let total = paths.len().max(1);
                let mut failed = None;

                for (index, path) in paths.iter().enumerate() {
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    if request_was_cancelled(&mut cancelled_requests, request_id) {
                        failed = Some(cancelled_error());
                        break;
                    }

                    emit_progress(
                        &event_tx,
                        request_id,
                        BackendProgressStage::InspectingSource,
                        format!(
                            "Inspecting {} ({}/{})",
                            short_display_name(path),
                            index + 1,
                            total
                        ),
                    );
                    let result = engine.inspect_source(path).and_then(|asset| {
                        emit_progress(
                            &event_tx,
                            request_id,
                            BackendProgressStage::DecodingProxy,
                            format!(
                                "Preparing proxy for {} ({}/{})",
                                short_display_name(path),
                                index + 1,
                                total
                            ),
                        );
                        let preview = engine.render_preview_with_tiles(
                            &asset,
                            &roll_profile,
                            &recipe,
                            preview_spec,
                            PreviewTileRequest::full_frame(),
                        )?;
                        emit_progress(
                            &event_tx,
                            request_id,
                            BackendProgressStage::AnalyzingAutoCrop,
                            format!(
                                "Analyzing crop for {} ({}/{})",
                                short_display_name(path),
                                index + 1,
                                total
                            ),
                        );
                        Ok(preview)
                    });

                    match result {
                        Ok(preview) => {
                            if let Some(estimate) = estimate_auto_crop(&preview.display_image) {
                                estimates.push(estimate);
                            }
                        }
                        Err(error) => {
                            failed = Some(error);
                            break;
                        }
                    }
                }

                if let Some(error) = failed {
                    let _ = event_tx.send(BackendEvent::Failed {
                        request_id,
                        message: error.to_string(),
                    });
                } else {
                    let _ = event_tx.send(BackendEvent::AutoCropReady {
                        request_id,
                        crop_rect: combine_auto_crop_estimates(&estimates),
                        analyzed: paths.len(),
                    });
                }
            }
            BackendCommand::SampleWhiteBalance {
                request_id,
                path,
                roll_profile,
                recipe,
                export_spec,
                normalized_x,
                normalized_y,
                radius,
                axis_scale,
            } => {
                emit_progress(
                    &event_tx,
                    request_id,
                    BackendProgressStage::InspectingSource,
                    format!("Inspecting {}", short_display_name(&path)),
                );
                let result = engine.inspect_source(&path).and_then(|asset| {
                    if request_was_cancelled(&mut cancelled_requests, request_id) {
                        return Err(cancelled_error());
                    }
                    drain_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    emit_progress(
                        &event_tx,
                        request_id,
                        BackendProgressStage::SamplingWhiteBalance,
                        format!("Sampling white balance from {}", short_display_name(&path)),
                    );
                    engine.sample_white_balance_from_source(
                        &asset,
                        &roll_profile,
                        &recipe,
                        export_spec,
                        normalized_x,
                        normalized_y,
                        radius,
                        axis_scale,
                    )
                });
                match result {
                    Ok(sample) => {
                        let _ = event_tx.send(BackendEvent::WhiteBalanceSampled {
                            request_id,
                            sample_rgb: sample.sample_rgb,
                            delta_temp: sample.delta_temp,
                            delta_tint: sample.delta_tint,
                        });
                    }
                    Err(error) => {
                        let _ = event_tx.send(BackendEvent::Failed {
                            request_id,
                            message: format!("{}: {}", short_display_name(&path), error),
                        });
                    }
                }
            }
            BackendCommand::QueueExport { request_id, .. } => {
                decrement_export_queue(&snapshot);
                let message =
                    "internal routing error: export reached the preview worker".to_string();
                set_last_error(&snapshot, Some(message.clone()));
                let _ = event_tx.send(BackendEvent::Failed {
                    request_id,
                    message,
                });
            }
        }

        set_preview_busy(&snapshot, false);
    }
}

fn export_worker_loop(
    command_rx: Receiver<BackendCommand>,
    event_tx: Sender<BackendEvent>,
    snapshot: Arc<Mutex<BackendSnapshot>>,
    engine: &mut RenderEngine<IoRenderSourceProvider>,
) {
    let mut pending = VecDeque::new();
    let mut cancelled_requests = HashSet::new();

    loop {
        let command = if let Some(command) = pending.pop_front() {
            command
        } else {
            match command_rx.recv() {
                Ok(command) => command,
                Err(_) => break,
            }
        };

        match command {
            BackendCommand::ConfigureGpu { config } => {
                log_gpu_config_snapshot("export_worker::ConfigureGpu", config.as_ref());
                engine.set_gpu_selection_config(config.clone());
                let _ = event_tx.send(BackendEvent::GpuConfigured {
                    worker: "export".to_string(),
                    config,
                });
            }
            BackendCommand::ClearRenderCaches => {
                engine.clear_render_caches();
            }
            BackendCommand::Shutdown => {
                engine.clear_render_caches();
                set_export_busy(&snapshot, false);
                break;
            }
            BackendCommand::Cancel { request_id } => {
                cancelled_requests.insert(request_id);
                let _ = event_tx.send(BackendEvent::Progress {
                    request_id,
                    stage: BackendProgressStage::Cancelled,
                    message: "cancelled".to_string(),
                });
            }
            BackendCommand::QueueExport {
                request_id,
                files,
                output_dir,
                roll_profile,
                recipe,
                export_spec,
                format,
                name_style,
            } => {
                set_export_busy(&snapshot, true);
                let ordered_files = sorted_export_files(files);
                let total = ordered_files.len();
                let mut exported = 0usize;
                let mut first_error = None;
                let mut cancelled = false;

                for (index, input_path) in ordered_files.iter().enumerate() {
                    drain_export_control_commands(
                        &command_rx,
                        &mut pending,
                        &mut cancelled_requests,
                        &event_tx,
                    );
                    if request_was_cancelled(&mut cancelled_requests, request_id) {
                        cancelled = true;
                        break;
                    }

                    let export_start = Instant::now();
                    let inspect_start = Instant::now();
                    let mut gpu_status = None;
                    let (result, inspect_ms, render_ms, write_ms) = match engine
                        .inspect_source(input_path)
                    {
                        Ok(asset) => {
                            let inspect_ms = inspect_start.elapsed();
                            let render_start = Instant::now();
                            match engine.export_replay(&asset, &roll_profile, &recipe, export_spec)
                            {
                                Ok(result) => {
                                    let render_ms = render_start.elapsed();
                                    gpu_status = export_gpu_status(&result);
                                    let output_path =
                                        output_dir.join(build_output_file_name_with_style(
                                            input_path, format, name_style,
                                        ));
                                    let write_start = Instant::now();
                                    let write_result = write_export_image(
                                        &result,
                                        &export_spec,
                                        &output_path,
                                        format,
                                    );
                                    let write_ms = write_start.elapsed();
                                    (write_result, inspect_ms, render_ms, write_ms)
                                }
                                Err(error) => {
                                    let render_ms = render_start.elapsed();
                                    (Err(error), inspect_ms, render_ms, Duration::ZERO)
                                }
                            }
                        }
                        Err(error) => (
                            Err(error),
                            inspect_start.elapsed(),
                            Duration::ZERO,
                            Duration::ZERO,
                        ),
                    };
                    let export_total_ms = export_start.elapsed();
                    log_export_stage_timings(
                        input_path,
                        inspect_ms,
                        render_ms,
                        write_ms,
                        export_total_ms,
                        gpu_status.as_deref(),
                    );

                    match result {
                        Ok(()) => {
                            exported += 1;
                            log_pipeline_event(
                                "exportRendered",
                                input_path,
                                gpu_status.as_deref().unwrap_or("gpu_status=none"),
                            );
                        }
                        Err(error) => {
                            if first_error.is_none() {
                                first_error = Some(error.to_string());
                                set_last_error(&snapshot, first_error.clone());
                            }
                        }
                    }

                    let _ = event_tx.send(BackendEvent::ExportProgress {
                        request_id,
                        completed: index + 1,
                        total,
                        current: short_display_name(input_path),
                        gpu_status,
                    });
                }

                decrement_export_queue(&snapshot);
                let _ = event_tx.send(BackendEvent::ExportFinished {
                    request_id,
                    exported,
                    total,
                    output_dir,
                    first_error,
                    cancelled,
                });
                set_export_busy(&snapshot, false);
            }
            BackendCommand::ConfigureProxyCache { .. } => {}
            other => {
                let request_id = command_request_id(&other);
                let _ = event_tx.send(BackendEvent::Failed {
                    request_id,
                    message: "internal routing error: preview command reached the export worker"
                        .to_string(),
                });
            }
        }
    }
}

fn send_preview_result(
    event_tx: &Sender<BackendEvent>,
    request_id: u64,
    path: PathBuf,
    result: Result<(SourceAsset, silverturn_core::render::PreviewResult), SilverTurnError>,
) {
    match result {
        Ok((asset, preview)) => {
            let _ = event_tx.send(BackendEvent::PreviewReady {
                request_id,
                path,
                asset,
                working_image: preview.working_image,
                display_image: preview.display_image,
                statistics: preview.statistics,
                timings: preview.timings,
            });
        }
        Err(error) => {
            let _ = event_tx.send(BackendEvent::Failed {
                request_id,
                message: format!("{}: {}", short_display_name(&path), error),
            });
        }
    }
}

fn emit_progress(
    event_tx: &Sender<BackendEvent>,
    request_id: u64,
    stage: BackendProgressStage,
    message: String,
) {
    let _ = event_tx.send(BackendEvent::Progress {
        request_id,
        stage,
        message,
    });
}

fn log_pipeline_event(event: &str, path: &Path, detail: &str) {
    eprintln!(
        "silverturn::pipeline event={} path=\"{}\" detail=\"{}\"",
        event,
        path.display(),
        detail
    );
}

fn log_render_timings(
    event: &str,
    path: &Path,
    timings: &ConversionStageTimings,
    extra: Option<&str>,
) {
    let extra = extra.unwrap_or("");
    eprintln!(
        "silverturn::stage_timing event={} path=\"{}\" prep_ms={:.3} inversion_ms={:.3} auto_expose_ms={:.3} white_balance_ms={:.3} metrics_ms={:.3} other_ms={:.3} total_ms={:.3} {}",
        event,
        path.display(),
        duration_ms(timings.prep_ms),
        duration_ms(timings.inversion_cap_ms),
        duration_ms(timings.auto_expose_ms),
        duration_ms(timings.white_balance_ms),
        duration_ms(timings.metrics_ms),
        duration_ms(timings.other_ms),
        duration_ms(timings.total_ms),
        extra
    );
}

fn log_export_stage_timings(
    path: &Path,
    inspect_ms: Duration,
    render_ms: Duration,
    write_ms: Duration,
    total_ms: Duration,
    gpu_status: Option<&str>,
) {
    eprintln!(
        "silverturn::stage_timing event=exportFile path=\"{}\" inspect_ms={:.3} render_ms={:.3} write_ms={:.3} total_ms={:.3} gpu_status=\"{}\"",
        path.display(),
        duration_ms(inspect_ms),
        duration_ms(render_ms),
        duration_ms(write_ms),
        duration_ms(total_ms),
        gpu_status.unwrap_or("none")
    );
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn write_export_image(
    result: &ExportReplayResult,
    export_spec: &ExportSpec,
    path: &Path,
    format: BackendSaveFormat,
) -> Result<(), SilverTurnError> {
    write_export_result(
        result,
        path,
        match format {
            BackendSaveFormat::Tiff => ExportImageFormat::Tiff,
            BackendSaveFormat::Png => ExportImageFormat::Png,
            BackendSaveFormat::Jpeg => ExportImageFormat::Jpeg,
        },
        export_spec,
    )
    .map(|_| ())
}

fn export_gpu_status(result: &ExportReplayResult) -> Option<String> {
    export_gpu_status_from_warnings(&result.statistics.neutral_negative_report.as_ref()?.warnings)
}

fn export_gpu_status_from_warnings(warnings: &[String]) -> Option<String> {
    warnings.iter().find_map(|warning| {
        let normalized = warning.to_ascii_lowercase();
        let mentions_gpu_backend = normalized.contains("cuda")
            || normalized.contains("d3d12")
            || normalized.contains("gpu");
        if normalized.contains("production") && mentions_gpu_backend {
            Some(
                if normalized.contains("fallback")
                    || normalized.contains("unavailable")
                    || normalized.contains("failed")
                {
                    format!("GPU fallback: {warning}")
                } else if normalized.contains("cuda") {
                    format!("CUDA production active: {warning}")
                } else if normalized.contains("d3d12") {
                    format!("D3D12 production active: {warning}")
                } else {
                    format!("GPU active: {warning}")
                },
            )
        } else {
            None
        }
    })
}

fn build_output_file_name_with_style(
    input_path: &Path,
    format: BackendSaveFormat,
    name_style: BackendNameStyle,
) -> String {
    match name_style {
        BackendNameStyle::Positive => build_positive_output_file_name(input_path, format),
        BackendNameStyle::SourceStem => build_source_stem_output_file_name(input_path, format),
        BackendNameStyle::BakedSingle => build_baked_single_file_name(input_path, format),
    }
}

fn build_positive_output_file_name(input_path: &Path, format: BackendSaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    let output_ext = format.extension();
    let source_ext = input_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(normalized_extension);

    if let Some(source_ext) = source_ext {
        if source_ext != output_ext {
            return format!("{}_{}_positive.{}", stem, source_ext, output_ext);
        }
    }

    format!("{}_positive.{}", stem, output_ext)
}

fn build_source_stem_output_file_name(input_path: &Path, format: BackendSaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    format!("{stem}.{}", format.extension())
}

fn build_baked_single_file_name(input_path: &Path, format: BackendSaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    format!("{stem}_baked.{}", format.extension())
}

fn normalized_extension(ext: &str) -> String {
    ext.to_ascii_lowercase()
}

fn short_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_string())
        .unwrap_or_else(|| path.display().to_string())
}

fn sorted_export_files(mut files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
    files
}

fn set_preview_busy(snapshot: &Arc<Mutex<BackendSnapshot>>, busy: bool) {
    if let Ok(mut snapshot) = snapshot.lock() {
        snapshot.preview_busy = busy;
        snapshot.busy = snapshot.preview_busy || snapshot.export_busy;
    }
}

fn set_export_busy(snapshot: &Arc<Mutex<BackendSnapshot>>, busy: bool) {
    if let Ok(mut snapshot) = snapshot.lock() {
        snapshot.export_busy = busy;
        snapshot.busy = snapshot.preview_busy || snapshot.export_busy;
    }
}

fn set_last_error(snapshot: &Arc<Mutex<BackendSnapshot>>, last_error: Option<String>) {
    if let Ok(mut snapshot) = snapshot.lock() {
        snapshot.last_error = last_error;
    }
}

fn decrement_export_queue(snapshot: &Arc<Mutex<BackendSnapshot>>) {
    if let Ok(mut snapshot) = snapshot.lock() {
        snapshot.queued_exports = snapshot.queued_exports.saturating_sub(1);
    }
}

fn request_was_cancelled(cancelled_requests: &mut HashSet<u64>, request_id: u64) -> bool {
    cancelled_requests.remove(&request_id)
}

fn cancelled_error() -> SilverTurnError {
    SilverTurnError::Pipeline {
        reason: "request cancelled".into(),
    }
}

fn next_preview_command(
    command_rx: &Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
) -> Option<BackendCommand> {
    if pending.is_empty() {
        let command = command_rx.recv().ok()?;
        enqueue_pending_preview_command(pending, command);
    }

    drain_available_preview_commands(command_rx, pending);
    pending.pop_front()
}

fn drain_available_preview_commands(
    command_rx: &Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
) {
    loop {
        match command_rx.try_recv() {
            Ok(command) => enqueue_pending_preview_command(pending, command),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
}

fn enqueue_pending_preview_command(
    pending: &mut VecDeque<BackendCommand>,
    command: BackendCommand,
) {
    let priority = preview_command_priority(&command);
    let insert_at = pending
        .iter()
        .position(|queued| preview_command_priority(queued) > priority)
        .unwrap_or(pending.len());
    pending.insert(insert_at, command);
}

fn preview_command_priority(command: &BackendCommand) -> u8 {
    match command {
        BackendCommand::Cancel { .. }
        | BackendCommand::Shutdown
        | BackendCommand::ConfigureGpu { .. }
        | BackendCommand::ConfigureProxyCache { .. }
        | BackendCommand::ClearRenderCaches => 0,
        BackendCommand::OpenSourcePreview { .. }
        | BackendCommand::OpenAsset { .. }
        | BackendCommand::RenderPreview { .. }
        | BackendCommand::AutoCropBatch { .. }
        | BackendCommand::SampleWhiteBalance { .. } => 1,
        BackendCommand::PrefetchNeighbors { .. } | BackendCommand::PrefetchProcessed { .. } => 2,
        BackendCommand::QueueExport { .. } => 3,
    }
}

fn drain_control_commands(
    command_rx: &Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
    cancelled_requests: &mut HashSet<u64>,
    event_tx: &Sender<BackendEvent>,
) {
    loop {
        match command_rx.try_recv() {
            Ok(BackendCommand::Cancel { request_id }) => {
                cancelled_requests.insert(request_id);
                let _ = event_tx.send(BackendEvent::Progress {
                    request_id,
                    stage: BackendProgressStage::Cancelled,
                    message: "cancelled".to_string(),
                });
            }
            Ok(other) => enqueue_pending_preview_command(pending, other),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
}

fn drain_export_control_commands(
    command_rx: &Receiver<BackendCommand>,
    pending: &mut VecDeque<BackendCommand>,
    cancelled_requests: &mut HashSet<u64>,
    event_tx: &Sender<BackendEvent>,
) {
    loop {
        match command_rx.try_recv() {
            Ok(BackendCommand::Cancel { request_id }) => {
                cancelled_requests.insert(request_id);
                let _ = event_tx.send(BackendEvent::Progress {
                    request_id,
                    stage: BackendProgressStage::Cancelled,
                    message: "cancelled".to_string(),
                });
            }
            Ok(command @ BackendCommand::QueueExport { .. }) => pending.push_back(command),
            Ok(command @ BackendCommand::ConfigureGpu { .. }) => pending.push_back(command),
            Ok(command @ BackendCommand::ClearRenderCaches) => pending.push_back(command),
            Ok(BackendCommand::ConfigureProxyCache { .. }) => {}
            Ok(other) => {
                let request_id = command_request_id(&other);
                let _ = event_tx.send(BackendEvent::Failed {
                    request_id,
                    message: "internal routing error: preview command reached the export worker"
                        .to_string(),
                });
            }
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
}

fn command_request_id(command: &BackendCommand) -> u64 {
    match command {
        BackendCommand::ConfigureGpu { .. }
        | BackendCommand::ConfigureProxyCache { .. }
        | BackendCommand::ClearRenderCaches
        | BackendCommand::Shutdown => 0,
        BackendCommand::OpenAsset { request_id, .. }
        | BackendCommand::RenderPreview { request_id, .. }
        | BackendCommand::OpenSourcePreview { request_id, .. }
        | BackendCommand::AutoCropBatch { request_id, .. }
        | BackendCommand::SampleWhiteBalance { request_id, .. }
        | BackendCommand::Cancel { request_id }
        | BackendCommand::QueueExport { request_id, .. } => *request_id,
        BackendCommand::PrefetchNeighbors { content_id, .. }
        | BackendCommand::PrefetchProcessed { content_id, .. } => *content_id,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RowStats {
    mean_luma: f32,
    stddev_luma: f32,
    range_luma: f32,
    detail_energy: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct AutoCropEstimate {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CropEdgeAxis {
    HorizontalRows,
    VerticalColumns,
}

fn estimate_auto_crop(image: &ImageBuffer) -> Option<AutoCropEstimate> {
    if image.width() < 8 || image.height() < 16 {
        return None;
    }

    let row_stats: Vec<RowStats> = image.rows().map(line_stats).collect();
    let column_stats = column_stats(image);
    let top = detect_edge_trim(&row_stats, false, CropEdgeAxis::HorizontalRows);
    let bottom = detect_edge_trim(&row_stats, true, CropEdgeAxis::HorizontalRows);
    let left = detect_edge_trim(&column_stats, false, CropEdgeAxis::VerticalColumns);
    let right = detect_edge_trim(&column_stats, true, CropEdgeAxis::VerticalColumns);

    if left <= 0.0 && top <= 0.0 && right <= 0.0 && bottom <= 0.0 {
        None
    } else {
        Some(AutoCropEstimate {
            left,
            top,
            right,
            bottom,
        })
    }
}

fn luma(pixel: [f32; 3]) -> f32 {
    0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]
}

fn line_stats(samples: &[f32]) -> RowStats {
    let width = (samples.len() / 3).max(1);
    let mut sum = 0.0;
    let mut min_luma = f32::INFINITY;
    let mut max_luma = f32::NEG_INFINITY;
    let mut previous_luma: Option<f32> = None;
    let mut detail_sum = 0.0;

    for pixel in samples.chunks_exact(3) {
        let value = luma([pixel[0], pixel[1], pixel[2]]);
        sum += value;
        min_luma = min_luma.min(value);
        max_luma = max_luma.max(value);
        if let Some(previous) = previous_luma {
            detail_sum += (value - previous).abs();
        }
        previous_luma = Some(value);
    }

    let mean_luma = sum / width as f32;
    let mut variance = 0.0;
    for pixel in samples.chunks_exact(3) {
        let value = luma([pixel[0], pixel[1], pixel[2]]);
        let delta = value - mean_luma;
        variance += delta * delta;
    }

    RowStats {
        mean_luma,
        stddev_luma: (variance / width as f32).sqrt(),
        range_luma: (max_luma - min_luma).max(0.0),
        detail_energy: detail_sum / width.saturating_sub(1).max(1) as f32,
    }
}

fn median_stat(mut values: Vec<f32>) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let mid = values.len() / 2;
    if values.len() % 2 == 0 {
        (values[mid - 1] + values[mid]) * 0.5
    } else {
        values[mid]
    }
}

fn column_stats(image: &ImageBuffer) -> Vec<RowStats> {
    let mut columns = Vec::with_capacity(image.width() as usize);
    let mut samples = Vec::with_capacity(image.height() as usize * 3);
    for x in 0..image.width() {
        samples.clear();
        for y in 0..image.height() {
            samples.extend_from_slice(image.pixel(x, y));
        }
        columns.push(line_stats(&samples));
    }
    columns
}

fn detect_edge_trim(stats: &[RowStats], from_far_edge: bool, axis: CropEdgeAxis) -> f32 {
    if stats.len() < 16 {
        return 0.0;
    }

    let sample_rows = (stats.len() / 40).clamp(3, 8);
    let max_fraction = match axis {
        CropEdgeAxis::HorizontalRows => 45,
        CropEdgeAxis::VerticalColumns => 40,
    };
    let max_search_rows =
        ((stats.len() * max_fraction / 100).max(sample_rows + 8)).min(stats.len());
    let mut indices = Vec::with_capacity(max_search_rows);
    for offset in 0..max_search_rows {
        let index = if from_far_edge {
            stats.len() - 1 - offset
        } else {
            offset
        };
        indices.push(index);
    }

    let edge_slice = &indices[..sample_rows];
    let edge_mean = edge_slice
        .iter()
        .map(|&index| stats[index].mean_luma)
        .sum::<f32>()
        / sample_rows as f32;
    let edge_std = edge_slice
        .iter()
        .map(|&index| stats[index].stddev_luma)
        .sum::<f32>()
        / sample_rows as f32;
    let edge_range = edge_slice
        .iter()
        .map(|&index| stats[index].range_luma)
        .sum::<f32>()
        / sample_rows as f32;
    let edge_detail = edge_slice
        .iter()
        .map(|&index| stats[index].detail_energy)
        .sum::<f32>()
        / sample_rows as f32;

    let interior_start = (stats.len() / 5).max(sample_rows + 2);
    let interior_end = (stats.len() * 4 / 5)
        .max(interior_start + 1)
        .min(stats.len());
    let interior_slice = &stats[interior_start..interior_end];
    let interior_std = median_stat(interior_slice.iter().map(|row| row.stddev_luma).collect());
    let interior_range = median_stat(interior_slice.iter().map(|row| row.range_luma).collect());
    let interior_detail = median_stat(interior_slice.iter().map(|row| row.detail_energy).collect());

    let (mean_gain, texture_gain, floor_gain) = match axis {
        CropEdgeAxis::HorizontalRows => (1.55, 1.75, 1.35),
        CropEdgeAxis::VerticalColumns => (1.0, 1.0, 1.0),
    };
    let mean_limit = ((edge_std * 2.0 + edge_range * 0.22) * mean_gain).max(0.04 * floor_gain);
    let std_limit = ((edge_std + (interior_std - edge_std).max(0.02) * 0.18) * texture_gain)
        .max(0.018 * floor_gain);
    let range_limit = ((edge_range + (interior_range - edge_range).max(0.05) * 0.18)
        * texture_gain)
        .max(0.05 * floor_gain);
    let detail_limit = ((edge_detail + (interior_detail - edge_detail).max(0.02) * 0.15)
        * texture_gain)
        .max(0.02 * floor_gain);
    let run_required = 2usize;
    let mut run_start = None;
    let mut run_length = 0usize;

    for (offset, &index) in indices.iter().enumerate().skip(sample_rows) {
        let sample = stats[index];
        let matches_edge = (sample.mean_luma - edge_mean).abs() <= mean_limit
            && sample.stddev_luma <= std_limit
            && sample.range_luma <= range_limit
            && sample.detail_energy <= detail_limit;

        if matches_edge {
            run_start = None;
            run_length = 0;
            continue;
        }

        run_start.get_or_insert(offset);
        run_length += 1;
        if run_length >= run_required {
            let crop_rows = run_start.unwrap_or(offset).saturating_add(1);
            return crop_rows as f32 / stats.len() as f32;
        }
    }

    0.0
}

fn combine_auto_crop_estimates(estimates: &[AutoCropEstimate]) -> Option<[f32; 4]> {
    let left = median_stat(
        estimates
            .iter()
            .filter_map(|estimate| (estimate.left > 0.0).then_some(estimate.left))
            .collect(),
    )
    .clamp(0.0, 0.45);
    let top = median_stat(
        estimates
            .iter()
            .filter_map(|estimate| (estimate.top > 0.0).then_some(estimate.top))
            .collect(),
    )
    .clamp(0.0, 0.45);
    let right = median_stat(
        estimates
            .iter()
            .filter_map(|estimate| (estimate.right > 0.0).then_some(estimate.right))
            .collect(),
    )
    .clamp(0.0, 0.45);
    let bottom = median_stat(
        estimates
            .iter()
            .filter_map(|estimate| (estimate.bottom > 0.0).then_some(estimate.bottom))
            .collect(),
    )
    .clamp(0.0, 0.45);

    if left <= 0.0 && top <= 0.0 && right <= 0.0 && bottom <= 0.0 {
        return None;
    }

    Some([
        left,
        top,
        (1.0 - left - right).clamp(0.05, 1.0),
        (1.0 - top - bottom).clamp(0.05, 1.0),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use silverturn_core::{list_available_gpus, GpuApiBackend, GpuMode};
    use std::sync::mpsc;

    #[test]
    fn output_name_styles_match_watch_folder_contract() {
        let input = PathBuf::from("E:/jobs/roll001/file.dng");
        assert_eq!(
            build_output_file_name_with_style(
                &input,
                BackendSaveFormat::Jpeg,
                BackendNameStyle::Positive
            ),
            "file_dng_positive.jpg"
        );
        assert_eq!(
            build_output_file_name_with_style(
                &input,
                BackendSaveFormat::Png,
                BackendNameStyle::SourceStem
            ),
            "file.png"
        );
        assert_eq!(
            build_output_file_name_with_style(
                &input,
                BackendSaveFormat::Tiff,
                BackendNameStyle::BakedSingle
            ),
            "file_baked.tiff"
        );
    }

    #[test]
    fn export_gpu_status_reports_cuda_and_fallback() {
        let cuda = export_gpu_status_from_warnings(&[
            "cuda production full density pipeline used on NVIDIA GeForce RTX 3070 Laptop GPU"
                .to_string(),
        ])
        .expect("cuda status");
        assert!(cuda.starts_with("CUDA production active"));

        let fallback = export_gpu_status_from_warnings(&[
            "d3d12 production neutral-density pipeline unavailable; CPU fallback used: no adapter"
                .to_string(),
        ])
        .expect("fallback status");
        assert!(fallback.starts_with("GPU fallback"));
    }

    #[test]
    fn request_cancellation_consumes_marker_once() {
        let mut cancelled = HashSet::from([7u64]);

        assert!(request_was_cancelled(&mut cancelled, 7));
        assert!(!request_was_cancelled(&mut cancelled, 7));
    }

    #[test]
    fn drain_control_commands_collects_cancel_and_requeues_other_work() {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let mut pending = VecDeque::new();
        let mut cancelled = HashSet::new();

        command_tx
            .send(BackendCommand::Cancel { request_id: 9 })
            .expect("cancel should enqueue");
        command_tx
            .send(BackendCommand::RenderPreview {
                request_id: 10,
                asset: SourceAsset {
                    path: PathBuf::from("fixture.png"),
                    format: silverturn_core::render::SourceFormat::Raster,
                    width: 4,
                    height: 4,
                    revision_key: 1,
                    raw_meta: None,
                },
                roll_profile: RollProfile::default(),
                recipe: EditRecipe::default(),
                preview_spec: PreviewSpec::default(),
                tile_request: PreviewTileRequest::default(),
            })
            .expect("render should enqueue");

        drain_control_commands(&command_rx, &mut pending, &mut cancelled, &event_tx);

        assert!(cancelled.contains(&9));
        assert!(matches!(
            pending.front(),
            Some(BackendCommand::RenderPreview { request_id: 10, .. })
        ));
        assert!(matches!(
            event_rx.try_recv().expect("cancel progress"),
            BackendEvent::Progress {
                request_id: 9,
                stage: BackendProgressStage::Cancelled,
                ..
            }
        ));
    }

    #[test]
    fn preview_pending_queue_prioritizes_current_request_over_batch_prefetch() {
        let mut pending = VecDeque::new();

        enqueue_pending_preview_command(&mut pending, test_prefetch_neighbors_command(1));
        enqueue_pending_preview_command(&mut pending, test_open_source_preview_command(2));

        assert!(matches!(
            pending.pop_front(),
            Some(BackendCommand::OpenSourcePreview { request_id: 2, .. })
        ));
        assert!(matches!(
            pending.pop_front(),
            Some(BackendCommand::PrefetchNeighbors { content_id: 1, .. })
        ));
    }

    #[test]
    fn next_preview_command_checks_channel_before_continuing_pending_batch() {
        let (command_tx, command_rx) = mpsc::channel();
        let mut pending = VecDeque::new();
        pending.push_back(test_prefetch_neighbors_command(1));
        command_tx
            .send(test_open_source_preview_command(2))
            .expect("current request should enqueue");

        let command =
            next_preview_command(&command_rx, &mut pending).expect("command should be selected");

        assert!(matches!(
            command,
            BackendCommand::OpenSourcePreview { request_id: 2, .. }
        ));
        assert!(matches!(
            pending.front(),
            Some(BackendCommand::PrefetchNeighbors { content_id: 1, .. })
        ));
    }

    fn test_open_source_preview_command(request_id: u64) -> BackendCommand {
        BackendCommand::OpenSourcePreview {
            request_id,
            path: PathBuf::from("current.rw2"),
            preview_spec: PreviewSpec::default(),
            tile_request: PreviewTileRequest::default(),
        }
    }

    fn test_prefetch_neighbors_command(content_id: u64) -> BackendCommand {
        BackendCommand::PrefetchNeighbors {
            content_id,
            paths: vec![
                PathBuf::from("batch_001.rw2"),
                PathBuf::from("batch_002.rw2"),
            ],
            roll_profile: RollProfile::default(),
            recipe: EditRecipe::default(),
            preview_spec: PreviewSpec::default(),
            tile_request: PreviewTileRequest::default(),
            thumbnail_max_dim: 180,
        }
    }

    #[test]
    fn backend_snapshot_tracks_preview_and_export_busy_independently() {
        let snapshot = Arc::new(Mutex::new(BackendSnapshot::default()));

        set_export_busy(&snapshot, true);
        {
            let state = snapshot.lock().expect("snapshot lock");
            assert!(state.busy);
            assert!(!state.preview_busy);
            assert!(state.export_busy);
        }

        set_preview_busy(&snapshot, true);
        set_export_busy(&snapshot, false);
        {
            let state = snapshot.lock().expect("snapshot lock");
            assert!(state.busy);
            assert!(state.preview_busy);
            assert!(!state.export_busy);
        }

        set_preview_busy(&snapshot, false);
        assert!(!snapshot.lock().expect("snapshot lock").busy);
    }

    #[test]
    fn sorted_export_files_orders_case_insensitively_for_deterministic_exports() {
        let sorted = sorted_export_files(vec![
            PathBuf::from("b\\Frame03.dng"),
            PathBuf::from("A\\frame02.dng"),
            PathBuf::from("a\\Frame01.dng"),
        ]);

        assert_eq!(
            sorted,
            vec![
                PathBuf::from("a\\Frame01.dng"),
                PathBuf::from("A\\frame02.dng"),
                PathBuf::from("b\\Frame03.dng"),
            ]
        );
    }

    #[test]
    fn default_gpu_processing_config_pins_preferred_d3d12_when_available() {
        let has_d3d12 = list_available_gpus()
            .iter()
            .any(|device| device.api_backend == GpuApiBackend::D3d12);
        let config = default_gpu_processing_config();

        assert_eq!(config.is_some(), has_d3d12);
        if let Some(config) = config {
            assert_eq!(config.gpu_mode, GpuMode::Custom);
            assert_eq!(config.processing_backend, GpuApiBackend::D3d12);
            assert_eq!(config.export_backend, GpuApiBackend::D3d12);
            assert_eq!(config.display_backend, GpuApiBackend::D3d12);
            assert!(config.gpu_index.is_some());
            assert!(config.force_gpu_name.is_some());
            assert!(config.use_gpu_processing);
            assert!(config.prefer_high_performance_gpu);
        }
    }

    #[test]
    fn auto_crop_detects_uniform_rebate_on_all_sides() {
        let mut image = ImageBuffer::new(24, 20);
        for y in 0..20 {
            for x in 0..24 {
                let pixel = image.pixel_mut(x, y);
                if x < 4 || x >= 22 || y < 3 || y >= 17 {
                    pixel.copy_from_slice(&[0.92, 0.12, 0.82]);
                } else {
                    let value = (x as f32 / 24.0) * 0.6 + (y as f32 / 20.0) * 0.2;
                    pixel.copy_from_slice(&[value, value * 0.8, value * 0.5]);
                }
            }
        }

        let estimate = estimate_auto_crop(&image).expect("crop should be detected");

        assert!(estimate.left > 0.08 && estimate.left < 0.25);
        assert!(estimate.top > 0.05 && estimate.top < 0.25);
        assert!(estimate.right > 0.02 && estimate.right < 0.18);
        assert!(estimate.bottom > 0.08 && estimate.bottom < 0.25);
    }

    #[test]
    fn auto_crop_tolerates_noisy_horizontal_rebate() {
        let mut image = ImageBuffer::new(64, 48);
        for y in 0..48 {
            for x in 0..64 {
                let pixel = image.pixel_mut(x, y);
                if y < 8 || y >= 40 {
                    let band_noise = ((x % 9) as f32) * 0.006 + ((y % 5) as f32) * 0.004;
                    pixel.copy_from_slice(&[0.82 + band_noise, 0.18 + band_noise, 0.74]);
                } else if x < 4 || x >= 60 {
                    pixel.copy_from_slice(&[0.86, 0.16, 0.78]);
                } else {
                    let value = 0.18 + (x as f32 / 64.0) * 0.44 + (y as f32 / 48.0) * 0.2;
                    pixel.copy_from_slice(&[value, value * 0.85, value * 0.65]);
                }
            }
        }

        let estimate = estimate_auto_crop(&image).expect("crop should be detected");

        assert!(
            estimate.top > 0.10,
            "top crop should include noisy rebate: {estimate:?}"
        );
        assert!(
            estimate.bottom > 0.10,
            "bottom crop should include noisy rebate: {estimate:?}"
        );
    }

    #[test]
    fn combine_auto_crop_estimates_uses_median_confident_trim() {
        let crop_rect = combine_auto_crop_estimates(&[
            AutoCropEstimate {
                left: 0.08,
                top: 0.12,
                right: 0.05,
                bottom: 0.08,
            },
            AutoCropEstimate {
                left: 0.06,
                top: 0.09,
                right: 0.04,
                bottom: 0.10,
            },
            AutoCropEstimate {
                left: 0.0,
                top: 0.0,
                right: 0.03,
                bottom: 0.07,
            },
        ])
        .expect("combined crop should exist");

        assert!((crop_rect[0] - 0.07).abs() < 1.0e-6);
        assert!((crop_rect[1] - 0.105).abs() < 1.0e-6);
        assert!((crop_rect[2] - 0.89).abs() < 1.0e-6);
        assert!((crop_rect[3] - 0.815).abs() < 1.0e-6);
    }
}
