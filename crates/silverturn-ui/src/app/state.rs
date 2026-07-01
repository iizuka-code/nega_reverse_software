//! [`SilverTurnUi`] — the application state struct, and its constructor.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, TextureHandle};
use eframe::CreationContext;
use silverturn_app::{ImageId, ImageStore, ProcessingBackend};
use silverturn_core::render::ExportResolution;
use silverturn_core::{
    list_available_gpus, preferred_d3d12_gpu_config_from_devices, CloneOperation, CloneStrokeId,
    CudaAdapterIdentity, GpuApiBackend, GpuDeviceInfo, GpuSelectionConfig, GpuSmokeTestResult,
    HealOperation, ImageBuffer, RetouchTool,
};

use super::types::{
    AppLifecycleState, CropEditState, EditRevision, EditingControls, ExportBusyState,
    OutputFormats, PerfSample, PreferencesTab, PreviewCacheKey, QueuedExportJob, RenderBusyState,
    RenderSummary, SelectedRetouchTarget, ToastMessage, UndoSnapshot,
};
use crate::ui::theme::{
    apply_ui_scale, configure_fonts, configure_visuals, FontConfig, UiLanguage, UiTheme,
};
use crate::util::files::WatchFolderJob;
use crate::util::persist::{load_ui_state, UiState};

pub const MAX_EDIT_PROXY_DIM: u32 = 1440;
pub const MAX_PREVIEW_DIM: u32 = 1600;
pub const MAX_THUMBNAIL_DIM: u32 = 180;
pub const UI_REPAINT_INTERVAL: Duration = Duration::from_millis(33);
pub const EDIT_RENDER_DEBOUNCE: Duration = Duration::from_millis(90);
pub const WATCH_POLL_INTERVAL: Duration = Duration::from_millis(900);
pub const STARTUP_SPLASH_MIN_DURATION: Duration = Duration::from_millis(250);
pub const MAX_PERF_HISTORY: usize = 64;
pub const DEFAULT_PROCESSED_PREVIEW_CACHE_MAX_BYTES: usize = 384 * 1024 * 1024;
pub const ORIGINAL_RAW_PROCESSED_PREVIEW_CACHE_MAX_BYTES: usize = 96 * 1024 * 1024;
pub const PROCESSED_PREVIEW_CACHE_NEIGHBOR_RADIUS: usize = 2;
pub const DEFAULT_CLONE_BRUSH_RADIUS: f32 = 0.035;
pub const DEFAULT_CLONE_BRUSH_FEATHER: f32 = 0.55;
pub const DEFAULT_CLONE_BRUSH_OPACITY: f32 = 1.0;
pub const DEFAULT_CLONE_BRUSH_SPACING_RATIO: f32 = 0.35;
pub const MIN_CLONE_STROKE_SPACING_RATIO: f32 = 0.10;
pub const MAX_CLONE_STROKE_SPACING_RATIO: f32 = 1.00;

pub(crate) struct StartupInitResult {
    pub(crate) gpu_devices: Vec<GpuDeviceInfo>,
    pub(crate) preferred_d3d12_config: Option<GpuSelectionConfig>,
}

#[derive(Clone)]
pub(crate) struct ProcessedPreviewCacheEntry {
    pub(crate) key: PreviewCacheKey,
    pub(crate) loaded_content_id: u64,
    pub(crate) recipe_hash: u64,
    pub(crate) roll_profile_hash: u64,
    pub(crate) preview_spec_hash: u64,
    pub(crate) proxy_resolution: super::types::ProxyResolution,
    pub(crate) estimated_bytes: usize,
    pub(crate) working_image: Arc<ImageBuffer>,
    pub(crate) texture: TextureHandle,
    pub(crate) summary: RenderSummary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessedPreviewCacheIdentity {
    pub(crate) loaded_content_id: u64,
    pub(crate) recipe_hash: u64,
    pub(crate) roll_profile_hash: u64,
    pub(crate) preview_spec_hash: u64,
    pub(crate) proxy_resolution: super::types::ProxyResolution,
}

#[derive(Debug, Clone)]
pub(crate) struct ActiveCloneStroke {
    pub(crate) stroke_id: CloneStrokeId,
    pub(crate) source_offset: (f32, f32),
    pub(crate) last_stamp_target: (f32, f32),
    pub(crate) next_stroke_index: u32,
    pub(crate) created_operation_ids: Vec<silverturn_core::OperationId>,
}

impl ProcessedPreviewCacheEntry {
    pub(crate) fn identity(&self) -> ProcessedPreviewCacheIdentity {
        ProcessedPreviewCacheIdentity {
            loaded_content_id: self.loaded_content_id,
            recipe_hash: self.recipe_hash,
            roll_profile_hash: self.roll_profile_hash,
            preview_spec_hash: self.preview_spec_hash,
            proxy_resolution: self.proxy_resolution,
        }
    }

