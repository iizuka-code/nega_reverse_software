pub mod color;
pub mod dust;
pub mod editing;
pub mod gpu;
pub mod image;
pub mod metrics;
pub mod pipeline;
pub mod render;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SilverTurnError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("TIFF decode error: {0}")]
    TiffDecode(tiff::TiffError),

    #[error("TIFF encode error: {0}")]
    TiffEncode(tiff::TiffError),

    #[error("image codec error: {reason}")]
    ImageCodec { reason: String },

    #[error("unsupported format: {reason}")]
    UnsupportedFormat { reason: String },

    #[error("invalid dimensions: {width}x{height} — {reason}")]
    InvalidDimensions {
        width: u32,
        height: u32,
        reason: String,
    },

    #[error("film base estimation failed: {reason}")]
    FilmBaseEstimation { reason: String },

    #[error("pipeline error: {reason}")]
    Pipeline { reason: String },

    #[error("RAW decode error: {0}")]
    RawDecode(String),
}

pub type Result<T> = std::result::Result<T, SilverTurnError>;

// Re-exports for convenience
pub use color::neutral_negative::{
    apply_inversion_in_place, convert_neutral_negative, convert_neutral_negative_with_gpu,
    convert_region_negative, invert_color_negative_density, invert_color_negative_density_with_gpu,
    reduce_film_noise, render_positive_from_linear, ColorNegativeDensityResult,
    ColorNegativeDensityTimings, FilmBaseEstimateMethod, FilmNoiseReductionDiagnostics,
    FilmNoiseReductionResult, FilmNoiseReductionSettings, GamutMode, InversionError,
    NeutralNegativeConfig, NeutralNegativeReport, NeutralNegativeResult, NoisePreset,
    OutputTransfer, PositiveRenderDiagnostics, PositiveRenderResult, PositiveRenderSettings,
    RegionDensitySettings, RegionInversionMode, RegionNegativeConfig, RenderPreset, ToneCurveMode,
    WhiteBalanceDensityPolicy, NEUTRAL_DENSITY_STOCK_MODEL, PASSTHROUGH_STOCK_MODEL,
    REGION_COLOR_NEGATIVE_STOCK_MODEL,
};
pub use dust::{detect_dust, DustDetectionConfig, DustDetectionResult, DustPolarity, DustSpot};
pub use editing::{
    ColorCastAdjust, ContrastAdjust, EditingConfig, ExposureAdjust, HighlightShadowAdjust,
    WhiteBalanceAdjust,
};
pub use gpu::{
    estimate_gpu_memory_used_mb, gpu_require_enabled, gpu_stress_hold_mb_from_env,
    gpu_trace_enabled, last_gpu_trace_snapshot, list_available_gpus, log_gpu_config_snapshot,
    log_gpu_fallback, preferred_d3d12_gpu_config, preferred_d3d12_gpu_config_from_devices,
    run_cuda_full_density_pipeline_self_test, run_cuda_pipeline_self_test, run_cuda_smoke_test,
    run_cuda_stress_test, run_gpu_adapter_self_test, run_gpu_bayer_sensor_proxy,
    run_gpu_density_mapping, run_gpu_density_pipeline, run_gpu_density_pipeline_production,
    run_gpu_full_density_pipeline, run_gpu_full_density_pipeline_production,
    run_gpu_identity_roundtrip, run_gpu_neutral_density_production, run_gpu_noise_reduction,
    run_gpu_normalize_base_log, run_gpu_render_srgb, run_gpu_smoke_test, run_gpu_stress_test,
    select_processing_backend, CpuGpuCompareDiagnostics, CudaAdapterIdentity,
    CudaPipelineSelfTestResult, CudaStressTestResult, D3d12AdapterIdentity, GpuApiBackend,
    GpuBayerProxyOutput, GpuDensityMappingOutput, GpuDensityPipelineOutput,
    GpuDensityPipelineProductionOutput, GpuDeviceInfo, GpuDeviceType, GpuFullDensityPipelineOutput,
    GpuIdentityOutput, GpuMode, GpuNeutralDensityProductionOutput, GpuNoiseReductionOutput,
    GpuNormalizeBaseLogOutput, GpuPerformanceTimings, GpuRenderSrgbOutput, GpuSelectionConfig,
    GpuSelectionDiagnostics, GpuSmokeTestResult, GpuStressTestOptions, GpuStressTestResult,
    GpuTraceRecord, TileHaloSetting, TileSizeSetting,
};
pub use image::buffer::{ColorSpace, ImageBuffer, ImageMetadata};
pub use pipeline::{convert, ConversionConfig, ConversionResult};
pub use render::{
    build_bayer_sensor_proxy, normalize_sensor_sample, BayerSensorProxySpec, CacheKey,
    CloneOperation, CloneStrokeId, EditRecipe, ExportColorMetadata, ExportColorProfile,
    ExportOutputTransform, ExportReplayResult, ExportResolution, ExportSpec, HealOperation,
    OperationId, PreviewResult, PreviewSpec, PreviewTileRequest, RawMeta, RawSensorKind,
    RenderChange, RenderEngine, RenderKind, RenderSourceProvider, RenderStage, RenderStatistics,
    RetouchOperation, RetouchStrokeId, RetouchTool, RollProfile, ScheduledTile,
    SensorProxyFallback, SensorProxyResult, SourceAsset, SourceFormat, TileCache, TilePriority,
    TileRenderSummary,
};
