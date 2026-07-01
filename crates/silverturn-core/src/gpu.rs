use serde::{Deserialize, Serialize};
use std::mem::size_of;
use std::str::FromStr;
use std::sync::Mutex;
use std::time::Instant;

use crate::color::color_space::linear_to_srgb;
use crate::{
    ColorSpace, FilmNoiseReductionSettings, GamutMode, ImageBuffer, NoisePreset,
    PositiveRenderSettings, ToneCurveMode,
};

const REC2020_TO_LINEAR_SRGB: [[f32; 3]; 3] = [
    [1.660491, -0.5876411, -0.07284987],
    [-0.12455047, 1.1328999, -0.008349423],
    [-0.018150762, -0.1005789, 1.1187297],
];
const CPU_IMAGE_CHANNELS: usize = 3;
const GPU_RGBA32F_CHANNELS: usize = 4;
const GPU_RGBA32F_TEXTURE_FORMAT: &str =
    "StructuredBuffer<float4> RGBA32Float, DXGI_FORMAT_UNKNOWN buffer";

#[cfg(windows)]
mod cuda_driver;
#[cfg(windows)]
mod d3d12_smoke;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuMode {
    Auto,
    Off,
    Custom,
}

impl GpuMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Off => "off",
            Self::Custom => "custom",
        }
    }
}

impl Default for GpuMode {
    fn default() -> Self {
        Self::Auto
    }
}

impl FromStr for GpuMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "off" => Ok(Self::Off),
            "custom" => Ok(Self::Custom),
            other => Err(format!("unsupported gpu mode: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuApiBackend {
    Auto,
    Cpu,
    D3d12,
    Cuda,
    Metal,
}

impl GpuApiBackend {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::D3d12 => "d3d12",
            Self::Cuda => "cuda",
            Self::Metal => "metal",
        }
    }
}

impl Default for GpuApiBackend {
    fn default() -> Self {
        Self::Auto
    }
}

impl FromStr for GpuApiBackend {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "cpu" => Ok(Self::Cpu),
            "d3d12" | "direct3d12" | "direct3d_12" => Ok(Self::D3d12),
            "cuda" => Ok(Self::Cuda),
            "metal" => Ok(Self::Metal),
            other => Err(format!("unsupported processing backend: {other}")),
        }
    }
}

pub trait GpuBackend {
    fn api_backend(&self) -> GpuApiBackend;
    fn name(&self) -> &'static str;
    fn production_ready(&self) -> bool;
    fn identity_self_test(&self, _config: &GpuSelectionConfig) -> GpuSmokeTestResult {
        GpuSmokeTestResult {
            backend: self.api_backend().label().to_string(),
            adapter_name: self.name().to_string(),
            adapter_vendor: "unimplemented".to_string(),
            input_len: 0,
            mean_abs_error: 0.0,
            max_abs_error: 0.0,
            p99_abs_error: 0.0,
            elapsed_ms: 0,
            passed: false,
            skipped_reason: Some(format!(
                "{} backend is a future production target and is not implemented yet.",
                self.name()
            )),
            error: None,
        }
    }
}

pub struct MetalBackendStub;

impl GpuBackend for MetalBackendStub {
    fn api_backend(&self) -> GpuApiBackend {
        GpuApiBackend::Metal
    }