    pub(crate) fn matches_identity(&self, identity: ProcessedPreviewCacheIdentity) -> bool {
        self.identity() == identity
    }
}

pub struct SilverTurnUi {
    // Backend
    pub(crate) backend: ProcessingBackend,
    pub(crate) lifecycle_state: AppLifecycleState,

    // Loaded content
    pub(crate) input_path: Option<PathBuf>,
    pub(crate) loaded_files: Vec<PathBuf>,
    pub(crate) current_index: usize,
    pub(crate) image_store: ImageStore,
    pub(crate) source_root: Option<PathBuf>,

    // Watch folder
    pub(crate) watch_folder: Option<PathBuf>,
    pub(crate) watch_known_files: HashSet<PathBuf>,
    pub(crate) watch_enabled: bool,
    pub(crate) watch_jobs: Vec<WatchFolderJob>,
    pub(crate) current_watch_job: Option<PathBuf>,
    pub(crate) last_watch_poll: Instant,

    // Presentation
    pub(crate) ui_language: UiLanguage,
    pub(crate) ui_theme: UiTheme,
    pub(crate) font_config: FontConfig,
    pub(crate) preferences_open: bool,
    pub(crate) preferences_tab: PreferencesTab,
    pub(crate) debug_window_open: bool,
    pub(crate) stats_window_open: bool,
    pub(crate) perf_history: VecDeque<PerfSample>,

    // Startup environment probe
    pub(crate) startup_started_at: Instant,
    pub(crate) startup_min_duration: Duration,
    pub(crate) startup_ready: bool,
    pub(crate) startup_status: String,
    pub(crate) startup_init_rx: Option<mpsc::Receiver<StartupInitResult>>,
    pub(crate) pending_launch_arg: Option<PathBuf>,

    // Preview viewport state
    pub(crate) thumbnail_scroll_x: f32,
    pub(crate) preview_zoom_steps: f32,
    pub(crate) preview_zoom_target_steps: f32,
    pub(crate) preview_pan: egui::Vec2,
    pub(crate) preview_pan_target: egui::Vec2,

    // Render output
    pub(crate) output_dir: Option<PathBuf>,
    pub(crate) source_image: Option<Arc<ImageBuffer>>,
    pub(crate) source_texture: Option<TextureHandle>,
    pub(crate) processed_image: Option<Arc<ImageBuffer>>,
    pub(crate) processed_texture: Option<TextureHandle>,
    pub(crate) show_processed_preview: bool,
    // Source and processed thumbnails must stay in separate stores. Processed
    // mode may fall back to source thumbnails for display, but fallback must
    // never overwrite source thumbnail state.
    pub(crate) source_thumbnail_textures: HashMap<PathBuf, TextureHandle>,
    pub(crate) processed_thumbnail_textures: HashMap<PathBuf, TextureHandle>,
    // Processed previews are indexed by session image id, edit revision, and
    // preview size. Path-based lookup must resolve through ImageStore first.
    pub(crate) processed_preview_cache: HashMap<PreviewCacheKey, ProcessedPreviewCacheEntry>,
    pub(crate) processed_preview_cache_max_bytes: usize,
    pub(crate) processed_preview_cache_current_bytes: usize,
    pub(crate) processed_preview_cache_lru_order: VecDeque<PreviewCacheKey>,

    // GPU diagnostics
    pub(crate) gpu_devices: Vec<GpuDeviceInfo>,
    pub(crate) gpu_self_test_running: bool,
    pub(crate) gpu_self_test_rx: Option<mpsc::Receiver<GpuSmokeTestResult>>,
    pub(crate) gpu_self_test_result: Option<GpuSmokeTestResult>,
    pub(crate) experimental_d3d12_processing: bool,
    pub(crate) gpu_backend: GpuApiBackend,
    pub(crate) gpu_backend_user_pinned: bool,
    pub(crate) selected_cuda_identity: Option<CudaAdapterIdentity>,

