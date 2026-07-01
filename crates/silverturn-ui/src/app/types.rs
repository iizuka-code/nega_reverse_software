//! Small value types used throughout the app layer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use silverturn_app::ImageId;
use silverturn_core::metrics::quality::ConversionMetrics;
use silverturn_core::pipeline::ConversionStageTimings;
use silverturn_core::render::ExportResolution;
use silverturn_core::{
    CloneOperation, ConversionConfig, FilmBaseEstimateMethod, HealOperation, NeutralNegativeReport,
    OperationId, RegionDensitySettings, RetouchStrokeId, RetouchTool,
};

use crate::util::files::BatchNameStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedRetouchTarget {
    Operation(OperationId),
    Stroke(RetouchStrokeId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EditRevision(u64);

impl EditRevision {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Self {
        Self::new(self.get().saturating_add(1))
    }
}

impl Default for EditRevision {
    fn default() -> Self {
        Self::new(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreviewSize {
    #[allow(dead_code)]
    Thumbnail {
        max_edge: u32,
    },
    Fit {
        max_proxy_dim: u32,
        max_preview_dim: u32,
    },
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PreviewCacheKey {
    pub image_id: ImageId,
    pub edit_revision: EditRevision,
    pub preview_size: PreviewSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PreviewJobId(u64);

impl PreviewJobId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum AppLifecycleState {
    Starting,
    StartupPreparing,
    ReadyNoSession,
    ImportingSources,
    BuildingAllSourceProxies,
    SourceReady,
    WaitingForRegionAndBaseSelection,
    ProcessingLoadedSet,
    ProcessedReady,
    EditingCurrentImage,
    ApplyingCurrentEditToAll,
    Exporting,
    ShuttingDown,
    Error,
}

impl AppLifecycleState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::StartupPreparing => "startup_preparing",
            Self::ReadyNoSession => "ready_no_session",
            Self::ImportingSources => "importing_sources",
            Self::BuildingAllSourceProxies => "building_all_source_proxies",
            Self::SourceReady => "source_ready",
            Self::WaitingForRegionAndBaseSelection => "waiting_for_region_and_base_selection",
            Self::ProcessingLoadedSet => "processing_loaded_set",
            Self::ProcessedReady => "processed_ready",
            Self::EditingCurrentImage => "editing_current_image",
            Self::ApplyingCurrentEditToAll => "applying_current_edit_to_all",
            Self::Exporting => "exporting",
            Self::ShuttingDown => "shutting_down",
            Self::Error => "error",
        }
    }

    pub fn allows(self, action: UiActionKind) -> bool {
        if matches!(
            self,
            Self::ShuttingDown | Self::StartupPreparing | Self::Starting
        ) {
            return matches!(action, UiActionKind::Cancel | UiActionKind::Shutdown);
        }
        match self {
            Self::ReadyNoSession | Self::SourceReady | Self::ProcessedReady => true,
            Self::WaitingForRegionAndBaseSelection => matches!(
                action,
                UiActionKind::Open
                    | UiActionKind::Navigate
                    | UiActionKind::SelectRegion
                    | UiActionKind::Process
                    | UiActionKind::Cancel
                    | UiActionKind::Shutdown
            ),
            Self::ImportingSources | Self::BuildingAllSourceProxies => matches!(
                action,
                UiActionKind::Navigate | UiActionKind::Cancel | UiActionKind::Shutdown
            ),
            Self::ProcessingLoadedSet | Self::ApplyingCurrentEditToAll => matches!(
                action,
                UiActionKind::Navigate | UiActionKind::Cancel | UiActionKind::Shutdown
            ),
            Self::EditingCurrentImage => matches!(
                action,
                UiActionKind::Navigate
                    | UiActionKind::EditCurrent
                    | UiActionKind::Cancel
                    | UiActionKind::Shutdown
            ),
            Self::Exporting => {
                matches!(action, UiActionKind::CancelExport | UiActionKind::Shutdown)
            }
            Self::Error => matches!(action, UiActionKind::Open | UiActionKind::Shutdown),
            Self::Starting | Self::StartupPreparing | Self::ShuttingDown => unreachable!(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum UiActionKind {
    Open,
    Navigate,
    SelectRegion,
    Process,
    EditCurrent,
    ApplyAll,
    Export,
    Cancel,
    CancelExport,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferencesTab {
    Appearance,
    Gpu,
    Language,
}

impl Default for PreferencesTab {
    fn default() -> Self {
        Self::Appearance
    }
}

/// One recorded render timing, kept in a small ring buffer for the developer
/// Statistics window (latest-first history + breakdown chart).
#[derive(Debug, Clone)]
pub struct PerfSample {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub timings: ConversionStageTimings,
    pub recorded_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProxyResolution {
    Auto,
    OriginalRaw,
    P540,
    P720,
    P1080,
    P1440,
}

impl Default for ProxyResolution {
    fn default() -> Self {
        Self::Auto
    }
}

impl ProxyResolution {
    pub const OPTIONS: [Self; 6] = [
        Self::Auto,
        Self::OriginalRaw,
        Self::P540,
        Self::P720,
        Self::P1080,
        Self::P1440,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::OriginalRaw => "Original RAW",
            Self::P540 => "540p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
        }
    }

    pub fn as_config_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::OriginalRaw => "original_raw",
            Self::P540 => "540p",
            Self::P720 => "720p",
            Self::P1080 => "1080p",
            Self::P1440 => "1440p",
        }
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "original" | "original_raw" | "raw" | "none" | "no_proxy" => Some(Self::OriginalRaw),
            "540" | "540p" => Some(Self::P540),
            "720" | "720p" => Some(Self::P720),
            "1080" | "1080p" => Some(Self::P1080),
            "1440" | "1440p" => Some(Self::P1440),
            _ => None,
        }
    }

    pub fn max_dim(self, loaded_count: usize) -> u32 {
        match self {
            Self::Auto => {
                let threads = std::thread::available_parallelism()
                    .map(|value| value.get())
                    .unwrap_or(4);
                auto_proxy_dim_for(threads, loaded_count)
            }
            Self::OriginalRaw => u32::MAX,
            Self::P540 => 540,
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P1440 => 1440,
        }
    }
}

pub fn auto_proxy_dim_for(threads: usize, loaded_count: usize) -> u32 {
    let count = loaded_count.max(1);
    if threads >= 12 && count <= 36 {
        1440
    } else if threads >= 8 && count <= 72 {
        1080
    } else if threads >= 6 && count <= 120 {
        720
    } else {
        540
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Tiff,
    Png,
    Jpeg,
}

impl SaveFormat {
    pub const OPTIONS: [Self; 3] = [Self::Png, Self::Jpeg, Self::Tiff];

    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Tiff => "TIFF",
            SaveFormat::Png => "PNG",
            SaveFormat::Jpeg => "JPEG",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            SaveFormat::Tiff => "tiff",
            SaveFormat::Png => "png",
            SaveFormat::Jpeg => "jpg",
        }
    }

    pub fn to_backend(self) -> silverturn_app::BackendSaveFormat {
        match self {
            SaveFormat::Tiff => silverturn_app::BackendSaveFormat::Tiff,
            SaveFormat::Png => silverturn_app::BackendSaveFormat::Png,
            SaveFormat::Jpeg => silverturn_app::BackendSaveFormat::Jpeg,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputFormats {
    pub png: bool,
    pub jpeg: bool,
    pub tiff: bool,
}

impl Default for OutputFormats {
    fn default() -> Self {
        Self {
            png: false,
            jpeg: false,
            tiff: true,
        }
    }
}

impl OutputFormats {
    pub fn is_enabled(self, format: SaveFormat) -> bool {
        match format {
            SaveFormat::Png => self.png,
            SaveFormat::Jpeg => self.jpeg,
            SaveFormat::Tiff => self.tiff,
        }
    }

    pub fn set_enabled(&mut self, format: SaveFormat, enabled: bool) {
        match format {
            SaveFormat::Png => self.png = enabled,
            SaveFormat::Jpeg => self.jpeg = enabled,
            SaveFormat::Tiff => self.tiff = enabled,
        }
        if self.enabled_formats().is_empty() {
            self.tiff = true;
        }
    }

    pub fn enabled_formats(self) -> Vec<SaveFormat> {
        SaveFormat::OPTIONS
            .into_iter()
            .filter(|format| self.is_enabled(*format))
            .collect()
    }

    pub fn label(self) -> String {
        self.enabled_formats()
            .into_iter()
            .map(SaveFormat::label)
            .collect::<Vec<_>>()
            .join(" + ")
    }

    pub fn as_config_value(self) -> String {
        self.enabled_formats()
            .into_iter()
            .map(|format| match format {
                SaveFormat::Png => "png",
                SaveFormat::Jpeg => "jpeg",
                SaveFormat::Tiff => "tiff",
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        let mut formats = Self {
            png: false,
            jpeg: false,
            tiff: false,
        };
        for part in value.split(',') {
            match part.trim().to_ascii_lowercase().as_str() {
                "png" => formats.png = true,
                "jpg" | "jpeg" => formats.jpeg = true,
                "tif" | "tiff" => formats.tiff = true,
                "" => {}
                _ => return None,
            }
        }
        if formats.enabled_formats().is_empty() {
            None
        } else {
            Some(formats)
        }
    }
}

/// Non-destructive edit controls. Mirrored in [`crate::ui::inspector`] via a
/// direct `&mut` reference; the inspector mutates this struct in place and
/// the app compares before/after to decide whether to push an undo entry.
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

#[derive(Debug, Clone)]
pub struct RenderSummary {
    pub timings: ConversionStageTimings,
    pub neutral_negative: Option<NeutralNegativeSummary>,
}

/// A complete mirror of the backend's negative-conversion report. Every field
/// is captured for the Developer Diagnostics window; the window surfaces the
/// most useful subset and the rest stay available for deeper inspection.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct NeutralNegativeSummary {
    pub base_rgb: [f32; 3],
    pub method: FilmBaseEstimateMethod,
    pub confidence: f32,
    pub neutral_candidate_count: usize,
    pub midtone_gains: [f32; 3],
    pub base_ratio_rg: f32,
    pub base_ratio_bg: f32,
    pub base_luminance: f32,
    pub mask_strength: f32,
    pub image_mean_luma: Option<f32>,
    pub inv_roi_mean_luma: Option<f32>,
    pub exposure_scale: Option<f32>,
    pub upper_luma: Option<f32>,
    pub target_positive_mean_luma: Option<f32>,
    pub negative_mean_position: Option<f32>,
    pub estimated_lower_luma: Option<f32>,
    pub roi_low_guard: Option<f32>,
    pub final_lower_luma: Option<f32>,
    pub luma_range: Option<f32>,
    pub white_clip_percent: Option<f32>,
    pub black_clip_percent: Option<f32>,
    pub processing_mode: Option<String>,
    pub base_density_median: Option<[f32; 3]>,
    pub base_image_overlap_percent: Option<f32>,
    pub input_color_stage: Option<String>,
    pub density_input_is_physical_sensor_linear: Option<bool>,
    pub black_rgb_source: Option<String>,
    pub black_rgb: Option<[f32; 3]>,
    pub negative_or_zero_signal_rate: Option<f32>,
    pub base_rgb_raw_median: Option<[f32; 3]>,
    pub base_rgb_after_black_correction: Option<[f32; 3]>,
    pub base_spatial_std: Option<[f32; 3]>,
    pub base_saturation_percent: Option<f32>,
    pub base_saturation_percent_per_channel: Option<[f32; 3]>,
    pub unexposed_valid_pixel_count: Option<usize>,
    pub image_valid_pixel_count: Option<usize>,
    pub base_model_type: Option<String>,
    pub base_confidence: Option<f32>,
    pub transmittance_percentiles: Option<[f32; 4]>,
    pub transmittance_percentiles_per_channel: Option<[[f32; 4]; 3]>,
    pub density_percentiles: Option<[f32; 4]>,
    pub density_log10_percentiles_per_channel: Option<[[f32; 4]; 3]>,
    pub density_luma_log10_p5_p50_p95: Option<[f32; 3]>,
    pub t_greater_than_one_rate: Option<f32>,
    pub density_negative_rate: Option<f32>,
    pub density_black: Option<f32>,
    pub density_white: Option<f32>,
    pub density_range: Option<f32>,
    pub density_gains: Option<[f32; 3]>,
    pub chroma_density_gain: Option<f32>,
    pub neutral_gains: Option<[f32; 3]>,
    pub used_linear_rgb: Option<bool>,
    pub input_bit_depth: Option<u16>,
    pub internal_data_type: Option<String>,
    pub warnings: Vec<String>,
}

pub fn render_summary_from(
    _width: u32,
    _height: u32,
    timings: ConversionStageTimings,
    _metrics: Option<ConversionMetrics>,
    neutral_negative_report: Option<NeutralNegativeReport>,
) -> RenderSummary {
    RenderSummary {
        timings,
        neutral_negative: neutral_negative_report.map(|report| NeutralNegativeSummary {
            base_rgb: report.base_rgb,
            method: report.base_estimation_method,
            confidence: report.base_estimation_confidence,
            neutral_candidate_count: report.neutral_candidate_count,
            midtone_gains: report.midtone_gains,
            base_ratio_rg: report.base_ratio_rg,
            base_ratio_bg: report.base_ratio_bg,
            base_luminance: report.base_luminance,
            mask_strength: report.mask_strength,
            image_mean_luma: report.image_mean_luma,
            inv_roi_mean_luma: report.inv_roi_mean_luma,
            exposure_scale: report.exposure_scale,
            upper_luma: report.upper_luma,
            target_positive_mean_luma: report.target_positive_mean_luma,
            negative_mean_position: report.negative_mean_position,
            estimated_lower_luma: report.estimated_lower_luma,
            roi_low_guard: report.roi_low_guard,
            final_lower_luma: report.final_lower_luma,
            luma_range: report.luma_range,
            white_clip_percent: report.white_clip_percent,
            black_clip_percent: report.black_clip_percent,
            processing_mode: report.processing_mode,
            base_density_median: report.base_density_median,
            base_image_overlap_percent: report.base_image_overlap_percent,
            input_color_stage: report.input_color_stage,
            density_input_is_physical_sensor_linear: report.density_input_is_physical_sensor_linear,
            black_rgb_source: report.black_rgb_source,
            black_rgb: report.black_rgb,
            negative_or_zero_signal_rate: report.negative_or_zero_signal_rate,
            base_rgb_raw_median: report.base_rgb_raw_median,
            base_rgb_after_black_correction: report.base_rgb_after_black_correction,
            base_spatial_std: report.base_spatial_std,
            base_saturation_percent: report.base_saturation_percent,
            base_saturation_percent_per_channel: report.base_saturation_percent_per_channel,
            unexposed_valid_pixel_count: report.unexposed_valid_pixel_count,
            image_valid_pixel_count: report.image_valid_pixel_count,
            base_model_type: report.base_model_type,
            base_confidence: report.base_confidence,
            transmittance_percentiles: report.transmittance_percentiles,
            transmittance_percentiles_per_channel: report.transmittance_percentiles_per_channel,
            density_percentiles: report.density_percentiles,
            density_log10_percentiles_per_channel: report.density_log10_percentiles_per_channel,
            density_luma_log10_p5_p50_p95: report.density_luma_log10_p5_p50_p95,
            t_greater_than_one_rate: report.t_greater_than_one_rate,
            density_negative_rate: report.density_negative_rate,
            density_black: report.density_black,
            density_white: report.density_white,
            density_range: report.density_range,
            density_gains: report.density_gains,
            chroma_density_gain: report.chroma_density_gain,
            neutral_gains: report.neutral_gains,
            used_linear_rgb: report.used_linear_rgb,
            input_bit_depth: report.input_bit_depth,
            internal_data_type: report.internal_data_type,
            warnings: report.warnings,
        }),
    }
}

#[derive(Debug, Clone)]
pub enum RenderBusyKind {
    SourcePreview,
    MainPreview,
    ProcessedPreview,
    AutoCropAnalysis,
    WhiteBalanceSample,
}

#[derive(Debug, Clone)]
pub struct RenderBusyState {
    pub request_id: u64,
    pub label: String,
    pub kind: RenderBusyKind,
    pub preview_job_id: Option<PreviewJobId>,
    pub preview_cache_key: Option<PreviewCacheKey>,
}

#[derive(Debug, Clone)]
pub struct ExportBusyState {
    pub request_id: u64,
    pub label: String,
    pub progress: Option<(usize, usize, String)>,
    pub watch_job: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ToastMessage {
    pub text: String,
    pub tone: ToastTone,
    pub created_at: Instant,
    pub ttl: Duration,
}

#[derive(Debug)]
pub enum ExportRequest {
    ExportBatch {
        request_id: u64,
        files: Vec<PathBuf>,
        output_dir: PathBuf,
        config: ConversionConfig,
        flip_horizontal: bool,
        crop_rect: Option<[f32; 4]>,
        clone_operations: Vec<CloneOperation>,
        heal_operations: Vec<HealOperation>,
        format: SaveFormat,
        export_display_gamma: bool,
        export_resolution: ExportResolution,
        name_style: BatchNameStyle,
    },
}

pub fn export_request_id(request: &ExportRequest) -> u64 {
    match request {
        ExportRequest::ExportBatch { request_id, .. } => *request_id,
    }
}

#[derive(Debug)]
pub struct QueuedExportJob {
    pub request: ExportRequest,
    pub label: String,
    pub progress: Option<(usize, usize, String)>,
    pub watch_job: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropEditKind {
    Auto,
    Manual,
    ImageRegion,
    BaseRegion,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropEditState {
    pub crop_rect: [f32; 4],
    pub kind: CropEditKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UndoSnapshot {
    // Undo snapshots restore editing/session state only. They intentionally do
    // not store TextureHandle, ImageBuffer, or processed preview cache entries;
    // visual surfaces are regenerated from restored state and backend results.
    pub input_path: Option<PathBuf>,
    pub loaded_files: Vec<PathBuf>,
    pub current_index: usize,
    pub source_root: Option<PathBuf>,
    pub current_watch_job: Option<PathBuf>,
    pub watch_folder: Option<PathBuf>,
    pub watch_enabled: bool,
    pub controls: EditingControls,
    pub per_image_controls: HashMap<PathBuf, EditingControls>,
    pub per_image_clone_operations: HashMap<ImageId, Vec<CloneOperation>>,
    pub per_image_heal_operations: HashMap<ImageId, Vec<HealOperation>>,
    pub per_image_edit_revisions: HashMap<ImageId, EditRevision>,
    pub retouch_tool: RetouchTool,
    pub shared_crop_rect: Option<[f32; 4]>,
    pub image_region_rect: Option<[f32; 4]>,
    pub unexposed_region_rect: Option<[f32; 4]>,
    pub film_base_rgb_sample: Option<[f32; 3]>,
    pub thumbnail_scroll_x: f32,
    pub preview_zoom_steps: f32,
    pub preview_zoom_target_steps: f32,
    pub preview_pan: [f32; 2],
    pub preview_pan_target: [f32; 2],
    pub auto_refresh: bool,
    pub export_display_gamma: bool,
    pub export_resolution: ExportResolution,
    pub save_formats: OutputFormats,
    pub proxy_resolution: ProxyResolution,
    pub output_dir: Option<PathBuf>,
    pub wb_picker_active: bool,
    pub film_base_picker_active: bool,
    pub inversion_enabled: bool,
    pub region_inversion_enabled: bool,
    pub processed_batch_active: bool,
    pub ui_language: crate::ui::theme::UiLanguage,
    pub ui_theme: crate::ui::theme::UiTheme,
}

pub fn option_if_nonzero(value: f32) -> Option<f32> {
    if value == 0.0 {
        None
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_resolution_auto_prefers_quality_when_workload_is_small() {
        assert_eq!(auto_proxy_dim_for(12, 12), 1440);
        assert_eq!(auto_proxy_dim_for(8, 40), 1080);
        assert_eq!(auto_proxy_dim_for(6, 100), 720);
    }

    #[test]
    fn proxy_resolution_auto_steps_down_for_large_batches() {
        assert_eq!(auto_proxy_dim_for(12, 200), 540);
        assert_eq!(auto_proxy_dim_for(4, 12), 540);
    }

    #[test]
    fn proxy_resolution_config_round_trip() {
        for option in ProxyResolution::OPTIONS {
            assert_eq!(
                ProxyResolution::from_config_value(option.as_config_value()),
                Some(option)
            );
        }
    }

    #[test]
    fn proxy_resolution_original_raw_disables_spatial_proxy_limit() {
        assert_eq!(
            ProxyResolution::from_config_value("no_proxy"),
            Some(ProxyResolution::OriginalRaw)
        );
        assert_eq!(ProxyResolution::OriginalRaw.max_dim(200), u32::MAX);
    }

    #[test]
    fn edit_revision_increments_monotonically() {
        let revision = EditRevision::default();

        assert_eq!(revision.get(), 1);
        assert_eq!(revision.next().get(), 2);
        assert_eq!(EditRevision::new(u64::MAX).next().get(), u64::MAX);
    }

    #[test]
    fn preview_cache_key_uses_image_id_revision_and_size() {
        let image = ImageId::new(1);
        let same_path_reimported = ImageId::new(2);
        let revision = EditRevision::new(4);
        let fit_size = PreviewSize::Fit {
            max_proxy_dim: 720,
            max_preview_dim: 720,
        };
        let key = PreviewCacheKey {
            image_id: image,
            edit_revision: revision,
            preview_size: fit_size,
        };

        assert_ne!(
            key,
            PreviewCacheKey {
                image_id: same_path_reimported,
                ..key
            }
        );
        assert_ne!(
            key,
            PreviewCacheKey {
                edit_revision: revision.next(),
                ..key
            }
        );
        assert_ne!(
            key,
            PreviewCacheKey {
                preview_size: PreviewSize::Thumbnail { max_edge: 180 },
                ..key
            }
        );
        assert_ne!(
            key,
            PreviewCacheKey {
                preview_size: PreviewSize::Full,
                ..key
            }
        );
    }

    #[test]
    fn preview_job_id_is_stable_value_type() {
        let job = PreviewJobId::new(42);

        assert_eq!(job.get(), 42);
        assert_eq!(job, PreviewJobId::new(42));
        assert_ne!(job, PreviewJobId::new(43));
    }

    #[test]
    fn output_formats_keep_at_least_one_format_enabled() {
        let mut formats = OutputFormats {
            png: false,
            jpeg: false,
            tiff: true,
        };

        formats.set_enabled(SaveFormat::Tiff, false);

        assert!(formats.tiff);
        assert_eq!(formats.enabled_formats(), vec![SaveFormat::Tiff]);
    }

    #[test]
    fn output_formats_config_round_trip() {
        let formats = OutputFormats {
            png: true,
            jpeg: true,
            tiff: false,
        };

        assert_eq!(
            OutputFormats::from_config_value(&formats.as_config_value()),
            Some(formats)
        );
    }

    #[test]
    fn startup_blocks_ui_until_ready() {
        assert!(!AppLifecycleState::StartupPreparing.allows(UiActionKind::Open));
        assert!(!AppLifecycleState::StartupPreparing.allows(UiActionKind::Process));
        assert!(!AppLifecycleState::StartupPreparing.allows(UiActionKind::Export));
        assert!(AppLifecycleState::ReadyNoSession.allows(UiActionKind::Open));
    }

    #[test]
    fn source_busy_states_keep_navigation_responsive_without_allowing_edits_or_exports() {
        for state in [
            AppLifecycleState::ImportingSources,
            AppLifecycleState::BuildingAllSourceProxies,
        ] {
            assert!(state.allows(UiActionKind::Cancel));
            assert!(state.allows(UiActionKind::Shutdown));
            assert!(state.allows(UiActionKind::Navigate));
            assert!(!state.allows(UiActionKind::Open));
            assert!(!state.allows(UiActionKind::EditCurrent));
            assert!(!state.allows(UiActionKind::Export));
        }
        assert!(AppLifecycleState::EditingCurrentImage.allows(UiActionKind::EditCurrent));
    }

    #[test]
    fn loaded_set_processing_keeps_navigation_responsive_without_allowing_mutation() {
        for state in [
            AppLifecycleState::ProcessingLoadedSet,
            AppLifecycleState::ApplyingCurrentEditToAll,
        ] {
            assert!(state.allows(UiActionKind::Cancel));
            assert!(state.allows(UiActionKind::Shutdown));
            assert!(state.allows(UiActionKind::Navigate));
            assert!(!state.allows(UiActionKind::Open));
            assert!(!state.allows(UiActionKind::EditCurrent));
            assert!(!state.allows(UiActionKind::ApplyAll));
            assert!(!state.allows(UiActionKind::Export));
        }
    }

    #[test]
    fn exporting_blocks_everything_except_export_cancel_and_shutdown() {
        assert!(AppLifecycleState::Exporting.allows(UiActionKind::CancelExport));
        assert!(AppLifecycleState::Exporting.allows(UiActionKind::Shutdown));
        assert!(!AppLifecycleState::Exporting.allows(UiActionKind::Open));
        assert!(!AppLifecycleState::Exporting.allows(UiActionKind::Process));
        assert!(!AppLifecycleState::Exporting.allows(UiActionKind::EditCurrent));
    }
}