    fn name(&self) -> &'static str {
        "metal"
    }

    fn production_ready(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuDeviceType {
    Cpu,
    Integrated,
    Discrete,
    Unknown,
}

impl GpuDeviceType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Integrated => "integrated",
            Self::Discrete => "discrete",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileSizeSetting {
    Auto,
    Fixed(u32),
}

impl Default for TileSizeSetting {
    fn default() -> Self {
        Self::Auto
    }
}

impl TileSizeSetting {
    pub fn resolved(self, image_width: u32, image_height: u32) -> u32 {
        match self {
            Self::Auto => {
                let long_edge = image_width.max(image_height);
                if long_edge >= 8_000 {
                    2048
                } else {
                    1024
                }
            }
            Self::Fixed(value) => value.max(128),
        }
    }
}

impl FromStr for TileSizeSetting {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        let parsed = value
            .parse::<u32>()
            .map_err(|_| format!("invalid tile size: {value}"))?;
        if parsed == 0 {
            return Err("tile size must be auto or a positive integer".to_string());
        }
        Ok(Self::Fixed(parsed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileHaloSetting {
    Auto,
    Fixed(u32),
}

impl Default for TileHaloSetting {
    fn default() -> Self {
        Self::Auto
    }
}

impl TileHaloSetting {
    pub fn resolved(self, denoise_radius: u32) -> u32 {
        match self {
            Self::Auto => denoise_radius.saturating_add(2),
            Self::Fixed(value) => value,
        }
    }
}

impl FromStr for TileHaloSetting {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        let parsed = value
            .parse::<u32>()
            .map_err(|_| format!("invalid tile halo: {value}"))?;
        Ok(Self::Fixed(parsed))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuSelectionConfig {
    pub gpu_mode: GpuMode,
    pub use_gpu_display: bool,
    pub use_gpu_processing: bool,
    pub use_gpu_export: bool,
    pub debug_gpu_identity: bool,
    pub processing_backend: GpuApiBackend,
    pub export_backend: GpuApiBackend,
    pub display_backend: GpuApiBackend,
    pub gpu_index: Option<usize>,
    #[serde(default)]
    pub selected_d3d12_identity: Option<D3d12AdapterIdentity>,
    #[serde(default)]
    pub selected_cuda_identity: Option<CudaAdapterIdentity>,
    pub prefer_high_performance_gpu: bool,
    pub force_gpu_name: Option<String>,
    pub tile_size: TileSizeSetting,
    pub tile_halo: TileHaloSetting,
}

impl Default for GpuSelectionConfig {
    fn default() -> Self {
        Self {
            gpu_mode: GpuMode::Auto,
            use_gpu_display: true,
            use_gpu_processing: true,
            use_gpu_export: true,
            debug_gpu_identity: false,
            processing_backend: GpuApiBackend::Auto,
            export_backend: GpuApiBackend::Auto,
            display_backend: GpuApiBackend::Auto,
            gpu_index: None,
            selected_d3d12_identity: None,
            selected_cuda_identity: None,
            prefer_high_performance_gpu: true,
            force_gpu_name: None,
            tile_size: TileSizeSetting::Auto,
            tile_halo: TileHaloSetting::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuDeviceInfo {
    pub index: usize,
    pub name: String,
    pub vendor: String,
    pub device_type: GpuDeviceType,
    pub api_backend: GpuApiBackend,
    pub is_integrated: bool,
    pub is_discrete: bool,
    pub memory_total_mb: Option<u64>,
    pub memory_available_mb: Option<u64>,
    #[serde(default)]
    pub adapter_luid_low: Option<u32>,
    #[serde(default)]
    pub adapter_luid_high: Option<i32>,
    #[serde(default)]
    pub vendor_id: Option<u32>,
    #[serde(default)]
    pub device_id: Option<u32>,
    #[serde(default)]
    pub subsystem_id: Option<u32>,
    #[serde(default)]
    pub revision: Option<u32>,
    #[serde(default)]
    pub dedicated_video_memory_bytes: Option<u64>,
    #[serde(default)]
    pub is_software_adapter: bool,
    #[serde(default)]
    pub cuda_ordinal: Option<i32>,
    #[serde(default)]
    pub cuda_uuid: Option<String>,
    #[serde(default)]
    pub cuda_luid: Option<String>,
    #[serde(default)]
    pub cuda_device_node_mask: Option<u32>,
}

impl GpuDeviceInfo {
    fn cpu_reference() -> Self {
        Self {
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
        }
    }

    pub fn d3d12_identity(&self) -> Option<D3d12AdapterIdentity> {
        if self.api_backend != GpuApiBackend::D3d12 {
            return None;
        }
        Some(D3d12AdapterIdentity {
            name: self.name.clone(),
            vendor_id: self.vendor_id?,
            device_id: self.device_id?,
            subsystem_id: self.subsystem_id,
            revision: self.revision,
            adapter_luid_low: self.adapter_luid_low?,
            adapter_luid_high: self.adapter_luid_high?,
            dedicated_video_memory_bytes: self.dedicated_video_memory_bytes?,
            is_software_adapter: self.is_software_adapter,
        })
    }

    pub fn cuda_identity(&self) -> Option<CudaAdapterIdentity> {
        if self.api_backend != GpuApiBackend::Cuda {
            return None;
        }
        Some(CudaAdapterIdentity {
            name: self.name.clone(),
            ordinal: self.cuda_ordinal.unwrap_or(self.index as i32),
            uuid: self.cuda_uuid.clone(),
            luid: self.cuda_luid.clone(),
            device_node_mask: self.cuda_device_node_mask,
            total_memory_bytes: self.dedicated_video_memory_bytes,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct D3d12AdapterIdentity {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub subsystem_id: Option<u32>,
    pub revision: Option<u32>,
    pub adapter_luid_low: u32,
    pub adapter_luid_high: i32,
    pub dedicated_video_memory_bytes: u64,
    pub is_software_adapter: bool,
}

impl D3d12AdapterIdentity {
    pub fn luid_label(&self) -> String {
        format!(
            "{:08X}:{:08X}",
            self.adapter_luid_high as u32, self.adapter_luid_low
        )
    }

    pub fn stable_label(&self) -> String {
        format!(
            "{} vendor=0x{:04X} device=0x{:04X} luid={}",
            self.name,
            self.vendor_id,
            self.device_id,
            self.luid_label()
        )
    }

    pub fn matches_runtime_luid(&self, other: &Self) -> bool {
        self.adapter_luid_low == other.adapter_luid_low
            && self.adapter_luid_high == other.adapter_luid_high
    }

    pub fn matches_stable_identity(&self, other: &Self) -> bool {
        self.vendor_id == other.vendor_id
            && self.device_id == other.device_id
            && self.name == other.name
            && self.dedicated_video_memory_bytes == other.dedicated_video_memory_bytes
            && self.is_software_adapter == other.is_software_adapter
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CudaAdapterIdentity {
    pub name: String,
    pub ordinal: i32,
    pub uuid: Option<String>,
    pub luid: Option<String>,
    pub device_node_mask: Option<u32>,
    pub total_memory_bytes: Option<u64>,
}

impl CudaAdapterIdentity {
    pub fn stable_label(&self) -> String {
        format!(
            "{} ordinal={} uuid={} luid={} total_memory_bytes={}",
            self.name,
            self.ordinal,
            self.uuid.as_deref().unwrap_or("unknown"),
            self.luid.as_deref().unwrap_or("unknown"),
            self.total_memory_bytes
                .map(|value| value.to_string())
                .unwrap_or_else(|| "unknown".to_string())
        )
    }

    pub fn matches_runtime_identity(&self, other: &Self) -> bool {
        if let (Some(left), Some(right)) = (self.uuid.as_deref(), other.uuid.as_deref()) {
            return left.eq_ignore_ascii_case(right);
        }
        if let (Some(left), Some(right)) = (self.luid.as_deref(), other.luid.as_deref()) {
            return left.eq_ignore_ascii_case(right);
        }
        self.ordinal == other.ordinal
            && self.name == other.name
            && self.total_memory_bytes == other.total_memory_bytes
    }

    pub fn matches_stable_identity(&self, other: &Self) -> bool {
        self.name == other.name && self.total_memory_bytes == other.total_memory_bytes
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuTraceRecord {
    pub function_name: String,
    pub shader_name: String,
    #[serde(default)]
    pub requested_backend: String,
    #[serde(default)]
    pub gpu_mode: String,
    #[serde(default)]
    pub use_gpu_display: bool,
    #[serde(default)]
    pub use_gpu_processing: bool,
    #[serde(default)]
    pub use_gpu_export: bool,
    #[serde(default)]
    pub processing_backend: String,
    #[serde(default)]
    pub export_backend: String,
    #[serde(default)]
    pub display_backend: String,
    #[serde(default)]
    pub gpu_index: Option<usize>,
    #[serde(default)]
    pub force_gpu_name: Option<String>,
    #[serde(default)]
    pub selected_d3d12_identity: Option<D3d12AdapterIdentity>,
    pub selected_adapter: Option<D3d12AdapterIdentity>,
    pub actual_adapter: Option<D3d12AdapterIdentity>,
    #[serde(default)]
    pub selected_cuda_adapter: Option<CudaAdapterIdentity>,
    #[serde(default)]
    pub actual_cuda_adapter: Option<CudaAdapterIdentity>,
    pub input_width: Option<u32>,
    pub input_height: Option<u32>,
    pub input_channels: Option<u32>,
    pub input_format: String,
    pub upload_bytes: u64,
    pub default_heap_bytes: u64,
    pub readback_bytes: u64,
    pub queue_type: String,
    pub dispatch_group_count: u32,
    pub cpu_upload_ms: Option<f64>,
    pub cpu_submit_wait_ms: Option<f64>,
    pub gpu_timestamp_ms: Option<f64>,
    #[serde(default)]
    pub real_cuda_gpu_ms: Option<f64>,
    pub cpu_readback_ms: Option<f64>,
    pub memory_budget_before_bytes: Option<u64>,
    pub memory_current_before_bytes: Option<u64>,
    pub memory_available_before_bytes: Option<u64>,
    pub memory_budget_after_bytes: Option<u64>,
    pub memory_current_after_bytes: Option<u64>,
    pub memory_available_after_bytes: Option<u64>,
    #[serde(default)]
    pub cuda_memory_free_before_bytes: Option<u64>,
    #[serde(default)]
    pub cuda_memory_total_before_bytes: Option<u64>,
    #[serde(default)]
    pub cuda_memory_free_after_bytes: Option<u64>,
    #[serde(default)]
    pub cuda_memory_total_after_bytes: Option<u64>,
    #[serde(default)]
    pub cuda_pipeline_cache_used: bool,
    #[serde(default)]
    pub cuda_smoke_wrapper_used: bool,
    #[serde(default)]
    pub cuda_device_resident_chain_used: bool,
    #[serde(default)]
    pub intermediate_readback_count: u32,
    #[serde(default)]
    pub kernel_count: u32,
    pub fallback_entered: bool,
    pub fallback_reason: Option<String>,
}

static LAST_GPU_TRACE: Mutex<Option<GpuTraceRecord>> = Mutex::new(None);

pub(crate) fn populate_trace_config(
    record: &mut GpuTraceRecord,
    config: &GpuSelectionConfig,
    requested_backend: GpuApiBackend,
) {
    record.requested_backend = requested_backend.label().to_string();
    record.gpu_mode = config.gpu_mode.label().to_string();
    record.use_gpu_display = config.use_gpu_display;
    record.use_gpu_processing = config.use_gpu_processing;
    record.use_gpu_export = config.use_gpu_export;
    record.processing_backend = config.processing_backend.label().to_string();
    record.export_backend = config.export_backend.label().to_string();
    record.display_backend = config.display_backend.label().to_string();
    record.gpu_index = config.gpu_index;
    record.force_gpu_name = config.force_gpu_name.clone();
    record.selected_d3d12_identity = config.selected_d3d12_identity.clone();
    if record.selected_cuda_adapter.is_none() {
        record.selected_cuda_adapter = config.selected_cuda_identity.clone();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuSelectionDiagnostics {
    pub gpu_mode: String,
    pub use_gpu_display: bool,
    pub use_gpu_processing: bool,
    pub use_gpu_export: bool,
    pub debug_gpu_identity: bool,
    pub processing_backend: String,
    pub export_backend: String,
    pub display_backend: String,
    pub selected_gpu_name: String,
    pub selected_gpu_vendor: String,
    pub selected_gpu_type: String,
    pub is_integrated: bool,
    pub is_discrete: bool,
    pub api_backend: String,
    pub fallback_used: bool,
    pub fallback_reason: String,
    pub gpu_memory_total_mb: Option<u64>,
    pub gpu_memory_used_estimate_mb: u64,
    pub tile_size: u32,
    pub tile_halo: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GpuPerformanceTimings {
    pub load_ms: u64,
    pub decode_ms: u64,
    pub normalize_ms: u64,
    pub base_estimation_ms: u64,
    pub density_log_ms: u64,
    pub percentile_ms: u64,
    pub density_mapping_ms: u64,
    pub noise_reduction_ms: u64,
    pub render_ms: u64,
    pub srgb_encode_ms: u64,
    pub upload_ms: u64,
    pub download_or_copy_ms: u64,
    pub encode_output_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuGpuCompareDiagnostics {
    pub enabled: bool,
    pub compared_stage: String,
    pub backend: String,
    pub adapter_name: String,
    pub mean_abs_error_final: f32,
    pub max_abs_error_final: f32,
    pub p99_9_abs_error_final: f32,
    pub mean_abs_error_p_linear: f32,
    pub max_abs_error_p_linear: f32,
    pub p99_9_abs_error_p_linear: f32,
    pub mean_abs_error_p_denoised: f32,
    pub max_abs_error_p_denoised: f32,
    pub p99_9_abs_error_p_denoised: f32,
    pub mean_abs_error_p_gamut_mapped: f32,
    pub max_abs_error_p_gamut_mapped: f32,
    pub p99_9_abs_error_p_gamut_mapped: f32,
    pub mean_abs_error_d: f32,
    pub max_abs_error_d: f32,
    pub passed: bool,
    pub skipped_reason: Option<String>,
}

impl Default for CpuGpuCompareDiagnostics {
    fn default() -> Self {
        Self {
            enabled: false,
            compared_stage: String::new(),
            backend: String::new(),
            adapter_name: String::new(),
            mean_abs_error_final: 0.0,
            max_abs_error_final: 0.0,
            p99_9_abs_error_final: 0.0,
            mean_abs_error_p_linear: 0.0,
            max_abs_error_p_linear: 0.0,
            p99_9_abs_error_p_linear: 0.0,
            mean_abs_error_p_denoised: 0.0,
            max_abs_error_p_denoised: 0.0,
            p99_9_abs_error_p_denoised: 0.0,
            mean_abs_error_p_gamut_mapped: 0.0,
            max_abs_error_p_gamut_mapped: 0.0,
            p99_9_abs_error_p_gamut_mapped: 0.0,
            mean_abs_error_d: 0.0,
            max_abs_error_d: 0.0,
            passed: true,
            skipped_reason: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuSmokeTestResult {
    pub backend: String,
    pub adapter_name: String,
    pub adapter_vendor: String,
    pub input_len: usize,
    pub mean_abs_error: f32,
    pub max_abs_error: f32,
    pub p99_abs_error: f32,
    pub passed: bool,
    pub elapsed_ms: u64,
    pub skipped_reason: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GpuDensityMappingOutput {
    pub device: GpuDeviceInfo,
    pub p_linear: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuRenderSrgbOutput {
    pub device: GpuDeviceInfo,
    pub final_srgb: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuDisplaySrgbOutput {
    pub device: GpuDeviceInfo,
    pub final_srgb: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuIdentityOutput {
    pub device: GpuDeviceInfo,
    pub image: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuBayerProxyOutput {
    pub device: GpuDeviceInfo,
    pub proxy: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuNoiseReductionOutput {
    pub device: GpuDeviceInfo,
    pub p_denoised: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuDensityPipelineOutput {
    pub device: GpuDeviceInfo,
    pub p_linear: ImageBuffer,
    pub p_denoised: ImageBuffer,
    pub p_gamut_mapped: ImageBuffer,
    pub final_srgb: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuDensityPipelineProductionOutput {
    pub device: GpuDeviceInfo,
    pub p_gamut_mapped: ImageBuffer,
    pub final_srgb: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct GpuNeutralDensityProductionOutput {
    pub device: GpuDeviceInfo,
    pub image: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuStressTestOptions {
    pub backend: GpuApiBackend,
    pub adapter_name: Option<String>,
    pub adapter_luid_low: Option<u32>,
    pub adapter_luid_high: Option<i32>,
    pub seconds: u64,
    pub width: u32,
    pub height: u32,
    pub repeat: u32,
    pub hold_mb: Option<u64>,
}

impl Default for GpuStressTestOptions {
    fn default() -> Self {
        Self {
            backend: GpuApiBackend::D3d12,
            adapter_name: None,
            adapter_luid_low: None,
            adapter_luid_high: None,
            seconds: 15,
            width: 8192,
            height: 8192,
            repeat: 1000,
            hold_mb: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuStressTestResult {
    pub backend: String,
    pub selected_adapter: D3d12AdapterIdentity,
    pub actual_adapter: D3d12AdapterIdentity,
    pub adapter_match: bool,
    pub allocated_default_heap_bytes: u64,
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    pub repeat: u32,
    pub dispatch_group_count: u32,
    pub gpu_timestamp_ms: Option<f64>,
    pub cpu_upload_ms: f64,
    pub cpu_submit_wait_ms: f64,
    pub cpu_readback_ms: f64,
    pub memory_budget_before_bytes: u64,
    pub memory_current_before_bytes: u64,
    pub memory_available_before_bytes: u64,
    pub memory_budget_after_alloc_bytes: u64,
    pub memory_current_after_alloc_bytes: u64,
    pub memory_available_after_alloc_bytes: u64,
    pub memory_budget_after_finish_bytes: u64,
    pub memory_current_after_finish_bytes: u64,
    pub memory_available_after_finish_bytes: u64,
    pub verification_passed: bool,
    pub fallback_entered: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CudaStressTestResult {
    pub backend: String,
    pub adapter_name: String,
    pub adapter_vendor: String,
    pub adapter_ordinal: Option<i32>,
    pub adapter_uuid: Option<String>,
    pub adapter_luid: Option<String>,
    pub total_memory_bytes: Option<u64>,
    pub cuda_free_before_bytes: Option<u64>,
    pub cuda_total_before_bytes: Option<u64>,
    pub cuda_free_after_alloc_bytes: Option<u64>,
    pub cuda_total_after_alloc_bytes: Option<u64>,
    pub cuda_free_after_finish_bytes: Option<u64>,
    pub cuda_total_after_finish_bytes: Option<u64>,
    pub cuda_free_after_free_bytes: Option<u64>,
    pub cuda_total_after_free_bytes: Option<u64>,
    pub allocated_device_bytes: u64,
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    pub repeat: u32,
    pub dispatch_group_count: u32,
    pub real_cuda_gpu_ms: Option<f32>,
    pub cpu_upload_ms: f64,
    pub cpu_submit_wait_ms: f64,
    pub cpu_readback_ms: f64,
    pub verification_passed: bool,
    pub fallback_entered: bool,
}

#[derive(Debug, Clone)]
pub struct GpuFullDensityPipelineOutput {
    pub device: GpuDeviceInfo,
    pub density: ImageBuffer,
    pub p_linear: ImageBuffer,
    pub p_denoised: ImageBuffer,
    pub p_gamut_mapped: ImageBuffer,
    pub final_srgb: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CudaPipelineSelfTestResult {
    pub backend: String,
    pub adapter_name: String,
    pub adapter_vendor: String,
    pub adapter_ordinal: Option<i32>,
    pub adapter_uuid: Option<String>,
    pub adapter_luid: Option<String>,
    pub input_len: usize,
    pub mean_abs_error: f32,
    pub max_abs_error: f32,
    pub p99_abs_error: f32,
    pub passed: bool,
    pub elapsed_ms: u64,
    pub real_cuda_gpu_ms: Option<f32>,
    pub cpu_upload_ms: Option<f64>,
    pub cpu_submit_sync_ms: Option<f64>,
    pub cpu_readback_ms: Option<f64>,
    pub cuda_free_before_bytes: Option<u64>,
    pub cuda_total_before_bytes: Option<u64>,
    pub cuda_free_after_bytes: Option<u64>,
    pub cuda_total_after_bytes: Option<u64>,
    pub upload_bytes: u64,
    pub readback_bytes: u64,
    pub device_bytes: u64,
    pub intermediate_readback_count: u32,
    pub kernel_count: u32,
    pub cache_used: bool,
    pub smoke_wrapper_used: bool,
    pub device_resident_chain_used: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GpuNormalizeBaseLogOutput {
    pub device: GpuDeviceInfo,
    pub density: ImageBuffer,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NormalizeBaseLogParams {
    pub black: [f32; 3],
    pub base: [f32; 3],
    pub density_gains: [f32; 3],
    pub chroma_density_gain: f32,
    pub epsilon: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DensityMappingParams {
    pub black: [f32; 3],
    pub white: [f32; 3],
    pub epsilon: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RenderSrgbParams {
    pub tone_curve_mode: u32,
    pub gamut_mode: u32,
    pub render_contrast: f32,
    pub render_saturation: f32,
    pub epsilon: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NoiseReductionParams {
    pub width: u32,
    pub height: u32,
    pub radius: u32,
    pub luma_strength: f32,
    pub chroma_strength: f32,
    pub spatial_sigma: f32,
    pub range_sigma: f32,
    pub edge_protection: f32,
    pub epsilon: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct DensityPipelineParams {
    pub density: DensityMappingParams,
    pub noise: NoiseReductionParams,
    pub render: RenderSrgbParams,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct FullDensityPipelineParams {
    pub normalize: NormalizeBaseLogParams,
    pub density: DensityMappingParams,
    pub noise: NoiseReductionParams,
    pub render: RenderSrgbParams,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NeutralDensityParams {
    pub base: [f32; 3],
    pub black: [f32; 3],
    pub white: [f32; 3],
    pub gains: [f32; 3],
    pub soft_shoulder: f32,
    pub epsilon: f32,
}

pub fn list_available_gpus() -> Vec<GpuDeviceInfo> {
    let mut devices = vec![GpuDeviceInfo::cpu_reference()];
    devices.extend(enumerate_native_gpus().into_iter().enumerate().map(
        |(native_idx, mut device)| {
            device.index = native_idx + 1;
            device
        },
    ));
    devices
}

pub fn gpu_trace_enabled() -> bool {
    std::env::var("SILVERTURN_GPU_TRACE")
        .ok()
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub fn gpu_require_enabled() -> bool {
    std::env::var("SILVERTURN_GPU_REQUIRE")
        .ok()
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

pub fn gpu_stress_hold_mb_from_env() -> Option<u64> {
    std::env::var("SILVERTURN_GPU_STRESS_HOLD_MB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
}

pub(crate) fn record_gpu_trace(record: GpuTraceRecord) {
    if gpu_trace_enabled() {
        eprintln!(
            "silverturn::gpu_trace function={} shader={} requested_backend={} gpu_mode={} use_gpu_display={} use_gpu_processing={} use_gpu_export={} processing_backend={} export_backend={} display_backend={} gpu_index={:?} force_gpu_name={} selected_d3d12_identity={} selected={} actual={} selected_cuda={} actual_cuda={} input={}x{}x{} format={} upload_bytes={} default_heap_bytes={} readback_bytes={} intermediate_readbacks={} kernel_count={} queue={} groups={} gpu_timestamp_ms={:?} real_cuda_gpu_ms={:?} upload_ms={:?} submit_wait_ms={:?} readback_ms={:?} local_budget_before={:?} local_usage_before={:?} local_available_before={:?} local_budget_after={:?} local_usage_after={:?} local_available_after={:?} cuda_free_before={:?} cuda_total_before={:?} cuda_free_after={:?} cuda_total_after={:?} cuda_cache_used={} cuda_smoke_wrapper_used={} cuda_device_resident_chain={} fallback={} fallback_reason={}",
            record.function_name,
            record.shader_name,
            record.requested_backend.as_str(),
            record.gpu_mode.as_str(),
            record.use_gpu_display,
            record.use_gpu_processing,
            record.use_gpu_export,
            record.processing_backend.as_str(),
            record.export_backend.as_str(),
            record.display_backend.as_str(),
            record.gpu_index,
            record.force_gpu_name.as_deref().unwrap_or("none"),
            record
                .selected_d3d12_identity
                .as_ref()
                .map(D3d12AdapterIdentity::stable_label)
                .unwrap_or_else(|| "none".to_string()),
            record
                .selected_adapter
                .as_ref()
                .map(D3d12AdapterIdentity::stable_label)
                .unwrap_or_else(|| "none".to_string()),
            record
                .actual_adapter
                .as_ref()
                .map(D3d12AdapterIdentity::stable_label)
                .unwrap_or_else(|| "none".to_string()),
            record
                .selected_cuda_adapter
                .as_ref()
                .map(CudaAdapterIdentity::stable_label)
                .unwrap_or_else(|| "none".to_string()),
            record
                .actual_cuda_adapter
                .as_ref()
                .map(CudaAdapterIdentity::stable_label)
                .unwrap_or_else(|| "none".to_string()),
            record.input_width.unwrap_or(0),
            record.input_height.unwrap_or(0),
            record.input_channels.unwrap_or(0),
            record.input_format.as_str(),
            record.upload_bytes,
            record.default_heap_bytes,
            record.readback_bytes,
            record.intermediate_readback_count,
            record.kernel_count,
            record.queue_type.as_str(),
            record.dispatch_group_count,
            record.gpu_timestamp_ms,
            record.real_cuda_gpu_ms,
            record.cpu_upload_ms,
            record.cpu_submit_wait_ms,
            record.cpu_readback_ms,
            record.memory_budget_before_bytes,
            record.memory_current_before_bytes,
            record.memory_available_before_bytes,
            record.memory_budget_after_bytes,
            record.memory_current_after_bytes,
            record.memory_available_after_bytes,
            record.cuda_memory_free_before_bytes,
            record.cuda_memory_total_before_bytes,
            record.cuda_memory_free_after_bytes,
            record.cuda_memory_total_after_bytes,
            record.cuda_pipeline_cache_used,
            record.cuda_smoke_wrapper_used,
            record.cuda_device_resident_chain_used,
            record.fallback_entered,
            record.fallback_reason.as_deref().unwrap_or("")
        );
    }
    if let Ok(mut slot) = LAST_GPU_TRACE.lock() {
        *slot = Some(record);
    }
}

#[allow(dead_code)]
fn record_cuda_trace(
    config: &GpuSelectionConfig,
    function_name: &str,
    shader_name: &str,
    width: u32,
    height: u32,
    input_len: usize,
    stage_count: u32,
    elapsed_ms: u64,
) {
    let mut record = GpuTraceRecord {
        function_name: function_name.to_string(),
        shader_name: shader_name.to_string(),
        input_width: Some(width),
        input_height: Some(height),
        input_channels: Some(GPU_RGBA32F_CHANNELS as u32),
        input_format: "StructuredBuffer<float4> RGBA32Float CUDA device buffer".to_string(),
        upload_bytes: (input_len * size_of::<[f32; 4]>()) as u64,
        default_heap_bytes: (input_len * size_of::<[f32; 4]>() * stage_count as usize) as u64,
        readback_bytes: (input_len * size_of::<[f32; 4]>()) as u64,
        queue_type: "cuda".to_string(),
        dispatch_group_count: input_len.div_ceil(128) as u32,
        cpu_submit_wait_ms: Some(elapsed_ms as f64),
        gpu_timestamp_ms: None,
        real_cuda_gpu_ms: None,
        cuda_smoke_wrapper_used: shader_name.contains("basic"),
        cuda_device_resident_chain_used: shader_name.contains("device_resident"),
        intermediate_readback_count: stage_count.saturating_sub(1),
        kernel_count: stage_count,
        fallback_entered: false,
        ..GpuTraceRecord::default()
    };
    #[cfg(windows)]
    {
        if let Ok((identity, memory)) = cuda_driver::query_selected_cuda_status(config) {
            record.selected_cuda_adapter = Some(identity.clone());
            record.actual_cuda_adapter = Some(identity);
            record.cuda_memory_free_after_bytes = memory.free_bytes;
            record.cuda_memory_total_after_bytes = memory.total_bytes;
        }
    }
    populate_trace_config(&mut record, config, GpuApiBackend::Cuda);
    record_gpu_trace(record);
}

#[cfg(windows)]
fn record_cuda_production_trace(
    config: &GpuSelectionConfig,
    function_name: &str,
    shader_name: &str,
    width: u32,
    height: u32,
    input_len: usize,
    trace: &cuda_driver::CudaProductionTrace,
) {
    let mut record = GpuTraceRecord {
        function_name: function_name.to_string(),
        shader_name: shader_name.to_string(),
        input_width: Some(width),
        input_height: Some(height),
        input_channels: Some(GPU_RGBA32F_CHANNELS as u32),
        input_format: "StructuredBuffer<float4> RGBA32Float CUDA device buffer".to_string(),
        upload_bytes: trace.upload_bytes as u64,
        default_heap_bytes: trace.device_bytes as u64,
        readback_bytes: trace.readback_bytes as u64,
        queue_type: "cuda".to_string(),
        dispatch_group_count: input_len.div_ceil(128) as u32,
        cpu_upload_ms: trace.cpu_upload_ms,
        cpu_submit_wait_ms: trace.cpu_submit_sync_ms,
        cpu_readback_ms: trace.cpu_readback_ms,
        gpu_timestamp_ms: None,
        real_cuda_gpu_ms: trace.gpu_elapsed_ms.map(f64::from),
        selected_cuda_adapter: trace.identity.clone(),
        actual_cuda_adapter: trace.identity.clone(),
        cuda_memory_free_before_bytes: trace.memory_before.free_bytes,
        cuda_memory_total_before_bytes: trace.memory_before.total_bytes,
        cuda_memory_free_after_bytes: trace.memory_after.free_bytes,
        cuda_memory_total_after_bytes: trace.memory_after.total_bytes,
        cuda_pipeline_cache_used: trace.cache_used,
        cuda_smoke_wrapper_used: trace.smoke_wrapper_used,
        cuda_device_resident_chain_used: trace.device_resident_chain_used,
        intermediate_readback_count: trace.intermediate_readback_count,
        kernel_count: trace.kernel_count,
        fallback_entered: false,
        ..GpuTraceRecord::default()
    };
    populate_trace_config(&mut record, config, GpuApiBackend::Cuda);
    record_gpu_trace(record);
}

pub fn last_gpu_trace_snapshot() -> Option<GpuTraceRecord> {
    LAST_GPU_TRACE.lock().ok().and_then(|slot| slot.clone())
}

pub fn gpu_config_snapshot_label(config: Option<&GpuSelectionConfig>) -> String {
    let Some(config) = config else {
        return "gpu_config=None".to_string();
    };
    format!(
        "gpu_mode={} use_gpu_display={} use_gpu_processing={} use_gpu_export={} processing_backend={} export_backend={} display_backend={} gpu_index={:?} force_gpu_name={} selected_d3d12_identity={} selected_cuda_identity={}",
        config.gpu_mode.label(),
        config.use_gpu_display,
        config.use_gpu_processing,
        config.use_gpu_export,
        config.processing_backend.label(),
        config.export_backend.label(),
        config.display_backend.label(),
        config.gpu_index,
        config.force_gpu_name.as_deref().unwrap_or("none"),
        config
            .selected_d3d12_identity
            .as_ref()
            .map(D3d12AdapterIdentity::stable_label)
            .unwrap_or_else(|| "none".to_string()),
        config
            .selected_cuda_identity
            .as_ref()
            .map(CudaAdapterIdentity::stable_label)
            .unwrap_or_else(|| "none".to_string())
    )
}

pub fn log_gpu_config_snapshot(context: &str, config: Option<&GpuSelectionConfig>) {
    if gpu_trace_enabled() {
        eprintln!(
            "silverturn::gpu_config context={} {}",
            context,
            gpu_config_snapshot_label(config)
        );
    }
}

pub fn log_gpu_fallback(
    function_name: &str,
    requested_backend: GpuApiBackend,
    requested_adapter: Option<&D3d12AdapterIdentity>,
    actual_adapter: Option<&D3d12AdapterIdentity>,
    failure_reason: &str,
) {
    eprintln!(
        "silverturn::gpu_fallback function={} requested_backend={} requested_adapter={} actual_adapter={} failure_reason=\"{}\" cpu_fallback_entered=true",
        function_name,
        requested_backend.label(),
        requested_adapter
            .map(D3d12AdapterIdentity::stable_label)
            .unwrap_or_else(|| "none".to_string()),
        actual_adapter
            .map(D3d12AdapterIdentity::stable_label)
            .unwrap_or_else(|| "none".to_string()),
        failure_reason
    );
    let mut record = GpuTraceRecord {
        function_name: function_name.to_string(),
        shader_name: "fallback".to_string(),
        requested_backend: requested_backend.label().to_string(),
        selected_adapter: requested_adapter.cloned(),
        selected_d3d12_identity: requested_adapter.cloned(),
        actual_adapter: actual_adapter.cloned(),
        fallback_entered: true,
        fallback_reason: Some(failure_reason.to_string()),
        ..GpuTraceRecord::default()
    };
    record.processing_backend = requested_backend.label().to_string();
    record_gpu_trace(record);
}

pub fn preferred_d3d12_gpu_config() -> Option<GpuSelectionConfig> {
    preferred_d3d12_gpu_config_from_devices(&list_available_gpus())
}

pub fn preferred_d3d12_gpu_config_from_devices(
    devices: &[GpuDeviceInfo],
) -> Option<GpuSelectionConfig> {
    let device = devices
        .iter()
        .filter(|device| device.api_backend == GpuApiBackend::D3d12)
        .max_by_key(|device| preferred_d3d12_rank(device))?;

    Some(GpuSelectionConfig {
        gpu_mode: GpuMode::Custom,
        processing_backend: GpuApiBackend::D3d12,
        export_backend: GpuApiBackend::D3d12,
        display_backend: GpuApiBackend::D3d12,
        gpu_index: Some(device.index),
        selected_d3d12_identity: device.d3d12_identity(),
        force_gpu_name: Some(device.name.clone()),
        prefer_high_performance_gpu: true,
        ..GpuSelectionConfig::default()
    })
}

fn preferred_d3d12_rank(device: &GpuDeviceInfo) -> (u64, u8, u8, u8, u64, usize) {
    let name = device.name.to_ascii_lowercase();
    let vendor = device.vendor.to_ascii_lowercase();
    let nvidia = vendor.contains("nvidia")
        || name.contains("nvidia")
        || name.contains("geforce")
        || name.contains("rtx")
        || name.contains("gtx");
    let high_performance = device.is_discrete || looks_like_high_performance_gpu(&device.name);
    let dedicated_mb = device
        .dedicated_video_memory_bytes
        .map(|bytes| bytes / (1024 * 1024))
        .or(device.memory_total_mb)
        .unwrap_or(0);
    let available_mb = device.memory_available_mb.unwrap_or(0).min(dedicated_mb);
    (
        available_mb,
        u8::from(nvidia),
        u8::from(device.is_discrete),
        u8::from(high_performance),
        dedicated_mb,
        usize::MAX.saturating_sub(device.index),
    )
}

pub fn run_gpu_smoke_test(config: &GpuSelectionConfig) -> GpuSmokeTestResult {
    let start = Instant::now();
    let normalize_input = build_normalize_base_log_smoke_input();
    let normalize_params = NormalizeBaseLogParams {
        black: [0.01, 0.015, 0.02],
        base: [0.72, 0.54, 0.38],
        density_gains: [1.0, 1.08, 0.96],
        chroma_density_gain: 1.12,
        epsilon: 1.0e-6,
    };
    let normalize_cpu_reference =
        normalize_base_log_cpu_reference(&normalize_input, normalize_params);
    let neutral_input = build_neutral_density_smoke_input();
    let neutral_params = NeutralDensityParams {
        base: [0.83, 0.62, 0.41],
        black: [0.02, 0.03, 0.04],
        white: [0.70, 0.76, 0.82],
        gains: [1.05, 0.97, 1.01],
        soft_shoulder: 0.35,
        epsilon: 1.0e-6,
    };
    let neutral_cpu_reference = neutral_density_cpu_reference(&neutral_input, neutral_params);
    let input = build_density_mapping_smoke_input();
    let params = DensityMappingParams {
        black: [0.10, 0.20, 0.15],
        white: [0.90, 1.10, 0.95],
        epsilon: 1.0e-6,
    };
    let cpu_reference = density_mapping_cpu_reference(&input, params);
    let bayer_mosaic = build_bayer_proxy_smoke_mosaic();
    let bayer_expected = build_bayer_proxy_smoke_reference();
    let bayer_filters = pack_bayer_filters([[0, 1], [1, 2]]);
    let display_input = build_display_srgb_smoke_input_rec2020();
    let display_expected = display_srgb_cpu_reference(&display_input, 1);
    let identity_input = build_identity_smoke_input_rgba32f();

    #[cfg(windows)]
    {
        match d3d12_smoke::run_identity_smoke(config, &identity_input).and_then(
            |(device, identity_gpu_output)| {
                let identity_diff = compare_float4_images(&identity_input, &identity_gpu_output);
                if identity_diff.max_abs_error > 0.0 {
                    return Err(format!(
                        "D3D12 RGBA32Float identity mismatch: max_abs_error={:.8}",
                        identity_diff.max_abs_error
                    ));
                }
                let (_, normalize_gpu_output) = d3d12_smoke::run_normalize_base_log_smoke(
                    config,
                    &normalize_input,
                    normalize_params,
                )?;
                let normalize_diff =
                    compare_float4_images(&normalize_cpu_reference, &normalize_gpu_output);
                let (_, neutral_gpu_output) = d3d12_smoke::run_neutral_density_production(
                    config,
                    &neutral_input,
                    neutral_params,
                )?;
                let neutral_diff =
                    compare_float4_images(&neutral_cpu_reference, &neutral_gpu_output);
                let (_, gpu_output) =
                    d3d12_smoke::run_density_mapping_smoke(config, &input, params)?;
                let density_diff = compare_float4_images(&cpu_reference, &gpu_output);
                let bayer_gpu = run_gpu_bayer_sensor_proxy(
                    config,
                    &bayer_mosaic,
                    4,
                    4,
                    Some([0, 0, 4, 4]),
                    bayer_filters,
                    Some(*b"RGBG"),
                    [0.0; 4],
                    4000.0,
                )?;
                let bayer_gpu_output =
                    image_to_gpu_rgba32f("gpu_self_test_bayer_proxy", &bayer_gpu.proxy);
                let bayer_diff = compare_float4_images(&bayer_expected, &bayer_gpu_output);
                let (_, display_gpu_output) =
                    d3d12_smoke::run_display_srgb_production(config, &display_input, 1)?;
                let display_diff = compare_float4_images(&display_expected, &display_gpu_output);
                Ok((
                    device,
                    identity_diff,
                    normalize_diff,
                    neutral_diff,
                    density_diff,
                    bayer_diff,
                    display_diff,
                ))
            },
        ) {
            Ok((
                device,
                identity_diff,
                normalize_diff,
                neutral_diff,
                density_diff,
                bayer_diff,
                display_diff,
            )) => {
                let mean_abs_error = identity_diff
                    .mean_abs_error
                    .max(normalize_diff.mean_abs_error)
                    .max(neutral_diff.mean_abs_error)
                    .max(density_diff.mean_abs_error)
                    .max(bayer_diff.mean_abs_error)
                    .max(display_diff.mean_abs_error);
                let max_abs_error = identity_diff
                    .max_abs_error
                    .max(normalize_diff.max_abs_error)
                    .max(neutral_diff.max_abs_error)
                    .max(density_diff.max_abs_error)
                    .max(bayer_diff.max_abs_error)
                    .max(display_diff.max_abs_error);
                let p99_abs_error = identity_diff
                    .p99_abs_error
                    .max(normalize_diff.p99_abs_error)
                    .max(neutral_diff.p99_abs_error)
                    .max(density_diff.p99_abs_error)
                    .max(bayer_diff.p99_abs_error)
                    .max(display_diff.p99_abs_error);
                GpuSmokeTestResult {
                    backend: GpuApiBackend::D3d12.label().to_string(),
                    adapter_name: device.name,
                    adapter_vendor: device.vendor,
                    input_len: input.len()
                        + normalize_input.len()
                        + neutral_input.len()
                        + bayer_mosaic.len()
                        + display_input.len()
                        + identity_input.len(),
                    mean_abs_error,
                    max_abs_error,
                    p99_abs_error,
                    passed: mean_abs_error <= 1.0e-5 && max_abs_error <= 1.0e-4,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    skipped_reason: None,
                    error: None,
                }
            }
            Err(err) => GpuSmokeTestResult {
                backend: GpuApiBackend::D3d12.label().to_string(),
                adapter_name: String::new(),
                adapter_vendor: String::new(),
                input_len: input.len()
                    + normalize_input.len()
                    + neutral_input.len()
                    + bayer_mosaic.len()
                    + display_input.len()
                    + identity_input.len(),
                mean_abs_error: 0.0,
                max_abs_error: 0.0,
                p99_abs_error: 0.0,
                passed: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
                skipped_reason: None,
                error: Some(err),
            },
        }
    }

    #[cfg(not(windows))]
    {
        let _ = cpu_reference;
        let _ = neutral_cpu_reference;
        let _ = neutral_input;
        let _ = bayer_mosaic;
        let _ = bayer_expected;
        let _ = bayer_filters;
        let _ = display_input;
        let _ = display_expected;
        let _ = identity_input;
        GpuSmokeTestResult {
            backend: GpuApiBackend::Cpu.label().to_string(),
            adapter_name: "CPU reference backend".to_string(),
            adapter_vendor: "SilverTurn".to_string(),
            input_len: input.len() + normalize_input.len(),
            mean_abs_error: 0.0,
            max_abs_error: 0.0,
            p99_abs_error: 0.0,
            passed: true,
            elapsed_ms: start.elapsed().as_millis() as u64,
            skipped_reason: Some("D3D12 GPU smoke test is only available on Windows.".to_string()),
            error: None,
        }
    }
}

pub fn run_gpu_adapter_self_test(
    config: &GpuSelectionConfig,
) -> Result<GpuStressTestResult, String> {
    let mut options = GpuStressTestOptions {
        seconds: 1,
        width: 2048,
        height: 2048,
        repeat: 32,
        hold_mb: Some(128),
        ..GpuStressTestOptions::default()
    };
    options.backend = GpuApiBackend::D3d12;
    if let Some(identity) = config.selected_d3d12_identity.as_ref() {
        options.adapter_luid_low = Some(identity.adapter_luid_low);
        options.adapter_luid_high = Some(identity.adapter_luid_high);
    } else if let Some(name) = config.force_gpu_name.clone() {
        options.adapter_name = Some(name);
    }
    run_gpu_stress_test(&options)
}

pub fn run_gpu_stress_test(options: &GpuStressTestOptions) -> Result<GpuStressTestResult, String> {
    if !matches!(options.backend, GpuApiBackend::D3d12 | GpuApiBackend::Auto) {
        return Err("GPU stress test currently supports the D3D12 backend only.".to_string());
    }

    #[cfg(windows)]
    {
        d3d12_smoke::run_stress_test(options)
    }

    #[cfg(not(windows))]
    {
        let _ = options;
        Err("D3D12 GPU stress test is only available on Windows.".to_string())
    }
}

pub fn run_cuda_stress_test(
    options: &GpuStressTestOptions,
) -> Result<CudaStressTestResult, String> {
    if !matches!(options.backend, GpuApiBackend::Cuda | GpuApiBackend::Auto) {
        return Err("CUDA stress test requires backend=cuda or backend=auto.".to_string());
    }

    #[cfg(windows)]
    {
        cuda_driver::run_stress_test(options)
    }

    #[cfg(not(windows))]
    {
        let _ = options;
        Err("CUDA stress test is only available on Windows.".to_string())
    }
}

pub fn run_cuda_smoke_test(config: &GpuSelectionConfig) -> GpuSmokeTestResult {
    let start = Instant::now();
    let normalize_input = build_normalize_base_log_smoke_input();
    let normalize_params = NormalizeBaseLogParams {
        black: [0.01, 0.015, 0.02],
        base: [0.72, 0.54, 0.38],
        density_gains: [1.0, 1.08, 0.96],
        chroma_density_gain: 1.12,
        epsilon: 1.0e-6,
    };
    let normalize_cpu_reference =
        normalize_base_log_cpu_reference(&normalize_input, normalize_params);
    let density_input = build_density_mapping_smoke_input();
    let density_params = DensityMappingParams {
        black: [0.10, 0.20, 0.15],
        white: [0.90, 1.10, 0.95],
        epsilon: 1.0e-6,
    };
    let density_cpu_reference = density_mapping_cpu_reference(&density_input, density_params);
    let neutral_input = build_neutral_density_smoke_input();
    let neutral_params = NeutralDensityParams {
        base: [0.83, 0.62, 0.41],
        black: [0.02, 0.03, 0.04],
        white: [0.70, 0.76, 0.82],
        gains: [1.05, 0.97, 1.01],
        soft_shoulder: 0.35,
        epsilon: 1.0e-6,
    };
    let neutral_cpu_reference = neutral_density_cpu_reference(&neutral_input, neutral_params);
    let render_input = build_render_srgb_smoke_input();
    let render_params = RenderSrgbParams {
        tone_curve_mode: 2,
        gamut_mode: 1,
        render_contrast: 1.08,
        render_saturation: 1.15,
        epsilon: 1.0e-6,
    };
    let render_cpu_reference = render_srgb_cpu_reference(&render_input, render_params);
    let display_input = build_display_srgb_smoke_input_rec2020();
    let display_cpu_reference = display_srgb_cpu_reference(&display_input, 1);
    let bayer_mosaic = build_bayer_proxy_smoke_mosaic();
    let bayer_expected = build_bayer_proxy_smoke_reference();
    let bayer_filters = pack_bayer_filters([[0, 1], [1, 2]]);
    let noise_input = build_noise_reduction_smoke_input(16, 16);
    let noise_params = NoiseReductionParams {
        width: 16,
        height: 16,
        radius: 5,
        luma_strength: 0.05,
        chroma_strength: 0.35,
        spatial_sigma: 1.5,
        range_sigma: 0.05,
        edge_protection: 1.0,
        epsilon: 1.0e-6,
    };
    let noise_cpu_reference = noise_reduction_cpu_reference(&noise_input, noise_params);
    let identity_input = build_identity_smoke_input_rgba32f();
    let input_len = normalize_input.len()
        + density_input.len()
        + neutral_input.len()
        + render_input.len()
        + display_input.len()
        + bayer_expected.len()
        + noise_input.len()
        + identity_input.len();

    #[cfg(windows)]
    {
        let mut cuda_config = config.clone();
        cuda_config.gpu_mode = GpuMode::Custom;
        cuda_config.processing_backend = GpuApiBackend::Cuda;
        cuda_config.display_backend = GpuApiBackend::Cuda;
        match cuda_driver::run_identity_smoke(&cuda_config, &identity_input).and_then(
            |(device, identity_cuda_output)| {
                let identity_diff = compare_float4_images(&identity_input, &identity_cuda_output);
                if identity_diff.max_abs_error > 0.0 {
                    return Err(format!(
                        "CUDA RGBA32Float identity mismatch: max_abs_error={:.8}",
                        identity_diff.max_abs_error
                    ));
                }
                let (_, normalize_cuda_output) = cuda_driver::run_normalize_base_log_smoke(
                    &cuda_config,
                    &normalize_input,
                    normalize_params,
                )?;
                let (_, density_cuda_output) = cuda_driver::run_density_mapping_smoke(
                    &cuda_config,
                    &density_input,
                    density_params,
                )?;
                let (_, neutral_cuda_output, _) =
                    cuda_driver::run_neutral_density_production_cached(
                        &cuda_config,
                        &neutral_input,
                        neutral_params,
                    )?;
                let (_, noise_cuda_output) =
                    cuda_driver::run_noise_reduction_smoke(&cuda_config, &noise_input, noise_params)?;
                let (_, render_cuda_output) =
                    cuda_driver::run_render_srgb_smoke(&cuda_config, &render_input, render_params)?;
                let (_, display_cuda_output, _) =
                    cuda_driver::run_display_srgb_production_cached(
                        &cuda_config,
                        &display_input,
                        1,
                    )?;
                let bayer_cuda = run_gpu_bayer_sensor_proxy(
                    &cuda_config,
                    &bayer_mosaic,
                    4,
                    4,
                    Some([0, 0, 4, 4]),
                    bayer_filters,
                    Some(*b"RGBG"),
                    [0.0; 4],
                    4000.0,
                )?;
                let bayer_cuda_output =
                    image_to_gpu_rgba32f("cuda_self_test_bayer_proxy", &bayer_cuda.proxy);
                Ok((
                    device,
                    identity_diff,
                    normalize_cuda_output,
                    density_cuda_output,
                    neutral_cuda_output,
                    noise_cuda_output,
                    render_cuda_output,
                    display_cuda_output,
                    bayer_cuda_output,
                ))
            },
        ) {
            Ok((
                device,
                identity_diff,
                normalize_cuda_output,
                density_cuda_output,
                neutral_cuda_output,
                noise_cuda_output,
                render_cuda_output,
                display_cuda_output,
                bayer_cuda_output,
            )) => {
                let normalize_diff =
                    compare_float4_images(&normalize_cpu_reference, &normalize_cuda_output);
                let density_diff =
                    compare_float4_images(&density_cpu_reference, &density_cuda_output);
                let neutral_diff =
                    compare_float4_images(&neutral_cpu_reference, &neutral_cuda_output);
                let noise_diff = compare_float4_images(&noise_cpu_reference, &noise_cuda_output);
                let render_diff = compare_float4_images(&render_cpu_reference, &render_cuda_output);
                let display_diff =
                    compare_float4_images(&display_cpu_reference, &display_cuda_output);
                let bayer_diff = compare_float4_images(&bayer_expected, &bayer_cuda_output);
                let mean_abs_error = identity_diff
                    .mean_abs_error
                    .max(normalize_diff.mean_abs_error)
                    .max(density_diff.mean_abs_error)
                    .max(neutral_diff.mean_abs_error)
                    .max(noise_diff.mean_abs_error)
                    .max(render_diff.mean_abs_error)
                    .max(display_diff.mean_abs_error)
                    .max(bayer_diff.mean_abs_error);
                let max_abs_error = identity_diff
                    .max_abs_error
                    .max(normalize_diff.max_abs_error)
                    .max(density_diff.max_abs_error)
                    .max(neutral_diff.max_abs_error)
                    .max(noise_diff.max_abs_error)
                    .max(render_diff.max_abs_error)
                    .max(display_diff.max_abs_error)
                    .max(bayer_diff.max_abs_error);
                let p99_abs_error = identity_diff
                    .p99_abs_error
                    .max(normalize_diff.p99_abs_error)
                    .max(density_diff.p99_abs_error)
                    .max(neutral_diff.p99_abs_error)
                    .max(noise_diff.p99_abs_error)
                    .max(render_diff.p99_abs_error)
                    .max(display_diff.p99_abs_error)
                    .max(bayer_diff.p99_abs_error);
                GpuSmokeTestResult {
                    backend: GpuApiBackend::Cuda.label().to_string(),
                    adapter_name: device.name,
                    adapter_vendor: device.vendor,
                    input_len,
                    mean_abs_error,
                    max_abs_error,
                    p99_abs_error,
                    passed: mean_abs_error <= 8.0e-4 && max_abs_error <= 8.0e-3,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    skipped_reason: None,
                    error: None,
                }
            }
            Err(err) => GpuSmokeTestResult {
                backend: GpuApiBackend::Cuda.label().to_string(),
                adapter_name: "none".to_string(),
                adapter_vendor: "NVIDIA".to_string(),
                input_len,
                mean_abs_error: f32::NAN,
                max_abs_error: f32::NAN,
                p99_abs_error: f32::NAN,
                passed: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
                skipped_reason: Some(
                    "CUDA normalize/base/log, density mapping, noise reduction, or render_srgb smoke test could not run."
                        .to_string(),
                ),
                error: Some(err),
            },
        }
    }

    #[cfg(not(windows))]
    {
        let _ = config;
        let _ = normalize_cpu_reference;
        let _ = density_cpu_reference;
        let _ = noise_cpu_reference;
        let _ = render_cpu_reference;
        GpuSmokeTestResult {
            backend: GpuApiBackend::Cuda.label().to_string(),
            adapter_name: "none".to_string(),
            adapter_vendor: "NVIDIA".to_string(),
            input_len,
            mean_abs_error: f32::NAN,
            max_abs_error: f32::NAN,
            p99_abs_error: f32::NAN,
            passed: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
            skipped_reason: Some(
                "CUDA smoke test is currently implemented only on Windows.".to_string(),
            ),
            error: None,
        }
    }
}

pub fn run_cuda_pipeline_self_test(config: &GpuSelectionConfig) -> CudaPipelineSelfTestResult {
    let start = Instant::now();
    let input = build_identity_smoke_input_rgba32f();
    let input_len = input.len();
    #[cfg(windows)]
    {
        let mut cuda_config = config.clone();
        cuda_config.gpu_mode = GpuMode::Custom;
        cuda_config.processing_backend = GpuApiBackend::Cuda;
        match cuda_driver::run_identity_cached(&cuda_config, &input) {
            Ok((device, output, trace)) => {
                let diff = compare_float4_images(&input, &output);
                let identity = trace.identity.clone();
                let mut record = GpuTraceRecord {
                    function_name: "run_cuda_pipeline_self_test".to_string(),
                    shader_name: "cuda_identity_cached_pipeline".to_string(),
                    input_width: Some(input_len as u32),
                    input_height: Some(1),
                    input_channels: Some(GPU_RGBA32F_CHANNELS as u32),
                    input_format: "StructuredBuffer<float4> RGBA32Float CUDA device buffer"
                        .to_string(),
                    upload_bytes: trace.upload_bytes,
                    default_heap_bytes: trace.device_bytes,
                    readback_bytes: trace.readback_bytes,
                    queue_type: "cuda".to_string(),
                    dispatch_group_count: input_len.div_ceil(128) as u32,
                    cpu_upload_ms: trace.cpu_upload_ms,
                    cpu_submit_wait_ms: trace.cpu_submit_sync_ms,
                    gpu_timestamp_ms: None,
                    real_cuda_gpu_ms: trace.gpu_elapsed_ms.map(f64::from),
                    cpu_readback_ms: trace.cpu_readback_ms,
                    cuda_memory_free_before_bytes: trace.memory_before.free_bytes,
                    cuda_memory_total_before_bytes: trace.memory_before.total_bytes,
                    cuda_memory_free_after_bytes: trace.memory_after.free_bytes,
                    cuda_memory_total_after_bytes: trace.memory_after.total_bytes,
                    cuda_pipeline_cache_used: trace.cache_used,
                    cuda_smoke_wrapper_used: trace.smoke_wrapper_used,
                    cuda_device_resident_chain_used: trace.device_resident_chain_used,
                    intermediate_readback_count: trace.intermediate_readback_count,
                    kernel_count: trace.kernel_count,
                    selected_cuda_adapter: identity.clone(),
                    actual_cuda_adapter: identity.clone(),
                    fallback_entered: false,
                    ..GpuTraceRecord::default()
                };
                populate_trace_config(&mut record, &cuda_config, GpuApiBackend::Cuda);
                record_gpu_trace(record);
                CudaPipelineSelfTestResult {
                    backend: GpuApiBackend::Cuda.label().to_string(),
                    adapter_name: device.name,
                    adapter_vendor: device.vendor,
                    adapter_ordinal: identity.as_ref().map(|value| value.ordinal),
                    adapter_uuid: identity.as_ref().and_then(|value| value.uuid.clone()),
                    adapter_luid: identity.as_ref().and_then(|value| value.luid.clone()),
                    input_len,
                    mean_abs_error: diff.mean_abs_error,
                    max_abs_error: diff.max_abs_error,
                    p99_abs_error: diff.p99_abs_error,
                    passed: diff.max_abs_error == 0.0,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    real_cuda_gpu_ms: trace.gpu_elapsed_ms,
                    cpu_upload_ms: trace.cpu_upload_ms,
                    cpu_submit_sync_ms: trace.cpu_submit_sync_ms,
                    cpu_readback_ms: trace.cpu_readback_ms,
                    cuda_free_before_bytes: trace.memory_before.free_bytes,
                    cuda_total_before_bytes: trace.memory_before.total_bytes,
                    cuda_free_after_bytes: trace.memory_after.free_bytes,
                    cuda_total_after_bytes: trace.memory_after.total_bytes,
                    upload_bytes: trace.upload_bytes,
                    readback_bytes: trace.readback_bytes,
                    device_bytes: trace.device_bytes,
                    intermediate_readback_count: trace.intermediate_readback_count,
                    kernel_count: trace.kernel_count,
                    cache_used: trace.cache_used,
                    smoke_wrapper_used: trace.smoke_wrapper_used,
                    device_resident_chain_used: trace.device_resident_chain_used,
                    error: None,
                }
            }
            Err(error) => CudaPipelineSelfTestResult {
                backend: GpuApiBackend::Cuda.label().to_string(),
                adapter_name: "none".to_string(),
                adapter_vendor: "NVIDIA".to_string(),
                adapter_ordinal: None,
                adapter_uuid: None,
                adapter_luid: None,
                input_len,
                mean_abs_error: f32::NAN,
                max_abs_error: f32::NAN,
                p99_abs_error: f32::NAN,
                passed: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
                real_cuda_gpu_ms: None,
                cpu_upload_ms: None,
                cpu_submit_sync_ms: None,
                cpu_readback_ms: None,
                cuda_free_before_bytes: None,
                cuda_total_before_bytes: None,
                cuda_free_after_bytes: None,
                cuda_total_after_bytes: None,
                upload_bytes: 0,
                readback_bytes: 0,
                device_bytes: 0,
                intermediate_readback_count: 0,
                kernel_count: 0,
                cache_used: false,
                smoke_wrapper_used: false,
                device_resident_chain_used: false,
                error: Some(error),
            },
        }
    }

    #[cfg(not(windows))]
    {
        let _ = config;
        CudaPipelineSelfTestResult {
            backend: GpuApiBackend::Cuda.label().to_string(),
            adapter_name: "none".to_string(),
            adapter_vendor: "NVIDIA".to_string(),
            adapter_ordinal: None,
            adapter_uuid: None,
            adapter_luid: None,
            input_len,
            mean_abs_error: f32::NAN,
            max_abs_error: f32::NAN,
            p99_abs_error: f32::NAN,
            passed: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
            real_cuda_gpu_ms: None,
            cpu_upload_ms: None,
            cpu_submit_sync_ms: None,
            cpu_readback_ms: None,
            cuda_free_before_bytes: None,
            cuda_total_before_bytes: None,
            cuda_free_after_bytes: None,
            cuda_total_after_bytes: None,
            upload_bytes: 0,
            readback_bytes: 0,
            device_bytes: 0,
            intermediate_readback_count: 0,
            kernel_count: 0,
            cache_used: false,
            smoke_wrapper_used: false,
            device_resident_chain_used: false,
            error: Some("CUDA pipeline self-test is currently implemented only on Windows.".into()),
        }
    }
}

pub fn run_cuda_full_density_pipeline_self_test(
    config: &GpuSelectionConfig,
) -> CudaPipelineSelfTestResult {
    let start = Instant::now();
    let input = build_normalize_base_log_smoke_input();
    let normalize = NormalizeBaseLogParams {
        black: [0.01, 0.015, 0.02],
        base: [0.72, 0.54, 0.38],
        density_gains: [1.0, 1.08, 0.96],
        chroma_density_gain: 1.12,
        epsilon: 1.0e-6,
    };
    let density = DensityMappingParams {
        black: [0.10, 0.20, 0.15],
        white: [0.90, 1.10, 0.95],
        epsilon: 1.0e-6,
    };
    let noise = NoiseReductionParams {
        width: input.len() as u32,
        height: 1,
        radius: 5,
        luma_strength: 0.18,
        chroma_strength: 0.22,
        spatial_sigma: 1.5,
        range_sigma: 0.05,
        edge_protection: 1.0,
        epsilon: 1.0e-6,
    };
    let render = RenderSrgbParams {
        tone_curve_mode: 2,
        gamut_mode: 1,
        render_contrast: 1.08,
        render_saturation: 1.15,
        epsilon: 1.0e-6,
    };
    let density_cpu = normalize_base_log_cpu_reference(&input, normalize);
    let p_linear_cpu = density_mapping_cpu_reference(&density_cpu, density);
    let p_denoised_cpu = noise_reduction_cpu_reference(&p_linear_cpu, noise);
    let (p_gamut_mapped_cpu, final_cpu) =
        render_srgb_cpu_reference_with_linear(&p_denoised_cpu, render);
    let input_len = input.len();

    #[cfg(windows)]
    {
        let mut cuda_config = config.clone();
        cuda_config.gpu_mode = GpuMode::Custom;
        cuda_config.processing_backend = GpuApiBackend::Cuda;
        match cuda_driver::run_full_density_pipeline_production_cached(
            &cuda_config,
            &input,
            normalize,
            density,
            noise,
            render,
        ) {
            Ok(output) => {
                let final_diff = compare_float4_images(&final_cpu, &output.final_srgb);
                let p_gamut_diff =
                    compare_float4_images(&p_gamut_mapped_cpu, &output.p_gamut_mapped);
                let mean_abs_error = final_diff.mean_abs_error.max(p_gamut_diff.mean_abs_error);
                let max_abs_error = final_diff.max_abs_error.max(p_gamut_diff.max_abs_error);
                let p99_abs_error = final_diff.p99_abs_error.max(p_gamut_diff.p99_abs_error);
                let identity = output.trace.identity.clone();
                record_cuda_production_trace(
                    &cuda_config,
                    "run_cuda_full_density_pipeline_self_test",
                    "cuda_full_density_cached_device_resident_self_test",
                    input_len as u32,
                    1,
                    input_len,
                    &output.trace,
                );
                CudaPipelineSelfTestResult {
                    backend: GpuApiBackend::Cuda.label().to_string(),
                    adapter_name: output.device.name,
                    adapter_vendor: output.device.vendor,
                    adapter_ordinal: identity.as_ref().map(|value| value.ordinal),
                    adapter_uuid: identity.as_ref().and_then(|value| value.uuid.clone()),
                    adapter_luid: identity.as_ref().and_then(|value| value.luid.clone()),
                    input_len,
                    mean_abs_error,
                    max_abs_error,
                    p99_abs_error,
                    passed: mean_abs_error <= 8.0e-4 && max_abs_error <= 8.0e-3,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    real_cuda_gpu_ms: output.trace.gpu_elapsed_ms,
                    cpu_upload_ms: output.trace.cpu_upload_ms,
                    cpu_submit_sync_ms: output.trace.cpu_submit_sync_ms,
                    cpu_readback_ms: output.trace.cpu_readback_ms,
                    cuda_free_before_bytes: output.trace.memory_before.free_bytes,
                    cuda_total_before_bytes: output.trace.memory_before.total_bytes,
                    cuda_free_after_bytes: output.trace.memory_after.free_bytes,
                    cuda_total_after_bytes: output.trace.memory_after.total_bytes,
                    upload_bytes: output.trace.upload_bytes,
                    readback_bytes: output.trace.readback_bytes,
                    device_bytes: output.trace.device_bytes,
                    intermediate_readback_count: output.trace.intermediate_readback_count,
                    kernel_count: output.trace.kernel_count,
                    cache_used: output.trace.cache_used,
                    smoke_wrapper_used: output.trace.smoke_wrapper_used,
                    device_resident_chain_used: output.trace.device_resident_chain_used,
                    error: None,
                }
            }
            Err(error) => CudaPipelineSelfTestResult {
                backend: GpuApiBackend::Cuda.label().to_string(),
                adapter_name: "none".to_string(),
                adapter_vendor: "NVIDIA".to_string(),
                adapter_ordinal: None,
                adapter_uuid: None,
                adapter_luid: None,
                input_len,
                mean_abs_error: f32::NAN,
                max_abs_error: f32::NAN,
                p99_abs_error: f32::NAN,
                passed: false,
                elapsed_ms: start.elapsed().as_millis() as u64,
                real_cuda_gpu_ms: None,
                cpu_upload_ms: None,
                cpu_submit_sync_ms: None,
                cpu_readback_ms: None,
                cuda_free_before_bytes: None,
                cuda_total_before_bytes: None,
                cuda_free_after_bytes: None,
                cuda_total_after_bytes: None,
                upload_bytes: 0,
                readback_bytes: 0,
                device_bytes: 0,
                intermediate_readback_count: 0,
                kernel_count: 0,
                cache_used: false,
                smoke_wrapper_used: false,
                device_resident_chain_used: false,
                error: Some(error),
            },
        }
    }

    #[cfg(not(windows))]
    {
        let _ = config;
        let _ = p_denoised_cpu;
        let _ = final_cpu;
        CudaPipelineSelfTestResult {
            backend: GpuApiBackend::Cuda.label().to_string(),
            adapter_name: "none".to_string(),
            adapter_vendor: "NVIDIA".to_string(),
            adapter_ordinal: None,
            adapter_uuid: None,
            adapter_luid: None,
            input_len,
            mean_abs_error: f32::NAN,
            max_abs_error: f32::NAN,
            p99_abs_error: f32::NAN,
            passed: false,
            elapsed_ms: start.elapsed().as_millis() as u64,
            real_cuda_gpu_ms: None,
            cpu_upload_ms: None,
            cpu_submit_sync_ms: None,
            cpu_readback_ms: None,
            cuda_free_before_bytes: None,
            cuda_total_before_bytes: None,
            cuda_free_after_bytes: None,
            cuda_total_after_bytes: None,
            upload_bytes: 0,
            readback_bytes: 0,
            device_bytes: 0,
            intermediate_readback_count: 0,
            kernel_count: 0,
            cache_used: false,
            smoke_wrapper_used: false,
            device_resident_chain_used: false,
            error: Some(
                "CUDA full-density pipeline self-test is currently implemented only on Windows."
                    .into(),
            ),
        }
    }
}

pub fn run_gpu_normalize_base_log(
    config: &GpuSelectionConfig,
    input: &ImageBuffer,
    black: [f32; 3],
    base: [f32; 3],
    density_gains: [f32; 3],
    chroma_density_gain: f32,
    epsilon: f32,
) -> Result<GpuNormalizeBaseLogOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU normalize/base/log was not requested by the current settings.".to_string(),
        );
    }
    let params = NormalizeBaseLogParams {
        black,
        base,
        density_gains,
        chroma_density_gain,
        epsilon,
    };
    let input_pixels = image_to_gpu_rgba32f("normalize_base_log", input);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            cuda_driver::run_normalize_base_log_smoke(config, &input_pixels, params)?
        } else {
            d3d12_smoke::run_normalize_base_log_smoke(config, &input_pixels, params)?
        };
        let density = image_from_gpu_rgba32f(
            "normalize_base_log",
            input.width(),
            input.height(),
            ColorSpace::LinearRgb,
            input,
            &gpu_output,
        );
        Ok(GpuNormalizeBaseLogOutput {
            device,
            density,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input_pixels;
        let _ = params;
        Err("D3D12 normalize/base/log is only available on Windows.".to_string())
    }
}

pub fn run_gpu_density_mapping(
    config: &GpuSelectionConfig,
    density: &ImageBuffer,
    black: [f32; 3],
    white: [f32; 3],
    epsilon: f32,
) -> Result<GpuDensityMappingOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err("GPU density mapping was not requested by the current settings.".to_string());
    }
    let params = DensityMappingParams {
        black,
        white,
        epsilon,
    };
    let input = image_to_gpu_rgba32f("density_mapping", density);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            cuda_driver::run_density_mapping_smoke(config, &input, params)?
        } else {
            d3d12_smoke::run_density_mapping_smoke(config, &input, params)?
        };
        let p_linear = image_from_gpu_rgba32f(
            "density_mapping",
            density.width(),
            density.height(),
            ColorSpace::LinearRgb,
            density,
            &gpu_output,
        );
        Ok(GpuDensityMappingOutput {
            device,
            p_linear,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        Err("D3D12 density mapping is only available on Windows.".to_string())
    }
}

pub fn run_gpu_noise_reduction(
    config: &GpuSelectionConfig,
    p_linear: &ImageBuffer,
    settings: &FilmNoiseReductionSettings,
) -> Result<GpuNoiseReductionOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err("GPU noise_reduction was not requested by the current settings.".to_string());
    }
    let mut effective = *settings;
    if matches!(effective.preset, NoisePreset::Off) {
        effective.luma_denoise_strength = 0.0;
        effective.chroma_denoise_strength = 0.0;
        effective.denoise_radius = 0;
    }
    let params = NoiseReductionParams {
        width: p_linear.width(),
        height: p_linear.height(),
        radius: effective.denoise_radius.min(5),
        luma_strength: effective.luma_denoise_strength.clamp(0.0, 1.0),
        chroma_strength: effective.chroma_denoise_strength.clamp(0.0, 1.0),
        spatial_sigma: effective.denoise_spatial_sigma.max(0.25),
        range_sigma: effective.denoise_range_sigma.max(0.005),
        edge_protection: effective.edge_protection.max(0.0),
        epsilon: 1.0e-6,
    };
    let input = image_to_gpu_rgba32f("noise_reduction", p_linear);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            cuda_driver::run_noise_reduction_smoke(config, &input, params)?
        } else {
            d3d12_smoke::run_noise_reduction_smoke(config, &input, params)?
        };
        let p_denoised = image_from_gpu_rgba32f(
            "noise_reduction",
            p_linear.width(),
            p_linear.height(),
            ColorSpace::LinearRgb,
            p_linear,
            &gpu_output,
        );
        Ok(GpuNoiseReductionOutput {
            device,
            p_denoised,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        let _ = params;
        Err("D3D12 noise_reduction is only available on Windows.".to_string())
    }
}

pub fn run_gpu_render_srgb(
    config: &GpuSelectionConfig,
    p_linear: &ImageBuffer,
    settings: &PositiveRenderSettings,
) -> Result<GpuRenderSrgbOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err("GPU render_srgb was not requested by the current settings.".to_string());
    }
    let params = RenderSrgbParams {
        tone_curve_mode: match settings.tone_curve_mode {
            ToneCurveMode::None => 0,
            ToneCurveMode::LinearContrast => 1,
            ToneCurveMode::LogitSCurve => 2,
        },
        gamut_mode: match settings.gamut_mode {
            GamutMode::Clip => 0,
            GamutMode::DesaturateToFit => 1,
        },
        render_contrast: settings.render_contrast,
        render_saturation: settings.render_saturation,
        epsilon: 1.0e-6,
    };
    let input = image_to_gpu_rgba32f("render_srgb", p_linear);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            cuda_driver::run_render_srgb_smoke(config, &input, params)?
        } else {
            d3d12_smoke::run_render_srgb_smoke(config, &input, params)?
        };
        let final_srgb = image_from_gpu_rgba32f(
            "render_srgb",
            p_linear.width(),
            p_linear.height(),
            ColorSpace::Srgb,
            p_linear,
            &gpu_output,
        );
        Ok(GpuRenderSrgbOutput {
            device,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        let _ = params;
        Err("D3D12 render_srgb is only available on Windows.".to_string())
    }
}

pub fn run_gpu_display_srgb(
    config: &GpuSelectionConfig,
    image: &ImageBuffer,
) -> Result<GpuDisplaySrgbOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_display
        || matches!(
            config.display_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU display sRGB transform was not requested by the current settings.".to_string(),
        );
    }
    let input = image_to_gpu_rgba32f("display_srgb", image);
    let start = Instant::now();
    let input_color_space = display_color_space_code(image.color_space);

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.display_backend, GpuApiBackend::Cuda) {
            let mut cuda_config = config.clone();
            cuda_config.gpu_mode = GpuMode::Custom;
            cuda_config.display_backend = GpuApiBackend::Cuda;
            let (device, output, trace) = cuda_driver::run_display_srgb_production_cached(
                &cuda_config,
                &input,
                input_color_space,
            )?;
            record_cuda_production_trace(
                &cuda_config,
                "run_gpu_display_srgb",
                "display_srgb_cuda_cached",
                image.width(),
                image.height(),
                input.len(),
                &trace,
            );
            (device, output)
        } else {
            d3d12_smoke::run_display_srgb_production(config, &input, input_color_space)?
        };
        let final_srgb = image_from_gpu_rgba32f(
            "display_srgb",
            image.width(),
            image.height(),
            ColorSpace::Srgb,
            image,
            &gpu_output,
        );
        Ok(GpuDisplaySrgbOutput {
            device,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        Err("GPU display sRGB transform is only available on Windows.".to_string())
    }
}

pub fn run_gpu_identity_roundtrip(
    config: &GpuSelectionConfig,
    image: &ImageBuffer,
) -> Result<GpuIdentityOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err("GPU RGBA32Float identity roundtrip was not requested.".to_string());
    }
    let input = image_to_gpu_rgba32f("identity_roundtrip", image);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            let mut cuda_config = config.clone();
            cuda_config.gpu_mode = GpuMode::Custom;
            cuda_config.processing_backend = GpuApiBackend::Cuda;
            cuda_driver::run_identity_smoke(&cuda_config, &input)?
        } else {
            d3d12_smoke::run_identity_smoke(config, &input)?
        };
        let image = image_from_gpu_rgba32f(
            "identity_roundtrip",
            image.width(),
            image.height(),
            image.color_space,
            image,
            &gpu_output,
        );
        Ok(GpuIdentityOutput {
            device,
            image,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        Err("GPU RGBA32Float identity roundtrip is only available on Windows.".to_string())
    }
}

fn display_color_space_code(color_space: ColorSpace) -> u32 {
    match color_space {
        ColorSpace::LinearRec2020 => 1,
        _ => 0,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_gpu_bayer_sensor_proxy(
    config: &GpuSelectionConfig,
    mosaic: &[u16],
    raw_width: u32,
    raw_height: u32,
    active_area: Option<[u32; 4]>,
    cfa_filters: u32,
    cdesc: Option<[u8; 4]>,
    black_level: [f32; 4],
    white_level: f32,
) -> Result<GpuBayerProxyOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU Bayer sensor proxy generation was not requested by the current settings."
                .to_string(),
        );
    }

    let expected_len = raw_width as usize * raw_height as usize;
    if mosaic.len() < expected_len {
        return Err("Bayer sensor proxy received a truncated mosaic buffer.".to_string());
    }

    let [left, top, width, height] = active_area.unwrap_or([0, 0, raw_width, raw_height]);
    let left = left.min(raw_width);
    let top = top.min(raw_height);
    let width = width.min(raw_width.saturating_sub(left));
    let height = height.min(raw_height.saturating_sub(top));
    if width < 2 || height < 2 {
        return Err("Bayer sensor proxy received an empty active area.".to_string());
    }

    let proxy_width = width / 2;
    let proxy_height = height / 2;
    let output_len = proxy_width as usize * proxy_height as usize;
    let constants = vec![
        output_len as u32,
        raw_width,
        raw_height,
        left,
        top,
        proxy_width,
        proxy_height,
        cfa_filters,
        black_level[0].to_bits(),
        black_level[1].to_bits(),
        black_level[2].to_bits(),
        black_level[3].to_bits(),
        white_level.to_bits(),
        pack_cfa_to_rgb(cdesc.unwrap_or(*b"RGBG")),
        0,
        0,
    ];
    log_bayer_mosaic_upload_layout("bayer_sensor_proxy", raw_width, raw_height, mosaic);
    let mosaic_u32: Vec<u32> = mosaic
        .iter()
        .take(expected_len)
        .map(|sample| u32::from(*sample))
        .collect();
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, gpu_output) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            let mut cuda_config = config.clone();
            cuda_config.gpu_mode = GpuMode::Custom;
            cuda_config.processing_backend = GpuApiBackend::Cuda;
            let (device, output, trace) = cuda_driver::run_bayer_proxy_production_cached(
                &cuda_config,
                &mosaic_u32,
                &constants,
                output_len,
            )?;
            record_cuda_production_trace(
                &cuda_config,
                "run_gpu_bayer_sensor_proxy",
                "bayer_proxy_cuda_cached",
                proxy_width,
                proxy_height,
                output_len,
                &trace,
            );
            (device, output)
        } else {
            d3d12_smoke::run_bayer_proxy_production(config, &mosaic_u32, &constants, output_len)?
        };
        let proxy = image_from_gpu_rgba32f(
            "bayer_sensor_proxy",
            proxy_width,
            proxy_height,
            ColorSpace::LinearRgb,
            &ImageBuffer::new(proxy_width, proxy_height),
            &gpu_output,
        );
        Ok(GpuBayerProxyOutput {
            device,
            proxy,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = mosaic_u32;
        let _ = constants;
        Err("GPU Bayer sensor proxy generation is only available on Windows.".to_string())
    }
}

fn pack_cfa_to_rgb(cdesc: [u8; 4]) -> u32 {
    cdesc
        .iter()
        .enumerate()
        .fold(0u32, |packed, (index, symbol)| {
            let channel = match symbol.to_ascii_uppercase() {
                b'R' => 0u32,
                b'G' => 1u32,
                b'B' => 2u32,
                _ => 255u32,
            };
            packed | (channel << (index * 8))
        })
}

fn density_pipeline_params(
    density: &ImageBuffer,
    black: [f32; 3],
    white: [f32; 3],
    epsilon: f32,
    noise_settings: &FilmNoiseReductionSettings,
    render_settings: &PositiveRenderSettings,
) -> DensityPipelineParams {
    let mut effective_noise = *noise_settings;
    if matches!(effective_noise.preset, NoisePreset::Off) {
        effective_noise.luma_denoise_strength = 0.0;
        effective_noise.chroma_denoise_strength = 0.0;
        effective_noise.denoise_radius = 0;
    }
    DensityPipelineParams {
        density: DensityMappingParams {
            black,
            white,
            epsilon,
        },
        noise: NoiseReductionParams {
            width: density.width(),
            height: density.height(),
            radius: effective_noise.denoise_radius.min(5),
            luma_strength: effective_noise.luma_denoise_strength.clamp(0.0, 1.0),
            chroma_strength: effective_noise.chroma_denoise_strength.clamp(0.0, 1.0),
            spatial_sigma: effective_noise.denoise_spatial_sigma.max(0.25),
            range_sigma: effective_noise.denoise_range_sigma.max(0.005),
            edge_protection: effective_noise.edge_protection.max(0.0),
            epsilon: 1.0e-6,
        },
        render: RenderSrgbParams {
            tone_curve_mode: match render_settings.tone_curve_mode {
                ToneCurveMode::None => 0,
                ToneCurveMode::LinearContrast => 1,
                ToneCurveMode::LogitSCurve => 2,
            },
            gamut_mode: match render_settings.gamut_mode {
                GamutMode::Clip => 0,
                GamutMode::DesaturateToFit => 1,
            },
            render_contrast: render_settings.render_contrast,
            render_saturation: render_settings.render_saturation,
            epsilon: 1.0e-6,
        },
    }
}

pub fn run_gpu_density_pipeline(
    config: &GpuSelectionConfig,
    density: &ImageBuffer,
    black: [f32; 3],
    white: [f32; 3],
    epsilon: f32,
    noise_settings: &FilmNoiseReductionSettings,
    render_settings: &PositiveRenderSettings,
) -> Result<GpuDensityPipelineOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Cuda | GpuApiBackend::Metal
        )
    {
        return Err(
            "D3D12 density pipeline was not requested by the current GPU settings.".to_string(),
        );
    }

    let params = density_pipeline_params(
        density,
        black,
        white,
        epsilon,
        noise_settings,
        render_settings,
    );
    let input = image_to_gpu_rgba32f("density_pipeline", density);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, p_linear_gpu, p_denoised_gpu, p_gamut_mapped_gpu, final_srgb_gpu) =
            d3d12_smoke::run_density_noise_render_smoke(config, &input, params)?;
        let p_linear = image_from_gpu_rgba32f(
            "density_pipeline:p_linear",
            density.width(),
            density.height(),
            ColorSpace::LinearRgb,
            density,
            &p_linear_gpu,
        );
        let p_denoised = image_from_gpu_rgba32f(
            "density_pipeline:p_denoised",
            density.width(),
            density.height(),
            ColorSpace::LinearRgb,
            density,
            &p_denoised_gpu,
        );
        let p_gamut_mapped = image_from_gpu_rgba32f(
            "density_pipeline:p_gamut_mapped",
            density.width(),
            density.height(),
            ColorSpace::LinearRgb,
            density,
            &p_gamut_mapped_gpu,
        );
        let final_srgb = image_from_gpu_rgba32f(
            "density_pipeline:final_srgb",
            density.width(),
            density.height(),
            ColorSpace::Srgb,
            density,
            &final_srgb_gpu,
        );
        Ok(GpuDensityPipelineOutput {
            device,
            p_linear,
            p_denoised,
            p_gamut_mapped,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        let _ = params;
        Err("D3D12 density pipeline is only available on Windows.".to_string())
    }
}

pub fn run_gpu_density_pipeline_production(
    config: &GpuSelectionConfig,
    density: &ImageBuffer,
    black: [f32; 3],
    white: [f32; 3],
    epsilon: f32,
    noise_settings: &FilmNoiseReductionSettings,
    render_settings: &PositiveRenderSettings,
) -> Result<GpuDensityPipelineProductionOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU production density pipeline was not requested by the current settings."
                .to_string(),
        );
    }

    let params = density_pipeline_params(
        density,
        black,
        white,
        epsilon,
        noise_settings,
        render_settings,
    );
    let input = image_to_gpu_rgba32f("density_pipeline_production", density);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, p_gamut_mapped, final_srgb) =
            if matches!(config.processing_backend, GpuApiBackend::Cuda) {
                let output = cuda_driver::run_density_pipeline_production_cached(
                    config,
                    &input,
                    params.density,
                    params.noise,
                    params.render,
                )?;
                let p_gamut_mapped = image_from_gpu_rgba32f(
                    "density_pipeline_production:cuda_p_gamut_mapped_linear",
                    density.width(),
                    density.height(),
                    ColorSpace::LinearRgb,
                    density,
                    &output.p_gamut_mapped,
                );
                let final_srgb = image_from_gpu_rgba32f(
                    "density_pipeline_production:cuda_final_srgb",
                    density.width(),
                    density.height(),
                    ColorSpace::Srgb,
                    density,
                    &output.final_srgb,
                );
                record_cuda_production_trace(
                    config,
                    "run_gpu_density_pipeline_production",
                    "cuda_density_noise_render_cached_device_resident",
                    density.width(),
                    density.height(),
                    input.len(),
                    &output.trace,
                );
                (output.device, p_gamut_mapped, final_srgb)
            } else {
                let (device, p_gamut_mapped_gpu, final_srgb_gpu) =
                    d3d12_smoke::run_density_noise_render_production(config, &input, params)?;
                let p_gamut_mapped = image_from_gpu_rgba32f(
                    "density_pipeline_production:p_gamut_mapped",
                    density.width(),
                    density.height(),
                    ColorSpace::LinearRgb,
                    density,
                    &p_gamut_mapped_gpu,
                );
                let final_srgb = image_from_gpu_rgba32f(
                    "density_pipeline_production:final_srgb",
                    density.width(),
                    density.height(),
                    ColorSpace::Srgb,
                    density,
                    &final_srgb_gpu,
                );
                (device, p_gamut_mapped, final_srgb)
            };
        Ok(GpuDensityPipelineProductionOutput {
            device,
            p_gamut_mapped,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input;
        let _ = params;
        Err("D3D12 production density pipeline is only available on Windows.".to_string())
    }
}

pub fn run_gpu_neutral_density_production(
    config: &GpuSelectionConfig,
    input: &ImageBuffer,
    base: [f32; 3],
    black: [f32; 3],
    white: [f32; 3],
    gains: [f32; 3],
    soft_shoulder: f32,
    epsilon: f32,
) -> Result<GpuNeutralDensityProductionOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU production neutral-density pipeline was not requested by the current settings."
                .to_string(),
        );
    }

    let params = NeutralDensityParams {
        base,
        black,
        white,
        gains,
        soft_shoulder,
        epsilon,
    };
    let input_pixels = image_to_gpu_rgba32f("neutral_density_pipeline_production", input);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, image_gpu) = if matches!(config.processing_backend, GpuApiBackend::Cuda) {
            let mut cuda_config = config.clone();
            cuda_config.gpu_mode = GpuMode::Custom;
            cuda_config.processing_backend = GpuApiBackend::Cuda;
            let (device, output, trace) = cuda_driver::run_neutral_density_production_cached(
                &cuda_config,
                &input_pixels,
                params,
            )?;
            record_cuda_production_trace(
                &cuda_config,
                "run_gpu_neutral_density_production",
                "neutral_density_cuda_cached",
                input.width(),
                input.height(),
                input_pixels.len(),
                &trace,
            );
            (device, output)
        } else {
            d3d12_smoke::run_neutral_density_production(config, &input_pixels, params)?
        };
        let image = image_from_gpu_rgba32f(
            "neutral_density_pipeline_production:image",
            input.width(),
            input.height(),
            input.color_space,
            input,
            &image_gpu,
        );
        Ok(GpuNeutralDensityProductionOutput {
            device,
            image,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input_pixels;
        let _ = params;
        Err("GPU production neutral-density pipeline is only available on Windows.".to_string())
    }
}

pub fn run_gpu_full_density_pipeline_production(
    config: &GpuSelectionConfig,
    input: &ImageBuffer,
    black: [f32; 3],
    base: [f32; 3],
    density_gains: [f32; 3],
    chroma_density_gain: f32,
    density_black: [f32; 3],
    density_white: [f32; 3],
    epsilon: f32,
    noise_settings: &FilmNoiseReductionSettings,
    render_settings: &PositiveRenderSettings,
) -> Result<GpuDensityPipelineProductionOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Metal
        )
    {
        return Err(
            "GPU production full density pipeline was not requested by the current settings."
                .to_string(),
        );
    }

    let mut effective_noise = *noise_settings;
    if matches!(effective_noise.preset, NoisePreset::Off) {
        effective_noise.luma_denoise_strength = 0.0;
        effective_noise.chroma_denoise_strength = 0.0;
        effective_noise.denoise_radius = 0;
    }
    let params = FullDensityPipelineParams {
        normalize: NormalizeBaseLogParams {
            black,
            base,
            density_gains,
            chroma_density_gain,
            epsilon,
        },
        density: DensityMappingParams {
            black: density_black,
            white: density_white,
            epsilon,
        },
        noise: NoiseReductionParams {
            width: input.width(),
            height: input.height(),
            radius: effective_noise.denoise_radius.min(5),
            luma_strength: effective_noise.luma_denoise_strength.clamp(0.0, 1.0),
            chroma_strength: effective_noise.chroma_denoise_strength.clamp(0.0, 1.0),
            spatial_sigma: effective_noise.denoise_spatial_sigma.max(0.25),
            range_sigma: effective_noise.denoise_range_sigma.max(0.005),
            edge_protection: effective_noise.edge_protection.max(0.0),
            epsilon: 1.0e-6,
        },
        render: RenderSrgbParams {
            tone_curve_mode: match render_settings.tone_curve_mode {
                ToneCurveMode::None => 0,
                ToneCurveMode::LinearContrast => 1,
                ToneCurveMode::LogitSCurve => 2,
            },
            gamut_mode: match render_settings.gamut_mode {
                GamutMode::Clip => 0,
                GamutMode::DesaturateToFit => 1,
            },
            render_contrast: render_settings.render_contrast,
            render_saturation: render_settings.render_saturation,
            epsilon: 1.0e-6,
        },
    };
    let input_pixels = image_to_gpu_rgba32f("full_density_pipeline_production", input);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, p_gamut_mapped, final_srgb) =
            if matches!(config.processing_backend, GpuApiBackend::Cuda) {
                let output = cuda_driver::run_full_density_pipeline_production_cached(
                    config,
                    &input_pixels,
                    params.normalize,
                    params.density,
                    params.noise,
                    params.render,
                )?;
                let p_gamut_mapped = image_from_gpu_rgba32f(
                    "full_density_pipeline_production:cuda_p_gamut_mapped_linear",
                    input.width(),
                    input.height(),
                    ColorSpace::LinearRgb,
                    input,
                    &output.p_gamut_mapped,
                );
                let final_srgb = image_from_gpu_rgba32f(
                    "full_density_pipeline_production:cuda_final_srgb",
                    input.width(),
                    input.height(),
                    ColorSpace::Srgb,
                    input,
                    &output.final_srgb,
                );
                record_cuda_production_trace(
                    config,
                    "run_gpu_full_density_pipeline_production",
                    "cuda_normalize_density_noise_render_cached_device_resident",
                    input.width(),
                    input.height(),
                    input_pixels.len(),
                    &output.trace,
                );
                (output.device, p_gamut_mapped, final_srgb)
            } else {
                let (device, p_gamut_mapped_gpu, final_srgb_gpu) =
                    d3d12_smoke::run_full_density_pipeline_production(
                        config,
                        &input_pixels,
                        params,
                    )?;
                let p_gamut_mapped = image_from_gpu_rgba32f(
                    "full_density_pipeline_production:p_gamut_mapped",
                    input.width(),
                    input.height(),
                    ColorSpace::LinearRgb,
                    input,
                    &p_gamut_mapped_gpu,
                );
                let final_srgb = image_from_gpu_rgba32f(
                    "full_density_pipeline_production:final_srgb",
                    input.width(),
                    input.height(),
                    ColorSpace::Srgb,
                    input,
                    &final_srgb_gpu,
                );
                (device, p_gamut_mapped, final_srgb)
            };
        Ok(GpuDensityPipelineProductionOutput {
            device,
            p_gamut_mapped,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input_pixels;
        let _ = params;
        Err("D3D12 production full density pipeline is only available on Windows.".to_string())
    }
}

pub fn run_gpu_full_density_pipeline(
    config: &GpuSelectionConfig,
    input: &ImageBuffer,
    black: [f32; 3],
    base: [f32; 3],
    density_gains: [f32; 3],
    chroma_density_gain: f32,
    density_black: [f32; 3],
    density_white: [f32; 3],
    epsilon: f32,
    noise_settings: &FilmNoiseReductionSettings,
    render_settings: &PositiveRenderSettings,
) -> Result<GpuFullDensityPipelineOutput, String> {
    if matches!(config.gpu_mode, GpuMode::Off)
        || !config.use_gpu_processing
        || matches!(
            config.processing_backend,
            GpuApiBackend::Cpu | GpuApiBackend::Cuda | GpuApiBackend::Metal
        )
    {
        return Err(
            "D3D12 full density pipeline was not requested by the current GPU settings."
                .to_string(),
        );
    }

    let mut effective_noise = *noise_settings;
    if matches!(effective_noise.preset, NoisePreset::Off) {
        effective_noise.luma_denoise_strength = 0.0;
        effective_noise.chroma_denoise_strength = 0.0;
        effective_noise.denoise_radius = 0;
    }
    let params = FullDensityPipelineParams {
        normalize: NormalizeBaseLogParams {
            black,
            base,
            density_gains,
            chroma_density_gain,
            epsilon,
        },
        density: DensityMappingParams {
            black: density_black,
            white: density_white,
            epsilon,
        },
        noise: NoiseReductionParams {
            width: input.width(),
            height: input.height(),
            radius: effective_noise.denoise_radius.min(5),
            luma_strength: effective_noise.luma_denoise_strength.clamp(0.0, 1.0),
            chroma_strength: effective_noise.chroma_denoise_strength.clamp(0.0, 1.0),
            spatial_sigma: effective_noise.denoise_spatial_sigma.max(0.25),
            range_sigma: effective_noise.denoise_range_sigma.max(0.005),
            edge_protection: effective_noise.edge_protection.max(0.0),
            epsilon: 1.0e-6,
        },
        render: RenderSrgbParams {
            tone_curve_mode: match render_settings.tone_curve_mode {
                ToneCurveMode::None => 0,
                ToneCurveMode::LinearContrast => 1,
                ToneCurveMode::LogitSCurve => 2,
            },
            gamut_mode: match render_settings.gamut_mode {
                GamutMode::Clip => 0,
                GamutMode::DesaturateToFit => 1,
            },
            render_contrast: render_settings.render_contrast,
            render_saturation: render_settings.render_saturation,
            epsilon: 1.0e-6,
        },
    };
    let input_pixels = image_to_gpu_rgba32f("full_density_pipeline", input);
    let start = Instant::now();

    #[cfg(windows)]
    {
        let (device, density_gpu, p_linear_gpu, p_denoised_gpu, p_gamut_mapped_gpu, final_srgb_gpu) =
            d3d12_smoke::run_full_density_pipeline_smoke(config, &input_pixels, params)?;
        let density = image_from_gpu_rgba32f(
            "full_density_pipeline:density",
            input.width(),
            input.height(),
            ColorSpace::LinearRgb,
            input,
            &density_gpu,
        );
        let p_linear = image_from_gpu_rgba32f(
            "full_density_pipeline:p_linear",
            input.width(),
            input.height(),
            ColorSpace::LinearRgb,
            input,
            &p_linear_gpu,
        );
        let p_denoised = image_from_gpu_rgba32f(
            "full_density_pipeline:p_denoised",
            input.width(),
            input.height(),
            ColorSpace::LinearRgb,
            input,
            &p_denoised_gpu,
        );
        let p_gamut_mapped = image_from_gpu_rgba32f(
            "full_density_pipeline:p_gamut_mapped",
            input.width(),
            input.height(),
            ColorSpace::LinearRgb,
            input,
            &p_gamut_mapped_gpu,
        );
        let final_srgb = image_from_gpu_rgba32f(
            "full_density_pipeline:final_srgb",
            input.width(),
            input.height(),
            ColorSpace::Srgb,
            input,
            &final_srgb_gpu,
        );
        Ok(GpuFullDensityPipelineOutput {
            device,
            density,
            p_linear,
            p_denoised,
            p_gamut_mapped,
            final_srgb,
            elapsed_ms: start.elapsed().as_millis() as u64,
        })
    }

    #[cfg(not(windows))]
    {
        let _ = input_pixels;
        let _ = params;
        Err("D3D12 full density pipeline is only available on Windows.".to_string())
    }
}

pub fn select_processing_backend(
    config: &GpuSelectionConfig,
    width: u32,
    height: u32,
    denoise_radius: u32,
) -> GpuSelectionDiagnostics {
    let tile_size = config.tile_size.resolved(width, height);
    let tile_halo = config.tile_halo.resolved(denoise_radius);
    let memory_estimate = estimate_gpu_memory_used_mb(width, height, 8);
    let devices = list_available_gpus();
    let cpu = devices
        .iter()
        .find(|device| device.api_backend == GpuApiBackend::Cpu)
        .cloned()
        .unwrap_or_else(GpuDeviceInfo::cpu_reference);
    let gpu_candidate = select_gpu_candidate(&devices, config);

    let mut fallback_used = false;
    let mut fallback_reason = String::new();
    let processing_backend = match config.gpu_mode {
        GpuMode::Off => {
            fallback_reason = "GPU mode is off; using CPU reference backend.".to_string();
            GpuApiBackend::Cpu
        }
        GpuMode::Auto | GpuMode::Custom => {
            if !config.use_gpu_processing {
                fallback_reason =
                    "GPU processing is disabled; using CPU reference backend.".to_string();
                GpuApiBackend::Cpu
            } else {
                match config.processing_backend {
                    GpuApiBackend::Cpu => GpuApiBackend::Cpu,
                    GpuApiBackend::Auto => {
                        if let Some(candidate) = gpu_candidate.as_ref() {
                            fallback_reason = format!(
                                "{} adapter auto-selected: {}. Production normalize/base/log, density mapping, noise reduction, and render kernels are available; CPU still owns decode, base estimation, percentile setup, diagnostics, and file encoding.",
                                candidate.api_backend.label(),
                                candidate.name
                            );
                            candidate.api_backend
                        } else {
                            fallback_used = true;
                            fallback_reason =
                                "No native D3D12/Metal/CUDA adapter was enumerated; using CPU reference backend."
                                    .to_string();
                            GpuApiBackend::Cpu
                        }
                    }
                    GpuApiBackend::D3d12 => {
                        if let Some(candidate) = gpu_candidate.as_ref() {
                            fallback_reason = format!(
                                "D3D12 adapter found: {}. Experimental production normalize/base/log, density mapping, noise reduction, and render kernels are available; CPU still owns decode, base estimation, percentile setup, diagnostics, and file encoding.",
                                candidate.name
                            );
                            GpuApiBackend::D3d12
                        } else {
                            fallback_used = true;
                            fallback_reason =
                                "D3D12 backend was requested, but no D3D12 adapter was enumerated; using CPU reference backend."
                                    .to_string();
                            GpuApiBackend::Cpu
                        }
                    }
                    GpuApiBackend::Cuda => {
                        if let Some(candidate) = gpu_candidate.as_ref() {
                            if candidate.api_backend == GpuApiBackend::Cuda {
                                fallback_reason = format!(
                                    "CUDA adapter found through the NVIDIA driver API: {}. Basic production region-density kernels are available; CPU still owns decode, base estimation, percentile setup, diagnostics, and file encoding.",
                                    candidate.name
                                );
                                GpuApiBackend::Cuda
                            } else {
                                fallback_used = true;
                                fallback_reason = format!(
                                    "CUDA backend was requested, but the selected device uses {} instead of CUDA; using CPU reference backend.",
                                    candidate.api_backend.label()
                                );
                                GpuApiBackend::Cpu
                            }
                        } else {
                            fallback_used = true;
                            fallback_reason =
                                "CUDA backend was requested, but no CUDA adapter was enumerated from nvcuda.dll; using CPU reference backend."
                                    .to_string();
                            GpuApiBackend::Cpu
                        }
                    }
                    GpuApiBackend::Metal => {
                        fallback_used = true;
                        fallback_reason =
                            "Metal compute backend is not implemented in phase 1; using CPU reference backend."
                                .to_string();
                        GpuApiBackend::Cpu
                    }
                }
            }
        }
    };
    let reported_device = if matches!(
        processing_backend,
        GpuApiBackend::D3d12 | GpuApiBackend::Cuda
    ) {
        gpu_candidate.as_ref().unwrap_or(&cpu)
    } else if fallback_used {
        gpu_candidate.as_ref().unwrap_or(&cpu)
    } else {
        &cpu
    };

    GpuSelectionDiagnostics {
        gpu_mode: config.gpu_mode.label().to_string(),
        use_gpu_display: config.use_gpu_display,
        use_gpu_processing: config.use_gpu_processing,
        use_gpu_export: config.use_gpu_export,
        debug_gpu_identity: config.debug_gpu_identity,
        processing_backend: processing_backend.label().to_string(),
        export_backend: resolved_backend_label(config.export_backend, config.use_gpu_export),
        display_backend: resolved_backend_label(config.display_backend, config.use_gpu_display),
        selected_gpu_name: reported_device.name.clone(),
        selected_gpu_vendor: reported_device.vendor.clone(),
        selected_gpu_type: reported_device.device_type.label().to_string(),
        is_integrated: reported_device.is_integrated,
        is_discrete: reported_device.is_discrete,
        api_backend: reported_device.api_backend.label().to_string(),
        fallback_used,
        fallback_reason,
        gpu_memory_total_mb: reported_device.memory_total_mb,
        gpu_memory_used_estimate_mb: memory_estimate,
        tile_size,
        tile_halo,
    }
}

fn image_from_gpu_rgba32f(
    stage: &str,
    width: u32,
    height: u32,
    color_space: ColorSpace,
    metadata_source: &ImageBuffer,
    pixels: &[[f32; 4]],
) -> ImageBuffer {
    log_gpu_rgba32f_layout(
        &format!("{stage}:readback"),
        width,
        height,
        pixels,
        GPU_RGBA32F_TEXTURE_FORMAT,
    );
    let mut out = ImageBuffer::new(width, height);
    for (source, target) in pixels.iter().zip(out.data_mut().chunks_exact_mut(3)) {
        target.copy_from_slice(&[source[0], source[1], source[2]]);
    }
    out.color_space = color_space;
    out.metadata = metadata_source.metadata.clone();
    log_cpu_rgb32f_layout(&format!("{stage}:cpu_image"), &out);
    out
}

fn image_to_gpu_rgba32f(stage: &str, image: &ImageBuffer) -> Vec<[f32; 4]> {
    log_cpu_rgb32f_layout(&format!("{stage}:cpu_upload_source"), image);
    let pixels: Vec<[f32; 4]> = image
        .data()
        .chunks_exact(CPU_IMAGE_CHANNELS)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], 1.0])
        .collect();
    log_gpu_rgba32f_layout(
        &format!("{stage}:gpu_upload_rgba32f"),
        image.width(),
        image.height(),
        &pixels,
        GPU_RGBA32F_TEXTURE_FORMAT,
    );
    pixels
}

fn gpu_pixel_debug_enabled() -> bool {
    std::env::var("SILVERTURN_GPU_PIXEL_DEBUG")
        .ok()
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn log_cpu_rgb32f_layout(stage: &str, image: &ImageBuffer) {
    if !gpu_pixel_debug_enabled() {
        return;
    }
    let (min_value, max_value) = value_range(image.data());
    let top_left = sample_image_rgb(image, 0, 0);
    let center = sample_image_rgb(image, image.width() / 2, image.height() / 2);
    let bottom_right = sample_image_rgb(
        image,
        image.width().saturating_sub(1),
        image.height().saturating_sub(1),
    );
    eprintln!(
        "silverturn::gpu_pixels stage={} width={} height={} channels={} dtype=f32 value_min={} value_max={} stride_pixels={} bytes_per_row={} texture_format=\"CPU ImageBuffer RGB32Float\" color_space={:?} top_left={:?} center={:?} bottom_right={:?}",
        stage,
        image.width(),
        image.height(),
        CPU_IMAGE_CHANNELS,
        min_value,
        max_value,
        CPU_IMAGE_CHANNELS,
        image.width() as usize * CPU_IMAGE_CHANNELS * size_of::<f32>(),
        image.color_space,
        top_left,
        center,
        bottom_right
    );
    tracing::debug!(
        target: "silverturn::gpu_pixels",
        stage,
        width = image.width(),
        height = image.height(),
        channels = CPU_IMAGE_CHANNELS,
        dtype = "f32",
        value_min = min_value,
        value_max = max_value,
        stride_pixels = CPU_IMAGE_CHANNELS,
        bytes_per_row = image.width() as usize * CPU_IMAGE_CHANNELS * size_of::<f32>(),
        texture_format = "CPU ImageBuffer RGB32Float",
        color_space = ?image.color_space,
        top_left = ?top_left,
        center = ?center,
        bottom_right = ?bottom_right,
        "pixel layout"
    );
}

fn log_gpu_rgba32f_layout(
    stage: &str,
    width: u32,
    height: u32,
    pixels: &[[f32; 4]],
    texture_format: &str,
) {
    if !gpu_pixel_debug_enabled() {
        return;
    }
    let (min_value, max_value) = value_range_rgba(pixels);
    let top_left = sample_rgba(pixels, width, height, 0, 0);
    let center = sample_rgba(pixels, width, height, width / 2, height / 2);
    let bottom_right = sample_rgba(
        pixels,
        width,
        height,
        width.saturating_sub(1),
        height.saturating_sub(1),
    );
    eprintln!(
        "silverturn::gpu_pixels stage={} width={} height={} channels={} dtype=f32 value_min={} value_max={} stride_pixels={} bytes_per_row={} texture_format=\"{}\" top_left={:?} center={:?} bottom_right={:?}",
        stage,
        width,
        height,
        GPU_RGBA32F_CHANNELS,
        min_value,
        max_value,
        GPU_RGBA32F_CHANNELS,
        width as usize * GPU_RGBA32F_CHANNELS * size_of::<f32>(),
        texture_format,
        top_left,
        center,
        bottom_right
    );
    tracing::debug!(
        target: "silverturn::gpu_pixels",
        stage,
        width,
        height,
        channels = GPU_RGBA32F_CHANNELS,
        dtype = "f32",
        value_min = min_value,
        value_max = max_value,
        stride_pixels = GPU_RGBA32F_CHANNELS,
        bytes_per_row = width as usize * GPU_RGBA32F_CHANNELS * size_of::<f32>(),
        texture_format,
        top_left = ?top_left,
        center = ?center,
        bottom_right = ?bottom_right,
        "pixel layout"
    );
}

fn log_bayer_mosaic_upload_layout(stage: &str, raw_width: u32, raw_height: u32, mosaic: &[u16]) {
    if !gpu_pixel_debug_enabled() {
        return;
    }
    let (min_value, max_value) = mosaic
        .iter()
        .fold((u16::MAX, u16::MIN), |(min_value, max_value), sample| {
            (min_value.min(*sample), max_value.max(*sample))
        });
    let top_left = sample_mosaic(mosaic, raw_width, raw_height, 0, 0);
    let center = sample_mosaic(mosaic, raw_width, raw_height, raw_width / 2, raw_height / 2);
    let bottom_right = sample_mosaic(
        mosaic,
        raw_width,
        raw_height,
        raw_width.saturating_sub(1),
        raw_height.saturating_sub(1),
    );
    eprintln!(
        "silverturn::gpu_pixels stage={} width={} height={} channels=1 dtype=\"u16 source expanded to u32 upload\" value_min={} value_max={} stride_pixels=1 bytes_per_row={} texture_format=\"StructuredBuffer<uint> Bayer mosaic\" top_left={} center={} bottom_right={}",
        stage,
        raw_width,
        raw_height,
        min_value,
        max_value,
        raw_width as usize * size_of::<u32>(),
        top_left,
        center,
        bottom_right
    );
    tracing::debug!(
        target: "silverturn::gpu_pixels",
        stage,
        width = raw_width,
        height = raw_height,
        channels = 1usize,
        dtype = "u16 source expanded to u32 upload",
        value_min = min_value,
        value_max = max_value,
        stride_pixels = 1usize,
        bytes_per_row = raw_width as usize * size_of::<u32>(),
        texture_format = "StructuredBuffer<uint> Bayer mosaic",
        top_left,
        center,
        bottom_right,
        "pixel layout"
    );
}

fn value_range(values: &[f32]) -> (f32, f32) {
    let (min_value, max_value) = values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(min_value, max_value), value| (min_value.min(value), max_value.max(value)),
        );
    if min_value.is_finite() && max_value.is_finite() {
        (min_value, max_value)
    } else {
        (0.0, 0.0)
    }
}

fn value_range_rgba(values: &[[f32; 4]]) -> (f32, f32) {
    let mut min_value = f32::INFINITY;
    let mut max_value = f32::NEG_INFINITY;
    for pixel in values {
        for channel in pixel {
            if channel.is_finite() {
                min_value = min_value.min(*channel);
                max_value = max_value.max(*channel);
            }
        }
    }
    if min_value.is_finite() && max_value.is_finite() {
        (min_value, max_value)
    } else {
        (0.0, 0.0)
    }
}

fn sample_image_rgb(image: &ImageBuffer, x: u32, y: u32) -> [f32; 4] {
    if image.width() == 0 || image.height() == 0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let pixel = image.pixel(x.min(image.width() - 1), y.min(image.height() - 1));
    [pixel[0], pixel[1], pixel[2], 1.0]
}

fn sample_rgba(pixels: &[[f32; 4]], width: u32, height: u32, x: u32, y: u32) -> [f32; 4] {
    if width == 0 || height == 0 || pixels.is_empty() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let x = x.min(width - 1);
    let y = y.min(height - 1);
    pixels
        .get((y as usize * width as usize) + x as usize)
        .copied()
        .unwrap_or([0.0, 0.0, 0.0, 1.0])
}

fn sample_mosaic(mosaic: &[u16], width: u32, height: u32, x: u32, y: u32) -> u16 {
    if width == 0 || height == 0 || mosaic.is_empty() {
        return 0;
    }
    let x = x.min(width - 1);
    let y = y.min(height - 1);
    mosaic
        .get((y as usize * width as usize) + x as usize)
        .copied()
        .unwrap_or(0)
}

pub(crate) fn density_mapping_cpu_reference(
    input: &[[f32; 4]],
    params: DensityMappingParams,
) -> Vec<[f32; 4]> {
    input
        .iter()
        .map(|pixel| {
            let mut out = [0.0; 4];
            for channel in 0..3 {
                let denom = (params.white[channel] - params.black[channel]).max(params.epsilon);
                out[channel] = ((pixel[channel] - params.black[channel]) / denom).clamp(0.0, 1.0);
            }
            out[3] = 1.0;
            out
        })
        .collect()
}

pub(crate) fn normalize_base_log_cpu_reference(
    input: &[[f32; 4]],
    params: NormalizeBaseLogParams,
) -> Vec<[f32; 4]> {
    input
        .iter()
        .map(|pixel| {
            let mut density = [0.0; 4];
            for channel in 0..3 {
                let signal = pixel[channel] - params.black[channel];
                let base = params.base[channel];
                let t = if signal.is_finite()
                    && signal > params.epsilon
                    && base.is_finite()
                    && base > params.epsilon
                {
                    signal / base
                } else {
                    f32::NAN
                };
                density[channel] = if t.is_finite() && t > 0.0 {
                    -t.log10() * params.density_gains[channel]
                } else {
                    f32::NAN
                };
            }
            let gain = params.chroma_density_gain.clamp(0.5, 2.0);
            if (gain - 1.0).abs() > f32::EPSILON {
                let density_luma = 0.2126 * density[0] + 0.7152 * density[1] + 0.0722 * density[2];
                for channel in 0..3 {
                    density[channel] = density_luma + gain * (density[channel] - density_luma);
                }
            }
            density[3] = 1.0;
            density
        })
        .collect()
}

pub(crate) fn neutral_density_cpu_reference(
    input: &[[f32; 4]],
    params: NeutralDensityParams,
) -> Vec<[f32; 4]> {
    input
        .iter()
        .map(|pixel| {
            let mut out = [0.0; 4];
            for channel in 0..3 {
                let transmission = (finite_or_zero(pixel[channel]).clamp(0.0, 1.0)
                    / params.base[channel].max(params.epsilon))
                .clamp(params.epsilon, 1.0);
                let density = -transmission.log10();
                let width = (params.white[channel] - params.black[channel]).max(1.0e-4);
                let scaled = soft_limit_cpu(
                    (density - params.black[channel]) / width,
                    params.soft_shoulder,
                )
                .clamp(0.0, 1.0);
                let neutral = (scaled * params.gains[channel]).clamp(0.0, 1.0);
                out[channel] = neutral_tone_cpu(neutral, params.soft_shoulder);
            }
            let neutralized = neutralize_highlight_white_cpu([out[0], out[1], out[2]]);
            out[0] = neutralized[0];
            out[1] = neutralized[1];
            out[2] = neutralized[2];
            out[3] = 1.0;
            out
        })
        .collect()
}

pub(crate) fn render_srgb_cpu_reference(
    input: &[[f32; 4]],
    params: RenderSrgbParams,
) -> Vec<[f32; 4]> {
    render_srgb_cpu_reference_with_linear(input, params).1
}

pub(crate) fn render_srgb_cpu_reference_with_linear(
    input: &[[f32; 4]],
    params: RenderSrgbParams,
) -> (Vec<[f32; 4]>, Vec<[f32; 4]>) {
    input
        .iter()
        .map(|pixel| {
            let linear = [
                finite_or_zero(pixel[0]),
                finite_or_zero(pixel[1]),
                finite_or_zero(pixel[2]),
            ];
            let y = luma(linear);
            let y_tone = tone_curve_cpu(
                y,
                params.tone_curve_mode,
                params.render_contrast,
                params.epsilon.max(1.0e-7),
            );
            let scale = if y > params.epsilon.max(1.0e-7) {
                y_tone / y
            } else {
                0.0
            };
            let toned = [linear[0] * scale, linear[1] * scale, linear[2] * scale];
            let y_sat = luma(toned);
            let saturation = params.render_saturation.clamp(0.0, 4.0);
            let saturated = [
                y_sat + saturation * (toned[0] - y_sat),
                y_sat + saturation * (toned[1] - y_sat),
                y_sat + saturation * (toned[2] - y_sat),
            ];
            let mapped = gamut_map_cpu(saturated, params.gamut_mode);
            let mapped_linear = [mapped[0], mapped[1], mapped[2], 1.0];
            let final_srgb = [
                srgb_encode_cpu(mapped[0]),
                srgb_encode_cpu(mapped[1]),
                srgb_encode_cpu(mapped[2]),
                1.0,
            ];
            (mapped_linear, final_srgb)
        })
        .unzip()
}

pub(crate) fn noise_reduction_cpu_reference(
    input: &[[f32; 4]],
    params: NoiseReductionParams,
) -> Vec<[f32; 4]> {
    let width = params.width as usize;
    let height = params.height as usize;
    if input.is_empty() || width == 0 || height == 0 {
        return Vec::new();
    }
    let radius = params.radius.min(5) as i32;
    let luma_strength = params.luma_strength.clamp(0.0, 1.0);
    let chroma_strength = params.chroma_strength.clamp(0.0, 1.0);
    let spatial_sigma = params.spatial_sigma.max(0.25);
    let range_sigma = params.range_sigma.max(0.005);
    let edge_protection = params.edge_protection.max(0.0);
    let epsilon = params.epsilon.max(1.0e-7);
    if radius <= 0 || (luma_strength <= 0.0 && chroma_strength <= 0.0) {
        return input
            .iter()
            .map(|pixel| {
                [
                    finite_or_zero(pixel[0]).clamp(0.0, 1.0),
                    finite_or_zero(pixel[1]).clamp(0.0, 1.0),
                    finite_or_zero(pixel[2]).clamp(0.0, 1.0),
                    1.0,
                ]
            })
            .collect();
    }

    let sample = |x: i32, y: i32| -> [f32; 3] {
        let cx = x.clamp(0, width as i32 - 1) as usize;
        let cy = y.clamp(0, height as i32 - 1) as usize;
        let idx = cy * width + cx;
        [
            finite_or_zero(input[idx][0]).clamp(0.0, 1.0),
            finite_or_zero(input[idx][1]).clamp(0.0, 1.0),
            finite_or_zero(input[idx][2]).clamp(0.0, 1.0),
        ]
    };
    let inv_two_spatial_sigma2 = 1.0 / (2.0 * spatial_sigma * spatial_sigma);
    let inv_two_range_sigma2 = 1.0 / (2.0 * range_sigma * range_sigma);
    let mut output = vec![[0.0; 4]; input.len()];

    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let idx = y as usize * width + x as usize;
            let source = sample(x, y);
            let center_y = luma(source);
            let dx = luma(sample(x + 1, y)) - luma(sample(x - 1, y));
            let dy = luma(sample(x, y + 1)) - luma(sample(x, y - 1));
            let grad = (dx * dx + dy * dy).sqrt();
            let flatness = (1.0 / (1.0 + edge_protection * grad * 24.0)).clamp(0.0, 1.0);
            let effective_luma_strength = luma_strength * flatness;
            let effective_chroma_strength = chroma_strength * flatness;

            let mut weight_sum = 0.0f32;
            let mut y_sum = 0.0f32;
            let mut chroma_sum = [0.0f32; 3];
            for oy in -radius..=radius {
                for ox in -radius..=radius {
                    let neighbor = sample(x + ox, y + oy);
                    let neighbor_y = luma(neighbor);
                    let distance2 = (ox * ox + oy * oy) as f32;
                    let range_delta = center_y - neighbor_y;
                    let weight = (-distance2 * inv_two_spatial_sigma2
                        - range_delta * range_delta * inv_two_range_sigma2)
                        .exp();
                    weight_sum += weight;
                    y_sum += neighbor_y * weight;
                    chroma_sum[0] += (neighbor[0] - neighbor_y) * weight;
                    chroma_sum[1] += (neighbor[1] - neighbor_y) * weight;
                    chroma_sum[2] += (neighbor[2] - neighbor_y) * weight;
                }
            }
            let inv_weight = 1.0 / weight_sum.max(epsilon);
            let filtered_y = y_sum * inv_weight;
            let y2 = center_y + effective_luma_strength * (filtered_y - center_y);
            let chroma = [
                source[0] - center_y,
                source[1] - center_y,
                source[2] - center_y,
            ];
            let filtered_chroma = [
                chroma_sum[0] * inv_weight,
                chroma_sum[1] * inv_weight,
                chroma_sum[2] * inv_weight,
            ];
            let chroma2 = [
                chroma[0] + effective_chroma_strength * (filtered_chroma[0] - chroma[0]),
                chroma[1] + effective_chroma_strength * (filtered_chroma[1] - chroma[1]),
                chroma[2] + effective_chroma_strength * (filtered_chroma[2] - chroma[2]),
            ];
            output[idx] = [
                (y2 + chroma2[0]).clamp(0.0, 1.0),
                (y2 + chroma2[1]).clamp(0.0, 1.0),
                (y2 + chroma2[2]).clamp(0.0, 1.0),
                1.0,
            ];
        }
    }
    output
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

fn tone_curve_cpu(y: f32, mode: u32, contrast: f32, epsilon: f32) -> f32 {
    let y = y.clamp(0.0, 1.0);
    match mode {
        1 => (0.5 + contrast * (y - 0.5)).clamp(0.0, 1.0),
        2 => {
            let y_safe = y.clamp(epsilon, 1.0 - epsilon);
            1.0 / (1.0 + ((1.0 - y_safe) / y_safe).powf(contrast))
        }
        _ => y,
    }
}

fn gamut_map_cpu(rgb: [f32; 3], mode: u32) -> [f32; 3] {
    if mode == 0 {
        return [
            rgb[0].clamp(0.0, 1.0),
            rgb[1].clamp(0.0, 1.0),
            rgb[2].clamp(0.0, 1.0),
        ];
    }

    if rgb.iter().all(|value| (0.0..=1.0).contains(value)) {
        return rgb;
    }

    let y = luma(rgb).clamp(0.0, 1.0);
    let chroma = [rgb[0] - y, rgb[1] - y, rgb[2] - y];
    let mut amount = 1.0f32;
    for delta in chroma {
        if delta > 1.0e-6 {
            amount = amount.min((1.0 - y) / delta);
        } else if delta < -1.0e-6 {
            amount = amount.min(-y / delta);
        }
    }
    amount = amount.clamp(0.0, 1.0);
    [
        (y + amount * chroma[0]).clamp(0.0, 1.0),
        (y + amount * chroma[1]).clamp(0.0, 1.0),
        (y + amount * chroma[2]).clamp(0.0, 1.0),
    ]
}

fn srgb_encode_cpu(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn soft_limit_cpu(value: f32, strength: f32) -> f32 {
    if strength <= 0.0 {
        return value;
    }
    if value < 0.0 {
        return value / (1.0 + strength * value.abs() * 4.0);
    }
    if value > 1.0 {
        let excess = value - 1.0;
        return 1.0 + excess / (1.0 + strength * excess * 4.0);
    }
    value
}

fn neutral_tone_cpu(value: f32, soft_shoulder_strength: f32) -> f32 {
    let shoulder = soft_shoulder_strength.clamp(0.0, 1.0);
    let x = value.clamp(0.0, 1.0);
    let smooth = x * x * (3.0 - 2.0 * x);
    let mut y = x * 0.72 + smooth * 0.28;
    if shoulder > 0.0 && y > 0.78 {
        let knee = 0.78;
        let compressed = knee + (1.0 - knee) * (1.0 - (-(y - knee) / (1.0 - knee)).exp());
        y = y * (1.0 - shoulder) + compressed * shoulder;
    }
    y.clamp(0.0, 1.0)
}

fn smoothstep_cpu(edge0: f32, edge1: f32, value: f32) -> f32 {
    if edge1 <= edge0 {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn neutralize_highlight_white_cpu(rgb: [f32; 3]) -> [f32; 3] {
    let y = luma(rgb).clamp(0.0, 1.0);
    if y <= 0.78 {
        return rgb;
    }
    let max_channel = rgb[0].max(rgb[1]).max(rgb[2]);
    let min_channel = rgb[0].min(rgb[1]).min(rgb[2]);
    let chroma = (max_channel - min_channel).max(0.0);
    if chroma >= 0.42 {
        return rgb;
    }
    let highlight_weight = smoothstep_cpu(0.78, 0.96, y);
    let white_likeness = 1.0 - smoothstep_cpu(0.16, 0.42, chroma);
    let amount = (highlight_weight * white_likeness * 0.9).clamp(0.0, 0.9);
    if amount <= 0.0 {
        return rgb;
    }
    [
        (rgb[0] * (1.0 - amount) + y * amount).clamp(0.0, 1.0),
        (rgb[1] * (1.0 - amount) + y * amount).clamp(0.0, 1.0),
        (rgb[2] * (1.0 - amount) + y * amount).clamp(0.0, 1.0),
    ]
}

fn select_gpu_candidate(
    devices: &[GpuDeviceInfo],
    config: &GpuSelectionConfig,
) -> Option<GpuDeviceInfo> {
    if let Some(identity) = config.selected_d3d12_identity.as_ref() {
        if let Some(device) = devices.iter().find(|device| {
            device
                .d3d12_identity()
                .as_ref()
                .is_some_and(|candidate| candidate.matches_runtime_luid(identity))
        }) {
            return Some(device.clone());
        }
        if let Some(device) = devices.iter().find(|device| {
            device
                .d3d12_identity()
                .as_ref()
                .is_some_and(|candidate| candidate.matches_stable_identity(identity))
        }) {
            return Some(device.clone());
        }
    }
    if let Some(identity) = config.selected_cuda_identity.as_ref() {
        if let Some(device) = devices.iter().find(|device| {
            device
                .cuda_identity()
                .as_ref()
                .is_some_and(|candidate| identity.matches_runtime_identity(candidate))
        }) {
            return Some(device.clone());
        }
        if let Some(device) = devices.iter().find(|device| {
            device
                .cuda_identity()
                .as_ref()
                .is_some_and(|candidate| identity.matches_stable_identity(candidate))
        }) {
            return Some(device.clone());
        }
    }
    if let Some(index) = config.gpu_index {
        return devices
            .iter()
            .find(|device| device.index == index && device.api_backend != GpuApiBackend::Cpu)
            .cloned();
    }
    if let Some(name) = config.force_gpu_name.as_ref() {
        let needle = name.to_ascii_lowercase();
        if let Some(device) = devices.iter().find(|device| {
            device.api_backend != GpuApiBackend::Cpu
                && device.name.to_ascii_lowercase().contains(&needle)
        }) {
            return Some(device.clone());
        }
    }
    if matches!(config.processing_backend, GpuApiBackend::Metal) {
        return devices
            .iter()
            .find(|device| device.api_backend == GpuApiBackend::Metal)
            .cloned();
    }
    if matches!(config.processing_backend, GpuApiBackend::Cuda) {
        let cuda_devices = devices
            .iter()
            .filter(|device| device.api_backend == GpuApiBackend::Cuda);
        if config.prefer_high_performance_gpu {
            if let Some(device) = cuda_devices
                .clone()
                .find(|device| device.is_discrete || looks_like_high_performance_gpu(&device.name))
            {
                return Some(device.clone());
            }
        }
        return cuda_devices.cloned().next();
    }
    if matches!(
        config.processing_backend,
        GpuApiBackend::Auto | GpuApiBackend::D3d12
    ) {
        let d3d12_devices = devices
            .iter()
            .filter(|device| device.api_backend == GpuApiBackend::D3d12);
        if config.prefer_high_performance_gpu {
            if let Some(device) = d3d12_devices
                .clone()
                .find(|device| device.is_discrete || looks_like_high_performance_gpu(&device.name))
            {
                return Some(device.clone());
            }
        }
        return d3d12_devices.cloned().next();
    }
    None
}

fn build_density_mapping_smoke_input() -> Vec<[f32; 4]> {
    (0..257)
        .map(|idx| {
            let t = idx as f32 / 256.0;
            [-0.05 + t * 1.10, 0.05 + t * 1.20, 0.01 + t * 1.08, 1.0]
        })
        .collect()
}

fn build_normalize_base_log_smoke_input() -> Vec<[f32; 4]> {
    (0..257)
        .map(|idx| {
            let t = idx as f32 / 256.0;
            [
                0.01 + 0.72 * (0.08 + 0.90 * t),
                0.015 + 0.54 * (0.12 + 0.80 * t),
                0.02 + 0.38 * (0.16 + 0.72 * t),
                1.0,
            ]
        })
        .collect()
}

fn build_neutral_density_smoke_input() -> Vec<[f32; 4]> {
    (0..257)
        .map(|idx| {
            let t = idx as f32 / 256.0;
            [
                0.83 * (0.18 + 0.78 * t),
                0.62 * (0.24 + 0.70 * t),
                0.41 * (0.30 + 0.62 * t),
                1.0,
            ]
        })
        .collect()
}

fn build_bayer_proxy_smoke_mosaic() -> Vec<u16> {
    vec![
        1000, 2000, 1500, 2500, 2000, 3000, 2500, 3500, 1200, 2200, 1800, 2800, 2200, 3200, 2800,
        3800,
    ]
}

fn build_bayer_proxy_smoke_reference() -> Vec<[f32; 4]> {
    vec![
        [0.25, 0.50, 0.75, 1.0],
        [0.375, 0.625, 0.875, 1.0],
        [0.30, 0.55, 0.80, 1.0],
        [0.45, 0.70, 0.95, 1.0],
    ]
}

fn build_display_srgb_smoke_input_rec2020() -> Vec<[f32; 4]> {
    vec![
        [0.6274039, 0.06909729, 0.016391438, 1.0],
        [0.32928303, 0.9195404, 0.08801331, 1.0],
        [0.04331307, 0.011362316, 0.89559525, 1.0],
        [0.5, 0.5, 0.5, 1.0],
    ]
}

fn build_identity_smoke_input_rgba32f() -> Vec<[f32; 4]> {
    vec![
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [230.0 / 255.0, 120.0 / 255.0, 80.0 / 255.0, 1.0],
    ]
}

fn display_srgb_cpu_reference(input: &[[f32; 4]], input_color_space: u32) -> Vec<[f32; 4]> {
    input
        .iter()
        .map(|pixel| {
            let rgb = if input_color_space == 1 {
                mul_matrix3x3_vector(
                    REC2020_TO_LINEAR_SRGB,
                    [
                        finite_or_zero(pixel[0]),
                        finite_or_zero(pixel[1]),
                        finite_or_zero(pixel[2]),
                    ],
                )
            } else {
                [
                    finite_or_zero(pixel[0]),
                    finite_or_zero(pixel[1]),
                    finite_or_zero(pixel[2]),
                ]
            };
            [
                linear_to_srgb(rgb[0]).clamp(0.0, 1.0),
                linear_to_srgb(rgb[1]).clamp(0.0, 1.0),
                linear_to_srgb(rgb[2]).clamp(0.0, 1.0),
                1.0,
            ]
        })
        .collect()
}

fn mul_matrix3x3_vector(matrix: [[f32; 3]; 3], value: [f32; 3]) -> [f32; 3] {
    [
        matrix[0][0] * value[0] + matrix[0][1] * value[1] + matrix[0][2] * value[2],
        matrix[1][0] * value[0] + matrix[1][1] * value[1] + matrix[1][2] * value[2],
        matrix[2][0] * value[0] + matrix[2][1] * value[1] + matrix[2][2] * value[2],
    ]
}

fn pack_bayer_filters(cell: [[u32; 2]; 2]) -> u32 {
    let mut filters = 0u32;
    for row in 0..8u32 {
        for col in 0..2u32 {
            let color = cell[(row as usize) & 1][(col as usize) & 1];
            let shift = ((((row << 1) & 14) + (col & 1)) << 1) as u32;
            filters |= color << shift;
        }
    }
    filters
}

fn build_render_srgb_smoke_input() -> Vec<[f32; 4]> {
    (0..257)
        .map(|idx| {
            let t = idx as f32 / 256.0;
            [
                (0.02 + 0.96 * t).clamp(0.0, 1.0),
                (0.03 + 0.80 * t).clamp(0.0, 1.0),
                (0.04 + 0.68 * t).clamp(0.0, 1.0),
                1.0,
            ]
        })
        .collect()
}

fn build_noise_reduction_smoke_input(width: u32, height: u32) -> Vec<[f32; 4]> {
    let mut input = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 / (width.saturating_sub(1).max(1)) as f32;
            let fy = y as f32 / (height.saturating_sub(1).max(1)) as f32;
            let checker = if (x + y) % 2 == 0 { 0.018 } else { -0.014 };
            input.push([
                (0.18 + 0.58 * fx + checker).clamp(0.0, 1.0),
                (0.22 + 0.52 * fy - checker * 0.5).clamp(0.0, 1.0),
                (0.20 + 0.40 * (1.0 - fx) + checker * 0.75).clamp(0.0, 1.0),
                1.0,
            ]);
        }
    }
    input
}

struct Float4Diff {
    mean_abs_error: f32,
    max_abs_error: f32,
    p99_abs_error: f32,
}

fn compare_float4_images(expected: &[[f32; 4]], actual: &[[f32; 4]]) -> Float4Diff {
    let mut errors = Vec::with_capacity(expected.len().saturating_mul(4));
    for (lhs, rhs) in expected.iter().zip(actual.iter()) {
        for channel in 0..4 {
            errors.push((lhs[channel] - rhs[channel]).abs());
        }
    }
    errors.sort_by(|a, b| a.total_cmp(b));
    let sum: f32 = errors.iter().sum();
    let mean_abs_error = if errors.is_empty() {
        0.0
    } else {
        sum / errors.len() as f32
    };
    let max_abs_error = errors.last().copied().unwrap_or(0.0);
    let p99_index = if errors.is_empty() {
        0
    } else {
        ((errors.len() - 1) as f32 * 0.99).round() as usize
    };
    Float4Diff {
        mean_abs_error,
        max_abs_error,
        p99_abs_error: errors.get(p99_index).copied().unwrap_or(0.0),
    }
}

fn looks_like_high_performance_gpu(name: &str) -> bool {
    let lowered = name.to_ascii_lowercase();
    lowered.contains("nvidia")
        || lowered.contains("geforce")
        || lowered.contains("rtx")
        || lowered.contains("gtx")
        || lowered.contains("radeon rx")
        || lowered.contains("radeon pro")
        || lowered.contains("rx ")
        || lowered.contains("arc")
}

fn vendor_name(vendor_id: u32) -> String {
    match vendor_id {
        0x10DE => "NVIDIA".to_string(),
        0x1002 | 0x1022 => "AMD".to_string(),
        0x8086 => "Intel".to_string(),
        0x1414 => "Microsoft".to_string(),
        other => format!("0x{other:04X}"),
    }
}

fn classify_device(name: &str, dedicated_video_memory: u64) -> GpuDeviceType {
    if looks_like_high_performance_gpu(name) || dedicated_video_memory >= 512 {
        GpuDeviceType::Discrete
    } else if dedicated_video_memory == 0 {
        GpuDeviceType::Integrated
    } else {
        GpuDeviceType::Unknown
    }
}

#[cfg(windows)]
fn enumerate_native_gpus() -> Vec<GpuDeviceInfo> {
    let mut devices = enumerate_d3d12_gpus();
    devices.extend(cuda_driver::enumerate_cuda_gpus());
    devices
}

#[cfg(windows)]
fn enumerate_d3d12_gpus() -> Vec<GpuDeviceInfo> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory6, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
    };

    let mut devices = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory6>() }) else {
        return devices;
    };
    let mut index = 0u32;
    loop {
        let adapter = unsafe {
            factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                index,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            )
        };
        let Ok(adapter) = adapter else {
            break;
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let name = utf16_device_name(&desc.Description);
            if name.eq_ignore_ascii_case("Microsoft Basic Render Driver") {
                index += 1;
                continue;
            }
            let dedicated_bytes = desc.DedicatedVideoMemory as u64;
            let dedicated_mb = dedicated_bytes / (1024 * 1024);
            let available_mb = query_d3d12_available_memory_mb(&adapter)
                .map(|available| available.min(dedicated_mb));
            let device_type = classify_device(&name, dedicated_mb);
            let is_software_adapter = (desc.Flags
                & windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)
                != 0;
            devices.push(GpuDeviceInfo {
                index: 0,
                name,
                vendor: vendor_name(desc.VendorId),
                device_type,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: device_type == GpuDeviceType::Integrated,
                is_discrete: device_type == GpuDeviceType::Discrete,
                memory_total_mb: Some(dedicated_mb),
                memory_available_mb: available_mb,
                adapter_luid_low: Some(desc.AdapterLuid.LowPart),
                adapter_luid_high: Some(desc.AdapterLuid.HighPart),
                vendor_id: Some(desc.VendorId),
                device_id: Some(desc.DeviceId),
                subsystem_id: Some(desc.SubSysId),
                revision: Some(desc.Revision),
                dedicated_video_memory_bytes: Some(dedicated_bytes),
                is_software_adapter,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            });
        }
        index += 1;
    }
    devices
}

#[cfg(windows)]
fn query_d3d12_available_memory_mb(
    adapter: &windows::Win32::Graphics::Dxgi::IDXGIAdapter1,
) -> Option<u64> {
    use windows::core::Interface;

    let adapter3 = adapter
        .cast::<windows::Win32::Graphics::Dxgi::IDXGIAdapter3>()
        .ok()?;
    let mut info = windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    unsafe {
        adapter3
            .QueryVideoMemoryInfo(
                0,
                windows::Win32::Graphics::Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
                &mut info,
            )
            .ok()?;
    }
    let available = info.Budget.saturating_sub(info.CurrentUsage);
    Some(available / (1024 * 1024))
}

#[cfg(not(windows))]
fn enumerate_native_gpus() -> Vec<GpuDeviceInfo> {
    Vec::new()
}

#[cfg(windows)]
fn utf16_device_name(values: &[u16]) -> String {
    let len = values
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(values.len());
    String::from_utf16_lossy(&values[..len])
}

fn resolved_backend_label(requested: GpuApiBackend, enabled: bool) -> String {
    if !enabled {
        return GpuApiBackend::Cpu.label().to_string();
    }
    match requested {
        GpuApiBackend::Auto => GpuApiBackend::Auto.label().to_string(),
        GpuApiBackend::D3d12 => GpuApiBackend::D3d12.label().to_string(),
        GpuApiBackend::Cuda => GpuApiBackend::Cuda.label().to_string(),
        GpuApiBackend::Metal => GpuApiBackend::Metal.label().to_string(),
        GpuApiBackend::Cpu => GpuApiBackend::Cpu.label().to_string(),
    }
}

pub fn estimate_gpu_memory_used_mb(width: u32, height: u32, float_rgba_buffers: u32) -> u64 {
    let bytes_per_float_rgba = 16_u64;
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    pixels
        .saturating_mul(bytes_per_float_rgba)
        .saturating_mul(u64::from(float_rgba_buffers))
        .div_ceil(1024 * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_to_gpu_rgba32f_expands_rgb_and_fixes_alpha() {
        let image = ImageBuffer::from_u8(
            &[
                255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 230, 120, 80, 12, 34, 56,
            ],
            3,
            2,
        );

        let rgba = image_to_gpu_rgba32f("test_rgba_contract", &image);

        assert_eq!(rgba[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(rgba[1], [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(rgba[2], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(rgba[3], [1.0, 1.0, 1.0, 1.0]);
        assert!((rgba[4][0] - 230.0 / 255.0).abs() <= f32::EPSILON);
        assert!((rgba[4][1] - 120.0 / 255.0).abs() <= f32::EPSILON);
        assert!((rgba[4][2] - 80.0 / 255.0).abs() <= f32::EPSILON);
        assert_eq!(rgba[4][3], 1.0);
    }

    #[test]
    fn image_from_gpu_rgba32f_ignores_alpha_and_preserves_rgb_order() {
        let source = ImageBuffer::new(2, 3);
        let rgba = vec![
            [1.0, 0.0, 0.0, 0.25],
            [0.0, 1.0, 0.0, 0.50],
            [0.0, 0.0, 1.0, 0.75],
            [1.0, 1.0, 1.0, 1.0],
            [230.0 / 255.0, 120.0 / 255.0, 80.0 / 255.0, 0.0],
            [12.0 / 255.0, 34.0 / 255.0, 56.0 / 255.0, 1.0],
        ];

        let image = image_from_gpu_rgba32f(
            "test_rgba_contract",
            2,
            3,
            ColorSpace::LinearRgb,
            &source,
            &rgba,
        );

        assert_eq!(
            image.to_u8(),
            vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 230, 120, 80, 12, 34, 56,]
        );
    }

    #[test]
    fn identity_smoke_input_contains_channel_order_sentinels() {
        let input = build_identity_smoke_input_rgba32f();

        assert_eq!(input[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(input[1], [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(input[2], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(input[3], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(input[4][3], 1.0);
        assert!(input[4][0] > input[4][1]);
        assert!(input[4][1] > input[4][2]);
    }

    #[test]
    fn auto_backend_prefers_d3d12_when_available() {
        let diag = select_processing_backend(&GpuSelectionConfig::default(), 4000, 3000, 2);
        if list_available_gpus()
            .iter()
            .any(|device| device.api_backend == GpuApiBackend::D3d12)
        {
            assert_eq!(diag.processing_backend, "d3d12");
            assert!(!diag.fallback_used);
            assert!(diag.fallback_reason.contains("auto-selected"));
        } else {
            assert_eq!(diag.processing_backend, "cpu");
            assert!(diag.fallback_used);
            assert!(diag.fallback_reason.contains("CPU reference"));
        }
    }

    #[test]
    fn gpu_mode_off_uses_cpu_without_backend_fallback() {
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Off,
            ..GpuSelectionConfig::default()
        };
        let diag = select_processing_backend(&config, 1200, 800, 0);
        assert_eq!(diag.processing_backend, "cpu");
        assert!(!diag.fallback_used);
        assert!(diag.fallback_reason.contains("off"));
    }

    #[test]
    fn cuda_backend_api_is_production_processing_candidate() {
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Custom,
            processing_backend: GpuApiBackend::Cuda,
            export_backend: GpuApiBackend::Cuda,
            display_backend: GpuApiBackend::Cuda,
            ..GpuSelectionConfig::default()
        };
        let diag = select_processing_backend(&config, 1200, 800, 0);

        if list_available_gpus()
            .iter()
            .any(|device| device.api_backend == GpuApiBackend::Cuda)
        {
            assert_eq!(diag.processing_backend, "cuda");
            assert!(!diag.fallback_used);
            assert!(diag.fallback_reason.contains("Basic production"));
        } else {
            assert_eq!(diag.processing_backend, "cpu");
            assert!(diag.fallback_used);
        }
        assert_eq!(diag.export_backend, "cuda");
        assert_eq!(diag.display_backend, "cuda");
        assert!(diag.fallback_reason.contains("CUDA"));
    }

    #[test]
    fn cuda_candidate_selection_uses_cuda_devices_only() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7018),
                adapter_luid_low: Some(11),
                adapter_luid_high: Some(1),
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
            GpuDeviceInfo {
                index: 2,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8191),
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(8191 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
        ];
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Custom,
            processing_backend: GpuApiBackend::Cuda,
            ..GpuSelectionConfig::default()
        };

        let selected = select_gpu_candidate(&devices, &config).unwrap();
        assert_eq!(selected.api_backend, GpuApiBackend::Cuda);
        assert_eq!(selected.index, 2);
    }

    #[test]
    fn cuda_candidate_selection_prefers_pinned_uuid_over_index() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "NVIDIA GeForce RTX 2060".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(6144),
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(6144 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-2060".to_string()),
                cuda_luid: Some("00000000:00001234".to_string()),
                cuda_device_node_mask: Some(1),
            },
            GpuDeviceInfo {
                index: 2,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8191),
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(8191 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(1),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
        ];
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Custom,
            processing_backend: GpuApiBackend::Cuda,
            gpu_index: Some(1),
            selected_cuda_identity: Some(CudaAdapterIdentity {
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                ordinal: 99,
                uuid: Some("CUDA-RTX-3070".to_string()),
                luid: None,
                device_node_mask: None,
                total_memory_bytes: Some(8191 * 1024 * 1024),
            }),
            ..GpuSelectionConfig::default()
        };

        let selected = select_gpu_candidate(&devices, &config).unwrap();
        assert_eq!(selected.index, 2);
        assert_eq!(
            selected.cuda_identity().and_then(|identity| identity.uuid),
            Some("cuda-rtx-3070".to_string())
        );
    }

    #[test]
    fn preferred_d3d12_config_pins_nvidia_adapter_when_present() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "AMD Radeon(TM) Graphics".to_string(),
                vendor: "AMD".to_string(),
                device_type: GpuDeviceType::Unknown,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: true,
                is_discrete: false,
                memory_total_mb: Some(496),
                memory_available_mb: Some(320),
                adapter_luid_low: Some(21),
                adapter_luid_high: Some(2),
                vendor_id: Some(0x1002),
                device_id: Some(0x1638),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(496 * 1024 * 1024),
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
                memory_available_mb: Some(7018),
                adapter_luid_low: Some(22),
                adapter_luid_high: Some(2),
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
            GpuDeviceInfo {
                index: 3,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8191),
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(8191 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
        ];

        let config = preferred_d3d12_gpu_config_from_devices(&devices).unwrap();

        assert_eq!(config.gpu_mode, GpuMode::Custom);
        assert_eq!(config.processing_backend, GpuApiBackend::D3d12);
        assert_eq!(config.export_backend, GpuApiBackend::D3d12);
        assert_eq!(config.display_backend, GpuApiBackend::D3d12);
        assert_eq!(config.gpu_index, Some(2));
        assert_eq!(
            config.force_gpu_name.as_deref(),
            Some("NVIDIA GeForce RTX 3070 Laptop GPU")
        );
        assert_eq!(
            config
                .selected_d3d12_identity
                .as_ref()
                .map(D3d12AdapterIdentity::luid_label)
                .as_deref(),
            Some("00000002:00000016")
        );
        assert!(config.prefer_high_performance_gpu);
    }

    #[test]
    fn preferred_d3d12_selects_rtx_over_integrated_shared_memory() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "AMD Radeon(TM) Graphics".to_string(),
                vendor: "AMD".to_string(),
                device_type: GpuDeviceType::Integrated,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: true,
                is_discrete: false,
                memory_total_mb: Some(496),
                // Simulates DXGI shared-memory looking much larger than
                // dedicated VRAM. Ranking must cap this to DedicatedVideoMemory.
                memory_available_mb: Some(15_000),
                adapter_luid_low: Some(0x155A4),
                adapter_luid_high: Some(0),
                vendor_id: Some(0x1002),
                device_id: Some(0x1638),
                subsystem_id: Some(0x103C1043),
                revision: Some(197),
                dedicated_video_memory_bytes: Some(496 * 1024 * 1024),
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
                memory_available_mb: Some(7250),
                adapter_luid_low: Some(0x184FD),
                adapter_luid_high: Some(0),
                vendor_id: Some(0x10DE),
                device_id: Some(0x249D),
                subsystem_id: Some(0x103C1043),
                revision: Some(161),
                dedicated_video_memory_bytes: Some(8018 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
        ];

        let config = preferred_d3d12_gpu_config_from_devices(&devices).unwrap();

        assert_eq!(config.gpu_index, Some(2));
        assert_eq!(
            config.force_gpu_name.as_deref(),
            Some("NVIDIA GeForce RTX 3070 Laptop GPU")
        );
        assert_eq!(
            config
                .selected_d3d12_identity
                .as_ref()
                .map(|identity| identity.vendor_id),
            Some(0x10DE)
        );
    }

    #[test]
    fn auto_mode_uses_d3d12_not_cuda_for_production() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7250),
                adapter_luid_low: Some(1),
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
            GpuDeviceInfo {
                index: 2,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::Cuda,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8191),
                memory_available_mb: None,
                adapter_luid_low: None,
                adapter_luid_high: None,
                vendor_id: None,
                device_id: None,
                subsystem_id: None,
                revision: None,
                dedicated_video_memory_bytes: Some(8191 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: Some(0),
                cuda_uuid: Some("cuda-rtx-3070".to_string()),
                cuda_luid: Some("00000000:00018EA1".to_string()),
                cuda_device_node_mask: Some(1),
            },
        ];
        let selected = select_gpu_candidate(&devices, &GpuSelectionConfig::default()).unwrap();

        assert_eq!(selected.api_backend, GpuApiBackend::D3d12);
        assert_eq!(selected.index, 1);
    }

    #[test]
    fn metal_backend_stub_is_diagnostic_only() {
        let backend = MetalBackendStub;
        let result = backend.identity_self_test(&GpuSelectionConfig::default());

        assert_eq!(backend.api_backend(), GpuApiBackend::Metal);
        assert!(!backend.production_ready());
        assert!(!result.passed);
        assert_eq!(result.backend, "metal");
        assert!(result
            .skipped_reason
            .as_deref()
            .unwrap_or_default()
            .contains("future production target"));
    }

    #[test]
    fn d3d12_adapter_identity_uses_luid_for_runtime_verification() {
        let selected = D3d12AdapterIdentity {
            name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
            vendor_id: 0x10DE,
            device_id: 0x24DD,
            subsystem_id: Some(0x1458),
            revision: Some(1),
            adapter_luid_low: 0x1234,
            adapter_luid_high: 0xABCD,
            dedicated_video_memory_bytes: 8 * 1024 * 1024 * 1024,
            is_software_adapter: false,
        };
        let mut actual = selected.clone();
        actual.name = "Renamed adapter".to_string();

        assert!(selected.matches_runtime_luid(&actual));
        actual.adapter_luid_low = 0x5678;
        assert!(!selected.matches_runtime_luid(&actual));
    }

    #[test]
    fn d3d12_adapter_identity_can_be_reselected_after_luid_changes() {
        let stored = D3d12AdapterIdentity {
            name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
            vendor_id: 0x10DE,
            device_id: 0x24DD,
            subsystem_id: Some(0),
            revision: Some(1),
            adapter_luid_low: 100,
            adapter_luid_high: 1,
            dedicated_video_memory_bytes: 8018 * 1024 * 1024,
            is_software_adapter: false,
        };
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 7,
                name: stored.name.clone(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(7000),
                adapter_luid_low: Some(200),
                adapter_luid_high: Some(2),
                vendor_id: Some(stored.vendor_id),
                device_id: Some(stored.device_id),
                subsystem_id: stored.subsystem_id,
                revision: stored.revision,
                dedicated_video_memory_bytes: Some(stored.dedicated_video_memory_bytes),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
        ];
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Custom,
            processing_backend: GpuApiBackend::D3d12,
            selected_d3d12_identity: Some(stored),
            ..GpuSelectionConfig::default()
        };

        let selected = select_gpu_candidate(&devices, &config).unwrap();

        assert_eq!(selected.index, 7);
        assert_eq!(selected.adapter_luid_low, Some(200));
    }

    #[test]
    fn preferred_d3d12_config_uses_available_vram_first() {
        let devices = vec![
            GpuDeviceInfo::cpu_reference(),
            GpuDeviceInfo {
                index: 1,
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                vendor: "NVIDIA".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(8018),
                memory_available_mb: Some(512),
                adapter_luid_low: Some(31),
                adapter_luid_high: Some(3),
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
            GpuDeviceInfo {
                index: 2,
                name: "AMD Radeon RX 7900".to_string(),
                vendor: "AMD".to_string(),
                device_type: GpuDeviceType::Discrete,
                api_backend: GpuApiBackend::D3d12,
                is_integrated: false,
                is_discrete: true,
                memory_total_mb: Some(16000),
                memory_available_mb: Some(12000),
                adapter_luid_low: Some(32),
                adapter_luid_high: Some(3),
                vendor_id: Some(0x1002),
                device_id: Some(0x744C),
                subsystem_id: Some(0),
                revision: Some(1),
                dedicated_video_memory_bytes: Some(16000 * 1024 * 1024),
                is_software_adapter: false,
                cuda_ordinal: None,
                cuda_uuid: None,
                cuda_luid: None,
                cuda_device_node_mask: None,
            },
        ];

        let config = preferred_d3d12_gpu_config_from_devices(&devices).unwrap();

        assert_eq!(config.gpu_index, Some(2));
        assert_eq!(config.force_gpu_name.as_deref(), Some("AMD Radeon RX 7900"));
    }

    #[test]
    fn cuda_smoke_result_is_structured_even_when_driver_is_missing() {
        let result = run_cuda_smoke_test(&GpuSelectionConfig::default());
        assert_eq!(result.backend, "cuda");
        assert_eq!(
            result.input_len,
            build_normalize_base_log_smoke_input().len()
                + build_density_mapping_smoke_input().len()
                + build_neutral_density_smoke_input().len()
                + build_noise_reduction_smoke_input(16, 16).len()
                + build_render_srgb_smoke_input().len()
                + build_display_srgb_smoke_input_rec2020().len()
                + build_bayer_proxy_smoke_reference().len()
                + build_identity_smoke_input_rgba32f().len()
        );
        if !result.passed {
            assert!(result.skipped_reason.is_some() || result.error.is_some());
        }
    }

    #[test]
    fn device_list_always_includes_cpu_reference() {
        let devices = list_available_gpus();
        assert!(devices.iter().any(|device| {
            device.api_backend == GpuApiBackend::Cpu && device.name == "CPU reference backend"
        }));
    }

    #[test]
    fn parses_tile_settings() {
        assert_eq!(
            "2048".parse::<TileSizeSetting>().unwrap(),
            TileSizeSetting::Fixed(2048)
        );
        assert_eq!(
            "auto".parse::<TileHaloSetting>().unwrap(),
            TileHaloSetting::Auto
        );
    }

    #[test]
    fn density_mapping_cpu_reference_clamps_per_channel() {
        let input = [[0.0, 0.2, 2.0, 0.0], [0.5, 0.65, 0.55, 0.0]];
        let params = DensityMappingParams {
            black: [0.1, 0.2, 0.3],
            white: [0.9, 1.1, 0.8],
            epsilon: 1.0e-6,
        };
        let output = density_mapping_cpu_reference(&input, params);
        assert_eq!(output[0], [0.0, 0.0, 1.0, 1.0]);
        assert!((output[1][0] - 0.5).abs() < 1.0e-6);
        assert!((output[1][1] - 0.5).abs() < 1.0e-6);
        assert!((output[1][2] - 0.5).abs() < 1.0e-6);
        assert_eq!(output[1][3], 1.0);
    }

    #[test]
    fn normalize_base_log_cpu_reference_matches_density_equation() {
        let input = [[0.73, 0.555, 0.40, 1.0], [0.37, 0.285, 0.21, 1.0]];
        let params = NormalizeBaseLogParams {
            black: [0.01, 0.015, 0.02],
            base: [0.72, 0.54, 0.38],
            density_gains: [1.0, 1.0, 1.0],
            chroma_density_gain: 1.0,
            epsilon: 1.0e-6,
        };
        let output = normalize_base_log_cpu_reference(&input, params);
        assert!(output[0][0].abs() < 1.0e-6);
        assert!(output[0][1].abs() < 1.0e-6);
        assert!(output[0][2].abs() < 1.0e-6);
        for channel in 0..3 {
            assert!((output[1][channel] - 0.30103).abs() < 1.0e-4);
        }
    }

    #[test]
    fn render_srgb_cpu_reference_encodes_srgb() {
        let input = [[0.25, 0.5, 0.75, 1.0]];
        let params = RenderSrgbParams {
            tone_curve_mode: 0,
            gamut_mode: 0,
            render_contrast: 1.0,
            render_saturation: 1.0,
            epsilon: 1.0e-6,
        };
        let output = render_srgb_cpu_reference(&input, params);
        assert!(output[0][0] > input[0][0]);
        assert!(output[0][1] > input[0][1]);
        assert!(output[0][2] > input[0][2]);
        assert_eq!(output[0][3], 1.0);
    }

    #[test]
    fn render_srgb_cpu_reference_exposes_linear_and_srgb_outputs() {
        let input = [[0.18, 0.36, 0.72, 1.0]];
        let params = RenderSrgbParams {
            tone_curve_mode: 2,
            gamut_mode: 1,
            render_contrast: 1.08,
            render_saturation: 1.15,
            epsilon: 1.0e-6,
        };

        let (mapped_linear, final_srgb) = render_srgb_cpu_reference_with_linear(&input, params);

        assert_ne!(mapped_linear[0], final_srgb[0]);
        assert_eq!(mapped_linear[0][3], 1.0);
        assert_eq!(final_srgb[0][3], 1.0);
        assert!(mapped_linear[0][0] <= 1.0);
        assert!(final_srgb[0][0] > mapped_linear[0][0]);
    }

    #[test]
    fn render_srgb_cpu_reference_changes_with_render_parameters() {
        let input = [[0.22, 0.42, 0.68, 1.0]];
        let neutral = RenderSrgbParams {
            tone_curve_mode: 0,
            gamut_mode: 0,
            render_contrast: 1.0,
            render_saturation: 1.0,
            epsilon: 1.0e-6,
        };
        let punchy = RenderSrgbParams {
            tone_curve_mode: 2,
            gamut_mode: 1,
            render_contrast: 1.12,
            render_saturation: 1.3,
            epsilon: 1.0e-6,
        };

        let neutral_output = render_srgb_cpu_reference(&input, neutral);
        let punchy_output = render_srgb_cpu_reference(&input, punchy);
        let diff: f32 = neutral_output[0][0..3]
            .iter()
            .zip(punchy_output[0][0..3].iter())
            .map(|(a, b)| (a - b).abs())
            .sum();

        assert!(diff > 0.01);
    }

    #[cfg(windows)]
    #[test]
    fn cuda_full_density_self_test_uses_cached_device_resident_pipeline_when_available() {
        let result = run_cuda_full_density_pipeline_self_test(&GpuSelectionConfig::default());

        if result.error.is_some() {
            return;
        }

        assert!(result.passed);
        assert!(result.cache_used);
        assert!(!result.smoke_wrapper_used);
        assert!(result.device_resident_chain_used);
        assert_eq!(result.intermediate_readback_count, 0);
        assert_eq!(result.kernel_count, 4);
        assert!(result.real_cuda_gpu_ms.unwrap_or_default() > 0.0);
    }

    #[test]
    fn neutral_density_cpu_reference_matches_expected_channel_order() {
        let input = [[0.83, 0.31, 0.205, 1.0]];
        let params = NeutralDensityParams {
            base: [0.83, 0.62, 0.41],
            black: [0.0, 0.0, 0.0],
            white: [1.0, 1.0, 1.0],
            gains: [1.0, 1.0, 1.0],
            soft_shoulder: 0.0,
            epsilon: 1.0e-6,
        };
        let output = neutral_density_cpu_reference(&input, params);

        assert!(output[0][0] < 1.0e-6);
        assert!((output[0][1] - output[0][2]).abs() < 1.0e-6);
        assert!(output[0][1] > 0.20);
        assert_eq!(output[0][3], 1.0);
    }

    #[test]
    fn neutral_density_highlight_white_guard_reduces_pink_cast() {
        let pinkish_white = [0.98, 0.86, 0.94];
        let neutralized = neutralize_highlight_white_cpu(pinkish_white);
        let before_chroma = pinkish_white[0].max(pinkish_white[1]).max(pinkish_white[2])
            - pinkish_white[0].min(pinkish_white[1]).min(pinkish_white[2]);
        let after_chroma = neutralized[0].max(neutralized[1]).max(neutralized[2])
            - neutralized[0].min(neutralized[1]).min(neutralized[2]);

        assert!(after_chroma < before_chroma * 0.5);
        assert!(luma(neutralized) > 0.88);
    }

    #[test]
    fn neutral_density_highlight_white_guard_preserves_saturated_color() {
        let saturated_yellow = [1.0, 0.95, 0.12];
        let neutralized = neutralize_highlight_white_cpu(saturated_yellow);
        let delta = (neutralized[0] - saturated_yellow[0]).abs()
            + (neutralized[1] - saturated_yellow[1]).abs()
            + (neutralized[2] - saturated_yellow[2]).abs();

        assert!(delta < 0.02);
    }

    #[test]
    fn production_full_density_pipeline_rejects_disabled_gpu() {
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Off,
            ..GpuSelectionConfig::default()
        };
        let image = ImageBuffer::new(1, 1);

        let err = run_gpu_full_density_pipeline_production(
            &config,
            &image,
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            1.0,
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            1.0e-6,
            &FilmNoiseReductionSettings::default(),
            &PositiveRenderSettings::default(),
        )
        .unwrap_err();

        assert!(err.contains("not requested"));
    }

    #[test]
    fn noise_reduction_cpu_reference_uses_radius_five_policy() {
        let input = build_noise_reduction_smoke_input(12, 12);
        let radius3 = NoiseReductionParams {
            width: 12,
            height: 12,
            radius: 3,
            luma_strength: 0.3,
            chroma_strength: 0.35,
            spatial_sigma: 2.2,
            range_sigma: 0.08,
            edge_protection: 1.0,
            epsilon: 1.0e-6,
        };
        let mut radius5 = radius3;
        radius5.radius = 5;
        let mut radius99 = radius3;
        radius99.radius = 99;

        let out3 = noise_reduction_cpu_reference(&input, radius3);
        let out5 = noise_reduction_cpu_reference(&input, radius5);
        let out99 = noise_reduction_cpu_reference(&input, radius99);

        let diff35 = compare_float4_images(&out3, &out5);
        let diff599 = compare_float4_images(&out5, &out99);
        assert!(diff35.mean_abs_error > 1.0e-5);
        assert!(diff599.max_abs_error < 1.0e-7);
    }

    #[test]
    fn production_neutral_density_pipeline_rejects_disabled_gpu() {
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Off,
            ..GpuSelectionConfig::default()
        };
        let image = ImageBuffer::new(1, 1);

        let err = run_gpu_neutral_density_production(
            &config,
            &image,
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            0.0,
            1.0e-6,
        )
        .unwrap_err();

        assert!(err.contains("not requested"));
    }

    #[test]
    fn display_srgb_rejects_disabled_gpu() {
        let config = GpuSelectionConfig {
            gpu_mode: GpuMode::Off,
            ..GpuSelectionConfig::default()
        };
        let image = ImageBuffer::new(1, 1);

        let err = run_gpu_display_srgb(&config, &image).unwrap_err();

        assert!(err.contains("display sRGB transform"));
    }

    #[test]
    fn noise_reduction_cpu_reference_off_is_identity() {
        let input = build_noise_reduction_smoke_input(4, 4);
        let params = NoiseReductionParams {
            width: 4,
            height: 4,
            radius: 0,
            luma_strength: 0.0,
            chroma_strength: 0.0,
            spatial_sigma: 1.0,
            range_sigma: 0.05,
            edge_protection: 1.0,
            epsilon: 1.0e-6,
        };
        let output = noise_reduction_cpu_reference(&input, params);
        assert_eq!(output, input);
    }
}