    // Edit state
    pub(crate) controls: EditingControls,
    pub(crate) shared_crop_rect: Option<[f32; 4]>,
    pub(crate) image_region_rect: Option<[f32; 4]>,
    pub(crate) unexposed_region_rect: Option<[f32; 4]>,
    pub(crate) film_base_rgb_sample: Option<[f32; 3]>,
    pub(crate) per_image_controls: HashMap<PathBuf, EditingControls>,
    pub(crate) per_image_clone_operations: HashMap<ImageId, Vec<CloneOperation>>,
    pub(crate) per_image_heal_operations: HashMap<ImageId, Vec<HealOperation>>,
    pub(crate) per_image_edit_revisions: HashMap<ImageId, EditRevision>,
    pub(crate) retouch_tool: RetouchTool,
    pub(crate) clone_brush_active: bool,
    pub(crate) clone_source_point: Option<(f32, f32)>,
    pub(crate) clone_brush_radius: f32,
    pub(crate) clone_brush_feather: f32,
    pub(crate) clone_brush_opacity: f32,
    pub(crate) clone_brush_spacing_ratio: f32,
    pub(crate) active_clone_stroke: Option<ActiveCloneStroke>,
    pub(crate) selected_retouch_target: Option<SelectedRetouchTarget>,
    pub(crate) selected_clone_operation_id: Option<silverturn_core::OperationId>,
    pub(crate) next_clone_operation_id: u64,
    pub(crate) next_clone_stroke_id: u64,
    pub(crate) crop_undo_stack: Vec<Option<[f32; 4]>>,
    pub(crate) auto_refresh: bool,
    pub(crate) export_display_gamma: bool,
    pub(crate) save_formats: OutputFormats,
    pub(crate) export_resolution: ExportResolution,
    pub(crate) proxy_resolution: super::types::ProxyResolution,
    pub(crate) wb_picker_active: bool,
    pub(crate) film_base_picker_active: bool,
    pub(crate) inversion_enabled: bool,
    pub(crate) region_inversion_enabled: bool,

    // Render/export sessions
    pub(crate) dirty: bool,
    pub(crate) status: String,
    pub(crate) last_status_snapshot: String,
    pub(crate) status_history: VecDeque<String>,
    pub(crate) toasts: VecDeque<ToastMessage>,
    pub(crate) next_toast_id: u64,
    pub(crate) last_summary: Option<RenderSummary>,
    pub(crate) texture_revision: u64,
    pub(crate) next_request_id: u64,
    pub(crate) next_preview_job_id: u64,
    pub(crate) loaded_content_id: u64,
    pub(crate) processed_content_id: Option<u64>,
    pub(crate) render_busy: Option<RenderBusyState>,
    pub(crate) thumbnail_busy: bool,
    pub(crate) export_busy: Option<ExportBusyState>,
    pub(crate) export_queue: VecDeque<QueuedExportJob>,
    pub(crate) queued_load_path: Option<PathBuf>,
    pub(crate) auto_crop_after_busy: bool,
    pub(crate) processed_batch_active: bool,
    pub(crate) pending_edit_render_deadline: Option<Instant>,

    // Undo
    pub(crate) undo_stack: Vec<UndoSnapshot>,
    pub(crate) redo_stack: Vec<UndoSnapshot>,
    pub(crate) restoring_undo: bool,
    pub(crate) rerender_after_busy: bool,
    pub(crate) crop_edit: Option<CropEditState>,
    pub(crate) pending_controls_undo: Option<UndoSnapshot>,
    pub(crate) pending_clone_operation_undo: Option<UndoSnapshot>,
    pub(crate) clone_operation_edit_active: bool,
}

impl SilverTurnUi {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        let persisted_state = load_ui_state();
        configure_fonts(&cc.egui_ctx, &persisted_state.font);
        configure_visuals(&cc.egui_ctx, persisted_state.ui_theme);
        apply_ui_scale(&cc.egui_ctx, persisted_state.font.clamped_scale());
        let backend = ProcessingBackend::new();
        let (startup_tx, startup_rx) = mpsc::channel();
        thread::spawn(move || {
            let gpu_devices = list_available_gpus();
            let preferred_d3d12_config = preferred_d3d12_gpu_config_from_devices(&gpu_devices);
            let _ = startup_tx.send(StartupInitResult {
                gpu_devices,
                preferred_d3d12_config,
            });
        });
        let launch_arg = std::env::args_os().nth(1).map(PathBuf::from);

        let status = match persisted_state.ui_language {
            UiLanguage::English => "Open an image or folder to begin.".to_string(),
            UiLanguage::Japanese => "画像またはフォルダを開いて開始します。".to_string(),
        };

