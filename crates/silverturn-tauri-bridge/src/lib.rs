use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use silverturn_app::{
    render_export_image, render_preview_image, render_source_preview_image, write_export_result,
    write_preview_png, ExportImageFormat, ImageId, ImageRecord, ImageStore,
};
use silverturn_core::gpu::{last_gpu_trace_snapshot, GpuTraceRecord};
use silverturn_core::render::{
    identity_color_mix_matrix, CloneOperation, EditRecipe, ExportColorMetadata, ExportResolution,
    ExportSpec, HealOperation, OperationId, PreviewSpec, RollProfile,
};
use silverturn_core::{RenderPreset, WhiteBalanceDensityPolicy};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImageRecordDto {
    pub id: u64,
    pub path: String,
    pub file_name: String,
    pub display_name: String,
    pub original_index: usize,
    pub source_revision: String,
    pub missing: bool,
}

impl ImageRecordDto {
    pub fn from_record(record: &ImageRecord) -> Self {
        let file_name = record
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let display_name = if file_name.is_empty() {
            record.path.display().to_string()
        } else {
            file_name.clone()
        };

        Self {
            id: record.id.as_u64(),
            path: record.path.display().to_string(),
            file_name,
            display_name,
            original_index: record.session_index,
            source_revision: record.source_revision.to_string(),
            missing: !record.path.exists(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum PreviewSizeDto {
    Thumbnail,
    Fit,
    Full,
}

impl PreviewSizeDto {
    pub fn as_event_value(self) -> &'static str {
        match self {
            Self::Thumbnail => "thumbnail",
            Self::Fit => "fit",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum PreviewProxyResolutionDto {
    Auto,
    P540,
    P720,
    P1080,
    P1440,
    OriginalRaw,
}

impl Default for PreviewProxyResolutionDto {
    fn default() -> Self {
        Self::Auto
    }
}

impl PreviewProxyResolutionDto {
    pub fn as_event_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::P540 => "p540",
            Self::P720 => "p720",
            Self::P1080 => "p1080",
            Self::P1440 => "p1440",
            Self::OriginalRaw => "originalRaw",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRequestDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub preview_size: PreviewSizeDto,
    #[serde(default)]
    pub proxy_resolution: PreviewProxyResolutionDto,
    pub preview_job_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_hit: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewReadyEventDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub preview_size: PreviewSizeDto,
    #[serde(default)]
    pub proxy_resolution: PreviewProxyResolutionDto,
    pub preview_job_id: u64,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFailedEventDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub preview_size: PreviewSizeDto,
    #[serde(default)]
    pub proxy_resolution: PreviewProxyResolutionDto,
    pub preview_job_id: u64,
    pub error: AppErrorDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GpuStatusDto {
    pub function_name: String,
    pub shader_name: String,
    pub requested_backend: String,
    pub actual_backend: String,
    pub processing_backend: String,
    pub export_backend: String,
    pub display_backend: String,
    pub selected_adapter_name: Option<String>,
    pub actual_adapter_name: Option<String>,
    pub selected_cuda_name: Option<String>,
    pub actual_cuda_name: Option<String>,
    pub gpu_timestamp_ms: Option<f64>,
    pub real_cuda_gpu_ms: Option<f64>,
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    pub kernel_count: u32,
    pub fallback_entered: bool,
    pub fallback_reason: Option<String>,
}

impl GpuStatusDto {
    fn from_trace(trace: GpuTraceRecord) -> Self {
        let actual_backend = if trace.fallback_entered {
            "cpu".to_string()
        } else if trace.actual_cuda_adapter.is_some() {
            "cuda".to_string()
        } else if trace.actual_adapter.is_some() {
            "d3d12".to_string()
        } else if !trace.requested_backend.is_empty() {
            trace.requested_backend.clone()
        } else {
            "unknown".to_string()
        };
        Self {
            function_name: trace.function_name,
            shader_name: trace.shader_name,
            requested_backend: trace.requested_backend,
            actual_backend,
            processing_backend: trace.processing_backend,
            export_backend: trace.export_backend,
            display_backend: trace.display_backend,
            selected_adapter_name: trace.selected_adapter.map(|adapter| adapter.name),
            actual_adapter_name: trace.actual_adapter.map(|adapter| adapter.name),
            selected_cuda_name: trace.selected_cuda_adapter.map(|adapter| adapter.name),
            actual_cuda_name: trace.actual_cuda_adapter.map(|adapter| adapter.name),
            gpu_timestamp_ms: trace.gpu_timestamp_ms,
            real_cuda_gpu_ms: trace.real_cuda_gpu_ms,
            upload_bytes: trace.upload_bytes,
            readback_bytes: trace.readback_bytes,
            kernel_count: trace.kernel_count,
            fallback_entered: trace.fallback_entered,
            fallback_reason: trace.fallback_reason,
        }
    }
}

pub fn current_gpu_status() -> Option<GpuStatusDto> {
    last_gpu_trace_snapshot().map(GpuStatusDto::from_trace)
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailRequestDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub thumbnail_job_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailReadyEventDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub thumbnail_job_id: u64,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailFailedEventDto {
    pub image_id: u64,
    pub edit_revision: u64,
    pub thumbnail_job_id: u64,
    pub error: AppErrorDto,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImagePointDto {
    pub x: f32,
    pub y: f32,
}

impl ImagePointDto {
    pub fn normalized(self) -> Self {
        Self {
            x: self.x.clamp(0.0, 1.0),
            y: self.y.clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImageRectDto {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ImageRectDto {
    pub fn normalized(self) -> Self {
        let x = if self.x.is_finite() { self.x } else { 0.0 }.clamp(0.0, 1.0);
        let y = if self.y.is_finite() { self.y } else { 0.0 }.clamp(0.0, 1.0);
        let max_width = (1.0 - x).max(0.01);
        let max_height = (1.0 - y).max(0.01);
        Self {
            x,
            y,
            width: if self.width.is_finite() {
                self.width
            } else {
                1.0
            }
            .clamp(0.01, max_width),
            height: if self.height.is_finite() {
                self.height
            } else {
                1.0
            }
            .clamp(0.01, max_height),
        }
    }

    fn as_array(self) -> [f32; 4] {
        let normalized = self.normalized();
        [
            normalized.x,
            normalized.y,
            normalized.width,
            normalized.height,
        ]
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RetouchToolDto {
    Clone,
    Heal,
}

impl Default for RetouchToolDto {
    fn default() -> Self {
        Self::Clone
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RetouchOperationKindDto {
    Clone,
    Heal,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RenderPresetDto {
    Neutral,
    LinearFlat,
    LinearDeep,
    LabSoft,
    Standard,
    LabHard,
    CinematicFlat,
    CinematicRich,
    Punchy,
}

impl Default for RenderPresetDto {
    fn default() -> Self {
        Self::Standard
    }
}

impl From<RenderPresetDto> for RenderPreset {
    fn from(value: RenderPresetDto) -> Self {
        match value {
            RenderPresetDto::Neutral => RenderPreset::Neutral,
            RenderPresetDto::LinearFlat => RenderPreset::LinearFlat,
            RenderPresetDto::LinearDeep => RenderPreset::LinearDeep,
            RenderPresetDto::LabSoft => RenderPreset::LabSoft,
            RenderPresetDto::Standard => RenderPreset::Standard,
            RenderPresetDto::LabHard => RenderPreset::LabHard,
            RenderPresetDto::CinematicFlat => RenderPreset::CinematicFlat,
            RenderPresetDto::CinematicRich => RenderPreset::CinematicRich,
            RenderPresetDto::Punchy => RenderPreset::Punchy,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum WbDensityPolicyDto {
    NeutralDensity,
    AddDensity,
    SubtractDensity,
}

impl Default for WbDensityPolicyDto {
    fn default() -> Self {
        Self::NeutralDensity
    }
}

impl From<WbDensityPolicyDto> for WhiteBalanceDensityPolicy {
    fn from(value: WbDensityPolicyDto) -> Self {
        match value {
            WbDensityPolicyDto::NeutralDensity => WhiteBalanceDensityPolicy::NeutralDensity,
            WbDensityPolicyDto::AddDensity => WhiteBalanceDensityPolicy::AddDensity,
            WbDensityPolicyDto::SubtractDensity => WhiteBalanceDensityPolicy::SubtractDensity,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AddCloneOperationDto {
    pub source: ImagePointDto,
    pub target: ImagePointDto,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetouchOperationDto {
    pub id: u64,
    pub image_id: u64,
    pub kind: RetouchOperationKindDto,
    pub source: ImagePointDto,
    pub target: ImagePointDto,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetouchMutationResultDto {
    pub edit_revision: u64,
    pub operation: Option<RetouchOperationDto>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EditRevisionUpdateDto {
    pub image_id: u64,
    pub edit_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResizeDto {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ExportResolutionModeDto {
    Low,
    Medium,
    High,
    Original,
    Custom,
}

impl Default for ExportResolutionModeDto {
    fn default() -> Self {
        Self::Original
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequestDto {
    pub image_ids: Vec<u64>,
    pub output_dir: String,
    pub format: String,
    pub quality: Option<u8>,
    #[serde(default)]
    pub resolution_mode: ExportResolutionModeDto,
    pub resize: Option<ResizeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportJobDto {
    pub job_id: u64,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ExportJobStatusDto {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportJobStateDto {
    pub job_id: u64,
    pub status: ExportJobStatusDto,
    pub completed: usize,
    pub total: usize,
    pub output_dir: String,
    pub format: String,
    #[serde(default)]
    pub resolution_mode: ExportResolutionModeDto,
    pub resize: Option<ResizeDto>,
    pub source_replay: bool,
    pub current_image_id: Option<u64>,
    pub message: Option<String>,
    pub error: Option<AppErrorDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgressEventDto {
    pub job_id: u64,
    pub completed: usize,
    pub total: usize,
    pub current_image_id: Option<u64>,
    pub message: Option<String>,
    pub retouch_operation_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportCompletedEventDto {
    pub job_id: u64,
    pub completed: usize,
    pub total: usize,
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportFailedEventDto {
    pub job_id: u64,
    pub error: AppErrorDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportCancelledEventDto {
    pub job_id: u64,
    pub completed: usize,
    pub total: usize,
}

pub const PROJECT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectExportSettingsDto {
    pub scope: String,
    pub output_dir: String,
    pub format: String,
    pub quality: Option<u8>,
    #[serde(default)]
    pub resolution_mode: ExportResolutionModeDto,
    pub resize: Option<ResizeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectImageRecordV1 {
    pub project_image_id: String,
    pub path: String,
    pub original_index: usize,
    pub source_revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEditRecipeV1 {
    pub project_image_id: String,
    pub exposure: f32,
    #[serde(default)]
    pub negative_inversion: bool,
    #[serde(default)]
    pub image_region: Option<ImageRectDto>,
    #[serde(default)]
    pub base_region: Option<ImageRectDto>,
    #[serde(default = "identity_color_mix_matrix")]
    pub color_mix_matrix: [[f32; 3]; 3],
    #[serde(default)]
    pub render_preset: RenderPresetDto,
    #[serde(default)]
    pub wb_density_policy: WbDensityPolicyDto,
    pub clone_source: Option<ImagePointDto>,
    pub retouch_operations: Vec<RetouchOperationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFileV1 {
    pub schema_version: u32,
    pub created_at: String,
    pub updated_at: String,
    pub images: Vec<ProjectImageRecordV1>,
    pub recipes: Vec<ProjectEditRecipeV1>,
    pub export_settings: Option<ProjectExportSettingsDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEditRecipeDto {
    pub image_id: u64,
    pub exposure: f32,
    pub negative_inversion: bool,
    pub image_region: Option<ImageRectDto>,
    pub base_region: Option<ImageRectDto>,
    pub color_mix_matrix: [[f32; 3]; 3],
    pub render_preset: RenderPresetDto,
    pub wb_density_policy: WbDensityPolicyDto,
    pub clone_source: Option<ImagePointDto>,
    pub retouch_operations: Vec<RetouchOperationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLoadResultDto {
    pub schema_version: u32,
    pub images: Vec<ImageRecordDto>,
    pub recipes: Vec<ProjectEditRecipeDto>,
    pub missing_image_ids: Vec<u64>,
    pub export_settings: Option<ProjectExportSettingsDto>,
    pub project_path: Option<String>,
    pub is_dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSaveResultDto {
    pub schema_version: u32,
    pub image_count: usize,
    pub recipe_count: usize,
    pub project_path: String,
    pub is_dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppErrorDto {
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

impl AppErrorDto {
    pub fn invalid_image_id(image_id: u64) -> Self {
        Self {
            code: "invalidImageId".to_string(),
            message: format!("Image id {image_id} is not loaded."),
            detail: None,
        }
    }

    pub fn invalid_path(path: impl AsRef<Path>) -> Self {
        Self {
            code: "invalidPath".to_string(),
            message: "Image path is not valid UTF-8 or cannot be used.".to_string(),
            detail: Some(path.as_ref().display().to_string()),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "internal".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn invalid_operation(operation_id: u64) -> Self {
        Self {
            code: "invalidOperation".to_string(),
            message: format!("Retouch operation id {operation_id} is not loaded."),
            detail: None,
        }
    }

    pub fn history_unavailable(message: impl Into<String>) -> Self {
        Self {
            code: "historyUnavailable".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn invalid_export_request(message: impl Into<String>) -> Self {
        Self {
            code: "invalidExportRequest".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn invalid_export_job(job_id: u64) -> Self {
        Self {
            code: "invalidExportJob".to_string(),
            message: format!("Export job id {job_id} is not loaded."),
            detail: None,
        }
    }

    pub fn export_failed(message: impl Into<String>) -> Self {
        Self {
            code: "exportFailed".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn preview_failed(message: impl Into<String>) -> Self {
        Self {
            code: "previewFailed".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn project_load_failed(message: impl Into<String>) -> Self {
        Self {
            code: "projectLoadFailed".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn project_save_failed(message: impl Into<String>) -> Self {
        Self {
            code: "projectSaveFailed".to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn unsupported_project_version(version: u32) -> Self {
        Self {
            code: "unsupportedProjectVersion".to_string(),
            message: format!("Unsupported project schema version {version}."),
            detail: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PreparedExportTask {
    pub image_id: u64,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub format: ExportImageFormat,
    pub export_spec: ExportSpec,
    pub roll_profile: RollProfile,
    pub recipe: EditRecipe,
}
impl PreparedExportTask {
    pub fn display_name(&self) -> String {
        self.input_path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| self.input_path.display().to_string())
    }
}

#[derive(Debug, Clone)]
pub struct PreparedPreviewTask {
    pub image_id: u64,
    pub edit_revision: u64,
    pub preview_size: PreviewSizeDto,
    pub proxy_resolution: PreviewProxyResolutionDto,
    pub preview_job_id: u64,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub preview_spec: PreviewSpec,
    pub roll_profile: RollProfile,
    pub recipe: EditRecipe,
    pub source_only: bool,
}

#[derive(Debug, Clone)]
pub struct PreparedThumbnailTask {
    pub image_id: u64,
    pub edit_revision: u64,
    pub thumbnail_job_id: u64,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub preview_spec: PreviewSpec,
    pub roll_profile: RollProfile,
    pub recipe: EditRecipe,
    pub source_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPreviewFile {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub cache_hit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EditHistoryStateDto {
    pub recipes: Vec<ProjectEditRecipeDto>,
    pub is_dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Clone)]
struct EditHistorySnapshot {
    edit_revisions: HashMap<ImageId, u64>,
    exposure_values: HashMap<ImageId, f32>,
    negative_inversion_enabled: HashMap<ImageId, bool>,
    image_regions: HashMap<ImageId, ImageRectDto>,
    base_regions: HashMap<ImageId, ImageRectDto>,
    color_mix_matrices: HashMap<ImageId, [[f32; 3]; 3]>,
    render_presets: HashMap<ImageId, RenderPresetDto>,
    wb_density_policies: HashMap<ImageId, WbDensityPolicyDto>,
    retouch_tool: RetouchToolDto,
    clone_sources: HashMap<ImageId, ImagePointDto>,
    retouch_operations: HashMap<ImageId, Vec<RetouchOperationDto>>,
    selected_retouch_operations: HashMap<ImageId, u64>,
    next_retouch_operation_id: u64,
    project_dirty: bool,
}

const EDIT_HISTORY_LIMIT: usize = 64;

#[derive(Debug, Default)]
pub struct TauriBridgeState {
    image_store: ImageStore,
    edit_revisions: HashMap<ImageId, u64>,
    exposure_values: HashMap<ImageId, f32>,
    negative_inversion_enabled: HashMap<ImageId, bool>,
    image_regions: HashMap<ImageId, ImageRectDto>,
    base_regions: HashMap<ImageId, ImageRectDto>,
    color_mix_matrices: HashMap<ImageId, [[f32; 3]; 3]>,
    render_presets: HashMap<ImageId, RenderPresetDto>,
    wb_density_policies: HashMap<ImageId, WbDensityPolicyDto>,
    retouch_tool: RetouchToolDto,
    clone_sources: HashMap<ImageId, ImagePointDto>,
    retouch_operations: HashMap<ImageId, Vec<RetouchOperationDto>>,
    selected_retouch_operations: HashMap<ImageId, u64>,
    next_retouch_operation_id: u64,
    export_jobs: HashMap<u64, ExportJobStateDto>,
    next_export_job_id: u64,
    next_preview_job_id: u64,
    next_thumbnail_job_id: u64,
    project_dirty: bool,
    last_saved_project_path: Option<String>,
    undo_stack: Vec<EditHistorySnapshot>,
    redo_stack: Vec<EditHistorySnapshot>,
}

impl TauriBridgeState {
    pub fn new() -> Self {
        Self {
            image_store: ImageStore::new(),
            edit_revisions: HashMap::new(),
            exposure_values: HashMap::new(),
            negative_inversion_enabled: HashMap::new(),
            image_regions: HashMap::new(),
            base_regions: HashMap::new(),
            color_mix_matrices: HashMap::new(),
            render_presets: HashMap::new(),
            wb_density_policies: HashMap::new(),
            retouch_tool: RetouchToolDto::Clone,
            clone_sources: HashMap::new(),
            retouch_operations: HashMap::new(),
            selected_retouch_operations: HashMap::new(),
            next_retouch_operation_id: 1,
            export_jobs: HashMap::new(),
            next_export_job_id: 1,
            next_preview_job_id: 1,
            next_thumbnail_job_id: 1,
            project_dirty: false,
            last_saved_project_path: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    fn edit_history_snapshot(&self) -> EditHistorySnapshot {
        EditHistorySnapshot {
            edit_revisions: self.edit_revisions.clone(),
            exposure_values: self.exposure_values.clone(),
            negative_inversion_enabled: self.negative_inversion_enabled.clone(),
            image_regions: self.image_regions.clone(),
            base_regions: self.base_regions.clone(),
            color_mix_matrices: self.color_mix_matrices.clone(),
            render_presets: self.render_presets.clone(),
            wb_density_policies: self.wb_density_policies.clone(),
            retouch_tool: self.retouch_tool,
            clone_sources: self.clone_sources.clone(),
            retouch_operations: self.retouch_operations.clone(),
            selected_retouch_operations: self.selected_retouch_operations.clone(),
            next_retouch_operation_id: self.next_retouch_operation_id,
            project_dirty: self.project_dirty,
        }
    }

    fn push_undo_snapshot(&mut self) {
        self.undo_stack.push(self.edit_history_snapshot());
        if self.undo_stack.len() > EDIT_HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn restore_edit_history_snapshot(&mut self, snapshot: EditHistorySnapshot) {
        self.edit_revisions = snapshot.edit_revisions;
        self.exposure_values = snapshot.exposure_values;
        self.negative_inversion_enabled = snapshot.negative_inversion_enabled;
        self.image_regions = snapshot.image_regions;
        self.base_regions = snapshot.base_regions;
        self.color_mix_matrices = snapshot.color_mix_matrices;
        self.render_presets = snapshot.render_presets;
        self.wb_density_policies = snapshot.wb_density_policies;
        self.retouch_tool = snapshot.retouch_tool;
        self.clone_sources = snapshot.clone_sources;
        self.retouch_operations = snapshot.retouch_operations;
        self.selected_retouch_operations = snapshot.selected_retouch_operations;
        self.next_retouch_operation_id = snapshot.next_retouch_operation_id;
        self.project_dirty = snapshot.project_dirty;
        self.bump_all_edit_revisions();
    }

    fn bump_all_edit_revisions(&mut self) {
        for record in self.image_store.iter() {
            let revision = self.edit_revisions.entry(record.id).or_insert(1);
            *revision = revision.saturating_add(1);
        }
    }

    fn clear_edit_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn edit_history_state(&self) -> EditHistoryStateDto {
        EditHistoryStateDto {
            recipes: self.project_recipe_dtos(),
            is_dirty: self.project_dirty,
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
        }
    }

    pub fn undo_edit_state(&mut self) -> Result<EditHistoryStateDto, AppErrorDto> {
        let snapshot = self.undo_stack.pop().ok_or_else(|| {
            AppErrorDto::history_unavailable("There is no editing state to undo.")
        })?;
        let current = self.edit_history_snapshot();
        self.redo_stack.push(current);
        self.restore_edit_history_snapshot(snapshot);
        Ok(self.edit_history_state())
    }

    pub fn redo_edit_state(&mut self) -> Result<EditHistoryStateDto, AppErrorDto> {
        let snapshot = self.redo_stack.pop().ok_or_else(|| {
            AppErrorDto::history_unavailable("There is no editing state to redo.")
        })?;
        let current = self.edit_history_snapshot();
        self.undo_stack.push(current);
        self.restore_edit_history_snapshot(snapshot);
        Ok(self.edit_history_state())
    }

    pub fn replace_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.clear_edit_history();
        self.image_store.replace_paths(paths);
        let loaded: Vec<ImageId> = self.image_store.iter().map(|record| record.id).collect();
        self.edit_revisions
            .retain(|image_id, _| loaded.contains(image_id));
        self.exposure_values
            .retain(|image_id, _| loaded.contains(image_id));
        self.negative_inversion_enabled
            .retain(|image_id, _| loaded.contains(image_id));
        self.image_regions
            .retain(|image_id, _| loaded.contains(image_id));
        self.base_regions
            .retain(|image_id, _| loaded.contains(image_id));
        self.color_mix_matrices
            .retain(|image_id, _| loaded.contains(image_id));
        self.clone_sources
            .retain(|image_id, _| loaded.contains(image_id));
        self.retouch_operations
            .retain(|image_id, _| loaded.contains(image_id));
        self.selected_retouch_operations
            .retain(|image_id, _| loaded.contains(image_id));
        for image_id in loaded {
            self.edit_revisions.entry(image_id).or_insert(1);
            self.exposure_values.entry(image_id).or_insert(0.0);
            self.negative_inversion_enabled
                .entry(image_id)
                .or_insert(false);
            self.color_mix_matrices
                .entry(image_id)
                .or_insert_with(identity_color_mix_matrix);
        }
        self.project_dirty = true;
    }

    pub fn list_images(&self) -> Vec<ImageRecordDto> {
        self.image_store
            .iter()
            .map(ImageRecordDto::from_record)
            .collect()
    }

    pub fn select_image(&mut self, image_id: u64) -> Result<(), AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.select_id(image_id).is_some() {
            Ok(())
        } else {
            Err(AppErrorDto::invalid_image_id(image_id.as_u64()))
        }
    }

    pub fn request_preview(
        &mut self,
        image_id: u64,
        preview_size: PreviewSizeDto,
    ) -> Result<PreviewRequestDto, AppErrorDto> {
        self.request_preview_with_proxy_resolution(
            image_id,
            preview_size,
            PreviewProxyResolutionDto::Auto,
        )
    }

    pub fn request_preview_with_proxy_resolution(
        &mut self,
        image_id: u64,
        preview_size: PreviewSizeDto,
        proxy_resolution: PreviewProxyResolutionDto,
    ) -> Result<PreviewRequestDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        let edit_revision = *self.edit_revisions.entry(image_id).or_insert(1);
        let preview_job_id = self.next_preview_job_id;
        self.next_preview_job_id = self.next_preview_job_id.saturating_add(1);
        Ok(PreviewRequestDto {
            image_id: image_id.as_u64(),
            edit_revision,
            preview_size,
            proxy_resolution,
            preview_job_id,
            cached_url: None,
            cached_width: None,
            cached_height: None,
            cache_hit: None,
        })
    }

    pub fn preview_ready_event(
        &self,
        request: &PreviewRequestDto,
        url: impl Into<String>,
    ) -> PreviewReadyEventDto {
        self.preview_ready_event_with_dimensions(request, url, None, None)
    }

    pub fn preview_ready_event_with_dimensions(
        &self,
        request: &PreviewRequestDto,
        url: impl Into<String>,
        width: Option<u32>,
        height: Option<u32>,
    ) -> PreviewReadyEventDto {
        PreviewReadyEventDto {
            image_id: request.image_id,
            edit_revision: request.edit_revision,
            preview_size: request.preview_size,
            proxy_resolution: request.proxy_resolution,
            preview_job_id: request.preview_job_id,
            url: url.into(),
            width,
            height,
        }
    }

    pub fn prepare_preview_task(
        &self,
        request: &PreviewRequestDto,
        cache_root: &Path,
    ) -> Result<PreparedPreviewTask, AppErrorDto> {
        let id = ImageId::new(request.image_id);
        let record = self
            .image_store
            .get(id)
            .ok_or_else(|| AppErrorDto::invalid_image_id(request.image_id))?;
        if !record.path.exists() {
            return Err(AppErrorDto::invalid_export_request(format!(
                "Source image is missing: {}",
                record.path.display()
            )));
        }
        let source_only = self.uses_source_preview_path(id);
        Ok(PreparedPreviewTask {
            image_id: request.image_id,
            edit_revision: request.edit_revision,
            preview_size: request.preview_size,
            proxy_resolution: request.proxy_resolution,
            preview_job_id: request.preview_job_id,
            input_path: record.path.clone(),
            output_path: preview_cache_path(
                cache_root,
                "preview",
                request.image_id,
                request.edit_revision,
                &preview_cache_label(request.preview_size, request.proxy_resolution),
            ),
            preview_spec: preview_spec_for_size(request.preview_size, request.proxy_resolution),
            roll_profile: self.roll_profile_for_image(id),
            recipe: self.edit_recipe_for_image(id),
            source_only,
        })
    }

    pub fn request_thumbnail(&mut self, image_id: u64) -> Result<ThumbnailRequestDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        let edit_revision = *self.edit_revisions.entry(image_id).or_insert(1);
        let thumbnail_job_id = self.next_thumbnail_job_id;
        self.next_thumbnail_job_id = self.next_thumbnail_job_id.saturating_add(1);
        Ok(ThumbnailRequestDto {
            image_id: image_id.as_u64(),
            edit_revision,
            thumbnail_job_id,
        })
    }

    pub fn request_thumbnails(
        &mut self,
        image_ids: impl IntoIterator<Item = u64>,
    ) -> Result<Vec<ThumbnailRequestDto>, AppErrorDto> {
        image_ids
            .into_iter()
            .map(|image_id| self.request_thumbnail(image_id))
            .collect()
    }

    pub fn thumbnail_ready_event(
        &self,
        request: &ThumbnailRequestDto,
        url: impl Into<String>,
    ) -> ThumbnailReadyEventDto {
        self.thumbnail_ready_event_with_dimensions(request, url, None, None)
    }

    pub fn thumbnail_ready_event_with_dimensions(
        &self,
        request: &ThumbnailRequestDto,
        url: impl Into<String>,
        width: Option<u32>,
        height: Option<u32>,
    ) -> ThumbnailReadyEventDto {
        ThumbnailReadyEventDto {
            image_id: request.image_id,
            edit_revision: request.edit_revision,
            thumbnail_job_id: request.thumbnail_job_id,
            url: url.into(),
            width,
            height,
        }
    }

    pub fn prepare_thumbnail_task(
        &self,
        request: &ThumbnailRequestDto,
        cache_root: &Path,
    ) -> Result<PreparedThumbnailTask, AppErrorDto> {
        let id = ImageId::new(request.image_id);
        let record = self
            .image_store
            .get(id)
            .ok_or_else(|| AppErrorDto::invalid_image_id(request.image_id))?;
        if !record.path.exists() {
            return Err(AppErrorDto::invalid_export_request(format!(
                "Source image is missing: {}",
                record.path.display()
            )));
        }
        let source_only = self.uses_source_preview_path(id);
        Ok(PreparedThumbnailTask {
            image_id: request.image_id,
            edit_revision: request.edit_revision,
            thumbnail_job_id: request.thumbnail_job_id,
            input_path: record.path.clone(),
            output_path: preview_cache_path(
                cache_root,
                "thumbnail",
                request.image_id,
                request.edit_revision,
                "thumb",
            ),
            preview_spec: preview_spec_for_size(
                PreviewSizeDto::Thumbnail,
                PreviewProxyResolutionDto::Auto,
            ),
            roll_profile: self.roll_profile_for_image(id),
            recipe: self.edit_recipe_for_image(id),
            source_only,
        })
    }

    pub fn bump_edit_revision(&mut self, image_id: u64) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        let revision = self.edit_revisions.entry(image_id).or_insert(1);
        *revision = revision.saturating_add(1);
        Ok(*revision)
    }

    pub fn set_exposure(&mut self, image_id: u64, exposure: f32) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        self.exposure_values
            .insert(image_id, exposure.clamp(-5.0, 5.0));
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }

    pub fn set_negative_inversion(
        &mut self,
        image_id: u64,
        enabled: bool,
    ) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        self.negative_inversion_enabled.insert(image_id, enabled);
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }
    pub fn set_negative_inversion_loaded_set(
        &mut self,
        enabled: bool,
    ) -> Vec<EditRevisionUpdateDto> {
        self.push_undo_snapshot();
        let image_ids: Vec<ImageId> = self.image_store.iter().map(|record| record.id).collect();
        let mut updates = Vec::with_capacity(image_ids.len());
        for image_id in image_ids {
            self.negative_inversion_enabled.insert(image_id, enabled);
            let revision = self.edit_revisions.entry(image_id).or_insert(1);
            *revision = revision.saturating_add(1);
            updates.push(EditRevisionUpdateDto {
                image_id: image_id.as_u64(),
                edit_revision: *revision,
            });
        }
        self.project_dirty = true;
        updates
    }

    pub fn negative_inversion(&self, image_id: u64) -> Result<bool, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(*self
            .negative_inversion_enabled
            .get(&image_id)
            .unwrap_or(&false))
    }

    pub fn set_inversion_regions(
        &mut self,
        image_id: u64,
        image_region: Option<ImageRectDto>,
        base_region: Option<ImageRectDto>,
    ) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        if let Some(region) = image_region {
            self.image_regions.insert(image_id, region.normalized());
        } else {
            self.image_regions.remove(&image_id);
        }
        if let Some(region) = base_region {
            self.base_regions.insert(image_id, region.normalized());
        } else {
            self.base_regions.remove(&image_id);
        }
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }

    pub fn inversion_regions(
        &self,
        image_id: u64,
    ) -> Result<(Option<ImageRectDto>, Option<ImageRectDto>), AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok((
            self.image_regions.get(&image_id).copied(),
            self.base_regions.get(&image_id).copied(),
        ))
    }

    pub fn set_color_mix_matrix(
        &mut self,
        image_id: u64,
        matrix: [[f32; 3]; 3],
    ) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        self.color_mix_matrices
            .insert(image_id, normalize_color_mix_matrix(matrix));
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }

    pub fn color_mix_matrix(&self, image_id: u64) -> Result<[[f32; 3]; 3], AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(self
            .color_mix_matrices
            .get(&image_id)
            .copied()
            .unwrap_or_else(identity_color_mix_matrix))
    }

    pub fn set_render_preset(
        &mut self,
        image_id: u64,
        preset: RenderPresetDto,
    ) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        self.render_presets.insert(image_id, preset);
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }

    pub fn render_preset(&self, image_id: u64) -> Result<RenderPresetDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(*self
            .render_presets
            .get(&image_id)
            .unwrap_or(&RenderPresetDto::default()))
    }

    pub fn set_wb_density_policy(
        &mut self,
        image_id: u64,
        policy: WbDensityPolicyDto,
    ) -> Result<u64, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        self.wb_density_policies.insert(image_id, policy);
        self.project_dirty = true;
        self.bump_edit_revision(image_id.as_u64())
    }

    pub fn wb_density_policy(&self, image_id: u64) -> Result<WbDensityPolicyDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(*self
            .wb_density_policies
            .get(&image_id)
            .unwrap_or(&WbDensityPolicyDto::default()))
    }

    pub fn exposure(&self, image_id: u64) -> Result<f32, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(*self.exposure_values.get(&image_id).unwrap_or(&0.0))
    }

    pub fn set_retouch_tool(&mut self, tool: RetouchToolDto) -> RetouchToolDto {
        self.retouch_tool = tool;
        self.retouch_tool
    }

    pub fn retouch_tool(&self) -> RetouchToolDto {
        self.retouch_tool
    }

    pub fn set_clone_source(
        &mut self,
        image_id: u64,
        point: ImagePointDto,
    ) -> Result<ImagePointDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        let point = point.normalized();
        self.clone_sources.insert(image_id, point);
        self.project_dirty = true;
        Ok(point)
    }

    pub fn clone_source(&self, image_id: u64) -> Result<Option<ImagePointDto>, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(self.clone_sources.get(&image_id).copied())
    }

    pub fn add_clone_operation(
        &mut self,
        image_id: u64,
        request: AddCloneOperationDto,
    ) -> Result<RetouchMutationResultDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        self.push_undo_snapshot();
        let operation_id = self.next_retouch_operation_id;
        self.next_retouch_operation_id = self.next_retouch_operation_id.saturating_add(1);
        let operation = RetouchOperationDto {
            id: operation_id,
            image_id: image_id.as_u64(),
            kind: RetouchOperationKindDto::Clone,
            source: request.source.normalized(),
            target: request.target.normalized(),
            radius: request.radius.clamp(0.005, 0.5),
            feather: request.feather.clamp(0.0, 1.0),
            opacity: request.opacity.clamp(0.0, 1.0),
            enabled: true,
        };
        self.retouch_operations
            .entry(image_id)
            .or_default()
            .push(operation.clone());
        self.selected_retouch_operations
            .insert(image_id, operation.id);
        self.project_dirty = true;
        let edit_revision = self.bump_edit_revision(image_id.as_u64())?;
        Ok(RetouchMutationResultDto {
            edit_revision,
            operation: Some(operation),
        })
    }

    pub fn list_retouch_operations(
        &self,
        image_id: u64,
    ) -> Result<Vec<RetouchOperationDto>, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        Ok(self
            .retouch_operations
            .get(&image_id)
            .cloned()
            .unwrap_or_default())
    }

    pub fn select_retouch_operation(
        &mut self,
        image_id: u64,
        operation_id: u64,
    ) -> Result<RetouchOperationDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        let operation = self
            .retouch_operations
            .get(&image_id)
            .and_then(|operations| {
                operations
                    .iter()
                    .find(|operation| operation.id == operation_id)
            })
            .cloned()
            .ok_or_else(|| AppErrorDto::invalid_operation(operation_id))?;
        self.selected_retouch_operations
            .insert(image_id, operation_id);
        Ok(operation)
    }

    pub fn delete_retouch_operation(
        &mut self,
        image_id: u64,
        operation_id: u64,
    ) -> Result<RetouchMutationResultDto, AppErrorDto> {
        let image_id = ImageId::new(image_id);
        if self.image_store.get(image_id).is_none() {
            return Err(AppErrorDto::invalid_image_id(image_id.as_u64()));
        }
        let exists = self
            .retouch_operations
            .get(&image_id)
            .is_some_and(|operations| {
                operations
                    .iter()
                    .any(|operation| operation.id == operation_id)
            });
        if !exists {
            return Err(AppErrorDto::invalid_operation(operation_id));
        }
        self.push_undo_snapshot();
        if let Some(operations) = self.retouch_operations.get_mut(&image_id) {
            operations.retain(|operation| operation.id != operation_id);
        }
        if self
            .selected_retouch_operations
            .get(&image_id)
            .is_some_and(|selected| *selected == operation_id)
        {
            self.selected_retouch_operations.remove(&image_id);
        }
        self.project_dirty = true;
        let edit_revision = self.bump_edit_revision(image_id.as_u64())?;
        Ok(RetouchMutationResultDto {
            edit_revision,
            operation: None,
        })
    }

    pub fn start_export(&mut self, request: ExportRequestDto) -> Result<ExportJobDto, AppErrorDto> {
        let image_ids = self.validate_export_request(&request)?;
        let job_id = self.next_export_job_id;
        self.next_export_job_id = self.next_export_job_id.saturating_add(1);
        let total = image_ids.len();
        self.export_jobs.insert(
            job_id,
            ExportJobStateDto {
                job_id,
                status: ExportJobStatusDto::Queued,
                completed: 0,
                total,
                output_dir: request.output_dir.trim().to_string(),
                format: normalized_export_format(&request.format),
                resolution_mode: request.resolution_mode,
                resize: request.resize.clone(),
                source_replay: true,
                current_image_id: None,
                message: Some("Export queued".to_string()),
                error: None,
            },
        );
        Ok(ExportJobDto { job_id, total })
    }

    pub fn prepare_export_tasks(
        &self,
        request: &ExportRequestDto,
    ) -> Result<Vec<PreparedExportTask>, AppErrorDto> {
        let image_ids = self.validate_export_request(request)?;
        let output_dir = PathBuf::from(request.output_dir.trim());
        let format = export_image_format(&request.format)?;
        let export_spec = export_spec_from_request(request);

        image_ids
            .into_iter()
            .map(|image_id| {
                let id = ImageId::new(image_id);
                let record = self
                    .image_store
                    .get(id)
                    .ok_or_else(|| AppErrorDto::invalid_image_id(image_id))?;
                if !record.path.exists() {
                    return Err(AppErrorDto::invalid_export_request(format!(
                        "Source image is missing: {}",
                        record.path.display()
                    )));
                }
                let output_path = output_dir.join(export_output_file_name(&record.path, format));
                Ok(PreparedExportTask {
                    image_id,
                    input_path: record.path.clone(),
                    output_path,
                    format,
                    export_spec,
                    roll_profile: self.roll_profile_for_image(id),
                    recipe: self.edit_recipe_for_image(id),
                })
            })
            .collect()
    }

    pub fn cancel_export(&mut self, job_id: u64) -> Result<(), AppErrorDto> {
        let job = self
            .export_jobs
            .get_mut(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        if !matches!(
            job.status,
            ExportJobStatusDto::Completed | ExportJobStatusDto::Failed
        ) {
            job.status = ExportJobStatusDto::Cancelled;
            job.message = Some("Export cancelled".to_string());
        }
        Ok(())
    }

    pub fn list_export_jobs(&self) -> Vec<ExportJobStateDto> {
        let mut jobs: Vec<_> = self.export_jobs.values().cloned().collect();
        jobs.sort_by_key(|job| job.job_id);
        jobs
    }

    pub fn project_file(&self, export_settings: Option<ProjectExportSettingsDto>) -> ProjectFileV1 {
        let timestamp = unix_timestamp_string();
        let images: Vec<ProjectImageRecordV1> = self
            .image_store
            .iter()
            .map(|record| ProjectImageRecordV1 {
                project_image_id: project_image_id(record.id),
                path: record.path.display().to_string(),
                original_index: record.session_index,
                source_revision: record.source_revision.to_string(),
            })
            .collect();
        let recipes = self.project_recipes();
        ProjectFileV1 {
            schema_version: PROJECT_SCHEMA_VERSION,
            created_at: timestamp.clone(),
            updated_at: timestamp,
            images,
            recipes,
            export_settings,
        }
    }

    pub fn project_json(
        &self,
        export_settings: Option<ProjectExportSettingsDto>,
    ) -> Result<String, AppErrorDto> {
        serde_json::to_string_pretty(&self.project_file(export_settings))
            .map_err(|err| AppErrorDto::project_save_failed(err.to_string()))
    }

    pub fn mark_project_saved(&mut self, path: impl Into<String>) -> ProjectSaveResultDto {
        let path = path.into();
        self.project_dirty = false;
        self.last_saved_project_path = Some(path.clone());
        let recipe_count = self.project_recipes().len();
        ProjectSaveResultDto {
            schema_version: PROJECT_SCHEMA_VERSION,
            image_count: self.image_store.iter().count(),
            recipe_count,
            project_path: path,
            is_dirty: self.project_dirty,
        }
    }

    pub fn load_project_json(
        &mut self,
        json: &str,
        project_path: Option<String>,
    ) -> Result<ProjectLoadResultDto, AppErrorDto> {
        let project: ProjectFileV1 = serde_json::from_str(json)
            .map_err(|err| AppErrorDto::project_load_failed(err.to_string()))?;
        self.load_project_file(project, project_path)
    }

    pub fn load_project_file(
        &mut self,
        project: ProjectFileV1,
        project_path: Option<String>,
    ) -> Result<ProjectLoadResultDto, AppErrorDto> {
        if project.schema_version != PROJECT_SCHEMA_VERSION {
            return Err(AppErrorDto::unsupported_project_version(
                project.schema_version,
            ));
        }

        let paths: Vec<PathBuf> = project
            .images
            .iter()
            .map(|image| PathBuf::from(&image.path))
            .collect();
        self.replace_paths(paths);
        self.edit_revisions.clear();
        self.exposure_values.clear();
        self.negative_inversion_enabled.clear();
        self.image_regions.clear();
        self.base_regions.clear();
        self.color_mix_matrices.clear();
        self.render_presets.clear();
        self.wb_density_policies.clear();
        self.clone_sources.clear();
        self.retouch_operations.clear();
        self.selected_retouch_operations.clear();

        let mut project_to_runtime: HashMap<String, ImageId> = HashMap::new();
        for (project_image, record) in project.images.iter().zip(self.image_store.iter()) {
            project_to_runtime.insert(project_image.project_image_id.clone(), record.id);
            self.edit_revisions.insert(record.id, 1);
            self.exposure_values.insert(record.id, 0.0);
            self.negative_inversion_enabled.insert(record.id, false);
            self.color_mix_matrices
                .insert(record.id, identity_color_mix_matrix());
            self.render_presets
                .insert(record.id, RenderPresetDto::default());
            self.wb_density_policies
                .insert(record.id, WbDensityPolicyDto::default());
        }

        for recipe in &project.recipes {
            let Some(image_id) = project_to_runtime.get(&recipe.project_image_id).copied() else {
                continue;
            };
            self.exposure_values.insert(image_id, recipe.exposure);
            self.negative_inversion_enabled
                .insert(image_id, recipe.negative_inversion);
            if let Some(region) = recipe.image_region {
                self.image_regions.insert(image_id, region.normalized());
            }
            if let Some(region) = recipe.base_region {
                self.base_regions.insert(image_id, region.normalized());
            }
            self.color_mix_matrices.insert(
                image_id,
                normalize_color_mix_matrix(recipe.color_mix_matrix),
            );
            self.render_presets.insert(image_id, recipe.render_preset);
            self.wb_density_policies
                .insert(image_id, recipe.wb_density_policy);
            if let Some(source) = recipe.clone_source {
                self.clone_sources.insert(image_id, source.normalized());
            }
            let operations: Vec<RetouchOperationDto> = recipe
                .retouch_operations
                .iter()
                .cloned()
                .map(|mut operation| {
                    operation.image_id = image_id.as_u64();
                    operation.source = operation.source.normalized();
                    operation.target = operation.target.normalized();
                    operation
                })
                .collect();
            if !operations.is_empty() {
                self.retouch_operations.insert(image_id, operations);
            }
        }
        self.next_retouch_operation_id = self
            .retouch_operations
            .values()
            .flat_map(|operations| operations.iter().map(|operation| operation.id))
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        self.export_jobs.clear();
        self.next_export_job_id = 1;
        self.project_dirty = false;
        self.last_saved_project_path = project_path.clone();
        self.clear_edit_history();

        Ok(ProjectLoadResultDto {
            schema_version: PROJECT_SCHEMA_VERSION,
            images: self.list_images(),
            recipes: self.project_recipe_dtos(),
            missing_image_ids: self.missing_image_ids(),
            export_settings: project.export_settings,
            project_path,
            is_dirty: self.project_dirty,
        })
    }

    pub fn new_project(&mut self) -> ProjectLoadResultDto {
        self.image_store = ImageStore::new();
        self.edit_revisions.clear();
        self.exposure_values.clear();
        self.negative_inversion_enabled.clear();
        self.image_regions.clear();
        self.base_regions.clear();
        self.color_mix_matrices.clear();
        self.render_presets.clear();
        self.wb_density_policies.clear();
        self.clone_sources.clear();
        self.retouch_operations.clear();
        self.selected_retouch_operations.clear();
        self.export_jobs.clear();
        self.next_retouch_operation_id = 1;
        self.next_export_job_id = 1;
        self.next_preview_job_id = 1;
        self.next_thumbnail_job_id = 1;
        self.project_dirty = false;
        self.last_saved_project_path = None;
        self.clear_edit_history();
        ProjectLoadResultDto {
            schema_version: PROJECT_SCHEMA_VERSION,
            images: Vec::new(),
            recipes: Vec::new(),
            missing_image_ids: Vec::new(),
            export_settings: None,
            project_path: None,
            is_dirty: false,
        }
    }

    pub fn project_status(&self) -> (bool, Option<String>) {
        (self.project_dirty, self.last_saved_project_path.clone())
    }

    pub fn mark_export_started(&mut self, job_id: u64) -> Result<ExportJobStateDto, AppErrorDto> {
        let job = self
            .export_jobs
            .get_mut(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        if job.status != ExportJobStatusDto::Cancelled {
            job.status = ExportJobStatusDto::Running;
            job.message = Some("Export started".to_string());
        }
        Ok(job.clone())
    }

    pub fn mark_export_progress(
        &mut self,
        job_id: u64,
        completed: usize,
        current_image_id: Option<u64>,
        message: Option<String>,
    ) -> Result<ExportProgressEventDto, AppErrorDto> {
        let retouch_operation_count = current_image_id
            .map(|image_id| self.retouch_operation_count(image_id))
            .unwrap_or(0);
        let job = self
            .export_jobs
            .get_mut(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        if job.status == ExportJobStatusDto::Cancelled {
            return Ok(ExportProgressEventDto {
                job_id,
                completed: job.completed,
                total: job.total,
                current_image_id: job.current_image_id,
                message: Some("Export cancelled".to_string()),
                retouch_operation_count,
            });
        }
        job.status = ExportJobStatusDto::Running;
        job.completed = completed.min(job.total);
        job.current_image_id = current_image_id;
        job.message = message;
        Ok(ExportProgressEventDto {
            job_id,
            completed: job.completed,
            total: job.total,
            current_image_id,
            message: job.message.clone(),
            retouch_operation_count,
        })
    }

    pub fn mark_export_completed(
        &mut self,
        job_id: u64,
    ) -> Result<ExportCompletedEventDto, AppErrorDto> {
        let job = self
            .export_jobs
            .get_mut(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        if job.status == ExportJobStatusDto::Cancelled {
            return Err(AppErrorDto::invalid_export_request(
                "Cannot complete a cancelled export job.",
            ));
        }
        job.status = ExportJobStatusDto::Completed;
        job.completed = job.total;
        job.current_image_id = None;
        job.message = Some("Export completed".to_string());
        Ok(ExportCompletedEventDto {
            job_id,
            completed: job.completed,
            total: job.total,
            output_dir: job.output_dir.clone(),
        })
    }

    pub fn mark_export_failed(
        &mut self,
        job_id: u64,
        error: AppErrorDto,
    ) -> Result<ExportFailedEventDto, AppErrorDto> {
        let job = self
            .export_jobs
            .get_mut(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        job.status = ExportJobStatusDto::Failed;
        job.error = Some(error.clone());
        job.message = Some(error.message.clone());
        Ok(ExportFailedEventDto { job_id, error })
    }

    pub fn export_cancelled_event(
        &self,
        job_id: u64,
    ) -> Result<ExportCancelledEventDto, AppErrorDto> {
        let job = self
            .export_jobs
            .get(&job_id)
            .ok_or_else(|| AppErrorDto::invalid_export_job(job_id))?;
        Ok(ExportCancelledEventDto {
            job_id,
            completed: job.completed,
            total: job.total,
        })
    }

    pub fn is_export_cancelled(&self, job_id: u64) -> bool {
        self.export_jobs
            .get(&job_id)
            .is_some_and(|job| job.status == ExportJobStatusDto::Cancelled)
    }

    pub fn export_image_ids(&self, image_ids: &[u64]) -> Result<Vec<u64>, AppErrorDto> {
        image_ids
            .iter()
            .copied()
            .map(|image_id| {
                let id = ImageId::new(image_id);
                if self.image_store.get(id).is_some() {
                    Ok(image_id)
                } else {
                    Err(AppErrorDto::invalid_image_id(image_id))
                }
            })
            .collect()
    }

    fn validate_export_request(&self, request: &ExportRequestDto) -> Result<Vec<u64>, AppErrorDto> {
        if request.image_ids.is_empty() {
            return Err(AppErrorDto::invalid_export_request(
                "Select at least one image to export.",
            ));
        }
        if request.output_dir.trim().is_empty() {
            return Err(AppErrorDto::invalid_export_request(
                "Choose an output folder before exporting.",
            ));
        }
        let format = normalized_export_format(&request.format);
        if !matches!(format.as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff") {
            return Err(AppErrorDto::invalid_export_request(format!(
                "Unsupported export format: {}",
                request.format
            )));
        }
        if request
            .quality
            .is_some_and(|quality| !(1..=100).contains(&quality))
        {
            return Err(AppErrorDto::invalid_export_request(
                "Export quality must be between 1 and 100.",
            ));
        }
        if let Some(resize) = request.resize.as_ref() {
            if resize.width == 0 || resize.height == 0 {
                return Err(AppErrorDto::invalid_export_request(
                    "Resize dimensions must be greater than zero.",
                ));
            }
            let pixels = u64::from(resize.width) * u64::from(resize.height);
            if pixels > 300_000_000 {
                return Err(AppErrorDto::invalid_export_request(
                    "Resize dimensions exceed the export safety limit.",
                ));
            }
        }
        self.export_image_ids(&request.image_ids)
    }

    fn retouch_operation_count(&self, image_id: u64) -> usize {
        self.retouch_operations
            .get(&ImageId::new(image_id))
            .map(Vec::len)
            .unwrap_or(0)
    }

    fn project_recipes(&self) -> Vec<ProjectEditRecipeV1> {
        self.image_store
            .iter()
            .map(|record| ProjectEditRecipeV1 {
                project_image_id: project_image_id(record.id),
                exposure: *self.exposure_values.get(&record.id).unwrap_or(&0.0),
                negative_inversion: *self
                    .negative_inversion_enabled
                    .get(&record.id)
                    .unwrap_or(&false),
                image_region: self.image_regions.get(&record.id).copied(),
                base_region: self.base_regions.get(&record.id).copied(),
                color_mix_matrix: self
                    .color_mix_matrices
                    .get(&record.id)
                    .copied()
                    .unwrap_or_else(identity_color_mix_matrix),
                render_preset: *self
                    .render_presets
                    .get(&record.id)
                    .unwrap_or(&RenderPresetDto::default()),
                wb_density_policy: *self
                    .wb_density_policies
                    .get(&record.id)
                    .unwrap_or(&WbDensityPolicyDto::default()),
                clone_source: self.clone_sources.get(&record.id).copied(),
                retouch_operations: self
                    .retouch_operations
                    .get(&record.id)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect()
    }

    fn uses_source_preview_path(&self, image_id: ImageId) -> bool {
        let inversion_enabled = *self
            .negative_inversion_enabled
            .get(&image_id)
            .unwrap_or(&false);
        if inversion_enabled {
            return false;
        }

        let exposure = *self.exposure_values.get(&image_id).unwrap_or(&0.0);
        if exposure.abs() > f32::EPSILON {
            return false;
        }

        let color_mix = self
            .color_mix_matrices
            .get(&image_id)
            .copied()
            .unwrap_or_else(identity_color_mix_matrix);
        if color_mix != identity_color_mix_matrix() {
            return false;
        }

        self.retouch_operations
            .get(&image_id)
            .map(|operations| operations.is_empty())
            .unwrap_or(true)
    }
    fn edit_recipe_for_image(&self, image_id: ImageId) -> EditRecipe {
        let mut recipe = EditRecipe {
            exposure_ev: *self.exposure_values.get(&image_id).unwrap_or(&0.0),
            color_mix_matrix: self
                .color_mix_matrices
                .get(&image_id)
                .copied()
                .unwrap_or_else(identity_color_mix_matrix),
            ..EditRecipe::default()
        };
        for operation in self.retouch_operations.get(&image_id).into_iter().flatten() {
            match operation.kind {
                RetouchOperationKindDto::Clone => {
                    recipe.clone_operations.push(CloneOperation {
                        id: OperationId(operation.id),
                        enabled: operation.enabled,
                        image_id: Some(operation.image_id),
                        stroke_id: None,
                        stroke_index: None,
                        target_x: operation.target.x,
                        target_y: operation.target.y,
                        source_x: operation.source.x,
                        source_y: operation.source.y,
                        radius: operation.radius,
                        feather: operation.feather,
                        opacity: operation.opacity,
                        algorithm_version: 1,
                    });
                }
                RetouchOperationKindDto::Heal => {
                    recipe.heal_operations.push(HealOperation {
                        id: OperationId(operation.id),
                        enabled: operation.enabled,
                        image_id: Some(operation.image_id),
                        stroke_id: None,
                        stroke_index: None,
                        target_x: operation.target.x,
                        target_y: operation.target.y,
                        source_x: operation.source.x,
                        source_y: operation.source.y,
                        radius: operation.radius,
                        feather: operation.feather,
                        opacity: operation.opacity,
                        algorithm_version: 1,
                    });
                }
            }
        }
        recipe
    }

    fn region_density_settings_for_image(
        &self,
        image_id: ImageId,
    ) -> silverturn_core::RegionDensitySettings {
        let mut settings = silverturn_core::RegionDensitySettings::default();
        settings.render_preset = self
            .render_presets
            .get(&image_id)
            .copied()
            .unwrap_or_default()
            .into();
        settings.wb_density_policy = self
            .wb_density_policies
            .get(&image_id)
            .copied()
            .unwrap_or_default()
            .into();
        settings
    }

    fn roll_profile_for_image(&self, image_id: ImageId) -> RollProfile {
        if !*self
            .negative_inversion_enabled
            .get(&image_id)
            .unwrap_or(&false)
        {
            return RollProfile::passthrough_preview();
        }

        let region_density = self.region_density_settings_for_image(image_id);
        match (
            self.image_regions.get(&image_id).copied(),
            self.base_regions.get(&image_id).copied(),
        ) {
            (Some(image_region), Some(base_region)) => {
                RollProfile::region_color_negative_from_unexposed(
                    image_region.as_array(),
                    base_region.as_array(),
                )
                .with_region_density(region_density)
            }
            _ => RollProfile::neutral_density_default().with_region_density(region_density),
        }
    }
    fn project_recipe_dtos(&self) -> Vec<ProjectEditRecipeDto> {
        self.image_store
            .iter()
            .map(|record| ProjectEditRecipeDto {
                image_id: record.id.as_u64(),
                exposure: *self.exposure_values.get(&record.id).unwrap_or(&0.0),
                negative_inversion: *self
                    .negative_inversion_enabled
                    .get(&record.id)
                    .unwrap_or(&false),
                image_region: self.image_regions.get(&record.id).copied(),
                base_region: self.base_regions.get(&record.id).copied(),
                color_mix_matrix: self
                    .color_mix_matrices
                    .get(&record.id)
                    .copied()
                    .unwrap_or_else(identity_color_mix_matrix),
                render_preset: *self
                    .render_presets
                    .get(&record.id)
                    .unwrap_or(&RenderPresetDto::default()),
                wb_density_policy: *self
                    .wb_density_policies
                    .get(&record.id)
                    .unwrap_or(&WbDensityPolicyDto::default()),
                clone_source: self.clone_sources.get(&record.id).copied(),
                retouch_operations: self
                    .retouch_operations
                    .get(&record.id)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect()
    }

    fn missing_image_ids(&self) -> Vec<u64> {
        self.image_store
            .iter()
            .filter(|record| !record.path.exists())
            .map(|record| record.id.as_u64())
            .collect()
    }
}

fn normalized_export_format(format: &str) -> String {
    format.trim().to_ascii_lowercase()
}

fn export_image_format(format: &str) -> Result<ExportImageFormat, AppErrorDto> {
    match normalized_export_format(format).as_str() {
        "png" => Ok(ExportImageFormat::Png),
        "jpg" | "jpeg" => Ok(ExportImageFormat::Jpeg),
        "tif" | "tiff" => Ok(ExportImageFormat::Tiff),
        _ => Err(AppErrorDto::invalid_export_request(format!(
            "Unsupported export format: {format}"
        ))),
    }
}

fn export_extension(format: ExportImageFormat) -> &'static str {
    match format {
        ExportImageFormat::Png => "png",
        ExportImageFormat::Jpeg => "jpg",
        ExportImageFormat::Tiff => "tiff",
    }
}

fn export_output_file_name(input_path: &Path, format: ExportImageFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    let output_ext = export_extension(format);
    let source_ext = input_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    if source_ext
        .as_deref()
        .is_some_and(|source_ext| source_ext != output_ext)
    {
        return format!(
            "{}_{}_positive.{}",
            stem,
            source_ext.unwrap_or_default(),
            output_ext
        );
    }
    format!("{stem}_positive.{output_ext}")
}

fn export_spec_from_request(request: &ExportRequestDto) -> ExportSpec {
    let mut spec = ExportSpec::from_display_gamma(true);
    spec.color_metadata = ExportColorMetadata::SidecarJson;
    spec.high_quality_decode = true;
    spec.resolution = export_resolution_from_request(request);
    spec.jpeg_quality = request.quality.unwrap_or(95).clamp(1, 100);
    spec
}

fn export_resolution_from_request(request: &ExportRequestDto) -> ExportResolution {
    match request.resolution_mode {
        ExportResolutionModeDto::Low => ExportResolution::Low,
        ExportResolutionModeDto::Medium => ExportResolution::Medium,
        ExportResolutionModeDto::High => ExportResolution::High,
        ExportResolutionModeDto::Original => ExportResolution::Original,
        ExportResolutionModeDto::Custom => request
            .resize
            .as_ref()
            .map(|resize| ExportResolution::Custom {
                width: resize.width.max(1),
                height: resize.height.max(1),
            })
            .unwrap_or(ExportResolution::Original),
    }
}

fn preview_spec_for_size(
    preview_size: PreviewSizeDto,
    proxy_resolution: PreviewProxyResolutionDto,
) -> PreviewSpec {
    if preview_size == PreviewSizeDto::Thumbnail {
        return PreviewSpec {
            max_proxy_dim: 320,
            max_preview_dim: 240,
            tile_size: 128,
            display_gamma: true,
        };
    }

    let selected_dim = match proxy_resolution {
        PreviewProxyResolutionDto::Auto => match preview_size {
            PreviewSizeDto::Full => 2400,
            PreviewSizeDto::Fit | PreviewSizeDto::Thumbnail => 1600,
        },
        PreviewProxyResolutionDto::P540 => 960,
        PreviewProxyResolutionDto::P720 => 1280,
        PreviewProxyResolutionDto::P1080 => 1920,
        PreviewProxyResolutionDto::P1440 => 2560,
        // This is intentionally heavy and should only be used when the user
        // explicitly asks for no preview proxy/original-like preview behavior.
        PreviewProxyResolutionDto::OriginalRaw => 16384,
    };

    PreviewSpec {
        max_proxy_dim: selected_dim,
        max_preview_dim: selected_dim,
        tile_size: if selected_dim > 4096 { 512 } else { 256 },
        display_gamma: true,
    }
}

fn preview_cache_label(
    preview_size: PreviewSizeDto,
    proxy_resolution: PreviewProxyResolutionDto,
) -> String {
    format!(
        "{}_{}",
        preview_size.as_event_value(),
        proxy_resolution.as_event_value()
    )
}

fn preview_cache_path(
    cache_root: &Path,
    prefix: &str,
    image_id: u64,
    edit_revision: u64,
    label: &str,
) -> PathBuf {
    cache_root.join(format!("{prefix}_{image_id}_{edit_revision}_{label}.png"))
}

fn cached_png_dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0_u8; 24];
    file.read_exact(&mut header).ok()?;
    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
    if header[0..8] != PNG_SIGNATURE || &header[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}
fn normalize_color_mix_matrix(matrix: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut normalized = matrix;
    for (row_index, row) in normalized.iter_mut().enumerate() {
        for (col_index, value) in row.iter_mut().enumerate() {
            *value = if row_index == col_index {
                1.0
            } else if value.is_finite() {
                value.clamp(-1.0, 0.0)
            } else {
                0.0
            };
        }
    }
    normalized
}

pub fn cached_preview_file(task: &PreparedPreviewTask) -> Option<RenderedPreviewFile> {
    let (width, height) = cached_png_dimensions(&task.output_path)?;
    Some(RenderedPreviewFile {
        path: task.output_path.clone(),
        width,
        height,
        cache_hit: true,
    })
}

pub fn execute_preview_task(
    task: &PreparedPreviewTask,
) -> Result<RenderedPreviewFile, AppErrorDto> {
    if let Some(rendered) = cached_preview_file(task) {
        return Ok(rendered);
    }
    if let Some(parent) = task.output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| AppErrorDto::preview_failed(err.to_string()))?;
    }
    let result = if task.source_only {
        render_source_preview_image(&task.input_path, task.preview_spec)
    } else {
        render_preview_image(
            &task.input_path,
            &task.roll_profile,
            &task.recipe,
            task.preview_spec,
        )
    }
    .map_err(|err| AppErrorDto::preview_failed(err.to_string()))?;
    write_preview_png(&result.display_image, &task.output_path)
        .map_err(|err| AppErrorDto::preview_failed(err.to_string()))?;
    Ok(RenderedPreviewFile {
        path: task.output_path.clone(),
        width: result.display_image.width(),
        height: result.display_image.height(),
        cache_hit: false,
    })
}

pub fn execute_thumbnail_task(
    task: &PreparedThumbnailTask,
) -> Result<RenderedPreviewFile, AppErrorDto> {
    let preview_task = PreparedPreviewTask {
        image_id: task.image_id,
        edit_revision: task.edit_revision,
        preview_size: PreviewSizeDto::Thumbnail,
        proxy_resolution: PreviewProxyResolutionDto::Auto,
        preview_job_id: task.thumbnail_job_id,
        input_path: task.input_path.clone(),
        output_path: task.output_path.clone(),
        preview_spec: task.preview_spec,
        roll_profile: task.roll_profile.clone(),
        recipe: task.recipe.clone(),
        source_only: task.source_only,
    };
    execute_preview_task(&preview_task)
}

pub fn execute_export_task(task: &PreparedExportTask) -> Result<(), AppErrorDto> {
    if let Some(parent) = task.output_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| AppErrorDto::export_failed(err.to_string()))?;
    }
    let result = render_export_image(
        &task.input_path,
        &task.roll_profile,
        &task.recipe,
        task.export_spec,
    )
    .map_err(|err| AppErrorDto::export_failed(err.to_string()))?;
    write_export_result(&result, &task.output_path, task.format, &task.export_spec)
        .map_err(|err| AppErrorDto::export_failed(err.to_string()))?;
    Ok(())
}

fn project_image_id(image_id: ImageId) -> String {
    format!("image-{}", image_id.as_u64())
}

fn unix_timestamp_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().to_string())
        .unwrap_or_else(|_| "0".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_name(prefix: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        format!("{prefix}_{nanos}")
    }

    #[test]
    fn bridge_lists_images_with_session_ids() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2"), PathBuf::from("scan_002.fff")]);

        let images = state.list_images();

        assert_eq!(images.len(), 2);
        assert_eq!(images[0].id, 1);
        assert_eq!(images[0].file_name, "scan_001.rw2");
        assert!(images[0].missing);
        assert_eq!(images[1].id, 2);
        assert_eq!(images[1].display_name, "scan_002.fff");
        assert!(images[1].missing);
    }

    #[test]
    fn bridge_rejects_unknown_selected_image() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let err = state.select_image(99).unwrap_err();

        assert_eq!(err.code, "invalidImageId");
    }

    #[test]
    fn bridge_preview_request_uses_revision_and_job_generation() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let first = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let second = state.request_preview(1, PreviewSizeDto::Thumbnail).unwrap();
        let bumped = state.bump_edit_revision(1).unwrap();
        let third = state.request_preview(1, PreviewSizeDto::Fit).unwrap();

        assert_eq!(first.edit_revision, 1);
        assert_eq!(first.preview_job_id, 1);
        assert_eq!(second.edit_revision, 1);
        assert_eq!(second.preview_job_id, 2);
        assert_eq!(bumped, 2);
        assert_eq!(third.edit_revision, 2);
        assert_eq!(third.preview_job_id, 3);
    }

    #[test]
    fn bridge_preview_proxy_resolution_maps_to_preview_spec_and_cache_key() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_preview_proxy"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);

        let request = state
            .request_preview_with_proxy_resolution(
                1,
                PreviewSizeDto::Fit,
                PreviewProxyResolutionDto::P720,
            )
            .unwrap();
        let task = state.prepare_preview_task(&request, &cache_root).unwrap();

        assert_eq!(request.proxy_resolution, PreviewProxyResolutionDto::P720);
        assert_eq!(task.proxy_resolution, PreviewProxyResolutionDto::P720);
        assert_eq!(task.preview_spec.max_proxy_dim, 1280);
        assert_eq!(task.preview_spec.max_preview_dim, 1280);
        assert!(task.output_path.to_string_lossy().contains("fit_p720"));

        let original_request = state
            .request_preview_with_proxy_resolution(
                1,
                PreviewSizeDto::Fit,
                PreviewProxyResolutionDto::OriginalRaw,
            )
            .unwrap();
        let original_task = state
            .prepare_preview_task(&original_request, &cache_root)
            .unwrap();
        assert_eq!(original_task.preview_spec.max_proxy_dim, 16384);
        assert!(original_task
            .output_path
            .to_string_lossy()
            .contains("fit_originalRaw"));

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_prepare_preview_uses_source_path_until_processing_is_requested() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_source_only"));
        std::fs::create_dir_all(&temp_root).unwrap();
        let input_path = temp_root.join("scan_001.png");
        std::fs::write(&input_path, b"placeholder").unwrap();
        let cache_root = temp_root.join("cache");

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let source_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let source_task = state
            .prepare_preview_task(&source_request, &cache_root)
            .unwrap();

        assert!(source_task.source_only);

        state.set_negative_inversion(1, true).unwrap();
        let processed_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let processed_task = state
            .prepare_preview_task(&processed_request, &cache_root)
            .unwrap();

        assert!(!processed_task.source_only);

        let _ = std::fs::remove_dir_all(temp_root);
    }
    #[test]
    fn bridge_set_exposure_increments_revision_and_clamps_value() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let revision = state.set_exposure(1, 9.0).unwrap();
        let request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();

        assert_eq!(revision, 2);
        assert_eq!(state.exposure(1).unwrap(), 5.0);
        assert_eq!(request.edit_revision, 2);
    }

    #[test]
    fn bridge_set_negative_inversion_loaded_set_updates_all_images_with_single_undo() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([
            PathBuf::from("scan_001.rw2"),
            PathBuf::from("scan_002.rw2"),
            PathBuf::from("scan_003.rw2"),
        ]);

        let updates = state.set_negative_inversion_loaded_set(true);

        assert_eq!(updates.len(), 3);
        assert_eq!(
            updates
                .iter()
                .map(|update| update.image_id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(updates.iter().all(|update| update.edit_revision == 2));
        assert!(state.negative_inversion(1).unwrap());
        assert!(state.negative_inversion(2).unwrap());
        assert!(state.negative_inversion(3).unwrap());
        assert!(state.edit_history_state().can_undo);

        let history = state.undo_edit_state().unwrap();

        assert!(history
            .recipes
            .iter()
            .all(|recipe| !recipe.negative_inversion));
        assert!(!state.negative_inversion(1).unwrap());
        assert!(!state.negative_inversion(2).unwrap());
        assert!(!state.negative_inversion(3).unwrap());
    }
    #[test]
    fn bridge_set_negative_inversion_updates_roll_profile_and_revision() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_negative_preview"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path.clone()]);

        let off_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let off_task = state
            .prepare_preview_task(&off_request, &cache_root)
            .unwrap();
        assert_eq!(
            off_task.roll_profile.stock_model.as_deref(),
            Some(silverturn_core::PASSTHROUGH_STOCK_MODEL)
        );

        let revision = state.set_negative_inversion(1, true).unwrap();
        let on_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let on_task = state
            .prepare_preview_task(&on_request, &cache_root)
            .unwrap();

        assert_eq!(revision, 2);
        assert!(state.negative_inversion(1).unwrap());
        assert_eq!(on_request.edit_revision, 2);
        assert_eq!(
            on_task.roll_profile.stock_model.as_deref(),
            Some(silverturn_core::NEUTRAL_DENSITY_STOCK_MODEL)
        );

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_set_inversion_regions_updates_region_roll_profile() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_regions"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        state.set_negative_inversion(1, true).unwrap();
        let revision = state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: -1.0,
                    y: 0.0,
                    width: 0.08,
                    height: 2.0,
                }),
            )
            .unwrap();
        let request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let task = state.prepare_preview_task(&request, &cache_root).unwrap();

        assert_eq!(revision, 3);
        assert_eq!(request.edit_revision, 3);
        assert_eq!(
            task.roll_profile.stock_model.as_deref(),
            Some(silverturn_core::REGION_COLOR_NEGATIVE_STOCK_MODEL)
        );
        assert_eq!(task.roll_profile.image_region, Some([0.1, 0.2, 0.7, 0.6]));
        assert_eq!(
            task.roll_profile.unexposed_region,
            Some([0.0, 0.0, 0.08, 1.0])
        );

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_region_density_controls_update_roll_profile_and_project_recipe() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state.set_negative_inversion(1, true).unwrap();
        state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
            )
            .unwrap();

        let render_revision = state
            .set_render_preset(1, RenderPresetDto::LabSoft)
            .unwrap();
        let wb_revision = state
            .set_wb_density_policy(1, WbDensityPolicyDto::AddDensity)
            .unwrap();
        let profile = state.roll_profile_for_image(ImageId::new(1));
        let project = state.project_file(None);

        assert!(wb_revision > render_revision);
        assert_eq!(state.render_preset(1).unwrap(), RenderPresetDto::LabSoft);
        assert_eq!(
            state.wb_density_policy(1).unwrap(),
            WbDensityPolicyDto::AddDensity
        );
        assert_eq!(profile.region_density.render_preset, RenderPreset::LabSoft);
        assert_eq!(
            profile.region_density.wb_density_policy,
            WhiteBalanceDensityPolicy::AddDensity
        );
        assert_eq!(project.recipes[0].render_preset, RenderPresetDto::LabSoft);
        assert_eq!(
            project.recipes[0].wb_density_policy,
            WbDensityPolicyDto::AddDensity
        );
    }
    #[test]
    fn bridge_set_color_mix_matrix_normalizes_and_updates_recipe() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_color_mix"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let revision = state
            .set_color_mix_matrix(
                1,
                [[2.0, 0.3, f32::NAN], [-2.0, 3.0, -0.25], [0.4, -0.5, 4.0]],
            )
            .unwrap();
        let request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let task = state.prepare_preview_task(&request, &cache_root).unwrap();

        assert_eq!(revision, 2);
        assert_eq!(
            state.color_mix_matrix(1).unwrap(),
            [[1.0, 0.0, 0.0], [-1.0, 1.0, -0.25], [0.0, -0.5, 1.0]]
        );
        assert_eq!(
            task.recipe.color_mix_matrix,
            state.color_mix_matrix(1).unwrap()
        );

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn preview_ready_event_does_not_embed_image_bytes() {
        let state = TauriBridgeState::new();
        let request = PreviewRequestDto {
            image_id: 7,
            edit_revision: 3,
            preview_size: PreviewSizeDto::Fit,
            proxy_resolution: PreviewProxyResolutionDto::P1080,
            preview_job_id: 11,
            cached_url: None,
            cached_width: None,
            cached_height: None,
            cache_hit: None,
        };

        let event = state.preview_ready_event(&request, "asset://preview/7/11.webp");

        assert_eq!(event.image_id, 7);
        assert_eq!(event.edit_revision, 3);
        assert_eq!(event.preview_size, PreviewSizeDto::Fit);
        assert_eq!(event.proxy_resolution, PreviewProxyResolutionDto::P1080);
        assert_eq!(event.preview_job_id, 11);
        assert_eq!(event.url, "asset://preview/7/11.webp");
    }

    #[test]
    fn bridge_thumbnail_request_uses_current_edit_revision() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let first = state.request_thumbnail(1).unwrap();
        let revision = state.set_exposure(1, 0.5).unwrap();
        let second = state.request_thumbnail(1).unwrap();

        assert_eq!(first.edit_revision, 1);
        assert_eq!(first.thumbnail_job_id, 1);
        assert_eq!(revision, 2);
        assert_eq!(second.edit_revision, 2);
        assert_eq!(second.thumbnail_job_id, 2);
    }

    #[test]
    fn thumbnail_ready_event_does_not_embed_image_bytes() {
        let state = TauriBridgeState::new();
        let request = ThumbnailRequestDto {
            image_id: 5,
            edit_revision: 2,
            thumbnail_job_id: 17,
        };

        let event = state.thumbnail_ready_event(&request, "asset://thumbnail/5/17.webp");

        assert_eq!(event.image_id, 5);
        assert_eq!(event.thumbnail_job_id, 17);
        assert_eq!(event.edit_revision, 2);
        assert_eq!(event.url, "asset://thumbnail/5/17.webp");
    }

    #[test]
    fn bridge_add_clone_operation_increments_revision_and_clamps_values() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let result = state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: -0.2, y: 1.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 9.0,
                    feather: -1.0,
                    opacity: 2.0,
                },
            )
            .unwrap();
        let operation = result.operation.unwrap();
        let preview = state.request_preview(1, PreviewSizeDto::Fit).unwrap();

        assert_eq!(result.edit_revision, 2);
        assert_eq!(preview.edit_revision, 2);
        assert_eq!(operation.image_id, 1);
        assert_eq!(operation.kind, RetouchOperationKindDto::Clone);
        assert_eq!(operation.source, ImagePointDto { x: 0.0, y: 1.0 });
        assert_eq!(operation.radius, 0.5);
        assert_eq!(operation.feather, 0.0);
        assert_eq!(operation.opacity, 1.0);
        assert!(operation.enabled);
    }

    #[test]
    fn bridge_delete_clone_operation_increments_revision() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        let added = state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.1, y: 0.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 0.08,
                    feather: 0.25,
                    opacity: 0.9,
                },
            )
            .unwrap()
            .operation
            .unwrap();

        let deleted = state.delete_retouch_operation(1, added.id).unwrap();
        let operations = state.list_retouch_operations(1).unwrap();

        assert_eq!(deleted.edit_revision, 3);
        assert!(deleted.operation.is_none());
        assert!(operations.is_empty());
    }

    #[test]
    fn bridge_lists_retouch_operations_for_requested_image_only() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2"), PathBuf::from("scan_002.rw2")]);

        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.1, y: 0.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 0.08,
                    feather: 0.25,
                    opacity: 0.9,
                },
            )
            .unwrap();
        state
            .add_clone_operation(
                2,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.2, y: 0.3 },
                    target: ImagePointDto { x: 0.5, y: 0.7 },
                    radius: 0.12,
                    feather: 0.15,
                    opacity: 0.8,
                },
            )
            .unwrap();

        let first = state.list_retouch_operations(1).unwrap();
        let second = state.list_retouch_operations(2).unwrap();

        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 1);
        assert_eq!(first[0].image_id, 1);
        assert_eq!(second[0].image_id, 2);
    }

    #[test]
    fn bridge_set_clone_source_clamps_point_without_revision_change() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let point = state
            .set_clone_source(1, ImagePointDto { x: 1.2, y: -0.2 })
            .unwrap();
        let preview = state.request_preview(1, PreviewSizeDto::Fit).unwrap();

        assert_eq!(point, ImagePointDto { x: 1.0, y: 0.0 });
        assert_eq!(state.clone_source(1).unwrap(), Some(point));
        assert_eq!(preview.edit_revision, 1);
    }

    #[test]
    fn bridge_undo_redo_restores_edit_recipe_and_revisions() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        state.set_exposure(1, 0.8).unwrap();
        let changed = state.edit_history_state();
        assert_eq!(changed.recipes[0].exposure, 0.8);
        assert!(changed.can_undo);
        assert!(!changed.can_redo);

        let undone = state.undo_edit_state().unwrap();
        assert_eq!(undone.recipes[0].exposure, 0.0);
        assert!(!undone.can_undo);
        assert!(undone.can_redo);
        assert_eq!(
            state
                .request_preview(1, PreviewSizeDto::Fit)
                .unwrap()
                .edit_revision,
            2
        );

        let redone = state.redo_edit_state().unwrap();
        assert_eq!(redone.recipes[0].exposure, 0.8);
        assert!(redone.can_undo);
        assert!(!redone.can_redo);
        assert_eq!(
            state
                .request_preview(1, PreviewSizeDto::Fit)
                .unwrap()
                .edit_revision,
            3
        );
    }

    #[test]
    fn bridge_undo_redo_restores_clone_operations_without_image_buffers() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.2, y: 0.3 },
                    target: ImagePointDto { x: 0.7, y: 0.8 },
                    radius: 0.09,
                    feather: 0.2,
                    opacity: 0.75,
                },
            )
            .unwrap();
        assert_eq!(state.list_retouch_operations(1).unwrap().len(), 1);

        let undone = state.undo_edit_state().unwrap();
        assert!(undone.recipes[0].retouch_operations.is_empty());
        assert!(state.list_retouch_operations(1).unwrap().is_empty());
        assert!(undone.can_redo);

        let redone = state.redo_edit_state().unwrap();
        assert_eq!(redone.recipes[0].retouch_operations.len(), 1);
        assert_eq!(state.list_retouch_operations(1).unwrap().len(), 1);
    }

    #[test]
    fn bridge_failed_delete_does_not_push_undo_snapshot() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let err = state.delete_retouch_operation(1, 999).unwrap_err();

        assert_eq!(err.code, "invalidOperation");
        assert!(!state.edit_history_state().can_undo);
    }
    #[test]
    fn bridge_start_export_creates_job() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2"), PathBuf::from("scan_002.rw2")]);

        let job = state
            .start_export(ExportRequestDto {
                image_ids: vec![1, 2],
                output_dir: "exports".to_string(),
                format: "PNG".to_string(),
                quality: Some(90),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap();
        let jobs = state.list_export_jobs();

        assert_eq!(job.job_id, 1);
        assert_eq!(job.total, 2);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, ExportJobStatusDto::Queued);
        assert_eq!(jobs[0].format, "png");
        assert_eq!(jobs[0].resolution_mode, ExportResolutionModeDto::Original);
        assert!(jobs[0].resize.is_none());
        assert!(jobs[0].source_replay);
    }

    #[test]
    fn bridge_cancel_export_marks_job_cancelled() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        let job = state
            .start_export(ExportRequestDto {
                image_ids: vec![1],
                output_dir: "exports".to_string(),
                format: "jpg".to_string(),
                quality: Some(80),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap();

        state.cancel_export(job.job_id).unwrap();
        let cancelled = state.export_cancelled_event(job.job_id).unwrap();
        let jobs = state.list_export_jobs();

        assert!(state.is_export_cancelled(job.job_id));
        assert_eq!(cancelled.job_id, job.job_id);
        assert_eq!(jobs[0].status, ExportJobStatusDto::Cancelled);
    }

    #[test]
    fn bridge_export_progress_event_contains_job_id_and_retouch_count() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.1, y: 0.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 0.08,
                    feather: 0.25,
                    opacity: 0.9,
                },
            )
            .unwrap();
        let job = state
            .start_export(ExportRequestDto {
                image_ids: vec![1],
                output_dir: "exports".to_string(),
                format: "tiff".to_string(),
                quality: None,
                resolution_mode: ExportResolutionModeDto::Custom,
                resize: Some(ResizeDto {
                    width: 1600,
                    height: 1200,
                }),
            })
            .unwrap();

        state.mark_export_started(job.job_id).unwrap();
        let progress = state
            .mark_export_progress(job.job_id, 1, Some(1), Some("Exporting".to_string()))
            .unwrap();

        assert_eq!(progress.job_id, job.job_id);
        assert_eq!(progress.completed, 1);
        assert_eq!(progress.total, 1);
        assert_eq!(progress.current_image_id, Some(1));
        assert_eq!(progress.retouch_operation_count, 1);
    }

    #[test]
    fn bridge_export_error_returns_app_error() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);

        let err = state
            .start_export(ExportRequestDto {
                image_ids: vec![],
                output_dir: "exports".to_string(),
                format: "png".to_string(),
                quality: Some(90),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap_err();

        assert_eq!(err.code, "invalidExportRequest");
    }

    #[test]
    fn bridge_prepare_export_tasks_preserves_recipe_and_output_path() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_prepare_export"));
        let input_path = temp_root.join("scan_001.tiff");
        let output_dir = temp_root.join("exports");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path.clone()]);
        state.set_exposure(1, 0.75).unwrap();
        state.set_negative_inversion(1, true).unwrap();
        state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
            )
            .unwrap();
        state
            .set_color_mix_matrix(1, [[1.0, -0.2, 0.0], [0.0, 1.0, 0.0], [0.0, -0.1, 1.0]])
            .unwrap();
        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.1, y: 0.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 0.08,
                    feather: 0.25,
                    opacity: 0.9,
                },
            )
            .unwrap();

        let tasks = state
            .prepare_export_tasks(&ExportRequestDto {
                image_ids: vec![1],
                output_dir: output_dir.display().to_string(),
                format: "png".to_string(),
                quality: Some(83),
                resolution_mode: ExportResolutionModeDto::Custom,
                resize: Some(ResizeDto {
                    width: 1600,
                    height: 1200,
                }),
            })
            .unwrap();

        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].image_id, 1);
        assert_eq!(tasks[0].input_path, input_path);
        assert_eq!(
            tasks[0].output_path,
            output_dir.join("scan_001_tiff_positive.png")
        );
        assert_eq!(tasks[0].format, ExportImageFormat::Png);
        assert!(tasks[0].export_spec.high_quality_decode);
        assert_eq!(
            tasks[0].export_spec.resolution,
            ExportResolution::Custom {
                width: 1600,
                height: 1200
            }
        );
        assert_eq!(tasks[0].export_spec.jpeg_quality, 83);
        assert_eq!(
            tasks[0].roll_profile.stock_model.as_deref(),
            Some(silverturn_core::REGION_COLOR_NEGATIVE_STOCK_MODEL)
        );
        assert_eq!(
            tasks[0].roll_profile.image_region,
            Some([0.1, 0.2, 0.7, 0.6])
        );
        assert_eq!(
            tasks[0].roll_profile.unexposed_region,
            Some([0.0, 0.0, 0.08, 1.0])
        );
        assert_eq!(tasks[0].recipe.exposure_ev, 0.75);
        assert_eq!(
            tasks[0].recipe.color_mix_matrix,
            [[1.0, -0.2, 0.0], [0.0, 1.0, 0.0], [0.0, -0.1, 1.0]]
        );
        assert_eq!(tasks[0].recipe.clone_operations.len(), 1);

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_export_resolution_mode_maps_to_core_export_resolution() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_export_resolution"));
        let input_path = temp_root.join("scan_001.rw2");
        let output_dir = temp_root.join("exports");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);

        for (mode, expected) in [
            (ExportResolutionModeDto::Low, ExportResolution::Low),
            (ExportResolutionModeDto::Medium, ExportResolution::Medium),
            (ExportResolutionModeDto::High, ExportResolution::High),
            (
                ExportResolutionModeDto::Original,
                ExportResolution::Original,
            ),
        ] {
            let tasks = state
                .prepare_export_tasks(&ExportRequestDto {
                    image_ids: vec![1],
                    output_dir: output_dir.display().to_string(),
                    format: "png".to_string(),
                    quality: Some(90),
                    resolution_mode: mode,
                    resize: Some(ResizeDto {
                        width: 1600,
                        height: 1200,
                    }),
                })
                .unwrap();

            assert_eq!(tasks[0].export_spec.resolution, expected);
        }

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_preview_and_export_share_recipe_and_roll_profile() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_preview_export_parity"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        let output_dir = temp_root.join("exports");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path.clone()]);
        state.set_exposure(1, 0.65).unwrap();
        state.set_negative_inversion(1, true).unwrap();
        state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
            )
            .unwrap();
        state
            .set_color_mix_matrix(1, [[1.0, -0.15, 0.0], [0.0, 1.0, 0.0], [0.0, -0.05, 1.0]])
            .unwrap();
        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.2, y: 0.3 },
                    target: ImagePointDto { x: 0.5, y: 0.6 },
                    radius: 0.07,
                    feather: 0.3,
                    opacity: 0.8,
                },
            )
            .unwrap();

        let preview_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let preview_task = state
            .prepare_preview_task(&preview_request, &cache_root)
            .unwrap();
        let export_tasks = state
            .prepare_export_tasks(&ExportRequestDto {
                image_ids: vec![1],
                output_dir: output_dir.display().to_string(),
                format: "png".to_string(),
                quality: Some(90),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap();

        assert_eq!(export_tasks.len(), 1);
        assert_eq!(preview_task.input_path, input_path);
        assert_eq!(export_tasks[0].input_path, preview_task.input_path);
        assert_eq!(export_tasks[0].roll_profile, preview_task.roll_profile);
        assert_eq!(export_tasks[0].recipe, preview_task.recipe);
        assert_eq!(
            preview_task.roll_profile.stock_model.as_deref(),
            Some(silverturn_core::REGION_COLOR_NEGATIVE_STOCK_MODEL)
        );
        assert_eq!(preview_task.recipe.exposure_ev, 0.65);
        assert_eq!(
            preview_task.recipe.color_mix_matrix,
            [[1.0, -0.15, 0.0], [0.0, 1.0, 0.0], [0.0, -0.05, 1.0]]
        );
        assert_eq!(preview_task.recipe.clone_operations.len(), 1);

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_preview_and_export_share_neutral_negative_fallback() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_preview_export_neutral"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        let output_dir = temp_root.join("exports");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"fixture exists").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        state.set_negative_inversion(1, true).unwrap();

        let preview_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let preview_task = state
            .prepare_preview_task(&preview_request, &cache_root)
            .unwrap();
        let export_tasks = state
            .prepare_export_tasks(&ExportRequestDto {
                image_ids: vec![1],
                output_dir: output_dir.display().to_string(),
                format: "png".to_string(),
                quality: Some(90),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap();

        assert_eq!(export_tasks.len(), 1);
        assert_eq!(export_tasks[0].roll_profile, preview_task.roll_profile);
        assert_eq!(export_tasks[0].recipe, preview_task.recipe);
        assert_eq!(
            preview_task.roll_profile.stock_model.as_deref(),
            Some(silverturn_core::NEUTRAL_DENSITY_STOCK_MODEL)
        );

        let _ = std::fs::remove_dir_all(temp_root);
    }
    #[test]
    fn bridge_preview_task_reuses_identity_cache_file_without_rewriting() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_preview_cache_reuse"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        silverturn_app::export_tiff_16bit(
            &silverturn_core::ImageBuffer::synthetic_negative(24, 16),
            &input_path,
        )
        .unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let first_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let first_task = state
            .prepare_preview_task(&first_request, &cache_root)
            .unwrap();
        let first_rendered = execute_preview_task(&first_task).unwrap();
        let second_request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let second_task = state
            .prepare_preview_task(&second_request, &cache_root)
            .unwrap();
        let cached = cached_preview_file(&second_task).unwrap();
        let second_rendered = execute_preview_task(&second_task).unwrap();

        assert_ne!(first_request.preview_job_id, second_request.preview_job_id);
        assert_eq!(first_task.output_path, second_task.output_path);
        assert!(!first_rendered.cache_hit);
        assert!(cached.cache_hit);
        assert!(second_rendered.cache_hit);
        assert_eq!(second_rendered.width, 24);
        assert_eq!(second_rendered.height, 16);

        let _ = std::fs::remove_dir_all(temp_root);
    }
    #[test]
    fn bridge_execute_preview_task_writes_real_png() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_execute_preview"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        silverturn_app::export_tiff_16bit(
            &silverturn_core::ImageBuffer::synthetic_negative(24, 16),
            &input_path,
        )
        .unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let task = state.prepare_preview_task(&request, &cache_root).unwrap();
        let rendered = execute_preview_task(&task).unwrap();

        assert_eq!(rendered.path, task.output_path);
        assert!(rendered.path.exists());
        assert_eq!(rendered.width, 24);
        assert_eq!(rendered.height, 16);

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_execute_thumbnail_task_writes_small_real_png() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_execute_thumbnail"));
        let input_path = temp_root.join("scan_001.tiff");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        silverturn_app::export_tiff_16bit(
            &silverturn_core::ImageBuffer::synthetic_negative(640, 480),
            &input_path,
        )
        .unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let request = state.request_thumbnail(1).unwrap();
        let task = state.prepare_thumbnail_task(&request, &cache_root).unwrap();
        let rendered = execute_thumbnail_task(&task).unwrap();

        assert_eq!(rendered.path, task.output_path);
        assert!(rendered.path.exists());
        assert!(rendered.width <= 240 || rendered.height <= 240);

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_execute_preview_task_reports_preview_failed_for_decode_errors() {
        let temp_root =
            std::env::temp_dir().join(unique_name("silverturn_tauri_preview_decode_error"));
        let input_path = temp_root.join("broken.png");
        let cache_root = temp_root.join("cache");
        std::fs::create_dir_all(&temp_root).unwrap();
        std::fs::write(&input_path, b"not a png").unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let request = state.request_preview(1, PreviewSizeDto::Fit).unwrap();
        let task = state.prepare_preview_task(&request, &cache_root).unwrap();
        let err = execute_preview_task(&task).unwrap_err();

        assert_eq!(err.code, "previewFailed");
        assert!(err.message.to_ascii_lowercase().contains("png"));

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn bridge_execute_export_task_writes_output_file() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_tauri_execute_export"));
        let input_path = temp_root.join("scan_001.tiff");
        let output_dir = temp_root.join("exports");
        std::fs::create_dir_all(&temp_root).unwrap();
        silverturn_app::export_tiff_16bit(
            &silverturn_core::ImageBuffer::synthetic_negative(16, 12),
            &input_path,
        )
        .unwrap();

        let mut state = TauriBridgeState::new();
        state.replace_paths([input_path]);
        let tasks = state
            .prepare_export_tasks(&ExportRequestDto {
                image_ids: vec![1],
                output_dir: output_dir.display().to_string(),
                format: "png".to_string(),
                quality: Some(90),
                resolution_mode: ExportResolutionModeDto::Original,
                resize: None,
            })
            .unwrap();

        execute_export_task(&tasks[0]).unwrap();

        assert!(tasks[0].output_path.exists());
        assert!(tasks[0].output_path.with_extension("png.json").exists());

        let _ = std::fs::remove_dir_all(temp_root);
    }

    #[test]
    fn project_save_includes_schema_images_and_clone_operations() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state.set_exposure(1, 0.75).unwrap();
        state.set_negative_inversion(1, true).unwrap();
        state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
            )
            .unwrap();
        state
            .set_color_mix_matrix(1, [[1.0, -0.1, 0.0], [0.0, 1.0, -0.2], [-0.3, 0.0, 1.0]])
            .unwrap();
        state
            .set_clone_source(1, ImagePointDto { x: 0.1, y: 0.2 })
            .unwrap();
        state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.1, y: 0.2 },
                    target: ImagePointDto { x: 0.4, y: 0.6 },
                    radius: 0.08,
                    feather: 0.25,
                    opacity: 0.9,
                },
            )
            .unwrap();

        let project = state.project_file(Some(ProjectExportSettingsDto {
            scope: "all".to_string(),
            output_dir: "exports".to_string(),
            format: "png".to_string(),
            quality: Some(90),
            resolution_mode: ExportResolutionModeDto::Original,
            resize: None,
        }));

        assert_eq!(project.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(project.images.len(), 1);
        assert_eq!(project.recipes.len(), 1);
        assert_eq!(project.recipes[0].exposure, 0.75);
        assert!(project.recipes[0].negative_inversion);
        assert_eq!(
            project.recipes[0].color_mix_matrix,
            [[1.0, -0.1, 0.0], [0.0, 1.0, -0.2], [-0.3, 0.0, 1.0]]
        );
        assert_eq!(
            project.recipes[0].clone_source,
            Some(ImagePointDto { x: 0.1, y: 0.2 })
        );
        assert_eq!(project.recipes[0].retouch_operations.len(), 1);
        assert_eq!(project.export_settings.unwrap().format, "png");
    }

    #[test]
    fn project_save_then_load_roundtrip_preserves_retouch_operations() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state.set_exposure(1, -0.5).unwrap();
        state.set_negative_inversion(1, true).unwrap();
        state
            .set_inversion_regions(
                1,
                Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
            )
            .unwrap();
        state
            .set_color_mix_matrix(1, [[1.0, 0.0, -0.1], [-0.2, 1.0, 0.0], [0.0, -0.3, 1.0]])
            .unwrap();
        let operation = state
            .add_clone_operation(
                1,
                AddCloneOperationDto {
                    source: ImagePointDto { x: 0.2, y: 0.3 },
                    target: ImagePointDto { x: 0.5, y: 0.7 },
                    radius: 0.12,
                    feather: 0.15,
                    opacity: 0.8,
                },
            )
            .unwrap()
            .operation
            .unwrap();
        let json = state.project_json(None).unwrap();

        let mut loaded = TauriBridgeState::new();
        let result = loaded
            .load_project_json(&json, Some("project.silverturn.json".to_string()))
            .unwrap();
        let operations = loaded.list_retouch_operations(1).unwrap();

        assert_eq!(result.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(result.images.len(), 1);
        assert_eq!(result.recipes[0].exposure, -0.5);
        assert!(result.recipes[0].negative_inversion);
        assert!(loaded.negative_inversion(1).unwrap());
        assert_eq!(
            result.recipes[0].image_region,
            Some(ImageRectDto {
                x: 0.1,
                y: 0.2,
                width: 0.7,
                height: 0.6
            })
        );
        assert_eq!(
            result.recipes[0].base_region,
            Some(ImageRectDto {
                x: 0.0,
                y: 0.0,
                width: 0.08,
                height: 1.0
            })
        );
        assert_eq!(
            result.recipes[0].color_mix_matrix,
            [[1.0, 0.0, -0.1], [-0.2, 1.0, 0.0], [0.0, -0.3, 1.0]]
        );
        assert_eq!(
            loaded.color_mix_matrix(1).unwrap(),
            result.recipes[0].color_mix_matrix
        );
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0].id, operation.id);
        assert_eq!(operations[0].image_id, 1);
        assert!(!result.is_dirty);
    }

    #[test]
    fn project_load_handles_missing_images_without_failing() {
        let project = ProjectFileV1 {
            schema_version: PROJECT_SCHEMA_VERSION,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
            images: vec![ProjectImageRecordV1 {
                project_image_id: "stable-1".to_string(),
                path: "__missing_silverturn_fixture__.rw2".to_string(),
                original_index: 0,
                source_revision: "missing".to_string(),
            }],
            recipes: vec![ProjectEditRecipeV1 {
                project_image_id: "stable-1".to_string(),
                exposure: 0.25,
                negative_inversion: true,
                image_region: Some(ImageRectDto {
                    x: 0.1,
                    y: 0.2,
                    width: 0.7,
                    height: 0.6,
                }),
                base_region: Some(ImageRectDto {
                    x: 0.0,
                    y: 0.0,
                    width: 0.08,
                    height: 1.0,
                }),
                color_mix_matrix: [[1.0, -0.1, 0.0], [0.0, 1.0, -0.2], [0.0, 0.0, 1.0]],
                render_preset: RenderPresetDto::default(),
                wb_density_policy: WbDensityPolicyDto::default(),
                clone_source: None,
                retouch_operations: Vec::new(),
            }],
            export_settings: None,
        };
        let mut state = TauriBridgeState::new();

        let result = state.load_project_file(project, None).unwrap();

        assert_eq!(result.images.len(), 1);
        assert!(result.images[0].missing);
        assert_eq!(result.missing_image_ids, vec![1]);
        assert_eq!(result.recipes[0].exposure, 0.25);
        assert!(result.recipes[0].negative_inversion);
        assert_eq!(
            result.recipes[0].color_mix_matrix,
            [[1.0, -0.1, 0.0], [0.0, 1.0, -0.2], [0.0, 0.0, 1.0]]
        );
    }

    #[test]
    fn gpu_status_dto_marks_fallback_as_cpu() {
        let status = GpuStatusDto::from_trace(GpuTraceRecord {
            function_name: "RenderEngine::display_ready_clone_with_gpu".to_string(),
            shader_name: "display_srgb".to_string(),
            requested_backend: "d3d12".to_string(),
            processing_backend: "d3d12".to_string(),
            export_backend: "d3d12".to_string(),
            display_backend: "d3d12".to_string(),
            upload_bytes: 1024,
            readback_bytes: 512,
            kernel_count: 1,
            fallback_entered: true,
            fallback_reason: Some("D3D12 display transform failed".to_string()),
            ..GpuTraceRecord::default()
        });

        assert_eq!(status.requested_backend, "d3d12");
        assert_eq!(status.actual_backend, "cpu");
        assert!(status.fallback_entered);
        assert_eq!(
            status.fallback_reason.as_deref(),
            Some("D3D12 display transform failed")
        );
    }
    #[test]
    fn app_error_codes_are_stable_for_ui_contracts() {
        assert_eq!(AppErrorDto::invalid_image_id(7).code, "invalidImageId");
        assert_eq!(AppErrorDto::invalid_operation(8).code, "invalidOperation");
        assert_eq!(
            AppErrorDto::invalid_export_request("bad").code,
            "invalidExportRequest"
        );
        assert_eq!(AppErrorDto::invalid_export_job(9).code, "invalidExportJob");
        assert_eq!(AppErrorDto::export_failed("bad").code, "exportFailed");
        assert_eq!(AppErrorDto::preview_failed("bad").code, "previewFailed");
        assert_eq!(
            AppErrorDto::project_load_failed("bad").code,
            "projectLoadFailed"
        );
        assert_eq!(
            AppErrorDto::project_save_failed("bad").code,
            "projectSaveFailed"
        );
        assert_eq!(
            AppErrorDto::unsupported_project_version(99).code,
            "unsupportedProjectVersion"
        );
    }

    #[test]
    fn project_load_unknown_schema_version_returns_error() {
        let project = ProjectFileV1 {
            schema_version: 999,
            created_at: "1".to_string(),
            updated_at: "1".to_string(),
            images: Vec::new(),
            recipes: Vec::new(),
            export_settings: None,
        };
        let mut state = TauriBridgeState::new();

        let err = state.load_project_file(project, None).unwrap_err();

        assert_eq!(err.code, "unsupportedProjectVersion");
    }

    #[test]
    fn project_new_clears_state_and_dirty_flag() {
        let mut state = TauriBridgeState::new();
        state.replace_paths([PathBuf::from("scan_001.rw2")]);
        state.set_exposure(1, 0.5).unwrap();
        state.set_negative_inversion(1, true).unwrap();

        let result = state.new_project();

        assert!(result.images.is_empty());
        assert!(state.list_images().is_empty());
        assert_eq!(state.project_status(), (false, None));
    }
}