        let mut app = Self {
            backend,
            lifecycle_state: AppLifecycleState::StartupPreparing,
            input_path: None,
            loaded_files: Vec::new(),
            current_index: 0,
            image_store: ImageStore::new(),
            source_root: None,

            watch_folder: persisted_state.watch_folder.clone(),
            watch_known_files: HashSet::new(),
            watch_enabled: persisted_state.watch_enabled && persisted_state.watch_folder.is_some(),
            watch_jobs: Vec::new(),
            current_watch_job: None,
            last_watch_poll: Instant::now(),

            ui_language: persisted_state.ui_language,
            ui_theme: persisted_state.ui_theme,
            font_config: persisted_state.font.clone(),
            preferences_open: false,
            preferences_tab: PreferencesTab::default(),
            debug_window_open: false,
            stats_window_open: false,
            perf_history: VecDeque::new(),

            startup_started_at: Instant::now(),
            startup_min_duration: STARTUP_SPLASH_MIN_DURATION,
            startup_ready: false,
            startup_status: match persisted_state.ui_language {
                UiLanguage::English => {
                    "Checking GPU memory, drivers, and startup paths...".to_string()
                }
                UiLanguage::Japanese => {
                    "GPUメモリ、ドライバー、起動時の環境を確認しています...".to_string()
                }
            },
            startup_init_rx: Some(startup_rx),
            pending_launch_arg: launch_arg,

            thumbnail_scroll_x: 0.0,
            preview_zoom_steps: 0.0,
            preview_zoom_target_steps: 0.0,
            preview_pan: egui::Vec2::ZERO,
            preview_pan_target: egui::Vec2::ZERO,

            output_dir: None,
            source_image: None,
            source_texture: None,
            processed_image: None,
            processed_texture: None,
            show_processed_preview: false,
            source_thumbnail_textures: HashMap::new(),
            processed_thumbnail_textures: HashMap::new(),
            processed_preview_cache: HashMap::new(),
            processed_preview_cache_max_bytes: DEFAULT_PROCESSED_PREVIEW_CACHE_MAX_BYTES,
            processed_preview_cache_current_bytes: 0,
            processed_preview_cache_lru_order: VecDeque::new(),

            gpu_devices: Vec::new(),
            gpu_self_test_running: false,
            gpu_self_test_rx: None,
            gpu_self_test_result: None,
            experimental_d3d12_processing: false,
            gpu_backend: persisted_state.gpu_backend,
            gpu_backend_user_pinned: persisted_state.gpu_backend_user_pinned,
            selected_cuda_identity: persisted_state.selected_cuda_identity.clone(),

            controls: EditingControls::default(),
            shared_crop_rect: None,
            image_region_rect: None,
            unexposed_region_rect: None,
            film_base_rgb_sample: None,
            per_image_controls: HashMap::new(),
            per_image_clone_operations: HashMap::new(),
            per_image_heal_operations: HashMap::new(),
            per_image_edit_revisions: HashMap::new(),
            retouch_tool: RetouchTool::Clone,
            clone_brush_active: false,
            clone_source_point: None,
            clone_brush_radius: DEFAULT_CLONE_BRUSH_RADIUS,
            clone_brush_feather: DEFAULT_CLONE_BRUSH_FEATHER,
            clone_brush_opacity: DEFAULT_CLONE_BRUSH_OPACITY,
            clone_brush_spacing_ratio: DEFAULT_CLONE_BRUSH_SPACING_RATIO,
            active_clone_stroke: None,
            selected_retouch_target: None,
            selected_clone_operation_id: None,
            next_clone_operation_id: 1,
            next_clone_stroke_id: 1,
            crop_undo_stack: Vec::new(),
            auto_refresh: false,
            export_display_gamma: true,
            save_formats: persisted_state.save_formats,
            export_resolution: persisted_state.export_resolution,
            proxy_resolution: persisted_state.proxy_resolution,
            wb_picker_active: false,
            film_base_picker_active: false,
            inversion_enabled: false,
            region_inversion_enabled: false,

            dirty: false,
            status: status.clone(),
            last_status_snapshot: String::new(),
            status_history: VecDeque::new(),
            toasts: VecDeque::new(),
            next_toast_id: 1,
            last_summary: None,
            texture_revision: 0,
            next_request_id: 1,
            next_preview_job_id: 1,
            loaded_content_id: 0,
            processed_content_id: None,
            render_busy: None,
            thumbnail_busy: false,
            export_busy: None,
            export_queue: VecDeque::new(),
            queued_load_path: None,
            auto_crop_after_busy: false,
            processed_batch_active: false,
            pending_edit_render_deadline: None,

            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            restoring_undo: false,
            rerender_after_busy: false,
            crop_edit: None,
            pending_controls_undo: None,
            pending_clone_operation_undo: None,
            clone_operation_edit_active: false,
        };

        app.refresh_watch_snapshot();
        app.last_status_snapshot = app.status.clone();
        app.status_history.push_front(app.status.clone());
        app
    }

    /// Persist the parts of UI state that survive across restarts.
    pub(crate) fn save_ui_state(&self) {
        crate::util::persist::save_ui_state(&UiState {
            watch_folder: self.watch_folder.clone(),
            watch_enabled: self.watch_enabled,
            ui_language: self.ui_language,
            ui_theme: self.ui_theme,
            proxy_resolution: self.proxy_resolution,
            export_resolution: self.export_resolution,
            save_formats: self.save_formats,
            gpu_backend: self.gpu_backend,
            gpu_backend_user_pinned: self.gpu_backend_user_pinned,
            selected_cuda_identity: self.selected_cuda_identity.clone(),
            font: self.font_config.clone(),
        });
    }
}
