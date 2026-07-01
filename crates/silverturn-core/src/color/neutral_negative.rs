use crate::color::color_space::linear_to_srgb;
use crate::gpu::{
    gpu_require_enabled, log_gpu_fallback, run_gpu_full_density_pipeline_production,
    run_gpu_neutral_density_production, GpuApiBackend, GpuMode, GpuSelectionConfig,
};
use crate::image::buffer::{ColorSpace, ImageBuffer};
use crate::{Result, SilverTurnError};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use thiserror::Error;

const EPS: f32 = 1.0e-5;
const REGION_EPS: f32 = 1.0e-6;
const INV_LN_10: f32 = 0.4342945;
pub const NEUTRAL_DENSITY_STOCK_MODEL: &str = "neutral_density_v0_1";
pub const PASSTHROUGH_STOCK_MODEL: &str = "passthrough_no_inversion_v0_1";
pub const REGION_COLOR_NEGATIVE_STOCK_MODEL: &str = "region_color_negative_v0_1";
const BASE_CANDIDATE_PERCENTILE: f32 = 99.5;
const BASE_FALLBACK_PERCENTILE: f32 = 99.9;
const MIN_STABLE_CLUSTER_SAMPLES: usize = 32;
const MAX_FILM_BASE_SAMPLE_PIXELS: usize = 250_000;
const MAX_NEUTRAL_GPU_PARAMETER_SAMPLE_PIXELS: usize = 524_288;
const MIN_REGION_PIXELS: usize = 32;
const DEFAULT_LINEAR_INVERSION_GAMMA: f32 = 2.2;
const MIN_LINEAR_INVERSION_RANGE: f32 = 0.0001;
const MIN_RECOMMENDED_BASE_PIXELS: usize = 300;
const MAX_DENSITY_FOR_LEVEL_ESTIMATION: f32 = 3.0;
fn default_linear_inversion_gamma() -> f32 {
    DEFAULT_LINEAR_INVERSION_GAMMA
}

fn default_region_inversion_mode() -> RegionInversionMode {
    RegionInversionMode::Density
}

fn default_mean_balance_enabled() -> bool {
    true
}

fn default_stretch_k() -> f32 {
    1.0
}

fn default_render_preset() -> RenderPreset {
    RenderPreset::Standard
}

fn default_render_contrast() -> f32 {
    PositiveRenderSettings::standard().render_contrast
}

fn default_render_saturation() -> f32 {
    PositiveRenderSettings::standard().render_saturation
}

fn default_tone_curve_mode() -> ToneCurveMode {
    ToneCurveMode::LogitSCurve
}

fn default_gamut_mode() -> GamutMode {
    GamutMode::DesaturateToFit
}

fn default_output_transfer() -> OutputTransfer {
    OutputTransfer::Srgb
}

fn default_wb_density_policy() -> WhiteBalanceDensityPolicy {
    WhiteBalanceDensityPolicy::NeutralDensity
}

fn default_noise_preset() -> NoisePreset {
    NoisePreset::ChromaLight
}

fn default_luma_denoise_strength() -> f32 {
    FilmNoiseReductionSettings::chroma_light().luma_denoise_strength
}

fn default_chroma_denoise_strength() -> f32 {
    FilmNoiseReductionSettings::chroma_light().chroma_denoise_strength
}

fn default_denoise_radius() -> u32 {
    FilmNoiseReductionSettings::chroma_light().denoise_radius
}

fn default_denoise_spatial_sigma() -> f32 {
    FilmNoiseReductionSettings::chroma_light().denoise_spatial_sigma
}

fn default_denoise_range_sigma() -> f32 {
    FilmNoiseReductionSettings::chroma_light().denoise_range_sigma
}

fn default_edge_protection() -> f32 {
    FilmNoiseReductionSettings::chroma_light().edge_protection
}

fn elapsed_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NeutralNegativeConfig {
    pub base_rgb: Option<[f32; 3]>,
    pub base_roi: Option<[u32; 4]>,
    pub black_percentile: f32,
    pub white_percentile: f32,
    pub midtone_neutral_strength: f32,
    pub soft_shoulder_strength: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RegionNegativeConfig {
    pub image_region: [f32; 4],
    pub base_rgb: Option<[f32; 3]>,
    pub unexposed_region: Option<[f32; 4]>,
    pub unexposed_highlight_percent: f32,
    pub trim_percent: f32,
    pub target_mean_luma: f32,
    pub black_percentile: f32,
    pub white_percentile: f32,
    pub min_range: f32,
    pub use_per_channel_lower: bool,
    pub density: RegionDensitySettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RegionDensitySettings {
    #[serde(default = "default_region_inversion_mode")]
    pub inversion_mode: RegionInversionMode,
    pub black_rgb: Option<[f32; 3]>,
    pub saturation_threshold: f32,
    pub base_luma_low_percentile: f32,
    pub base_luma_high_percentile: f32,
    pub density_black_percentile: f32,
    pub density_white_percentile: f32,
    pub min_density_range: f32,
    pub red_density_gain: f32,
    pub green_density_gain: f32,
    pub blue_density_gain: f32,
    pub chroma_density_gain: f32,
    #[serde(default = "default_linear_inversion_gamma")]
    pub linear_inversion_gamma: f32,
    #[serde(default = "default_mean_balance_enabled")]
    pub mean_balance_enabled: bool,
    #[serde(default = "default_stretch_k")]
    pub stretch_k: f32,
    pub output_exposure_offset: f32,
    pub output_contrast: f32,
    pub use_per_channel_density_range: bool,
    pub use_auto_gray_world: bool,
    #[serde(default = "default_wb_density_policy")]
    pub wb_density_policy: WhiteBalanceDensityPolicy,
    #[serde(default = "default_render_preset")]
    pub render_preset: RenderPreset,
    #[serde(default = "default_render_contrast")]
    pub render_contrast: f32,
    #[serde(default = "default_render_saturation")]
    pub render_saturation: f32,
    #[serde(default = "default_tone_curve_mode")]
    pub tone_curve_mode: ToneCurveMode,
    #[serde(default = "default_gamut_mode")]
    pub gamut_mode: GamutMode,
    #[serde(default = "default_output_transfer")]
    pub output_transfer: OutputTransfer,
    #[serde(default = "default_noise_preset")]
    pub noise_preset: NoisePreset,
    #[serde(default = "default_luma_denoise_strength")]
    pub luma_denoise_strength: f32,
    #[serde(default = "default_chroma_denoise_strength")]
    pub chroma_denoise_strength: f32,
    #[serde(default = "default_denoise_radius")]
    pub denoise_radius: u32,
    #[serde(default = "default_denoise_spatial_sigma")]
    pub denoise_spatial_sigma: f32,
    #[serde(default = "default_denoise_range_sigma")]
    pub denoise_range_sigma: f32,
    #[serde(default = "default_edge_protection")]
    pub edge_protection: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhiteBalanceDensityPolicy {
    /// White balance/color changes keep luminance stable. This remains the production default.
    NeutralDensity,
    /// Color imbalance contributes a small amount of density, giving a darker print-like response.
    AddDensity,
    /// Color imbalance subtracts a small amount of density, giving a brighter edit-like response.
    SubtractDensity,
}

impl WhiteBalanceDensityPolicy {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeutralDensity => "neutral_density",
            Self::AddDensity => "add_density",
            Self::SubtractDensity => "subtract_density",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegionInversionMode {
    /// Main diagnostic path: relative transmittance -> D = -log10(T) -> density-range mapping.
    Density,
    /// Diagnostic luminance-only view derived from D. Use this to isolate tone failures from color failures.
    Monochrome,
    /// Shows the current backend input as normalized f32 RGB without inversion.
    RawNormalized,
    /// Shows relative transmittance T. The sampled film base should be near neutral white.
    Transmittance,
    /// Shows D = -log10(T) before final color/tone mapping. Film base should be near black.
    DensityPreview,
    /// Shows invalid/clipped diagnostic classes, not a photographic result.
    ClipWarning,
    /// Legacy comparison path. Kept only to compare against old film-base/mean/K/simple inversion behavior.
    LegacyFilmBase,
    /// Simple display diagnostic: 1.0 - RGB. Not film-base or density aware.
    Simple,
}

impl RegionInversionMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Density => "diagnostic_density",
            Self::Monochrome => "monochrome_density",
            Self::RawNormalized => "raw_normalized",
            Self::Transmittance => "relative_transmittance",
            Self::DensityPreview => "density_preview",
            Self::ClipWarning => "clip_warning",
            Self::LegacyFilmBase => "legacy_film_base",
            Self::Simple => "simple_inversion",
        }
    }

    pub fn requires_film_base(self) -> bool {
        !matches!(self, Self::RawNormalized | Self::Simple)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderPreset {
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

impl RenderPreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::LinearFlat => "linear_flat",
            Self::LinearDeep => "linear_deep",
            Self::LabSoft => "lab_soft",
            Self::Standard => "standard",
            Self::LabHard => "lab_hard",
            Self::CinematicFlat => "cinematic_flat",
            Self::CinematicRich => "cinematic_rich",
            Self::Punchy => "punchy",
        }
    }

    pub fn settings(self) -> PositiveRenderSettings {
        match self {
            Self::Neutral => PositiveRenderSettings::neutral(),
            Self::LinearFlat => PositiveRenderSettings::linear_flat(),
            Self::LinearDeep => PositiveRenderSettings::linear_deep(),
            Self::LabSoft => PositiveRenderSettings::lab_soft(),
            Self::Standard => PositiveRenderSettings::standard(),
            Self::LabHard => PositiveRenderSettings::lab_hard(),
            Self::CinematicFlat => PositiveRenderSettings::cinematic_flat(),
            Self::CinematicRich => PositiveRenderSettings::cinematic_rich(),
            Self::Punchy => PositiveRenderSettings::punchy(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneCurveMode {
    None,
    LinearContrast,
    LogitSCurve,
}

impl ToneCurveMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::LinearContrast => "linear_contrast",
            Self::LogitSCurve => "logit_s_curve",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamutMode {
    Clip,
    DesaturateToFit,
}

impl GamutMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clip => "clip",
            Self::DesaturateToFit => "desaturate_to_fit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputTransfer {
    Srgb,
}

impl OutputTransfer {
    pub fn label(self) -> &'static str {
        match self {
            Self::Srgb => "srgb",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PositiveRenderSettings {
    pub preset: RenderPreset,
    pub render_contrast: f32,
    pub render_saturation: f32,
    pub tone_curve_mode: ToneCurveMode,
    pub gamut_mode: GamutMode,
    pub output_transfer: OutputTransfer,
}

impl PositiveRenderSettings {
    pub fn neutral() -> Self {
        Self {
            preset: RenderPreset::Neutral,
            render_contrast: 1.0,
            render_saturation: 1.0,
            tone_curve_mode: ToneCurveMode::None,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn linear_flat() -> Self {
        Self {
            preset: RenderPreset::LinearFlat,
            render_contrast: 0.98,
            render_saturation: 1.0,
            tone_curve_mode: ToneCurveMode::None,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn linear_deep() -> Self {
        Self {
            preset: RenderPreset::LinearDeep,
            render_contrast: 1.06,
            render_saturation: 1.05,
            tone_curve_mode: ToneCurveMode::LinearContrast,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn lab_soft() -> Self {
        Self {
            preset: RenderPreset::LabSoft,
            render_contrast: 1.03,
            render_saturation: 1.10,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn standard() -> Self {
        Self {
            preset: RenderPreset::Standard,
            render_contrast: 1.08,
            render_saturation: 1.15,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn lab_hard() -> Self {
        Self {
            preset: RenderPreset::LabHard,
            render_contrast: 1.16,
            render_saturation: 1.18,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn cinematic_flat() -> Self {
        Self {
            preset: RenderPreset::CinematicFlat,
            render_contrast: 0.95,
            render_saturation: 1.06,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn cinematic_rich() -> Self {
        Self {
            preset: RenderPreset::CinematicRich,
            render_contrast: 1.04,
            render_saturation: 1.22,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }

    pub fn punchy() -> Self {
        Self {
            preset: RenderPreset::Punchy,
            render_contrast: 1.12,
            render_saturation: 1.20,
            tone_curve_mode: ToneCurveMode::LogitSCurve,
            gamut_mode: GamutMode::DesaturateToFit,
            output_transfer: OutputTransfer::Srgb,
        }
    }
}

impl Default for PositiveRenderSettings {
    fn default() -> Self {
        Self::standard()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoisePreset {
    Off,
    ChromaLight,
    Standard,
    Strong,
}

impl NoisePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::ChromaLight => "chroma_light",
            Self::Standard => "standard",
            Self::Strong => "strong",
        }
    }

    pub fn settings(self) -> FilmNoiseReductionSettings {
        match self {
            Self::Off => FilmNoiseReductionSettings::off(),
            Self::ChromaLight => FilmNoiseReductionSettings::chroma_light(),
            Self::Standard => FilmNoiseReductionSettings::standard(),
            Self::Strong => FilmNoiseReductionSettings::strong(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilmNoiseReductionSettings {
    pub preset: NoisePreset,
    pub luma_denoise_strength: f32,
    pub chroma_denoise_strength: f32,
    pub denoise_radius: u32,
    pub denoise_spatial_sigma: f32,
    pub denoise_range_sigma: f32,
    pub edge_protection: f32,
}

impl FilmNoiseReductionSettings {
    pub fn off() -> Self {
        Self {
            preset: NoisePreset::Off,
            luma_denoise_strength: 0.0,
            chroma_denoise_strength: 0.0,
            denoise_radius: 0,
            denoise_spatial_sigma: 1.0,
            denoise_range_sigma: 0.05,
            edge_protection: 1.0,
        }
    }

    pub fn chroma_light() -> Self {
        Self {
            preset: NoisePreset::ChromaLight,
            luma_denoise_strength: 0.0,
            chroma_denoise_strength: 0.25,
            denoise_radius: 2,
            denoise_spatial_sigma: 1.2,
            denoise_range_sigma: 0.05,
            edge_protection: 1.0,
        }
    }

    pub fn standard() -> Self {
        Self {
            preset: NoisePreset::Standard,
            luma_denoise_strength: 0.05,
            chroma_denoise_strength: 0.35,
            denoise_radius: 2,
            denoise_spatial_sigma: 1.5,
            denoise_range_sigma: 0.05,
            edge_protection: 1.0,
        }
    }

    pub fn strong() -> Self {
        Self {
            preset: NoisePreset::Strong,
            luma_denoise_strength: 0.10,
            chroma_denoise_strength: 0.55,
            denoise_radius: 3,
            denoise_spatial_sigma: 1.8,
            denoise_range_sigma: 0.07,
            edge_protection: 1.0,
        }
    }
}

impl Default for FilmNoiseReductionSettings {
    fn default() -> Self {
        Self::chroma_light()
    }
}

impl Default for RegionDensitySettings {
    fn default() -> Self {
        let render = PositiveRenderSettings::standard();
        let noise = FilmNoiseReductionSettings::chroma_light();
        Self {
            inversion_mode: RegionInversionMode::Density,
            black_rgb: None,
            saturation_threshold: 0.995,
            base_luma_low_percentile: 50.0,
            base_luma_high_percentile: 99.0,
            density_black_percentile: 0.5,
            density_white_percentile: 99.5,
            min_density_range: 0.05,
            red_density_gain: 1.0,
            green_density_gain: 1.0,
            blue_density_gain: 1.0,
            chroma_density_gain: 1.0,
            linear_inversion_gamma: DEFAULT_LINEAR_INVERSION_GAMMA,
            mean_balance_enabled: true,
            stretch_k: 1.0,
            output_exposure_offset: 0.0,
            output_contrast: 1.0,
            use_per_channel_density_range: true,
            use_auto_gray_world: false,
            wb_density_policy: WhiteBalanceDensityPolicy::NeutralDensity,
            render_preset: render.preset,
            render_contrast: render.render_contrast,
            render_saturation: render.render_saturation,
            tone_curve_mode: render.tone_curve_mode,
            gamut_mode: render.gamut_mode,
            output_transfer: render.output_transfer,
            noise_preset: noise.preset,
            luma_denoise_strength: noise.luma_denoise_strength,
            chroma_denoise_strength: noise.chroma_denoise_strength,
            denoise_radius: noise.denoise_radius,
            denoise_spatial_sigma: noise.denoise_spatial_sigma,
            denoise_range_sigma: noise.denoise_range_sigma,
            edge_protection: noise.edge_protection,
        }
    }
}

impl RegionDensitySettings {
    pub fn render_settings(self) -> PositiveRenderSettings {
        PositiveRenderSettings {
            preset: self.render_preset,
            render_contrast: self.render_contrast,
            render_saturation: self.render_saturation,
            tone_curve_mode: self.tone_curve_mode,
            gamut_mode: self.gamut_mode,
            output_transfer: self.output_transfer,
        }
    }

    pub fn noise_settings(self) -> FilmNoiseReductionSettings {
        FilmNoiseReductionSettings {
            preset: self.noise_preset,
            luma_denoise_strength: self.luma_denoise_strength,
            chroma_denoise_strength: self.chroma_denoise_strength,
            denoise_radius: self.denoise_radius,
            denoise_spatial_sigma: self.denoise_spatial_sigma,
            denoise_range_sigma: self.denoise_range_sigma,
            edge_protection: self.edge_protection,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InversionError {
    #[error("base_val must be finite and at least 0.0001 greater than dense_val")]
    InvalidRange,
    #[error("gamma must be finite and greater than zero")]
    InvalidGamma,
}

/// Apply optical-density inversion directly to f32 transmittance samples.
///
/// `base_val` is the clear unexposed film-base transmittance, normally the high
/// end of the negative scan, and maps to black. `dense_val` is the dense exposed
/// signal, normally the low end of the negative scan, and maps to white.
pub fn apply_inversion_in_place(
    pixels: &mut [f32],
    base_val: f32,
    dense_val: f32,
    gamma: f32,
) -> std::result::Result<(), InversionError> {
    validate_linear_inversion_params(base_val, dense_val, gamma)?;
    let safe_t_base = base_val.max(REGION_EPS);
    let safe_t_dense = dense_val.max(REGION_EPS);
    let d_min = -safe_t_base.ln();
    let d_max = -safe_t_dense.ln();
    let d_range = d_max - d_min;
    if d_range <= REGION_EPS {
        return Err(InversionError::InvalidRange);
    }
    let inv_gamma = 1.0 / gamma;
    pixels.par_iter_mut().for_each(|pixel| {
        *pixel = invert_density_sample(*pixel, d_min, d_range, inv_gamma);
    });
    Ok(())
}

fn validate_linear_inversion_params(
    base_val: f32,
    dense_val: f32,
    gamma: f32,
) -> std::result::Result<(), InversionError> {
    if !base_val.is_finite()
        || !dense_val.is_finite()
        || base_val <= dense_val + MIN_LINEAR_INVERSION_RANGE
    {
        return Err(InversionError::InvalidRange);
    }
    if !gamma.is_finite() || gamma <= 0.0 {
        return Err(InversionError::InvalidGamma);
    }
    Ok(())
}

#[inline]
fn invert_density_sample(value: f32, d_min: f32, d_range: f32, inv_gamma: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let safe_value = value.max(REGION_EPS);
    let density = -safe_value.ln();
    ((density - d_min) / d_range)
        .clamp(0.0, 1.0)
        .powf(inv_gamma)
}

#[inline]
fn invert_simple_sample(value: f32) -> f32 {
    if value.is_finite() {
        (1.0 - value).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl RegionNegativeConfig {
    pub fn new(image_region: [f32; 4], base_rgb: [f32; 3]) -> Self {
        Self {
            image_region,
            base_rgb: Some(base_rgb),
            ..Self::default()
        }
    }

    pub fn from_unexposed_region(image_region: [f32; 4], unexposed_region: [f32; 4]) -> Self {
        Self {
            image_region,
            unexposed_region: Some(unexposed_region),
            ..Self::default()
        }
    }
}

impl Default for RegionNegativeConfig {
    fn default() -> Self {
        Self {
            image_region: [0.0, 0.0, 1.0, 1.0],
            base_rgb: None,
            unexposed_region: None,
            unexposed_highlight_percent: 1.0,
            trim_percent: 1.0,
            target_mean_luma: 0.45,
            black_percentile: 0.5,
            white_percentile: 99.5,
            min_range: 0.05,
            use_per_channel_lower: false,
            density: RegionDensitySettings::default(),
        }
    }
}

impl Default for NeutralNegativeConfig {
    fn default() -> Self {
        Self {
            base_rgb: None,
            base_roi: None,
            black_percentile: 1.0,
            white_percentile: 99.0,
            midtone_neutral_strength: 0.5,
            soft_shoulder_strength: 0.35,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilmBaseEstimateMethod {
    ManualRgb,
    Roi,
    BorderLowTexture,
    BrightStableCluster,
    TopLuminanceFallback,
    GlobalHighTransmission,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NeutralNegativeReport {
    pub base_rgb: [f32; 3],
    pub base_density: [f32; 3],
    pub base_ratio_rg: f32,
    pub base_ratio_bg: f32,
    pub base_luminance: f32,
    pub mask_strength: f32,
    pub base_estimation_method: FilmBaseEstimateMethod,
    pub base_estimation_confidence: f32,
    pub per_channel_black_points: [f32; 3],
    pub per_channel_white_points: [f32; 3],
    pub clip_low_rates: [f32; 3],
    pub clip_high_rates: [f32; 3],
    pub neutral_candidate_count: usize,
    pub midtone_gains: [f32; 3],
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
    pub image_area_white_clip_percent: Option<f32>,
    pub image_area_black_clip_percent: Option<f32>,
    pub frame_white_clip_percent: Option<f32>,
    pub frame_black_clip_percent: Option<f32>,
    pub global_white_clip_percent: Option<f32>,
    pub global_black_clip_percent: Option<f32>,
    pub image_area_white_clip_by_channel: Option<[f32; 3]>,
    pub image_area_black_clip_by_channel: Option<[f32; 3]>,
    pub processing_mode: Option<String>,
    pub base_density_median: Option<[f32; 3]>,
    pub base_image_overlap_percent: Option<f32>,
    pub input_color_stage: Option<String>,
    pub used_camera_transform_before_density: Option<bool>,
    pub used_capture_wb_before_density: Option<bool>,
    pub used_working_space_before_density: Option<bool>,
    pub density_input_is_physical_sensor_linear: Option<bool>,
    pub black_rgb_source: Option<String>,
    pub black_rgb: Option<[f32; 3]>,
    pub negative_signal_percentiles: Option<[f32; 4]>,
    pub negative_or_zero_signal_rate: Option<f32>,
    pub base_rgb_raw_median: Option<[f32; 3]>,
    pub base_rgb_after_black_correction: Option<[f32; 3]>,
    pub base_spatial_std: Option<[f32; 3]>,
    pub base_saturation_percent: Option<f32>,
    pub base_saturation_percent_per_channel: Option<[f32; 3]>,
    pub unexposed_valid_pixel_count: Option<usize>,
    pub image_valid_pixel_count: Option<usize>,
    pub base_model_type: Option<String>,
    pub base_model_residual_percentiles: Option<[f32; 4]>,
    pub base_confidence: Option<f32>,
    pub transmittance_percentiles: Option<[f32; 4]>,
    pub transmittance_percentiles_per_channel: Option<[[f32; 4]; 3]>,
    pub density_percentiles: Option<[f32; 4]>,
    pub density_ln_percentiles_per_channel: Option<[[f32; 4]; 3]>,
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
    pub render_preset: Option<String>,
    pub tone_curve_mode: Option<String>,
    pub render_contrast: Option<f32>,
    pub render_saturation: Option<f32>,
    pub gamut_mode: Option<String>,
    pub output_transfer: Option<String>,
    pub percent_out_of_gamut_before_mapping: Option<f32>,
    pub percent_desaturated_by_gamut_mapping: Option<f32>,
    pub mean_luminance_before_tone: Option<f32>,
    pub mean_luminance_after_tone: Option<f32>,
    pub mean_chroma_before_saturation: Option<f32>,
    pub mean_chroma_after_saturation: Option<f32>,
    pub noise_enabled: Option<bool>,
    pub noise_preset: Option<String>,
    pub luma_denoise_strength: Option<f32>,
    pub chroma_denoise_strength: Option<f32>,
    pub denoise_radius: Option<u32>,
    pub denoise_spatial_sigma: Option<f32>,
    pub denoise_range_sigma: Option<f32>,
    pub edge_protection: Option<f32>,
    pub mean_abs_residual_luma: Option<f32>,
    pub mean_abs_residual_chroma: Option<f32>,
    pub max_abs_residual: Option<f32>,
    pub percent_pixels_changed_more_than_0_02: Option<f32>,
    pub used_linear_rgb: Option<bool>,
    pub input_bit_depth: Option<u16>,
    pub internal_data_type: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct NeutralNegativeResult {
    pub image: ImageBuffer,
    pub report: NeutralNegativeReport,
}

#[derive(Debug, Clone)]
pub struct ColorNegativeDensityResult {
    pub s: ImageBuffer,
    pub t: ImageBuffer,
    pub d: ImageBuffer,
    pub p_unclamped: ImageBuffer,
    pub p_linear: ImageBuffer,
    pub p_denoised: ImageBuffer,
    pub p_tone: ImageBuffer,
    pub p_saturated: ImageBuffer,
    pub p_gamut_mapped: ImageBuffer,
    pub final_srgb: ImageBuffer,
    pub noise_diagnostics: FilmNoiseReductionDiagnostics,
    pub render_diagnostics: PositiveRenderDiagnostics,
    pub timings: ColorNegativeDensityTimings,
    pub diagnostics: NeutralNegativeReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ColorNegativeDensityTimings {
    pub base_estimation_ms: u64,
    pub normalize_ms: u64,
    pub density_log_ms: u64,
    pub density_mapping_ms: u64,
    pub noise_reduction_ms: u64,
    pub render_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilmNoiseReductionDiagnostics {
    pub enabled: bool,
    pub preset: String,
    pub stage: String,
    pub luma_denoise_strength: f32,
    pub chroma_denoise_strength: f32,
    pub denoise_radius: u32,
    pub denoise_spatial_sigma: f32,
    pub denoise_range_sigma: f32,
    pub edge_protection: f32,
    pub mean_abs_residual_luma: f32,
    pub mean_abs_residual_chroma: f32,
    pub max_abs_residual: f32,
    pub percent_pixels_changed_more_than_0_02: f32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FilmNoiseReductionResult {
    pub p_denoised: ImageBuffer,
    pub diagnostics: FilmNoiseReductionDiagnostics,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositiveRenderDiagnostics {
    pub preset: String,
    pub tone_curve: String,
    pub render_contrast: f32,
    pub render_saturation: f32,
    pub gamut_mode: String,
    pub output_transfer: String,
    pub percent_out_of_gamut_before_mapping: f32,
    pub percent_desaturated_by_gamut_mapping: f32,
    pub mean_luminance_before_tone: f32,
    pub mean_luminance_after_tone: f32,
    pub mean_chroma_before_saturation: f32,
    pub mean_chroma_after_saturation: f32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PositiveRenderResult {
    pub p_tone: ImageBuffer,
    pub p_saturated: ImageBuffer,
    pub p_gamut_mapped: ImageBuffer,
    pub final_srgb: ImageBuffer,
    pub diagnostics: PositiveRenderDiagnostics,
}

#[derive(Debug, Clone)]
struct BaseEstimate {
    rgb: [f32; 3],
    method: FilmBaseEstimateMethod,
    confidence: f32,
    warnings: Vec<String>,
    saturation_percent: Option<f32>,
    saturation_percent_per_channel: Option<[f32; 3]>,
    valid_pixel_count: Option<usize>,
    raw_rgb_median: Option<[f32; 3]>,
    spatial_std: Option<[f32; 3]>,
    model_type: Option<String>,
    residual_percentiles: Option<[f32; 4]>,
}

pub fn convert_neutral_negative(
    input: &ImageBuffer,
    config: &NeutralNegativeConfig,
) -> Result<NeutralNegativeResult> {
    if input.pixel_count() == 0 {
        return Err(SilverTurnError::Pipeline {
            reason: "neutral negative conversion received an empty image".into(),
        });
    }

    let base = estimate_base(input, config)?;
    let (mut density, base_density) = relative_density(input, base.rgb);
    let range_summary = normalize_density_ranges(&mut density, config);
    let neutral_summary = neutralize_midtones(&mut density, config.midtone_neutral_strength);
    apply_neutral_tone(&mut density, config.soft_shoulder_strength);

    density.color_space = input.color_space;
    density.metadata = input.metadata.clone();

    let report = NeutralNegativeReport {
        base_rgb: base.rgb,
        base_density,
        base_ratio_rg: base.rgb[0] / base.rgb[1].max(EPS),
        base_ratio_bg: base.rgb[2] / base.rgb[1].max(EPS),
        base_luminance: (base.rgb[0] + base.rgb[1] + base.rgb[2]) / 3.0,
        mask_strength: (1.0 - base.rgb[2] / base.rgb[0].max(EPS)).clamp(0.0, 1.0),
        base_estimation_method: base.method,
        base_estimation_confidence: base.confidence,
        per_channel_black_points: range_summary.black_points,
        per_channel_white_points: range_summary.white_points,
        clip_low_rates: range_summary.clip_low_rates,
        clip_high_rates: range_summary.clip_high_rates,
        neutral_candidate_count: neutral_summary.candidate_count,
        midtone_gains: neutral_summary.gains,
        image_mean_luma: None,
        inv_roi_mean_luma: None,
        exposure_scale: None,
        upper_luma: None,
        target_positive_mean_luma: None,
        negative_mean_position: None,
        estimated_lower_luma: None,
        roi_low_guard: None,
        final_lower_luma: None,
        luma_range: None,
        white_clip_percent: None,
        black_clip_percent: None,
        image_area_white_clip_percent: None,
        image_area_black_clip_percent: None,
        frame_white_clip_percent: None,
        frame_black_clip_percent: None,
        global_white_clip_percent: None,
        global_black_clip_percent: None,
        image_area_white_clip_by_channel: None,
        image_area_black_clip_by_channel: None,
        processing_mode: None,
        base_density_median: None,
        base_image_overlap_percent: None,
        input_color_stage: Some(color_stage_label(input.color_space).to_string()),
        used_camera_transform_before_density: None,
        used_capture_wb_before_density: None,
        used_working_space_before_density: None,
        density_input_is_physical_sensor_linear: None,
        black_rgb_source: None,
        black_rgb: None,
        negative_signal_percentiles: None,
        negative_or_zero_signal_rate: None,
        base_rgb_raw_median: base.raw_rgb_median,
        base_rgb_after_black_correction: None,
        base_spatial_std: base.spatial_std,
        base_saturation_percent: base.saturation_percent,
        base_saturation_percent_per_channel: base.saturation_percent_per_channel,
        unexposed_valid_pixel_count: base.valid_pixel_count,
        image_valid_pixel_count: None,
        base_model_type: base.model_type,
        base_model_residual_percentiles: base.residual_percentiles,
        base_confidence: Some(base.confidence),
        transmittance_percentiles: None,
        transmittance_percentiles_per_channel: None,
        density_percentiles: None,
        density_ln_percentiles_per_channel: None,
        density_log10_percentiles_per_channel: None,
        density_luma_log10_p5_p50_p95: None,
        t_greater_than_one_rate: None,
        density_negative_rate: None,
        density_black: None,
        density_white: None,
        density_range: None,
        density_gains: None,
        chroma_density_gain: None,
        neutral_gains: None,
        render_preset: None,
        tone_curve_mode: None,
        render_contrast: None,
        render_saturation: None,
        gamut_mode: None,
        output_transfer: None,
        percent_out_of_gamut_before_mapping: None,
        percent_desaturated_by_gamut_mapping: None,
        mean_luminance_before_tone: None,
        mean_luminance_after_tone: None,
        mean_chroma_before_saturation: None,
        mean_chroma_after_saturation: None,
        noise_enabled: None,
        noise_preset: None,
        luma_denoise_strength: None,
        chroma_denoise_strength: None,
        denoise_radius: None,
        denoise_spatial_sigma: None,
        denoise_range_sigma: None,
        edge_protection: None,
        mean_abs_residual_luma: None,
        mean_abs_residual_chroma: None,
        max_abs_residual: None,
        percent_pixels_changed_more_than_0_02: None,
        used_linear_rgb: Some(matches!(
            input.color_space,
            ColorSpace::LinearRgb | ColorSpace::LinearRec2020
        )),
        input_bit_depth: input.metadata.bit_depth,
        internal_data_type: Some("f32 linear RGB".to_string()),
        warnings: base
            .warnings
            .into_iter()
            .chain(neutral_summary.warnings)
            .collect(),
    };

    Ok(NeutralNegativeResult {
        image: density,
        report,
    })
}

pub fn convert_neutral_negative_with_gpu(
    input: &ImageBuffer,
    config: &NeutralNegativeConfig,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<NeutralNegativeResult> {
    let Some(gpu_config) = gpu_config else {
        return convert_neutral_negative(input, config);
    };
    if input.pixel_count() == 0 {
        return Err(SilverTurnError::Pipeline {
            reason: "neutral negative conversion received an empty image".into(),
        });
    }

    let base = estimate_base(input, config)?;
    let base_rgb = base.rgb;
    let sanitized_base = sanitize_base(base_rgb);
    let base_density = [
        -sanitized_base[0].log10(),
        -sanitized_base[1].log10(),
        -sanitized_base[2].log10(),
    ];
    let (mut sampled_density, sampled_pixels, sample_stride) = sampled_relative_density(
        input,
        sanitized_base,
        MAX_NEUTRAL_GPU_PARAMETER_SAMPLE_PIXELS,
    );
    let range_summary = normalize_density_ranges(&mut sampled_density, config);
    let neutral_summary =
        neutralize_midtones(&mut sampled_density, config.midtone_neutral_strength);

    let neutral_gpu_config = gpu_config;

    match run_gpu_neutral_density_production(
        neutral_gpu_config,
        input,
        sanitized_base,
        range_summary.black_points,
        range_summary.white_points,
        neutral_summary.gains,
        config.soft_shoulder_strength,
        EPS,
    ) {
        Ok(output) => {
            let mut image = output.image;
            image.color_space = input.color_space;
            image.metadata = input.metadata.clone();
            let mut report = build_neutral_negative_report(
                input,
                base,
                base_density,
                range_summary,
                neutral_summary,
            );
            report.warnings.push(format!(
                "{} production neutral-density pipeline used on {} ({} ms); parameter sample pixels={} stride={}.",
                neutral_gpu_config.processing_backend.label(),
                output.device.name,
                output.elapsed_ms,
                sampled_pixels,
                sample_stride
            ));
            Ok(NeutralNegativeResult { image, report })
        }
        Err(error) => {
            log_gpu_fallback(
                "convert_neutral_negative_with_gpu",
                neutral_gpu_config.processing_backend,
                neutral_gpu_config.selected_d3d12_identity.as_ref(),
                None,
                &error,
            );
            if gpu_require_enabled() {
                return Err(SilverTurnError::Pipeline {
                    reason: format!(
                        "SILVERTURN_GPU_REQUIRE=1: {} neutral-density pipeline failed: {error}",
                        neutral_gpu_config.processing_backend.label()
                    ),
                });
            }
            let mut result = convert_neutral_negative(input, config)?;
            result.report.warnings.push(format!(
                "{} production neutral-density pipeline unavailable; CPU fallback used: {error}",
                neutral_gpu_config.processing_backend.label()
            ));
            Ok(result)
        }
    }
}

fn build_neutral_negative_report(
    input: &ImageBuffer,
    base: BaseEstimate,
    base_density: [f32; 3],
    range_summary: RangeSummary,
    neutral_summary: NeutralSummary,
) -> NeutralNegativeReport {
    NeutralNegativeReport {
        base_rgb: base.rgb,
        base_density,
        base_ratio_rg: base.rgb[0] / base.rgb[1].max(EPS),
        base_ratio_bg: base.rgb[2] / base.rgb[1].max(EPS),
        base_luminance: (base.rgb[0] + base.rgb[1] + base.rgb[2]) / 3.0,
        mask_strength: (1.0 - base.rgb[2] / base.rgb[0].max(EPS)).clamp(0.0, 1.0),
        base_estimation_method: base.method,
        base_estimation_confidence: base.confidence,
        per_channel_black_points: range_summary.black_points,
        per_channel_white_points: range_summary.white_points,
        clip_low_rates: range_summary.clip_low_rates,
        clip_high_rates: range_summary.clip_high_rates,
        neutral_candidate_count: neutral_summary.candidate_count,
        midtone_gains: neutral_summary.gains,
        image_mean_luma: None,
        inv_roi_mean_luma: None,
        exposure_scale: None,
        upper_luma: None,
        target_positive_mean_luma: None,
        negative_mean_position: None,
        estimated_lower_luma: None,
        roi_low_guard: None,
        final_lower_luma: None,
        luma_range: None,
        white_clip_percent: None,
        black_clip_percent: None,
        image_area_white_clip_percent: None,
        image_area_black_clip_percent: None,
        frame_white_clip_percent: None,
        frame_black_clip_percent: None,
        global_white_clip_percent: None,
        global_black_clip_percent: None,
        image_area_white_clip_by_channel: None,
        image_area_black_clip_by_channel: None,
        processing_mode: None,
        base_density_median: None,
        base_image_overlap_percent: None,
        input_color_stage: Some(color_stage_label(input.color_space).to_string()),
        used_camera_transform_before_density: None,
        used_capture_wb_before_density: None,
        used_working_space_before_density: None,
        density_input_is_physical_sensor_linear: None,
        black_rgb_source: None,
        black_rgb: None,
        negative_signal_percentiles: None,
        negative_or_zero_signal_rate: None,
        base_rgb_raw_median: base.raw_rgb_median,
        base_rgb_after_black_correction: None,
        base_spatial_std: base.spatial_std,
        base_saturation_percent: base.saturation_percent,
        base_saturation_percent_per_channel: base.saturation_percent_per_channel,
        unexposed_valid_pixel_count: base.valid_pixel_count,
        image_valid_pixel_count: None,
        base_model_type: base.model_type,
        base_model_residual_percentiles: base.residual_percentiles,
        base_confidence: Some(base.confidence),
        transmittance_percentiles: None,
        transmittance_percentiles_per_channel: None,
        density_percentiles: None,
        density_ln_percentiles_per_channel: None,
        density_log10_percentiles_per_channel: None,
        density_luma_log10_p5_p50_p95: None,
        t_greater_than_one_rate: None,
        density_negative_rate: None,
        density_black: None,
        density_white: None,
        density_range: None,
        density_gains: None,
        chroma_density_gain: None,
        neutral_gains: None,
        render_preset: None,
        tone_curve_mode: None,
        render_contrast: None,
        render_saturation: None,
        gamut_mode: None,
        output_transfer: None,
        percent_out_of_gamut_before_mapping: None,
        percent_desaturated_by_gamut_mapping: None,
        mean_luminance_before_tone: None,
        mean_luminance_after_tone: None,
        mean_chroma_before_saturation: None,
        mean_chroma_after_saturation: None,
        noise_enabled: None,
        noise_preset: None,
        luma_denoise_strength: None,
        chroma_denoise_strength: None,
        denoise_radius: None,
        denoise_spatial_sigma: None,
        denoise_range_sigma: None,
        edge_protection: None,
        mean_abs_residual_luma: None,
        mean_abs_residual_chroma: None,
        max_abs_residual: None,
        percent_pixels_changed_more_than_0_02: None,
        used_linear_rgb: Some(matches!(
            input.color_space,
            ColorSpace::LinearRgb | ColorSpace::LinearRec2020
        )),
        input_bit_depth: input.metadata.bit_depth,
        internal_data_type: Some("f32 linear RGB".to_string()),
        warnings: base
            .warnings
            .into_iter()
            .chain(neutral_summary.warnings)
            .collect(),
    }
}

pub fn convert_region_negative(
    input: &ImageBuffer,
    config: &RegionNegativeConfig,
) -> Result<NeutralNegativeResult> {
    let prepared = prepare_region_negative(input, config)?;
    Ok(NeutralNegativeResult {
        image: prepared.image,
        report: prepared.report,
    })
}

struct RegionNegativePreparation {
    image: ImageBuffer,
    positive_unclipped: ImageBuffer,
    report: NeutralNegativeReport,
    black_rgb: [f32; 3],
    transmittance: ImageBuffer,
    density: ImageBuffer,
    range: DensityRange,
}

fn prepare_region_negative(
    input: &ImageBuffer,
    config: &RegionNegativeConfig,
) -> Result<RegionNegativePreparation> {
    if input.pixel_count() == 0 {
        return Err(SilverTurnError::Pipeline {
            reason: "region negative conversion received an empty image".into(),
        });
    }

    let image_rect = PixelRect::from_normalized(input, config.image_region, "image region")?;
    let unexposed_rect = config
        .unexposed_region
        .map(|rect| PixelRect::from_normalized(input, rect, "unexposed region"))
        .transpose()?;
    let mode = config.density.inversion_mode;
    let mut warnings = Vec::new();
    let stage_report = density_input_stage_report(input.color_space);
    if !stage_report.density_input_is_physical_sensor_linear {
        warnings.push(
            "濃度計算がカメラ変換後 RGB で行われています。film base 除算の物理的妥当性が低下します。"
                .to_string(),
        );
    }
    let (black_rgb, black_rgb_source) = match config.density.black_rgb {
        Some(value) => (sanitize_black_rgb(value), "settings".to_string()),
        None => (
            [0.0, 0.0, 0.0],
            "assumed_zero_after_upstream_normalization".to_string(),
        ),
    };

    let base_estimate = if let Some(base_rgb) = config.base_rgb {
        BaseEstimate {
            rgb: sanitize_base(base_rgb),
            method: FilmBaseEstimateMethod::ManualRgb,
            confidence: 1.0,
            warnings: Vec::new(),
            saturation_percent: None,
            saturation_percent_per_channel: None,
            valid_pixel_count: None,
            raw_rgb_median: Some(sanitize_base(base_rgb)),
            spatial_std: None,
            model_type: Some("manual_constant".to_string()),
            residual_percentiles: None,
        }
    } else if let Some(unexposed_rect) = unexposed_rect {
        estimate_density_film_base(input, unexposed_rect, black_rgb, &config.density)?
    } else if !mode.requires_film_base() {
        BaseEstimate {
            rgb: [1.0, 1.0, 1.0],
            method: FilmBaseEstimateMethod::ManualRgb,
            confidence: 1.0,
            warnings: Vec::new(),
            saturation_percent: None,
            saturation_percent_per_channel: None,
            valid_pixel_count: None,
            raw_rgb_median: Some([1.0, 1.0, 1.0]),
            spatial_std: None,
            model_type: Some("diagnostic_identity_base".to_string()),
            residual_percentiles: None,
        }
    } else {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "未露光フィルムベース領域を指定してください".into(),
        });
    };
    let base_rgb = base_estimate.rgb;
    warnings.extend(base_estimate.warnings);
    if base_rgb.iter().any(|value| *value <= 0.03) {
        warnings.push(
            "Region film-base RGB contains a very small channel; epsilon protection was applied."
                .to_string(),
        );
    }
    if config.use_per_channel_lower {
        warnings.push(
            "use_per_channel_lower is reserved; shared luminance density range was used."
                .to_string(),
        );
    }
    match mode {
        RegionInversionMode::Density => warnings.push(
            "Diagnostic density mode is active: S/base -> T -> D=-log10(T) -> per-channel image-region density percentile mapping; no max-minus reinversion is applied."
                .to_string(),
        ),
        RegionInversionMode::Monochrome => warnings.push(
            "Monochrome diagnostic mode is active: output is D-luma only, so color failures are intentionally removed."
                .to_string(),
        ),
        RegionInversionMode::RawNormalized => warnings.push(
            "Raw normalized diagnostic mode is active: no inversion or film-base correction is applied."
                .to_string(),
        ),
        RegionInversionMode::Transmittance => warnings.push(
            "Transmittance diagnostic mode is active: film base should appear near neutral white after base division."
                .to_string(),
        ),
        RegionInversionMode::DensityPreview => warnings.push(
            "Density preview mode is active: film base should be near black; bright positive subjects should be brighter."
                .to_string(),
        ),
        RegionInversionMode::ClipWarning => warnings.push(
            "Clip warning mode is active: red=white clip, blue=black clip, yellow=T>1, magenta=T<=0/invalid."
                .to_string(),
        ),
        RegionInversionMode::LegacyFilmBase => warnings.push(
            "Legacy comparison mode is active. This is verification-only and is not the recommended density path."
                .to_string(),
        ),
        RegionInversionMode::Simple => warnings.push(
            "Simple inversion mode is a rendering diagnostic and does not compensate film base or density."
                .to_string(),
        ),
    }
    if mode.requires_film_base() {
        warnings.push(
            "Current inversion input is demosaiced RGB f32, not raw CFA sensor planes; density diagnostics are in RGB transmittance space."
                .to_string(),
        );
    }

    if !matches!(
        input.color_space,
        ColorSpace::LinearRgb | ColorSpace::LinearRec2020
    ) {
        warnings.push(
            "Display-referred input may be in use; density conversion accuracy is limited."
                .to_string(),
        );
    }

    let base = sanitize_base(base_rgb);
    let base_after_black = [
        (base[0] - black_rgb[0]).max(REGION_EPS),
        (base[1] - black_rgb[1]).max(REGION_EPS),
        (base[2] - black_rgb[2]).max(REGION_EPS),
    ];
    let base_density = [
        -base_after_black[0].ln(),
        -base_after_black[1].ln(),
        -base_after_black[2].ln(),
    ];

    let image_valid_pixel_count = valid_pixel_count_for_rect(input, image_rect);
    if image_valid_pixel_count < MIN_REGION_PIXELS {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "指定領域が小さすぎます".into(),
        });
    }
    let base_image_overlap_percent = unexposed_rect.map(|rect| overlap_percent(image_rect, rect));
    if base_image_overlap_percent.unwrap_or(0.0) > 0.0 {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "base_area and image_area overlap; choose separate film-base and image regions"
                .into(),
        });
    }
    let image_area_percent =
        image_rect.pixel_count() as f32 * 100.0 / input.pixel_count().max(1) as f32;
    if image_area_percent > 92.0 {
        warnings.push(
            "image_area covers most of the frame; black borders, center bands, sprocket holes, or rebate may contaminate density percentiles."
                .to_string(),
        );
    }
    if base_estimate.valid_pixel_count.unwrap_or(usize::MAX) < MIN_RECOMMENDED_BASE_PIXELS {
        warnings.push(format!(
            "base_area has fewer than {MIN_RECOMMENDED_BASE_PIXELS} valid pixels; film-base estimate may be noisy."
        ));
    }

    let signal_stats = negative_signal_stats(input, image_rect, unexposed_rect, black_rgb);
    if signal_stats.negative_percent > 1.0 {
        warnings.push(format!(
            "Negative signal values were found before log protection ({:.2}%).",
            signal_stats.negative_percent
        ));
    }
    if signal_stats.negative_or_zero_percent > 0.1 {
        warnings.push(format!(
            "Non-positive sensor signal was excluded from density math ({:.2}%).",
            signal_stats.negative_or_zero_percent
        ));
    }

    let transmittance = compute_transmittance(input, black_rgb, base_after_black);
    let transmittance_percentiles = channel_value_percentiles(&transmittance);
    let transmittance_percentiles_per_channel =
        channel_value_percentiles_per_channel(&transmittance);
    let t_greater_than_one_rate = channel_sample_rate(&transmittance, |value| value > 1.0);
    let mut density = compute_density_log10(&transmittance);
    apply_density_channel_gains(&mut density, &config.density);
    apply_chroma_density_gain(&mut density, config.density.chroma_density_gain);
    let density_percentiles = channel_value_percentiles(&density);
    let density_ln_percentiles_per_channel = density_ln_percentiles_per_channel(&density);
    let density_log10_percentiles_per_channel = channel_value_percentiles_per_channel(&density);
    let density_luma_log10_p5_p50_p95 = density_luma_p5_p50_p95(&density);
    let density_negative_rate = channel_sample_rate(&density, |value| value < 0.0);
    let base_density_median =
        unexposed_rect.and_then(|rect| median_rgb_for_rect(&density, rect).ok());
    if let Some(median) = base_density_median {
        let max_abs = median.iter().copied().map(f32::abs).fold(0.0_f32, f32::max);
        if max_abs > 0.08 {
            warnings.push(format!(
                "base_area D median is not near zero ({:.3},{:.3},{:.3}); base selection, black level, or channel order may be wrong.",
                median[0], median[1], median[2]
            ));
        }
    }
    let mean_before_mapping = mean_luma_for_image(&density, image_rect)?;
    let range = compute_density_range_from_image_region(&density, image_rect, &config.density)?;
    warnings.extend(range.warnings.iter().cloned());
    let mut positive_unclipped = map_region_inversion(
        input,
        &transmittance,
        &density,
        &range,
        image_rect,
        black_rgb,
        base_after_black,
        &config.density,
    )?;
    let neutral_gains = if matches!(
        mode,
        RegionInversionMode::Density | RegionInversionMode::LegacyFilmBase
    ) && config.density.use_auto_gray_world
    {
        let gains = apply_neutral_balance_for_region(&mut positive_unclipped, image_rect);
        warnings.push(
            "Auto gray-world neutral balance is enabled; it can fail on strongly colored scenes."
                .to_string(),
        );
        Some(gains)
    } else {
        None
    };
    let image_mean_luma = mean_before_mapping;
    let inv_roi_mean_luma = mean_luma_for_image(&positive_unclipped, image_rect)?;
    let clip_stats = compute_clip_stats(&positive_unclipped, image_rect);
    let frame_rect = PixelRect {
        x0: 0,
        y0: 0,
        x1: input.width(),
        y1: input.height(),
    };
    let frame_clip_stats = compute_clip_stats(&positive_unclipped, frame_rect);
    let image_clip_by_channel = clip_rates_by_channel_for_rect(&positive_unclipped, image_rect);
    if clip_stats.white_clip_percent > 5.0 {
        warnings.push(format!(
            "High white clipping before final clamp ({:.2}%). Consider a higher density white percentile or lower output contrast/exposure.",
            clip_stats.white_clip_percent
        ));
    }
    if clip_stats.black_clip_percent > 5.0 {
        warnings.push(format!(
            "High black clipping before final clamp ({:.2}%). Consider a lower density black percentile or lower output contrast.",
            clip_stats.black_clip_percent
        ));
    }
    let (low_counts, high_counts) = clip_counts_by_channel(&positive_unclipped);
    let pixel_count = positive_unclipped.pixel_count().max(1);
    let mut positive = positive_unclipped.clone();
    for value in positive.data_mut() {
        *value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    positive.color_space = ColorSpace::LinearRgb;
    positive.metadata = input.metadata.clone();
    let report = NeutralNegativeReport {
        base_rgb: base,
        base_density,
        base_ratio_rg: base[0] / base[1].max(EPS),
        base_ratio_bg: base[2] / base[1].max(EPS),
        base_luminance: (base[0] + base[1] + base[2]) / 3.0,
        mask_strength: (1.0 - base[2] / base[0].max(EPS)).clamp(0.0, 1.0),
        base_estimation_method: base_estimate.method,
        base_estimation_confidence: base_estimate.confidence,
        per_channel_black_points: range.black_points,
        per_channel_white_points: range.white_points,
        clip_low_rates: [
            low_counts[0] as f32 / pixel_count as f32,
            low_counts[1] as f32 / pixel_count as f32,
            low_counts[2] as f32 / pixel_count as f32,
        ],
        clip_high_rates: [
            high_counts[0] as f32 / pixel_count as f32,
            high_counts[1] as f32 / pixel_count as f32,
            high_counts[2] as f32 / pixel_count as f32,
        ],
        neutral_candidate_count: image_rect.pixel_count(),
        midtone_gains: neutral_gains.unwrap_or([1.0, 1.0, 1.0]),
        image_mean_luma: Some(image_mean_luma),
        inv_roi_mean_luma: Some(inv_roi_mean_luma),
        exposure_scale: Some(1.0),
        upper_luma: Some(range.white_luma),
        target_positive_mean_luma: Some(0.5),
        negative_mean_position: Some(mean_before_mapping),
        estimated_lower_luma: Some(range.black_luma),
        roi_low_guard: None,
        final_lower_luma: Some(range.black_luma),
        luma_range: Some(range.range_luma),
        white_clip_percent: Some(clip_stats.white_clip_percent),
        black_clip_percent: Some(clip_stats.black_clip_percent),
        image_area_white_clip_percent: Some(clip_stats.white_clip_percent),
        image_area_black_clip_percent: Some(clip_stats.black_clip_percent),
        frame_white_clip_percent: Some(frame_clip_stats.white_clip_percent),
        frame_black_clip_percent: Some(frame_clip_stats.black_clip_percent),
        global_white_clip_percent: Some(frame_clip_stats.white_clip_percent),
        global_black_clip_percent: Some(frame_clip_stats.black_clip_percent),
        image_area_white_clip_by_channel: Some(image_clip_by_channel.1),
        image_area_black_clip_by_channel: Some(image_clip_by_channel.0),
        processing_mode: Some(mode.label().to_string()),
        base_density_median,
        base_image_overlap_percent,
        input_color_stage: Some(stage_report.input_color_stage.to_string()),
        used_camera_transform_before_density: Some(
            stage_report.used_camera_transform_before_density,
        ),
        used_capture_wb_before_density: Some(stage_report.used_capture_wb_before_density),
        used_working_space_before_density: Some(stage_report.used_working_space_before_density),
        density_input_is_physical_sensor_linear: Some(
            stage_report.density_input_is_physical_sensor_linear,
        ),
        black_rgb_source: Some(black_rgb_source),
        black_rgb: Some(black_rgb),
        negative_signal_percentiles: Some(signal_stats.percentiles),
        negative_or_zero_signal_rate: Some(signal_stats.negative_or_zero_percent),
        base_rgb_raw_median: base_estimate.raw_rgb_median,
        base_rgb_after_black_correction: Some(base_after_black),
        base_spatial_std: base_estimate.spatial_std,
        base_saturation_percent: base_estimate.saturation_percent,
        base_saturation_percent_per_channel: base_estimate.saturation_percent_per_channel,
        unexposed_valid_pixel_count: base_estimate.valid_pixel_count,
        image_valid_pixel_count: Some(image_valid_pixel_count),
        base_model_type: base_estimate.model_type,
        base_model_residual_percentiles: base_estimate.residual_percentiles,
        base_confidence: Some(base_estimate.confidence),
        transmittance_percentiles: Some(transmittance_percentiles),
        transmittance_percentiles_per_channel: Some(transmittance_percentiles_per_channel),
        density_percentiles: Some(density_percentiles),
        density_ln_percentiles_per_channel: Some(density_ln_percentiles_per_channel),
        density_log10_percentiles_per_channel: Some(density_log10_percentiles_per_channel),
        density_luma_log10_p5_p50_p95: Some(density_luma_log10_p5_p50_p95),
        t_greater_than_one_rate: Some(t_greater_than_one_rate),
        density_negative_rate: Some(density_negative_rate),
        density_black: Some(range.black_luma),
        density_white: Some(range.white_luma),
        density_range: Some(range.range_luma),
        density_gains: Some([
            config.density.red_density_gain,
            config.density.green_density_gain,
            config.density.blue_density_gain,
        ]),
        chroma_density_gain: Some(config.density.chroma_density_gain),
        neutral_gains,
        render_preset: None,
        tone_curve_mode: None,
        render_contrast: None,
        render_saturation: None,
        gamut_mode: None,
        output_transfer: None,
        percent_out_of_gamut_before_mapping: None,
        percent_desaturated_by_gamut_mapping: None,
        mean_luminance_before_tone: None,
        mean_luminance_after_tone: None,
        mean_chroma_before_saturation: None,
        mean_chroma_after_saturation: None,
        noise_enabled: None,
        noise_preset: None,
        luma_denoise_strength: None,
        chroma_denoise_strength: None,
        denoise_radius: None,
        denoise_spatial_sigma: None,
        denoise_range_sigma: None,
        edge_protection: None,
        mean_abs_residual_luma: None,
        mean_abs_residual_chroma: None,
        max_abs_residual: None,
        percent_pixels_changed_more_than_0_02: None,
        used_linear_rgb: Some(matches!(
            input.color_space,
            ColorSpace::LinearRgb | ColorSpace::LinearRec2020
        )),
        input_bit_depth: input.metadata.bit_depth,
        internal_data_type: Some("f32 linear RGB".to_string()),
        warnings,
    };

    Ok(RegionNegativePreparation {
        image: positive,
        positive_unclipped,
        report,
        black_rgb,
        transmittance,
        density,
        range,
    })
}

/// Shared production density inversion core.
///
/// GUI preview, GUI/CLI export, and diagnostics should treat `p_linear` as the
/// production image and `final_srgb` as the display/export preview image. The
/// unclamped `p_unclamped` image is diagnostic-only and must not be sent
/// directly to a preview texture or normal output encoder.
pub fn invert_color_negative_density(
    input: &ImageBuffer,
    config: &RegionNegativeConfig,
) -> Result<ColorNegativeDensityResult> {
    invert_color_negative_density_impl(input, config, None)
}

/// Experimental production GPU hook for the density inversion pipeline.
///
/// Base estimation and density range selection stay on the CPU reference path.
/// Explicit D3D12 settings run normalize/base/log, density mapping, noise
/// reduction, and render on the GPU while preserving the CPU reference math.
pub fn invert_color_negative_density_with_gpu(
    input: &ImageBuffer,
    config: &RegionNegativeConfig,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ColorNegativeDensityResult> {
    invert_color_negative_density_impl(input, config, gpu_config)
}

fn invert_color_negative_density_impl(
    input: &ImageBuffer,
    config: &RegionNegativeConfig,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ColorNegativeDensityResult> {
    let total_start = Instant::now();
    let mut density_config = *config;
    density_config.density.inversion_mode = RegionInversionMode::Density;
    density_config.density.use_per_channel_density_range = true;

    let base_start = Instant::now();
    let prepared = prepare_region_negative(input, &density_config)?;
    let base_estimation_ms = elapsed_ms(base_start.elapsed());
    let RegionNegativePreparation {
        image: prepared_positive,
        positive_unclipped,
        mut report,
        black_rgb,
        transmittance: t,
        density: d,
        range,
    } = prepared;

    let normalize_start = Instant::now();
    let s = compute_signal_image(input, black_rgb);
    let normalize_ms = elapsed_ms(normalize_start.elapsed());

    // Density was computed during preparation; do not recompute it for GPU/CPU tails.
    let density_log_ms = 0;

    let wb_density_gpu_supported = matches!(
        density_config.density.wb_density_policy,
        WhiteBalanceDensityPolicy::NeutralDensity
    );
    if !wb_density_gpu_supported {
        report.warnings.push(format!(
            "WB density policy '{}' is currently CPU-reference only; GPU production tail was skipped to keep preview/export color math identical.",
            density_config.density.wb_density_policy.label()
        ));
    }

    if wb_density_gpu_supported {
        if let Some(gpu_config) = gpu_config.filter(|config| production_gpu_requested(config)) {
            let density_gains = [
                density_config.density.red_density_gain.clamp(0.25, 4.0),
                density_config.density.green_density_gain.clamp(0.25, 4.0),
                density_config.density.blue_density_gain.clamp(0.25, 4.0),
            ];
            let base_after_black = report
                .base_rgb_after_black_correction
                .unwrap_or([REGION_EPS, REGION_EPS, REGION_EPS]);
            match run_gpu_full_density_pipeline_production(
                gpu_config,
                input,
                black_rgb,
                base_after_black,
                density_gains,
                density_config.density.chroma_density_gain.clamp(0.5, 2.0),
                range.black_points,
                range.white_points,
                REGION_EPS,
                &density_config.density.noise_settings(),
                &density_config.density.render_settings(),
            ) {
                Ok(gpu) => {
                    report.warnings.push(format!(
                    "{} production full density pipeline used on {}; GPU ran normalize/base/log, density mapping, noise reduction, and render. CPU still owns RAW decode, base estimation, density percentile setup, diagnostics, and output encoding.",
                    gpu_config.processing_backend.label(),
                    gpu.device.name
                ));
                    let noise_settings = density_config.density.noise_settings();
                    let noise_diagnostics = gpu_production_noise_diagnostics(
                        noise_settings,
                        noise_stage_enabled(noise_settings),
                        &gpu.device.name,
                    );
                    apply_noise_diagnostics_to_report(&mut report, &noise_diagnostics);
                    let render_settings = density_config.density.render_settings();
                    let render_diagnostics = gpu_render_diagnostics(
                        &gpu.p_gamut_mapped,
                        &gpu.p_gamut_mapped,
                        &render_settings,
                        &gpu.device.name,
                    );
                    apply_render_diagnostics_to_report(&mut report, &render_diagnostics);
                    let timings = ColorNegativeDensityTimings {
                        base_estimation_ms,
                        normalize_ms,
                        density_log_ms,
                        density_mapping_ms: gpu.elapsed_ms,
                        noise_reduction_ms: 0,
                        render_ms: 0,
                        total_ms: elapsed_ms(total_start.elapsed()),
                    };
                    return Ok(ColorNegativeDensityResult {
                        s,
                        t,
                        d,
                        p_unclamped: positive_unclipped,
                        p_linear: prepared_positive.clone(),
                        p_denoised: prepared_positive,
                        p_tone: gpu.p_gamut_mapped.clone(),
                        p_saturated: gpu.p_gamut_mapped.clone(),
                        p_gamut_mapped: gpu.p_gamut_mapped,
                        final_srgb: gpu.final_srgb,
                        noise_diagnostics,
                        render_diagnostics,
                        timings,
                        diagnostics: report,
                    });
                }
                Err(err) => {
                    log_gpu_fallback(
                        "invert_color_negative_density_with_gpu",
                        gpu_config.processing_backend,
                        gpu_config.selected_d3d12_identity.as_ref(),
                        None,
                        &err,
                    );
                    if gpu_require_enabled() {
                        return Err(SilverTurnError::Pipeline {
                            reason: format!(
                                "SILVERTURN_GPU_REQUIRE=1: {} full density pipeline failed: {err}",
                                gpu_config.processing_backend.label()
                            ),
                        });
                    }
                    report.warnings.push(format!(
                    "{} production full density pipeline failed and CPU reference path was used: {err}",
                    gpu_config.processing_backend.label()
                ));
                }
            }
        }
    }

    let density_mapping_start = Instant::now();
    let p_unclamped = positive_unclipped;
    let mut p_linear = prepared_positive;
    apply_wb_density_policy(&mut p_linear, density_config.density.wb_density_policy);
    let density_mapping_ms = elapsed_ms(density_mapping_start.elapsed());

    let noise_start = Instant::now();
    let noise = reduce_film_noise(&p_linear, &density_config.density.noise_settings())?;
    let noise_reduction_ms = elapsed_ms(noise_start.elapsed());
    apply_noise_diagnostics_to_report(&mut report, &noise.diagnostics);

    let render_start = Instant::now();
    let render =
        render_positive_from_linear(&noise.p_denoised, &density_config.density.render_settings())?;
    let render_ms = elapsed_ms(render_start.elapsed());
    apply_render_diagnostics_to_report(&mut report, &render.diagnostics);
    let timings = ColorNegativeDensityTimings {
        base_estimation_ms,
        normalize_ms,
        density_log_ms,
        density_mapping_ms,
        noise_reduction_ms,
        render_ms,
        total_ms: elapsed_ms(total_start.elapsed()),
    };

    Ok(ColorNegativeDensityResult {
        s,
        t,
        d,
        p_unclamped,
        p_linear,
        p_denoised: noise.p_denoised,
        p_tone: render.p_tone,
        p_saturated: render.p_saturated,
        p_gamut_mapped: render.p_gamut_mapped,
        final_srgb: render.final_srgb,
        noise_diagnostics: noise.diagnostics,
        render_diagnostics: render.diagnostics,
        timings,
        diagnostics: report,
    })
}

fn production_gpu_requested(config: &GpuSelectionConfig) -> bool {
    !matches!(config.gpu_mode, GpuMode::Off)
        && config.use_gpu_processing
        && matches!(
            config.processing_backend,
            GpuApiBackend::Auto | GpuApiBackend::D3d12 | GpuApiBackend::Cuda
        )
}

fn apply_wb_density_policy(image: &mut ImageBuffer, policy: WhiteBalanceDensityPolicy) {
    let strength = match policy {
        WhiteBalanceDensityPolicy::NeutralDensity => return,
        WhiteBalanceDensityPolicy::AddDensity => -0.18,
        WhiteBalanceDensityPolicy::SubtractDensity => 0.18,
    };

    image.data_mut().par_chunks_exact_mut(3).for_each(|pixel| {
        let y = luma(pixel).clamp(0.0, 1.0);
        let chroma = pixel
            .iter()
            .map(|channel| (sanitize01(*channel) - y).abs())
            .fold(0.0_f32, f32::max)
            .min(1.0);
        let scale = (1.0 + strength * chroma).clamp(0.72, 1.28);
        for channel in pixel.iter_mut() {
            *channel = sanitize01(*channel) * scale;
        }
    });
}

fn noise_stage_enabled(mut settings: FilmNoiseReductionSettings) -> bool {
    if matches!(settings.preset, NoisePreset::Off) {
        settings.luma_denoise_strength = 0.0;
        settings.chroma_denoise_strength = 0.0;
        settings.denoise_radius = 0;
    }
    settings.denoise_radius > 0
        && (settings.luma_denoise_strength > 0.0 || settings.chroma_denoise_strength > 0.0)
}

fn gpu_production_noise_diagnostics(
    settings: FilmNoiseReductionSettings,
    enabled: bool,
    device_name: &str,
) -> FilmNoiseReductionDiagnostics {
    FilmNoiseReductionDiagnostics {
        enabled,
        preset: settings.preset.label().to_string(),
        stage: "d3d12_production_tail".to_string(),
        luma_denoise_strength: settings.luma_denoise_strength,
        chroma_denoise_strength: settings.chroma_denoise_strength,
        denoise_radius: settings.denoise_radius,
        denoise_spatial_sigma: settings.denoise_spatial_sigma,
        denoise_range_sigma: settings.denoise_range_sigma,
        edge_protection: settings.edge_protection,
        mean_abs_residual_luma: 0.0,
        mean_abs_residual_chroma: 0.0,
        max_abs_residual: 0.0,
        percent_pixels_changed_more_than_0_02: 0.0,
        warnings: vec![format!(
            "GPU production noise diagnostics skip P_linear/P_denoised readback on {device_name}; residual metrics are only available in CPU/GPU compare diagnostics."
        )],
    }
}

fn gpu_render_diagnostics(
    before: &ImageBuffer,
    mapped: &ImageBuffer,
    settings: &PositiveRenderSettings,
    device_name: &str,
) -> PositiveRenderDiagnostics {
    PositiveRenderDiagnostics {
        preset: settings.preset.label().to_string(),
        tone_curve: settings.tone_curve_mode.label().to_string(),
        render_contrast: settings.render_contrast,
        render_saturation: settings.render_saturation,
        gamut_mode: settings.gamut_mode.label().to_string(),
        output_transfer: settings.output_transfer.label().to_string(),
        percent_out_of_gamut_before_mapping: 0.0,
        percent_desaturated_by_gamut_mapping: 0.0,
        mean_luminance_before_tone: mean_luminance(before),
        mean_luminance_after_tone: mean_luminance(mapped),
        mean_chroma_before_saturation: mean_chroma(before),
        mean_chroma_after_saturation: mean_chroma(mapped),
        warnings: vec![format!(
            "GPU render diagnostics are summarized from final production output on {device_name}; intermediate tone/saturation buffers are not materialized in the production GPU hook."
        )],
    }
}

pub fn reduce_film_noise(
    p_linear: &ImageBuffer,
    settings: &FilmNoiseReductionSettings,
) -> Result<FilmNoiseReductionResult> {
    let mut effective = *settings;
    if matches!(effective.preset, NoisePreset::Off) {
        effective.luma_denoise_strength = 0.0;
        effective.chroma_denoise_strength = 0.0;
        effective.denoise_radius = 0;
    }
    let enabled = effective.denoise_radius > 0
        && (effective.luma_denoise_strength > 0.0 || effective.chroma_denoise_strength > 0.0);
    if !enabled {
        let p_denoised = p_linear.clone();
        let diagnostics = noise_diagnostics(p_linear, &p_denoised, &effective, false);
        return Ok(FilmNoiseReductionResult {
            p_denoised,
            diagnostics,
        });
    }

    let width = p_linear.width() as usize;
    let height = p_linear.height() as usize;
    let luma_plane: Vec<f32> = p_linear.data().chunks_exact(3).map(luma).collect();
    let radius = effective.denoise_radius.min(5) as i32;
    let spatial_sigma = effective.denoise_spatial_sigma.max(0.25);
    let range_sigma = effective.denoise_range_sigma.max(0.005);
    let inv_two_spatial_sigma2 = 1.0 / (2.0 * spatial_sigma * spatial_sigma);
    let inv_two_range_sigma2 = 1.0 / (2.0 * range_sigma * range_sigma);

    let mut out = ImageBuffer::new(p_linear.width(), p_linear.height());
    out.data_mut()
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(idx, target)| {
            let x = (idx % width) as i32;
            let y = (idx / width) as i32;
            let center_y = luma_plane[idx];
            let source = &p_linear.data()[idx * 3..idx * 3 + 3];
            let grad = luma_gradient(&luma_plane, width, height, x as usize, y as usize);
            let flatness =
                (1.0 / (1.0 + effective.edge_protection.max(0.0) * grad * 24.0)).clamp(0.0, 1.0);
            let luma_strength = effective.luma_denoise_strength.clamp(0.0, 1.0) * flatness;
            let chroma_strength = effective.chroma_denoise_strength.clamp(0.0, 1.0) * flatness;

            let mut weight_sum = 0.0f32;
            let mut y_sum = 0.0f32;
            let mut chroma_sum = [0.0f32; 3];

            for oy in -radius..=radius {
                let ny = (y + oy).clamp(0, height as i32 - 1) as usize;
                for ox in -radius..=radius {
                    let nx = (x + ox).clamp(0, width as i32 - 1) as usize;
                    let nidx = ny * width + nx;
                    let neighbor_y = luma_plane[nidx];
                    let distance2 = (ox * ox + oy * oy) as f32;
                    let range_delta = center_y - neighbor_y;
                    let weight = (-distance2 * inv_two_spatial_sigma2).exp()
                        * (-(range_delta * range_delta) * inv_two_range_sigma2).exp();
                    let neighbor = &p_linear.data()[nidx * 3..nidx * 3 + 3];
                    weight_sum += weight;
                    y_sum += neighbor_y * weight;
                    for channel in 0..3 {
                        chroma_sum[channel] += (neighbor[channel] - neighbor_y) * weight;
                    }
                }
            }

            let inv_weight = 1.0 / weight_sum.max(REGION_EPS);
            let filtered_y = y_sum * inv_weight;
            let y2 = center_y + luma_strength * (filtered_y - center_y);
            for channel in 0..3 {
                let chroma = source[channel] - center_y;
                let filtered_chroma = chroma_sum[channel] * inv_weight;
                let chroma2 = chroma + chroma_strength * (filtered_chroma - chroma);
                target[channel] = (y2 + chroma2).clamp(0.0, 1.0);
            }
        });
    out.color_space = ColorSpace::LinearRgb;
    out.metadata = p_linear.metadata.clone();
    let diagnostics = noise_diagnostics(p_linear, &out, &effective, true);
    Ok(FilmNoiseReductionResult {
        p_denoised: out,
        diagnostics,
    })
}

fn luma_gradient(luma_plane: &[f32], width: usize, height: usize, x: usize, y: usize) -> f32 {
    let xm = x.saturating_sub(1);
    let xp = (x + 1).min(width.saturating_sub(1));
    let ym = y.saturating_sub(1);
    let yp = (y + 1).min(height.saturating_sub(1));
    let dx = luma_plane[y * width + xp] - luma_plane[y * width + xm];
    let dy = luma_plane[yp * width + x] - luma_plane[ym * width + x];
    (dx * dx + dy * dy).sqrt()
}

fn noise_diagnostics(
    before: &ImageBuffer,
    after: &ImageBuffer,
    settings: &FilmNoiseReductionSettings,
    enabled: bool,
) -> FilmNoiseReductionDiagnostics {
    let mut luma_sum = 0.0f32;
    let mut chroma_sum = 0.0f32;
    let mut max_abs = 0.0f32;
    let mut changed = 0usize;
    for (a, b) in before
        .data()
        .chunks_exact(3)
        .zip(after.data().chunks_exact(3))
    {
        let ya = luma(a);
        let yb = luma(b);
        luma_sum += (ya - yb).abs();
        let mut pixel_max = 0.0f32;
        for channel in 0..3 {
            let ca = a[channel] - ya;
            let cb = b[channel] - yb;
            let delta = (a[channel] - b[channel]).abs();
            pixel_max = pixel_max.max(delta);
            max_abs = max_abs.max(delta);
            chroma_sum += (ca - cb).abs();
        }
        if pixel_max > 0.02 {
            changed += 1;
        }
    }
    let pixels = before.pixel_count().max(1) as f32;
    let mut warnings = Vec::new();
    if settings.luma_denoise_strength > 0.15 {
        warnings.push(
            "luma denoise strength is high and may soften film grain or fine detail.".to_string(),
        );
    }
    if settings.chroma_denoise_strength > 0.65 {
        warnings
            .push("chroma denoise strength is high and may reduce color separation.".to_string());
    }
    if changed as f32 * 100.0 / pixels > 35.0 {
        warnings.push(
            "noise residual is large; inspect residual image for structure loss.".to_string(),
        );
    }
    FilmNoiseReductionDiagnostics {
        enabled,
        preset: settings.preset.label().to_string(),
        stage: "after_P_linear_before_render".to_string(),
        luma_denoise_strength: settings.luma_denoise_strength,
        chroma_denoise_strength: settings.chroma_denoise_strength,
        denoise_radius: settings.denoise_radius,
        denoise_spatial_sigma: settings.denoise_spatial_sigma,
        denoise_range_sigma: settings.denoise_range_sigma,
        edge_protection: settings.edge_protection,
        mean_abs_residual_luma: luma_sum / pixels,
        mean_abs_residual_chroma: chroma_sum / (pixels * 3.0),
        max_abs_residual: max_abs,
        percent_pixels_changed_more_than_0_02: changed as f32 * 100.0 / pixels,
        warnings,
    }
}

fn apply_noise_diagnostics_to_report(
    report: &mut NeutralNegativeReport,
    diagnostics: &FilmNoiseReductionDiagnostics,
) {
    report.noise_enabled = Some(diagnostics.enabled);
    report.noise_preset = Some(diagnostics.preset.clone());
    report.luma_denoise_strength = Some(diagnostics.luma_denoise_strength);
    report.chroma_denoise_strength = Some(diagnostics.chroma_denoise_strength);
    report.denoise_radius = Some(diagnostics.denoise_radius);
    report.denoise_spatial_sigma = Some(diagnostics.denoise_spatial_sigma);
    report.denoise_range_sigma = Some(diagnostics.denoise_range_sigma);
    report.edge_protection = Some(diagnostics.edge_protection);
    report.mean_abs_residual_luma = Some(diagnostics.mean_abs_residual_luma);
    report.mean_abs_residual_chroma = Some(diagnostics.mean_abs_residual_chroma);
    report.max_abs_residual = Some(diagnostics.max_abs_residual);
    report.percent_pixels_changed_more_than_0_02 =
        Some(diagnostics.percent_pixels_changed_more_than_0_02);
    report.warnings.extend(diagnostics.warnings.clone());
}

pub fn render_positive_from_linear(
    p_linear: &ImageBuffer,
    settings: &PositiveRenderSettings,
) -> Result<PositiveRenderResult> {
    let p_tone = apply_luminance_tone_curve(p_linear, settings);
    let p_saturated = apply_luminance_saturation(&p_tone, settings.render_saturation);
    let out_of_gamut = out_of_gamut_percent(&p_saturated);
    let (p_gamut_mapped, desaturated) = apply_gamut_mapping(&p_saturated, settings.gamut_mode);
    let final_srgb = match settings.output_transfer {
        OutputTransfer::Srgb => srgb_encoded_clone(&p_gamut_mapped),
    };

    let mut warnings = Vec::new();
    if out_of_gamut > 10.0 {
        warnings.push(format!(
            "Render saturation pushed {:.2}% of pixels outside RGB gamut before mapping.",
            out_of_gamut
        ));
    }
    if settings.render_saturation > 1.5 {
        warnings.push(
            "High render saturation can amplify grain color noise in low-saturation regions."
                .to_string(),
        );
    }
    if settings.render_contrast > 1.25 {
        warnings.push("High render contrast can increase preview/export clipping.".to_string());
    }

    let diagnostics = PositiveRenderDiagnostics {
        preset: settings.preset.label().to_string(),
        tone_curve: settings.tone_curve_mode.label().to_string(),
        render_contrast: settings.render_contrast,
        render_saturation: settings.render_saturation,
        gamut_mode: settings.gamut_mode.label().to_string(),
        output_transfer: settings.output_transfer.label().to_string(),
        percent_out_of_gamut_before_mapping: out_of_gamut,
        percent_desaturated_by_gamut_mapping: desaturated,
        mean_luminance_before_tone: mean_luminance(p_linear),
        mean_luminance_after_tone: mean_luminance(&p_tone),
        mean_chroma_before_saturation: mean_chroma(&p_tone),
        mean_chroma_after_saturation: mean_chroma(&p_saturated),
        warnings,
    };

    Ok(PositiveRenderResult {
        p_tone,
        p_saturated,
        p_gamut_mapped,
        final_srgb,
        diagnostics,
    })
}

fn apply_render_diagnostics_to_report(
    report: &mut NeutralNegativeReport,
    diagnostics: &PositiveRenderDiagnostics,
) {
    report.render_preset = Some(diagnostics.preset.clone());
    report.tone_curve_mode = Some(diagnostics.tone_curve.clone());
    report.render_contrast = Some(diagnostics.render_contrast);
    report.render_saturation = Some(diagnostics.render_saturation);
    report.gamut_mode = Some(diagnostics.gamut_mode.clone());
    report.output_transfer = Some(diagnostics.output_transfer.clone());
    report.percent_out_of_gamut_before_mapping =
        Some(diagnostics.percent_out_of_gamut_before_mapping);
    report.percent_desaturated_by_gamut_mapping =
        Some(diagnostics.percent_desaturated_by_gamut_mapping);
    report.mean_luminance_before_tone = Some(diagnostics.mean_luminance_before_tone);
    report.mean_luminance_after_tone = Some(diagnostics.mean_luminance_after_tone);
    report.mean_chroma_before_saturation = Some(diagnostics.mean_chroma_before_saturation);
    report.mean_chroma_after_saturation = Some(diagnostics.mean_chroma_after_saturation);
    report.warnings.extend(diagnostics.warnings.clone());
}

fn apply_luminance_tone_curve(
    input: &ImageBuffer,
    settings: &PositiveRenderSettings,
) -> ImageBuffer {
    let mut out = input.clone();
    out.data_mut()
        .par_chunks_exact_mut(3)
        .zip(input.data().par_chunks_exact(3))
        .for_each(|(target, source)| {
            let y = luma(source).clamp(0.0, 1.0);
            let y_tone = match settings.tone_curve_mode {
                ToneCurveMode::None => y,
                ToneCurveMode::LinearContrast => {
                    (0.5 + settings.render_contrast * (y - 0.5)).clamp(0.0, 1.0)
                }
                ToneCurveMode::LogitSCurve => {
                    let y_safe = y.clamp(REGION_EPS, 1.0 - REGION_EPS);
                    1.0 / (1.0 + ((1.0 - y_safe) / y_safe).powf(settings.render_contrast))
                }
            };
            let scale = if y > REGION_EPS { y_tone / y } else { 0.0 };
            for channel in 0..3 {
                target[channel] = if source[channel].is_finite() {
                    source[channel] * scale
                } else {
                    0.0
                };
            }
        });
    out.color_space = ColorSpace::LinearRgb;
    out.metadata = input.metadata.clone();
    out
}

fn apply_luminance_saturation(input: &ImageBuffer, saturation: f32) -> ImageBuffer {
    let mut out = input.clone();
    let saturation = saturation.clamp(0.0, 4.0);
    out.data_mut()
        .par_chunks_exact_mut(3)
        .zip(input.data().par_chunks_exact(3))
        .for_each(|(target, source)| {
            let y = luma(source);
            for channel in 0..3 {
                target[channel] = y + saturation * (source[channel] - y);
            }
        });
    out.color_space = ColorSpace::LinearRgb;
    out.metadata = input.metadata.clone();
    out
}

fn apply_gamut_mapping(input: &ImageBuffer, mode: GamutMode) -> (ImageBuffer, f32) {
    let mut out = input.clone();
    let changed = std::sync::atomic::AtomicUsize::new(0);
    out.data_mut().par_chunks_exact_mut(3).for_each(|pixel| {
        let source = [pixel[0], pixel[1], pixel[2]];
        match mode {
            GamutMode::Clip => {
                for value in pixel.iter_mut() {
                    *value = if value.is_finite() {
                        value.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            GamutMode::DesaturateToFit => {
                if source
                    .iter()
                    .all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0)
                {
                    return;
                }
                let y = if source.iter().all(|value| value.is_finite()) {
                    luma(&source).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let chroma = [source[0] - y, source[1] - y, source[2] - y];
                let mut amount = 1.0f32;
                for delta in chroma {
                    if delta > REGION_EPS {
                        amount = amount.min((1.0 - y) / delta);
                    } else if delta < -REGION_EPS {
                        amount = amount.min(-y / delta);
                    }
                }
                let amount = amount.clamp(0.0, 1.0);
                for channel in 0..3 {
                    pixel[channel] = if source[channel].is_finite() {
                        (y + amount * (source[channel] - y)).clamp(0.0, 1.0)
                    } else {
                        y
                    };
                }
                if amount < 0.999 {
                    changed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    });
    out.color_space = ColorSpace::LinearRgb;
    out.metadata = input.metadata.clone();
    let percent = changed.load(std::sync::atomic::Ordering::Relaxed) as f32 * 100.0
        / input.pixel_count().max(1) as f32;
    (out, percent)
}

fn out_of_gamut_percent(input: &ImageBuffer) -> f32 {
    let count = input
        .data()
        .par_chunks_exact(3)
        .filter(|pixel| {
            pixel
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
        })
        .count();
    count as f32 * 100.0 / input.pixel_count().max(1) as f32
}

fn mean_luminance(input: &ImageBuffer) -> f32 {
    let (sum, count) = input
        .data()
        .par_chunks_exact(3)
        .map(|pixel| (luma(pixel), 1usize))
        .reduce(|| (0.0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    sum / count.max(1) as f32
}

fn mean_chroma(input: &ImageBuffer) -> f32 {
    let (sum, count) = input
        .data()
        .par_chunks_exact(3)
        .map(|pixel| {
            let y = luma(pixel);
            let chroma =
                ((pixel[0] - y).powi(2) + (pixel[1] - y).powi(2) + (pixel[2] - y).powi(2)).sqrt();
            (chroma, 1usize)
        })
        .reduce(|| (0.0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    sum / count.max(1) as f32
}

fn estimate_base(input: &ImageBuffer, config: &NeutralNegativeConfig) -> Result<BaseEstimate> {
    if let Some(base_rgb) = config.base_rgb {
        return Ok(BaseEstimate {
            rgb: sanitize_base(base_rgb),
            method: FilmBaseEstimateMethod::ManualRgb,
            confidence: 1.0,
            warnings: Vec::new(),
            saturation_percent: None,
            saturation_percent_per_channel: None,
            valid_pixel_count: None,
            raw_rgb_median: None,
            spatial_std: None,
            model_type: None,
            residual_percentiles: None,
        });
    }

    if let Some([x, y, width, height]) = config.base_roi {
        let x0 = x.min(input.width().saturating_sub(1));
        let y0 = y.min(input.height().saturating_sub(1));
        let x1 = x0.saturating_add(width.max(1)).min(input.width());
        let y1 = y0.saturating_add(height.max(1)).min(input.height());
        let rgb = robust_median_for_region(input, x0, y0, x1, y1)?;
        return Ok(BaseEstimate {
            rgb,
            method: FilmBaseEstimateMethod::Roi,
            confidence: 0.95,
            warnings: Vec::new(),
            saturation_percent: None,
            saturation_percent_per_channel: None,
            valid_pixel_count: None,
            raw_rgb_median: None,
            spatial_std: None,
            model_type: None,
            residual_percentiles: None,
        });
    }

    estimate_base_from_bright_stable_cluster(input)
}

fn estimate_base_from_bright_stable_cluster(input: &ImageBuffer) -> Result<BaseEstimate> {
    let sampled_pixels = film_base_sample_count(input);
    let target_candidates = (sampled_pixels / 50).max(MIN_STABLE_CLUSTER_SAMPLES);
    let mut candidates = top_luminance_samples(input, BASE_CANDIDATE_PERCENTILE);
    if candidates.len() < target_candidates {
        let widened_percentile = (100.0
            - (target_candidates as f32 / sampled_pixels.max(1) as f32) * 100.0)
            .clamp(95.0, BASE_CANDIDATE_PERCENTILE);
        candidates = top_luminance_samples(input, widened_percentile);
    }

    if candidates.len() < 2 {
        return estimate_base_from_top_luminance_fallback(
            input,
            "Too few bright film-base candidates; used top-luminance fallback.",
        );
    }

    let normalized: Vec<[f32; 3]> = candidates
        .iter()
        .map(|sample| normalized_rgb(*sample))
        .collect();
    let cluster_count = if candidates.len() >= 96 { 3 } else { 2 };
    let labels = cluster_color_ratios(&normalized, cluster_count);
    let best_cluster = best_film_base_cluster(&candidates, &normalized, &labels, cluster_count);

    let selected: Vec<[f32; 3]> = candidates
        .iter()
        .zip(labels.iter())
        .filter_map(|(sample, label)| (*label == best_cluster).then_some(*sample))
        .collect();

    if selected.len() < MIN_STABLE_CLUSTER_SAMPLES.min(candidates.len()) {
        return estimate_base_from_top_luminance_fallback(
            input,
            "Stable bright cluster was too small; used top-luminance fallback.",
        );
    }

    let rgb = robust_median_samples(&selected)?;
    if base_is_abnormal(rgb) {
        return estimate_base_from_top_luminance_fallback(
            input,
            "Bright-cluster film base was abnormal; used top-luminance fallback.",
        );
    }

    let variance = cluster_variance(&normalized, &labels, best_cluster);
    let stability = (1.0 - variance * 120.0).clamp(0.0, 1.0);
    let coverage = (selected.len() as f32 / MIN_STABLE_CLUSTER_SAMPLES as f32).clamp(0.0, 1.0);
    let confidence = (0.75 * stability + 0.25 * coverage).clamp(0.0, 1.0);
    let warnings = if confidence < 0.45 {
        vec!["Film-base confidence is low; crop to the unexposed film area or set base RGB manually.".to_string()]
    } else {
        Vec::new()
    };

    Ok(BaseEstimate {
        rgb,
        method: FilmBaseEstimateMethod::BrightStableCluster,
        confidence,
        warnings,
        saturation_percent: None,
        saturation_percent_per_channel: None,
        valid_pixel_count: None,
        raw_rgb_median: None,
        spatial_std: None,
        model_type: None,
        residual_percentiles: None,
    })
}

fn estimate_base_from_top_luminance_fallback(
    input: &ImageBuffer,
    warning: &str,
) -> Result<BaseEstimate> {
    let samples = top_luminance_samples(input, BASE_FALLBACK_PERCENTILE);
    if samples.is_empty() {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "no bright pixels available for film-base estimation".into(),
        });
    }
    let rgb = mean_samples(&samples);
    Ok(BaseEstimate {
        rgb: sanitize_base(rgb),
        method: FilmBaseEstimateMethod::TopLuminanceFallback,
        confidence: 0.25,
        warnings: vec![warning.to_string()],
        saturation_percent: None,
        saturation_percent_per_channel: None,
        valid_pixel_count: None,
        raw_rgb_median: None,
        spatial_std: None,
        model_type: None,
        residual_percentiles: None,
    })
}

fn top_luminance_samples(input: &ImageBuffer, percentile_value: f32) -> Vec<[f32; 3]> {
    let stride = film_base_sample_stride(input);
    let sampled: Vec<([f32; 3], f32)> = input
        .data()
        .chunks_exact(3)
        .enumerate()
        .filter_map(|(index, pixel)| {
            (index % stride == 0).then(|| {
                let sample = [pixel[0], pixel[1], pixel[2]];
                (sample, luma(pixel))
            })
        })
        .collect();
    let threshold = percentile(
        sampled.iter().map(|(_, luminance)| *luminance).collect(),
        percentile_value,
    );
    sampled
        .into_iter()
        .filter_map(|(sample, luminance)| (luminance >= threshold).then_some(sample))
        .collect()
}

fn film_base_sample_stride(input: &ImageBuffer) -> usize {
    (input.pixel_count() / MAX_FILM_BASE_SAMPLE_PIXELS).max(1)
}

fn film_base_sample_count(input: &ImageBuffer) -> usize {
    let stride = film_base_sample_stride(input);
    (input.pixel_count() + stride - 1) / stride
}

fn normalized_rgb(sample: [f32; 3]) -> [f32; 3] {
    let sum = (sample[0] + sample[1] + sample[2]).max(EPS);
    [sample[0] / sum, sample[1] / sum, sample[2] / sum]
}

fn cluster_color_ratios(samples: &[[f32; 3]], cluster_count: usize) -> Vec<usize> {
    let cluster_count = cluster_count.clamp(1, 3).min(samples.len().max(1));
    if cluster_count == 1 {
        return vec![0; samples.len()];
    }

    let mut ranked: Vec<(usize, f32)> = samples
        .iter()
        .enumerate()
        .map(|(index, sample)| (index, sample[0] - sample[2]))
        .collect();
    ranked.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

    let mut centers = Vec::with_capacity(cluster_count);
    for cluster in 0..cluster_count {
        let idx = ((ranked.len() - 1) * (cluster + 1)) / (cluster_count + 1);
        centers.push(samples[ranked[idx].0]);
    }

    let mut labels = vec![0usize; samples.len()];
    for _ in 0..8 {
        for (index, sample) in samples.iter().enumerate() {
            labels[index] = nearest_center(*sample, &centers);
        }

        let mut sums = vec![[0.0f32; 3]; cluster_count];
        let mut counts = vec![0usize; cluster_count];
        for (sample, label) in samples.iter().zip(labels.iter()) {
            for channel in 0..3 {
                sums[*label][channel] += sample[channel];
            }
            counts[*label] += 1;
        }

        for cluster in 0..cluster_count {
            if counts[cluster] == 0 {
                continue;
            }
            for channel in 0..3 {
                centers[cluster][channel] = sums[cluster][channel] / counts[cluster] as f32;
            }
        }
    }

    labels
}

fn nearest_center(sample: [f32; 3], centers: &[[f32; 3]]) -> usize {
    centers
        .iter()
        .enumerate()
        .min_by(|(_, left), (_, right)| {
            distance2(sample, **left).total_cmp(&distance2(sample, **right))
        })
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn best_film_base_cluster(
    candidates: &[[f32; 3]],
    normalized: &[[f32; 3]],
    labels: &[usize],
    cluster_count: usize,
) -> usize {
    (0..cluster_count)
        .min_by(|left, right| {
            film_base_cluster_score(candidates, normalized, labels, *left).total_cmp(
                &film_base_cluster_score(candidates, normalized, labels, *right),
            )
        })
        .unwrap_or(0)
}

fn film_base_cluster_score(
    candidates: &[[f32; 3]],
    normalized: &[[f32; 3]],
    labels: &[usize],
    cluster: usize,
) -> f32 {
    let samples: Vec<[f32; 3]> = candidates
        .iter()
        .zip(labels.iter())
        .filter_map(|(sample, label)| (*label == cluster).then_some(*sample))
        .collect();
    if samples.is_empty() {
        return f32::INFINITY;
    }

    let base = robust_median_samples(&samples).unwrap_or([0.0, 0.0, 0.0]);
    let ordering_penalty = if base[0] + 0.01 >= base[1] && base[1] + 0.01 >= base[2] {
        0.0
    } else {
        0.02
    };
    let mask_strength = 1.0 - base[2] / base[0].max(EPS);
    let weak_mask_penalty = if mask_strength >= 0.03 { 0.0 } else { 0.02 };

    cluster_variance(normalized, labels, cluster) + ordering_penalty + weak_mask_penalty
}

fn cluster_variance(samples: &[[f32; 3]], labels: &[usize], cluster: usize) -> f32 {
    let mut mean = [0.0f32; 3];
    let mut count = 0usize;
    for (sample, label) in samples.iter().zip(labels.iter()) {
        if *label != cluster {
            continue;
        }
        for channel in 0..3 {
            mean[channel] += sample[channel];
        }
        count += 1;
    }
    if count == 0 {
        return f32::INFINITY;
    }
    for value in &mut mean {
        *value /= count as f32;
    }

    let mut variance = 0.0;
    for (sample, label) in samples.iter().zip(labels.iter()) {
        if *label == cluster {
            variance += distance2(*sample, mean);
        }
    }
    variance / count as f32
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn mean_samples(samples: &[[f32; 3]]) -> [f32; 3] {
    let mut sums = [0.0f32; 3];
    for sample in samples {
        for channel in 0..3 {
            sums[channel] += sanitize01(sample[channel]);
        }
    }
    [
        sums[0] / samples.len().max(1) as f32,
        sums[1] / samples.len().max(1) as f32,
        sums[2] / samples.len().max(1) as f32,
    ]
}

fn base_is_abnormal(base: [f32; 3]) -> bool {
    base.iter().any(|value| !value.is_finite() || *value < 0.02)
        || (base[0] + base[1] + base[2]) / 3.0 < 0.08
}

fn relative_density(input: &ImageBuffer, base_rgb: [f32; 3]) -> (ImageBuffer, [f32; 3]) {
    let base = sanitize_base(base_rgb);
    let base_density = [-base[0].log10(), -base[1].log10(), -base[2].log10()];
    let mut output = ImageBuffer::new(input.width(), input.height());

    input
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                let transmission =
                    (sanitize01(source[channel]) / base[channel].max(EPS)).clamp(EPS, 1.0);
                target[channel] = -transmission.log10();
            }
        });

    (output, base_density)
}

fn sampled_relative_density(
    input: &ImageBuffer,
    base_rgb: [f32; 3],
    max_samples: usize,
) -> (ImageBuffer, usize, usize) {
    let base = sanitize_base(base_rgb);
    let pixel_count = input.pixel_count();
    let sample_limit = max_samples.max(1);
    let stride = pixel_count.div_ceil(sample_limit).max(1);
    let sample_count = pixel_count.div_ceil(stride);
    let mut output = ImageBuffer::new(sample_count as u32, 1);
    output.color_space = input.color_space;
    output.metadata = input.metadata.clone();

    for (sample_index, pixel_index) in (0..pixel_count).step_by(stride).enumerate() {
        let source = &input.data()[pixel_index * 3..pixel_index * 3 + 3];
        let target = &mut output.data_mut()[sample_index * 3..sample_index * 3 + 3];
        for channel in 0..3 {
            let transmission =
                (sanitize01(source[channel]) / base[channel].max(EPS)).clamp(EPS, 1.0);
            target[channel] = -transmission.log10();
        }
    }

    (output, sample_count, stride)
}

#[derive(Debug, Clone, Copy)]
struct RangeSummary {
    black_points: [f32; 3],
    white_points: [f32; 3],
    clip_low_rates: [f32; 3],
    clip_high_rates: [f32; 3],
}

fn normalize_density_ranges(
    image: &mut ImageBuffer,
    config: &NeutralNegativeConfig,
) -> RangeSummary {
    let black_points = channel_percentiles(image, config.black_percentile);
    let white_points = channel_percentiles(image, config.white_percentile);
    let pixel_count = image.pixel_count().max(1);
    let shoulder = config.soft_shoulder_strength.clamp(0.0, 1.0);

    let (low_counts, high_counts) = image
        .data_mut()
        .par_chunks_exact_mut(3)
        .map(|pixel| {
            let mut low = [0usize; 3];
            let mut high = [0usize; 3];
            for channel in 0..3 {
                let width = (white_points[channel] - black_points[channel]).max(1.0e-4);
                let scaled = (pixel[channel] - black_points[channel]) / width;
                if scaled < 0.0 {
                    low[channel] += 1;
                }
                if scaled > 1.0 {
                    high[channel] += 1;
                }
                pixel[channel] = soft_limit(scaled, shoulder).clamp(0.0, 1.0);
            }
            (low, high)
        })
        .reduce(
            || ([0usize; 3], [0usize; 3]),
            |mut left, right| {
                for channel in 0..3 {
                    left.0[channel] += right.0[channel];
                    left.1[channel] += right.1[channel];
                }
                left
            },
        );

    RangeSummary {
        black_points,
        white_points,
        clip_low_rates: [
            low_counts[0] as f32 / pixel_count as f32,
            low_counts[1] as f32 / pixel_count as f32,
            low_counts[2] as f32 / pixel_count as f32,
        ],
        clip_high_rates: [
            high_counts[0] as f32 / pixel_count as f32,
            high_counts[1] as f32 / pixel_count as f32,
            high_counts[2] as f32 / pixel_count as f32,
        ],
    }
}

#[derive(Debug, Clone)]
struct NeutralSummary {
    candidate_count: usize,
    gains: [f32; 3],
    warnings: Vec<String>,
}

fn neutralize_midtones(image: &mut ImageBuffer, strength: f32) -> NeutralSummary {
    let strength = strength.clamp(0.0, 1.0);
    let chroma_values: Vec<f32> = image
        .data()
        .par_chunks_exact(3)
        .filter_map(|pixel| {
            let lum = luma(pixel);
            if lum > 0.25 && lum < 0.78 {
                Some(chroma(pixel))
            } else {
                None
            }
        })
        .collect();
    let chroma_limit = if chroma_values.is_empty() {
        0.05
    } else {
        percentile(chroma_values, 35.0).max(0.025)
    };
    let candidates: Vec<[f32; 3]> = image
        .data()
        .par_chunks_exact(3)
        .filter_map(|pixel| {
            let lum = luma(pixel);
            if lum > 0.25 && lum < 0.78 && chroma(pixel) <= chroma_limit {
                Some([pixel[0], pixel[1], pixel[2]])
            } else {
                None
            }
        })
        .collect();

    let mut warnings = Vec::new();
    let effective_strength = if candidates.len() < 32 {
        warnings
            .push("Few neutral midtone candidates; midtone correction was weakened.".to_string());
        strength * 0.25
    } else {
        strength
    };

    if candidates.is_empty() || effective_strength <= 0.0 {
        return NeutralSummary {
            candidate_count: candidates.len(),
            gains: [1.0, 1.0, 1.0],
            warnings,
        };
    }

    let median = robust_median_samples(&candidates).unwrap_or([1.0, 1.0, 1.0]);
    let target = (median[0] + median[1] + median[2]) / 3.0;
    let mut gains = [
        target / median[0].max(1.0e-4),
        target / median[1].max(1.0e-4),
        target / median[2].max(1.0e-4),
    ];
    let mean_gain = ((gains[0] + gains[1] + gains[2]) / 3.0).max(1.0e-4);
    for gain in &mut gains {
        *gain /= mean_gain;
        *gain = 1.0 + (*gain - 1.0) * effective_strength;
    }

    image.data_mut().par_chunks_exact_mut(3).for_each(|pixel| {
        pixel[0] = (pixel[0] * gains[0]).clamp(0.0, 1.0);
        pixel[1] = (pixel[1] * gains[1]).clamp(0.0, 1.0);
        pixel[2] = (pixel[2] * gains[2]).clamp(0.0, 1.0);
    });

    NeutralSummary {
        candidate_count: candidates.len(),
        gains,
        warnings,
    }
}

fn apply_neutral_tone(image: &mut ImageBuffer, soft_shoulder_strength: f32) {
    let shoulder = soft_shoulder_strength.clamp(0.0, 1.0);
    image.data_mut().par_chunks_exact_mut(3).for_each(|pixel| {
        for value in pixel.iter_mut() {
            let x = value.clamp(0.0, 1.0);
            let smooth = x * x * (3.0 - 2.0 * x);
            let mut y = x * 0.72 + smooth * 0.28;
            if shoulder > 0.0 && y > 0.78 {
                let knee = 0.78;
                let compressed = knee + (1.0 - knee) * (1.0 - (-(y - knee) / (1.0 - knee)).exp());
                y = y * (1.0 - shoulder) + compressed * shoulder;
            }
            *value = y.clamp(0.0, 1.0);
        }
        neutralize_highlight_white_pixel(pixel);
    });
}

fn neutralize_highlight_white_pixel(pixel: &mut [f32]) {
    let lum = luma(pixel).clamp(0.0, 1.0);
    if lum <= 0.78 {
        return;
    }
    let max_channel = pixel[0].max(pixel[1]).max(pixel[2]);
    let min_channel = pixel[0].min(pixel[1]).min(pixel[2]);
    let chroma = (max_channel - min_channel).max(0.0);
    if chroma >= 0.42 {
        return;
    }
    let highlight_weight = smoothstep(0.78, 0.96, lum);
    let white_likeness = 1.0 - smoothstep(0.16, 0.42, chroma);
    let amount = (highlight_weight * white_likeness * 0.9).clamp(0.0, 0.9);
    if amount <= 0.0 {
        return;
    }
    for channel in pixel {
        *channel = (*channel * (1.0 - amount) + lum * amount).clamp(0.0, 1.0);
    }
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if edge1 <= edge0 {
        return if value >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn robust_median_for_region(
    input: &ImageBuffer,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> Result<[f32; 3]> {
    let mut samples = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let pixel = input.pixel(x, y);
            samples.push([pixel[0], pixel[1], pixel[2]]);
        }
    }
    robust_median_samples(&samples)
}

#[derive(Debug, Clone, Copy)]
struct PixelRect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl PixelRect {
    fn from_normalized(input: &ImageBuffer, rect: [f32; 4], label: &str) -> Result<Self> {
        let width = input.width();
        let height = input.height();
        let left = rect[0].clamp(0.0, 1.0);
        let top = rect[1].clamp(0.0, 1.0);
        let right = (rect[0] + rect[2]).clamp(left, 1.0);
        let bottom = (rect[1] + rect[3]).clamp(top, 1.0);
        let x0 = ((left * width as f32).floor() as u32).min(width.saturating_sub(1));
        let y0 = ((top * height as f32).floor() as u32).min(height.saturating_sub(1));
        let x1 = ((right * width as f32).ceil() as u32).clamp(x0.saturating_add(1), width);
        let y1 = ((bottom * height as f32).ceil() as u32).clamp(y0.saturating_add(1), height);
        let out = Self { x0, y0, x1, y1 };
        if out.pixel_count() < MIN_REGION_PIXELS {
            return Err(SilverTurnError::FilmBaseEstimation {
                reason: format!(
                    "{label} is too small for region-based inversion / 指定領域が小さすぎます"
                ),
            });
        }
        Ok(out)
    }

    fn pixel_count(self) -> usize {
        (self.x1 - self.x0) as usize * (self.y1 - self.y0) as usize
    }
}

fn overlap_percent(a: PixelRect, b: PixelRect) -> f32 {
    let x0 = a.x0.max(b.x0);
    let y0 = a.y0.max(b.y0);
    let x1 = a.x1.min(b.x1);
    let y1 = a.y1.min(b.y1);
    if x1 <= x0 || y1 <= y0 {
        return 0.0;
    }
    let overlap = (x1 - x0) as usize * (y1 - y0) as usize;
    let denom = a.pixel_count().min(b.pixel_count()).max(1);
    overlap as f32 * 100.0 / denom as f32
}

fn median_rgb_for_rect(input: &ImageBuffer, rect: PixelRect) -> Result<[f32; 3]> {
    let mut channels = [
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
    ];
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = input.pixel(x, y);
            for channel in 0..3 {
                if pixel[channel].is_finite() {
                    channels[channel].push(pixel[channel]);
                }
            }
        }
    }
    if channels
        .iter()
        .any(|samples| samples.len() < MIN_REGION_PIXELS)
    {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "region does not contain enough finite RGB pixels".into(),
        });
    }
    Ok([
        percentile(std::mem::take(&mut channels[0]), 50.0),
        percentile(std::mem::take(&mut channels[1]), 50.0),
        percentile(std::mem::take(&mut channels[2]), 50.0),
    ])
}

fn estimate_density_film_base(
    input: &ImageBuffer,
    rect: PixelRect,
    black_rgb: [f32; 3],
    options: &RegionDensitySettings,
) -> Result<BaseEstimate> {
    let mut valid = Vec::with_capacity(rect.pixel_count());
    let mut relaxed = Vec::with_capacity(rect.pixel_count());
    let mut saturated = 0usize;
    let mut saturated_channels = [0usize; 3];
    let mut total = 0usize;

    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            total += 1;
            let pixel = input.pixel(x, y);
            if !pixel.iter().all(|value| value.is_finite()) {
                continue;
            }
            let corrected = [
                pixel[0] - black_rgb[0],
                pixel[1] - black_rgb[1],
                pixel[2] - black_rgb[2],
            ];
            if corrected.iter().any(|value| *value <= REGION_EPS) {
                continue;
            }
            let raw = [pixel[0], pixel[1], pixel[2]];
            let sample = (corrected, raw, luma(&corrected));
            for channel in 0..3 {
                if pixel[channel] >= options.saturation_threshold {
                    saturated_channels[channel] += 1;
                }
            }
            relaxed.push(sample);
            let is_saturated = pixel
                .iter()
                .any(|value| *value >= options.saturation_threshold);
            if is_saturated {
                saturated += 1;
            } else {
                valid.push(sample);
            }
        }
    }

    if total < MIN_REGION_PIXELS {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "指定領域が小さすぎます".into(),
        });
    }
    let saturation_percent = saturated as f32 * 100.0 / total.max(1) as f32;
    let mut warnings = Vec::new();
    if saturation_percent > 35.0 {
        warnings.push("未露光領域が飽和している可能性があります".to_string());
    }

    let source = if valid.len() >= MIN_REGION_PIXELS {
        &valid
    } else {
        warnings.push(
            "Unexposed sample had too few unsaturated pixels; relaxed saturation filtering was used."
                .to_string(),
        );
        &relaxed
    };
    if source.len() < MIN_REGION_PIXELS {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "未露光フィルムベースを安定して推定できません".into(),
        });
    }

    let valid_luma: Vec<f32> = source.iter().map(|(_, _, luminance)| *luminance).collect();
    let low = percentile(valid_luma.clone(), options.base_luma_low_percentile);
    let high = percentile(valid_luma, options.base_luma_high_percentile);
    let mut candidates: Vec<[f32; 3]> = source
        .iter()
        .filter_map(|(pixel, _, luminance)| {
            (*luminance >= low && *luminance <= high).then_some(*pixel)
        })
        .collect();
    let mut raw_candidates: Vec<[f32; 3]> = source
        .iter()
        .filter_map(|(_, raw, luminance)| (*luminance >= low && *luminance <= high).then_some(*raw))
        .collect();
    if candidates.len() < MIN_REGION_PIXELS {
        candidates = source.iter().map(|(pixel, _, _)| *pixel).collect();
        raw_candidates = source.iter().map(|(_, raw, _)| *raw).collect();
    }
    let rgb = robust_median_samples(&candidates)?;
    let raw_rgb = robust_median_samples(&raw_candidates).ok();
    let spatial_std = sample_std_rgb(&candidates, rgb);
    let base_luma = luma(&rgb);
    let residuals: Vec<f32> = candidates
        .iter()
        .map(|sample| (luma(sample) - base_luma).abs())
        .collect();
    let residual_percentiles = percentiles4(residuals);
    if rgb.iter().any(|value| *value <= REGION_EPS) {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "未露光フィルムベースを安定して推定できません".into(),
        });
    }
    warnings.push(format!(
        "Density inversion uses sampled film base RGB ({:.3},{:.3},{:.3}) as T=1.",
        rgb[0], rgb[1], rgb[2]
    ));

    Ok(BaseEstimate {
        rgb: sanitize_base(rgb),
        method: FilmBaseEstimateMethod::Roi,
        confidence: (source.len() as f32 / total.max(1) as f32).clamp(0.0, 1.0),
        warnings,
        saturation_percent: Some(saturation_percent),
        saturation_percent_per_channel: Some([
            saturated_channels[0] as f32 * 100.0 / total.max(1) as f32,
            saturated_channels[1] as f32 * 100.0 / total.max(1) as f32,
            saturated_channels[2] as f32 * 100.0 / total.max(1) as f32,
        ]),
        valid_pixel_count: Some(source.len()),
        raw_rgb_median: raw_rgb,
        spatial_std: Some(spatial_std),
        model_type: Some("constant_median_roi".to_string()),
        residual_percentiles: Some(residual_percentiles),
    })
}

#[derive(Debug, Clone, Copy)]
struct SignalStats {
    negative_percent: f32,
    negative_or_zero_percent: f32,
    percentiles: [f32; 4],
}

fn negative_signal_stats(
    input: &ImageBuffer,
    image_rect: PixelRect,
    unexposed_rect: Option<PixelRect>,
    black_rgb: [f32; 3],
) -> SignalStats {
    let mut negative = 0usize;
    let mut negative_or_zero = 0usize;
    let mut total = 0usize;
    let mut signal_values = Vec::with_capacity(
        image_rect
            .pixel_count()
            .saturating_add(unexposed_rect.map(|rect| rect.pixel_count()).unwrap_or(0))
            * 3,
    );
    for rect in [Some(image_rect), unexposed_rect].into_iter().flatten() {
        for y in rect.y0..rect.y1 {
            for x in rect.x0..rect.x1 {
                let pixel = input.pixel(x, y);
                total += 1;
                if (0..3).any(|channel| pixel[channel] - black_rgb[channel] < 0.0) {
                    negative += 1;
                }
                for channel in 0..3 {
                    let signal = pixel[channel] - black_rgb[channel];
                    if signal <= REGION_EPS {
                        negative_or_zero += 1;
                    }
                    if signal.is_finite() {
                        signal_values.push(signal);
                    }
                }
            }
        }
    }
    SignalStats {
        negative_percent: negative as f32 * 100.0 / total.max(1) as f32,
        negative_or_zero_percent: negative_or_zero as f32 * 100.0 / (total.max(1) * 3) as f32,
        percentiles: percentiles4(signal_values),
    }
}

fn compute_transmittance(
    input: &ImageBuffer,
    black_rgb: [f32; 3],
    base_rgb: [f32; 3],
) -> ImageBuffer {
    let mut output = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let signal = source[channel] - black_rgb[channel];
            let base = base_rgb[channel];
            target[channel] = if signal.is_finite()
                && signal > REGION_EPS
                && base.is_finite()
                && base > REGION_EPS
            {
                signal / base
            } else {
                f32::NAN
            };
        }
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

fn compute_signal_image(input: &ImageBuffer, black_rgb: [f32; 3]) -> ImageBuffer {
    let mut output = ImageBuffer::new(input.width(), input.height());
    input
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                target[channel] = source[channel] - black_rgb[channel];
            }
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

fn compute_density_log10(transmittance: &ImageBuffer) -> ImageBuffer {
    let mut output = ImageBuffer::new(transmittance.width(), transmittance.height());
    for (source, target) in transmittance
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let t = source[channel];
            target[channel] = if t.is_finite() && t > 0.0 {
                -t.ln() * INV_LN_10
            } else {
                f32::NAN
            };
        }
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = transmittance.metadata.clone();
    output
}

#[cfg(test)]
fn clamp_image_01_in_place(image: &mut ImageBuffer) {
    for value in image.data_mut() {
        *value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    image.color_space = ColorSpace::LinearRgb;
}

fn srgb_encoded_clone(linear: &ImageBuffer) -> ImageBuffer {
    let mut output = linear.clone();
    for value in output.data_mut() {
        *value = linear_to_srgb(value.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    }
    output.color_space = ColorSpace::Srgb;
    output
}

fn map_region_inversion(
    input: &ImageBuffer,
    transmittance: &ImageBuffer,
    density: &ImageBuffer,
    range: &DensityRange,
    image_rect: PixelRect,
    black_rgb: [f32; 3],
    base_after_black: [f32; 3],
    options: &RegionDensitySettings,
) -> Result<ImageBuffer> {
    match options.inversion_mode {
        RegionInversionMode::Density => map_density_positive(density, range, options),
        RegionInversionMode::Monochrome => map_monochrome_density_positive(density, range, options),
        RegionInversionMode::RawNormalized => map_raw_normalized(input),
        RegionInversionMode::Transmittance => map_transmittance_preview(transmittance),
        RegionInversionMode::DensityPreview => map_density_preview(density, range),
        RegionInversionMode::ClipWarning => {
            map_clip_warning_preview(transmittance, density, range, image_rect, options)
        }
        RegionInversionMode::LegacyFilmBase => {
            map_legacy_film_base_inversion(input, image_rect, black_rgb, base_after_black, options)
        }
        RegionInversionMode::Simple => map_simple_inversion(input),
    }
}

fn map_density_positive(
    density: &ImageBuffer,
    range: &DensityRange,
    options: &RegionDensitySettings,
) -> Result<ImageBuffer> {
    let contrast = options.output_contrast.clamp(0.25, 4.0);
    let exposure = options.output_exposure_offset;
    let mut output = ImageBuffer::new(density.width(), density.height());
    density
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                let black = range.black_points[channel];
                let white = range.white_points[channel];
                let value = source[channel];
                let positive = if value.is_finite() {
                    (value - black) / (white - black).max(REGION_EPS)
                } else {
                    0.0
                };
                target[channel] = 0.5 + (positive - 0.5) * contrast + exposure;
            }
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = density.metadata.clone();
    Ok(output)
}

fn map_monochrome_density_positive(
    density: &ImageBuffer,
    range: &DensityRange,
    options: &RegionDensitySettings,
) -> Result<ImageBuffer> {
    let contrast = options.output_contrast.clamp(0.25, 4.0);
    let exposure = options.output_exposure_offset;
    let mut output = ImageBuffer::new(density.width(), density.height());
    density
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            let value = luma(source);
            let positive = if value.is_finite() {
                (value - range.black_luma) / range.range_luma.max(REGION_EPS)
            } else {
                0.0
            };
            let mapped = 0.5 + (positive - 0.5) * contrast + exposure;
            target.copy_from_slice(&[mapped, mapped, mapped]);
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = density.metadata.clone();
    Ok(output)
}

fn map_raw_normalized(input: &ImageBuffer) -> Result<ImageBuffer> {
    let mut output = ImageBuffer::new(input.width(), input.height());
    input
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                target[channel] = if source[channel].is_finite() {
                    source[channel]
                } else {
                    0.0
                };
            }
        });
    output.color_space = input.color_space;
    output.metadata = input.metadata.clone();
    Ok(output)
}

fn map_transmittance_preview(transmittance: &ImageBuffer) -> Result<ImageBuffer> {
    let mut output = ImageBuffer::new(transmittance.width(), transmittance.height());
    transmittance
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                target[channel] = if source[channel].is_finite() {
                    source[channel]
                } else {
                    0.0
                };
            }
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = transmittance.metadata.clone();
    Ok(output)
}

fn map_density_preview(density: &ImageBuffer, range: &DensityRange) -> Result<ImageBuffer> {
    let mut output = ImageBuffer::new(density.width(), density.height());
    density
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                let value = source[channel];
                target[channel] = if value.is_finite() {
                    (value - range.black_points[channel])
                        / (range.white_points[channel] - range.black_points[channel])
                            .max(REGION_EPS)
                } else {
                    0.0
                };
            }
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = density.metadata.clone();
    Ok(output)
}

fn map_clip_warning_preview(
    transmittance: &ImageBuffer,
    density: &ImageBuffer,
    range: &DensityRange,
    image_rect: PixelRect,
    options: &RegionDensitySettings,
) -> Result<ImageBuffer> {
    let positive = map_density_positive(density, range, options)?;
    let mut output = ImageBuffer::new(density.width(), density.height());
    transmittance
        .data()
        .par_chunks_exact(3)
        .zip(positive.data().par_chunks_exact(3))
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|((t, p), target)| {
            let invalid_t = t.iter().any(|value| !value.is_finite() || *value <= 0.0);
            let t_above_base = t.iter().any(|value| value.is_finite() && *value > 1.0);
            let white_clip = p.iter().any(|value| *value > 1.0);
            let black_clip = p.iter().any(|value| *value < 0.0);
            let color = match (invalid_t, t_above_base, white_clip, black_clip) {
                (true, _, _, _) => [1.0, 0.0, 1.0],
                (_, true, _, _) => [1.0, 1.0, 0.0],
                (_, _, true, _) => [1.0, 0.0, 0.0],
                (_, _, _, true) => [0.0, 0.0, 1.0],
                _ => [0.0, 0.0, 0.0],
            };
            target.copy_from_slice(&color);
        });

    let width = output.width() as usize;
    let data = output.data_mut();
    for y in image_rect.y0..image_rect.y1 {
        for x in image_rect.x0..image_rect.x1 {
            let idx = (y as usize * width + x as usize) * 3;
            if data[idx] == 0.0 && data[idx + 1] == 0.0 && data[idx + 2] == 0.0 {
                data[idx] = 0.08;
                data[idx + 1] = 0.08;
                data[idx + 2] = 0.08;
            }
        }
    }

    output.color_space = ColorSpace::LinearRgb;
    output.metadata = density.metadata.clone();
    Ok(output)
}

fn map_legacy_film_base_inversion(
    input: &ImageBuffer,
    image_rect: PixelRect,
    black_rgb: [f32; 3],
    base_after_black: [f32; 3],
    options: &RegionDensitySettings,
) -> Result<ImageBuffer> {
    let mut normalized = ImageBuffer::new(input.width(), input.height());
    input
        .data()
        .par_chunks_exact(3)
        .zip(normalized.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                let signal = source[channel] - black_rgb[channel];
                let base = base_after_black[channel].max(REGION_EPS);
                let value = if signal.is_finite() {
                    signal / base
                } else {
                    0.0
                };
                target[channel] = invert_simple_sample(value);
            }
        });

    if options.mean_balance_enabled {
        let mean = mean_luma_for_image(&normalized, image_rect)?;
        let offset = 0.5 - mean;
        for value in normalized.data_mut() {
            if value.is_finite() {
                *value += offset;
            }
        }
    }

    let k = options.stretch_k;
    if k.is_finite() && (k - 1.0).abs() > f32::EPSILON {
        if k > 0.0 {
            for value in normalized.data_mut() {
                if value.is_finite() {
                    let delta = *value - 0.5;
                    let factor = if delta >= 0.0 { k } else { 1.0 / k };
                    *value = 0.5 + delta * factor;
                }
            }
        }
    }

    normalized.color_space = ColorSpace::LinearRgb;
    normalized.metadata = input.metadata.clone();
    Ok(normalized)
}

fn map_simple_inversion(input: &ImageBuffer) -> Result<ImageBuffer> {
    let mut output = ImageBuffer::new(input.width(), input.height());
    input
        .data()
        .par_chunks_exact(3)
        .zip(output.data_mut().par_chunks_exact_mut(3))
        .for_each(|(source, target)| {
            for channel in 0..3 {
                target[channel] = invert_simple_sample(source[channel]);
            }
        });
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    Ok(output)
}

fn apply_density_channel_gains(image: &mut ImageBuffer, options: &RegionDensitySettings) {
    let gains = [
        options.red_density_gain.clamp(0.25, 4.0),
        options.green_density_gain.clamp(0.25, 4.0),
        options.blue_density_gain.clamp(0.25, 4.0),
    ];
    for pixel in image.data_mut().chunks_exact_mut(3) {
        for channel in 0..3 {
            pixel[channel] *= gains[channel];
        }
    }
}

fn apply_chroma_density_gain(image: &mut ImageBuffer, chroma_gain: f32) {
    let gain = chroma_gain.clamp(0.5, 2.0);
    if (gain - 1.0).abs() < f32::EPSILON {
        return;
    }
    for pixel in image.data_mut().chunks_exact_mut(3) {
        let density_luma = 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
        for channel in 0..3 {
            pixel[channel] = density_luma + gain * (pixel[channel] - density_luma);
        }
    }
}

#[derive(Debug, Clone)]
struct DensityRange {
    black_points: [f32; 3],
    white_points: [f32; 3],
    black_luma: f32,
    white_luma: f32,
    range_luma: f32,
    warnings: Vec<String>,
}

fn compute_density_range_from_image_region(
    density: &ImageBuffer,
    rect: PixelRect,
    options: &RegionDensitySettings,
) -> Result<DensityRange> {
    let mut channels = [
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
    ];
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = density.pixel(x, y);
            if !pixel.iter().copied().all(valid_density_level_sample) {
                continue;
            }
            for channel in 0..3 {
                channels[channel].push(pixel[channel]);
            }
        }
    }
    let mut black = [0.0; 3];
    let mut white = [0.0; 3];
    let mut warnings = Vec::new();
    if !options.use_per_channel_density_range {
        warnings.push(
            "Common-luma density mapping is comparison-only; production density output uses per-channel density levels."
                .to_string(),
        );
    }
    for channel in 0..3 {
        if channels[channel].len() < MIN_REGION_PIXELS {
            return Err(SilverTurnError::FilmBaseEstimation {
                reason: "region does not contain enough finite density pixels".into(),
            });
        }
        black[channel] = percentile(channels[channel].clone(), options.density_black_percentile);
        white[channel] = percentile(channels[channel].clone(), options.density_white_percentile);
        if white[channel] <= black[channel]
            && matches!(options.inversion_mode, RegionInversionMode::Density)
        {
            return Err(SilverTurnError::FilmBaseEstimation {
                reason: "black_point >= white_point".into(),
            });
        }
        if white[channel] - black[channel] < options.min_density_range {
            white[channel] = black[channel] + options.min_density_range;
            warnings.push("濃度レンジが狭すぎるため、最小レンジを適用しました".to_string());
        }
    }
    Ok(DensityRange {
        black_points: black,
        white_points: white,
        black_luma: luma(&black),
        white_luma: luma(&white),
        range_luma: (luma(&white) - luma(&black)).max(options.min_density_range),
        warnings,
    })
}

fn apply_neutral_balance_for_region(image: &mut ImageBuffer, rect: PixelRect) -> [f32; 3] {
    let rgb = robust_mean_rgb_for_rect(image, rect, 5.0).unwrap_or([1.0, 1.0, 1.0]);
    let target = luma(&rgb).max(REGION_EPS);
    let gains = [
        (target / rgb[0].max(REGION_EPS)).clamp(0.25, 4.0),
        (target / rgb[1].max(REGION_EPS)).clamp(0.25, 4.0),
        (target / rgb[2].max(REGION_EPS)).clamp(0.25, 4.0),
    ];
    for pixel in image.data_mut().chunks_exact_mut(3) {
        for channel in 0..3 {
            pixel[channel] *= gains[channel];
        }
    }
    gains
}

fn robust_mean_rgb_for_rect(
    image: &ImageBuffer,
    rect: PixelRect,
    trim_percent: f32,
) -> Result<[f32; 3]> {
    let mut channels = [
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
        Vec::with_capacity(rect.pixel_count()),
    ];
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = image.pixel(x, y);
            for channel in 0..3 {
                channels[channel].push(pixel[channel]);
            }
        }
    }
    Ok([
        trimmed_mean_values(channels[0].clone(), trim_percent)?,
        trimmed_mean_values(channels[1].clone(), trim_percent)?,
        trimmed_mean_values(channels[2].clone(), trim_percent)?,
    ])
}

fn channel_value_percentiles(image: &ImageBuffer) -> [f32; 4] {
    let values: Vec<f32> = image
        .data()
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .collect();
    percentiles4(values)
}

fn channel_value_percentiles_per_channel(image: &ImageBuffer) -> [[f32; 4]; 3] {
    let mut channels = [
        Vec::with_capacity(image.pixel_count()),
        Vec::with_capacity(image.pixel_count()),
        Vec::with_capacity(image.pixel_count()),
    ];
    for pixel in image.data().chunks_exact(3) {
        for channel in 0..3 {
            if pixel[channel].is_finite() {
                channels[channel].push(pixel[channel]);
            }
        }
    }
    [
        percentiles4(std::mem::take(&mut channels[0])),
        percentiles4(std::mem::take(&mut channels[1])),
        percentiles4(std::mem::take(&mut channels[2])),
    ]
}

fn density_ln_percentiles_per_channel(density_log10: &ImageBuffer) -> [[f32; 4]; 3] {
    let ln10 = 10.0_f32.ln();
    let mut channels = [
        Vec::with_capacity(density_log10.pixel_count()),
        Vec::with_capacity(density_log10.pixel_count()),
        Vec::with_capacity(density_log10.pixel_count()),
    ];
    for pixel in density_log10.data().chunks_exact(3) {
        for channel in 0..3 {
            let value = pixel[channel] * ln10;
            if value.is_finite() {
                channels[channel].push(value);
            }
        }
    }
    [
        percentiles4(std::mem::take(&mut channels[0])),
        percentiles4(std::mem::take(&mut channels[1])),
        percentiles4(std::mem::take(&mut channels[2])),
    ]
}

fn density_luma_p5_p50_p95(density_log10: &ImageBuffer) -> [f32; 3] {
    let values: Vec<f32> = density_log10
        .data()
        .chunks_exact(3)
        .map(luma)
        .filter(|value| value.is_finite())
        .collect();
    [
        percentile(values.clone(), 5.0),
        percentile(values.clone(), 50.0),
        percentile(values, 95.0),
    ]
}

fn channel_sample_rate(image: &ImageBuffer, predicate: impl Fn(f32) -> bool) -> f32 {
    let mut matched = 0usize;
    let mut total = 0usize;
    for value in image
        .data()
        .iter()
        .copied()
        .filter(|value| value.is_finite())
    {
        total += 1;
        if predicate(value) {
            matched += 1;
        }
    }
    matched as f32 * 100.0 / total.max(1) as f32
}

fn percentiles4(values: Vec<f32>) -> [f32; 4] {
    [
        percentile(values.clone(), 0.0),
        percentile(values.clone(), 1.0),
        percentile(values.clone(), 99.0),
        percentile(values, 100.0),
    ]
}

fn sample_std_rgb(samples: &[[f32; 3]], center: [f32; 3]) -> [f32; 3] {
    if samples.is_empty() {
        return [0.0; 3];
    }
    let mut sum = [0.0f32; 3];
    for sample in samples {
        for channel in 0..3 {
            let delta = sample[channel] - center[channel];
            sum[channel] += delta * delta;
        }
    }
    [
        (sum[0] / samples.len() as f32).sqrt(),
        (sum[1] / samples.len() as f32).sqrt(),
        (sum[2] / samples.len() as f32).sqrt(),
    ]
}

fn valid_pixel_count_for_rect(input: &ImageBuffer, rect: PixelRect) -> usize {
    let mut count = 0usize;
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            if input.pixel(x, y).iter().all(|value| value.is_finite()) {
                count += 1;
            }
        }
    }
    count
}

fn clip_counts_by_channel(input: &ImageBuffer) -> ([usize; 3], [usize; 3]) {
    let mut low = [0usize; 3];
    let mut high = [0usize; 3];
    for pixel in input.data().chunks_exact(3) {
        for channel in 0..3 {
            if pixel[channel] < 0.0 {
                low[channel] += 1;
            }
            if pixel[channel] > 1.0 {
                high[channel] += 1;
            }
        }
    }
    (low, high)
}

fn clip_rates_by_channel_for_rect(input: &ImageBuffer, rect: PixelRect) -> ([f32; 3], [f32; 3]) {
    let mut low = [0usize; 3];
    let mut high = [0usize; 3];
    let total = rect.pixel_count().max(1) as f32;
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = input.pixel(x, y);
            for channel in 0..3 {
                if pixel[channel] < 0.0 {
                    low[channel] += 1;
                }
                if pixel[channel] > 1.0 {
                    high[channel] += 1;
                }
            }
        }
    }
    (
        [
            low[0] as f32 * 100.0 / total,
            low[1] as f32 * 100.0 / total,
            low[2] as f32 * 100.0 / total,
        ],
        [
            high[0] as f32 * 100.0 / total,
            high[1] as f32 * 100.0 / total,
            high[2] as f32 * 100.0 / total,
        ],
    )
}

fn trimmed_mean_values(values: Vec<f32>, trim_percent: f32) -> Result<f32> {
    let low = percentile(values.clone(), trim_percent);
    let high = percentile(values.clone(), 100.0 - trim_percent);
    let trimmed: Vec<f32> = values
        .into_iter()
        .filter(|value| *value >= low && *value <= high)
        .collect();
    if trimmed.is_empty() {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "image region does not contain enough luma samples".into(),
        });
    }
    Ok(trimmed.iter().sum::<f32>() / trimmed.len() as f32)
}

fn mean_luma_for_image(input: &ImageBuffer, rect: PixelRect) -> Result<f32> {
    let values = luma_values_for_rect(input, rect)?;
    Ok(values.iter().sum::<f32>() / values.len().max(1) as f32)
}

#[derive(Debug, Clone, Copy)]
struct ClipStats {
    white_clip_percent: f32,
    black_clip_percent: f32,
}

fn compute_clip_stats(input: &ImageBuffer, rect: PixelRect) -> ClipStats {
    let mut white = 0usize;
    let mut black = 0usize;
    let mut total = 0usize;
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = input.pixel(x, y);
            total += 1;
            if pixel.iter().any(|value| *value > 1.0) {
                white += 1;
            }
            if pixel.iter().any(|value| *value < 0.0) {
                black += 1;
            }
        }
    }
    let total = total.max(1) as f32;
    ClipStats {
        white_clip_percent: white as f32 * 100.0 / total,
        black_clip_percent: black as f32 * 100.0 / total,
    }
}

fn luma_values_for_rect(input: &ImageBuffer, rect: PixelRect) -> Result<Vec<f32>> {
    let mut values = Vec::with_capacity(rect.pixel_count());
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let pixel = input.pixel(x, y);
            if !pixel.iter().copied().all(valid_density_level_sample) {
                continue;
            }
            let value = luma(pixel);
            if value.is_finite() {
                values.push(value);
            }
        }
    }
    if values.len() < MIN_REGION_PIXELS {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "region does not contain enough pixels".into(),
        });
    }
    Ok(values)
}

fn valid_density_level_sample(value: f32) -> bool {
    value.is_finite() && value < MAX_DENSITY_FOR_LEVEL_ESTIMATION
}

fn robust_median_samples(samples: &[[f32; 3]]) -> Result<[f32; 3]> {
    if samples.is_empty() {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "no samples available for robust RGB median".into(),
        });
    }

    let mut out = [0.0f32; 3];
    for channel in 0..3 {
        let mut values: Vec<f32> = samples
            .iter()
            .map(|sample| sanitize01(sample[channel]))
            .collect();
        let lo = percentile(values.clone(), 5.0);
        let hi = percentile(values.clone(), 95.0);
        for value in &mut values {
            *value = value.clamp(lo, hi);
        }
        out[channel] = percentile(values, 50.0);
    }
    Ok(sanitize_base(out))
}

fn channel_percentiles(image: &ImageBuffer, percentile_value: f32) -> [f32; 3] {
    let mut channels = [
        Vec::with_capacity(image.pixel_count()),
        Vec::with_capacity(image.pixel_count()),
        Vec::with_capacity(image.pixel_count()),
    ];
    for pixel in image.data().chunks_exact(3) {
        channels[0].push(pixel[0]);
        channels[1].push(pixel[1]);
        channels[2].push(pixel[2]);
    }

    [
        percentile(std::mem::take(&mut channels[0]), percentile_value),
        percentile(std::mem::take(&mut channels[1]), percentile_value),
        percentile(std::mem::take(&mut channels[2]), percentile_value),
    ]
}

fn percentile(mut values: Vec<f32>, percentile_value: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_unstable_by(|a, b| a.total_cmp(b));
    let p = percentile_value.clamp(0.0, 100.0) / 100.0;
    let idx = ((values.len() - 1) as f32 * p).round() as usize;
    values[idx.min(values.len() - 1)]
}

#[cfg(test)]
fn is_border_pixel(x: u32, y: u32, width: u32, height: u32, border: u32) -> bool {
    x < border
        || y < border
        || x >= width.saturating_sub(border)
        || y >= height.saturating_sub(border)
}

fn luma(pixel: &[f32]) -> f32 {
    0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]
}

struct DensityInputStageReport {
    input_color_stage: &'static str,
    used_camera_transform_before_density: bool,
    used_capture_wb_before_density: bool,
    used_working_space_before_density: bool,
    density_input_is_physical_sensor_linear: bool,
}

fn density_input_stage_report(color_space: ColorSpace) -> DensityInputStageReport {
    match color_space {
        ColorSpace::LinearRgb => DensityInputStageReport {
            input_color_stage: "linear_rgb_or_sensor_like",
            used_camera_transform_before_density: false,
            used_capture_wb_before_density: false,
            used_working_space_before_density: false,
            density_input_is_physical_sensor_linear: true,
        },
        ColorSpace::LinearRec2020 => DensityInputStageReport {
            input_color_stage: "working_linear_rec2020_after_camera_transform",
            used_camera_transform_before_density: true,
            used_capture_wb_before_density: true,
            used_working_space_before_density: true,
            density_input_is_physical_sensor_linear: false,
        },
        ColorSpace::Srgb => DensityInputStageReport {
            input_color_stage: "display_referred_srgb",
            used_camera_transform_before_density: true,
            used_capture_wb_before_density: true,
            used_working_space_before_density: true,
            density_input_is_physical_sensor_linear: false,
        },
    }
}

fn color_stage_label(color_space: ColorSpace) -> &'static str {
    density_input_stage_report(color_space).input_color_stage
}

fn chroma(pixel: &[f32]) -> f32 {
    pixel[0].max(pixel[1]).max(pixel[2]) - pixel[0].min(pixel[1]).min(pixel[2])
}

fn soft_limit(value: f32, strength: f32) -> f32 {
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

fn sanitize_base(base: [f32; 3]) -> [f32; 3] {
    [
        sanitize01(base[0]).clamp(0.02, 0.995),
        sanitize01(base[1]).clamp(0.02, 0.995),
        sanitize01(base[2]).clamp(0.02, 0.995),
    ]
}

fn sanitize_black_rgb(black_rgb: [f32; 3]) -> [f32; 3] {
    [
        sanitize01(black_rgb[0]).clamp(0.0, 0.95),
        sanitize01(black_rgb[1]).clamp(0.0, 0.95),
        sanitize01(black_rgb[2]).clamp(0.0, 0.95),
    ]
}

fn sanitize01(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inversion_in_place_maps_base_to_black_and_dense_to_white() {
        let mut pixels = [0.92, 0.20, 0.56];

        apply_inversion_in_place(&mut pixels, 0.92, 0.20, 2.2).unwrap();

        assert_eq!(pixels[0], 0.0);
        assert_eq!(pixels[1], 1.0);
        assert!(pixels[2] > 0.0);
        assert!(pixels[2] < 1.0);
    }

    #[test]
    fn inversion_in_place_uses_density_formula_not_linear_slope() {
        let mut pixels = [0.46];
        let base = 0.92;
        let dense = 0.20;
        let gamma = 2.2;

        apply_inversion_in_place(&mut pixels, base, dense, gamma).unwrap();

        let d_min = -base.ln();
        let d_max = -dense.ln();
        let expected = ((-0.46_f32.ln() - d_min) / (d_max - d_min))
            .clamp(0.0, 1.0)
            .powf(1.0 / gamma);
        let old_linear =
            (1.0_f32 - ((0.46 - dense) / (base - dense)).clamp(0.0, 1.0)).powf(1.0 / gamma);

        assert!((pixels[0] - expected).abs() < 1.0e-6);
        assert!((pixels[0] - old_linear).abs() > 0.02);
    }

    #[test]
    fn inversion_in_place_rejects_invalid_parameters() {
        assert_eq!(
            apply_inversion_in_place(&mut [0.5], 0.8, 0.8, 2.2).unwrap_err(),
            InversionError::InvalidRange
        );
        assert_eq!(
            apply_inversion_in_place(&mut [0.5], 0.4, 0.8, 2.2).unwrap_err(),
            InversionError::InvalidRange
        );
        assert_eq!(
            apply_inversion_in_place(&mut [0.5], 0.80005, 0.8, 2.2).unwrap_err(),
            InversionError::InvalidRange
        );
        assert_eq!(
            apply_inversion_in_place(&mut [0.5], 0.8, 0.2, 0.0).unwrap_err(),
            InversionError::InvalidGamma
        );
    }

    #[test]
    fn inversion_in_place_clamps_out_of_domain_samples_without_underflow() {
        let mut pixels = [0.20, 0.80, 0.95, -0.10, f32::NAN];

        apply_inversion_in_place(&mut pixels, 0.80, 0.20, 2.2).unwrap();

        assert_eq!(pixels[0], 1.0);
        assert_eq!(pixels[1], 0.0);
        assert_eq!(pixels[2], 0.0);
        assert_eq!(pixels[3], 1.0);
        assert_eq!(pixels[4], 0.0);
    }

    fn synthetic_density_negative(width: u32, height: u32) -> ImageBuffer {
        let base = [0.94, 0.62, 0.36];
        let density_scale = [0.95, 1.08, 1.22];
        let border = (width.min(height) / 12).max(4);
        let mut image = ImageBuffer::new(width, height);

        for y in 0..height {
            for x in 0..width {
                let pixel = image.pixel_mut(x, y);
                if is_border_pixel(x, y, width, height, border) {
                    pixel.copy_from_slice(&base);
                    continue;
                }
                let t = (x.saturating_sub(border)) as f32
                    / width.saturating_sub(border * 2).max(1) as f32;
                let scene = 0.08 + t * 0.84;
                for channel in 0..3 {
                    pixel[channel] =
                        base[channel] * 10.0_f32.powf(-scene * density_scale[channel] * 0.82);
                }
            }
        }

        image
    }

    fn mean_channel_spread(image: &ImageBuffer, x0: u32, y0: u32, width: u32, height: u32) -> f32 {
        let mut sums = [0.0f32; 3];
        let mut count = 0.0f32;
        for y in y0..(y0 + height) {
            for x in x0..(x0 + width) {
                let pixel = image.pixel(x, y);
                sums[0] += pixel[0];
                sums[1] += pixel[1];
                sums[2] += pixel[2];
                count += 1.0;
            }
        }
        let means = [sums[0] / count, sums[1] / count, sums[2] / count];
        let mean = (means[0] + means[1] + means[2]) / 3.0;
        (((means[0] - mean).powi(2) + (means[1] - mean).powi(2) + (means[2] - mean).powi(2)) / 3.0)
            .sqrt()
    }

    fn channel_span(image: &ImageBuffer, channel: usize) -> f32 {
        let mut min_value = f32::INFINITY;
        let mut max_value = f32::NEG_INFINITY;
        for pixel in image.data().chunks_exact(3) {
            min_value = min_value.min(pixel[channel]);
            max_value = max_value.max(pixel[channel]);
        }
        max_value - min_value
    }

    fn mean_abs_diff(lhs: &ImageBuffer, rhs: &ImageBuffer) -> f32 {
        assert_eq!(lhs.width(), rhs.width());
        assert_eq!(lhs.height(), rhs.height());
        lhs.data()
            .iter()
            .zip(rhs.data())
            .map(|(left, right)| (left - right).abs())
            .sum::<f32>()
            / lhs.data().len() as f32
    }

    fn mean_luma_delta(lhs: &ImageBuffer, rhs: &ImageBuffer) -> f32 {
        assert_eq!(lhs.width(), rhs.width());
        assert_eq!(lhs.height(), rhs.height());
        lhs.data()
            .chunks_exact(3)
            .zip(rhs.data().chunks_exact(3))
            .map(|(left, right)| (luma(left) - luma(right)).abs())
            .sum::<f32>()
            / lhs.pixel_count().max(1) as f32
    }

    fn pixel_abs_delta(lhs: &ImageBuffer, rhs: &ImageBuffer, x: u32, y: u32) -> f32 {
        lhs.pixel(x, y)
            .iter()
            .zip(rhs.pixel(x, y))
            .map(|(left, right)| (left - right).abs())
            .sum::<f32>()
            / 3.0
    }

    fn synthetic_color_noise_image(width: u32, height: u32) -> ImageBuffer {
        let mut image = ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let t = x as f32 / width.saturating_sub(1).max(1) as f32;
                let base = 0.25 + 0.45 * t;
                let noise = if (x + y) % 2 == 0 { 0.045 } else { -0.045 };
                image.pixel_mut(x, y).copy_from_slice(&[
                    (base + noise).clamp(0.0, 1.0),
                    (base - noise * 0.8).clamp(0.0, 1.0),
                    (base + noise * 0.4).clamp(0.0, 1.0),
                ]);
            }
        }
        image
    }

    fn common_luma_reference_mapping(input: &ImageBuffer, base: [f32; 3]) -> ImageBuffer {
        let transmittance = compute_transmittance(input, [0.0, 0.0, 0.0], base);
        let density = compute_density_log10(&transmittance);
        let rect = PixelRect {
            x0: 0,
            y0: 0,
            x1: input.width(),
            y1: input.height(),
        };
        let values = luma_values_for_rect(&density, rect).unwrap();
        let black = percentile(values.clone(), 0.5);
        let white = percentile(values, 99.5);
        let range = DensityRange {
            black_points: [black; 3],
            white_points: [white; 3],
            black_luma: black,
            white_luma: white,
            range_luma: white - black,
            warnings: Vec::new(),
        };
        let mut out = map_density_positive(&density, &range, &RegionDensitySettings::default())
            .expect("common luma reference");
        clamp_image_01_in_place(&mut out);
        out
    }

    #[test]
    fn conversion_produces_finite_positive() {
        let input = synthetic_density_negative(96, 72);
        let result = convert_neutral_negative(&input, &NeutralNegativeConfig::default()).unwrap();

        assert!(result.image.data().iter().all(|value| value.is_finite()));
        assert!(result
            .image
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::BrightStableCluster
        );
        assert!(result.report.mask_strength > 0.4);
        assert!(result.report.base_ratio_rg > 1.0);
        assert!(result.report.base_ratio_bg < 1.0);
    }

    #[test]
    fn manual_base_rgb_takes_priority() {
        let input = synthetic_density_negative(64, 48);
        let manual = [0.88, 0.55, 0.31];
        let result = convert_neutral_negative(
            &input,
            &NeutralNegativeConfig {
                base_rgb: Some(manual),
                ..NeutralNegativeConfig::default()
            },
        )
        .unwrap();

        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::ManualRgb
        );
        assert_eq!(result.report.base_rgb, manual);
    }

    #[test]
    fn base_roi_estimates_from_region() {
        let mut input = synthetic_density_negative(64, 48);
        let base = [0.91, 0.58, 0.34];
        for y in 4..12 {
            for x in 5..17 {
                input.pixel_mut(x, y).copy_from_slice(&base);
            }
        }
        let result = convert_neutral_negative(
            &input,
            &NeutralNegativeConfig {
                base_roi: Some([5, 4, 12, 8]),
                ..NeutralNegativeConfig::default()
            },
        )
        .unwrap();

        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::Roi
        );
        for (actual, expected) in result.report.base_rgb.iter().zip(base) {
            assert!((*actual - expected).abs() < 0.01);
        }
    }

    #[test]
    fn bright_cluster_rejects_unstable_white_highlights() {
        let mut input = synthetic_density_negative(128, 96);
        for y in 18..30 {
            for x in 18..30 {
                input.pixel_mut(x, y).copy_from_slice(&[0.98, 0.98, 0.98]);
            }
        }

        let result = convert_neutral_negative(&input, &NeutralNegativeConfig::default()).unwrap();

        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::BrightStableCluster
        );
        assert!(result.report.base_rgb[0] > result.report.base_rgb[1]);
        assert!(result.report.base_rgb[1] > result.report.base_rgb[2]);
    }

    #[test]
    fn abnormal_bright_cluster_uses_top_luminance_fallback() {
        let mut input = ImageBuffer::new(32, 24);
        for pixel in input.data_mut().chunks_exact_mut(3) {
            pixel.copy_from_slice(&[0.01, 0.01, 0.01]);
        }

        let result = convert_neutral_negative(&input, &NeutralNegativeConfig::default()).unwrap();

        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::TopLuminanceFallback
        );
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("fallback")));
    }

    #[test]
    fn gray_gradient_order_is_preserved() {
        let input = synthetic_density_negative(96, 72);
        let result = convert_neutral_negative(&input, &NeutralNegativeConfig::default()).unwrap();
        let y = 36;
        let left = luma(result.image.pixel(12, y));
        let right = luma(result.image.pixel(66, y));

        assert!(
            right > left,
            "expected right side to remain brighter than left"
        );
    }

    #[test]
    fn neutral_midtones_reduce_channel_spread() {
        let input = synthetic_density_negative(96, 72);
        let no_neutral = convert_neutral_negative(
            &input,
            &NeutralNegativeConfig {
                midtone_neutral_strength: 0.0,
                ..NeutralNegativeConfig::default()
            },
        )
        .unwrap();
        let neutral = convert_neutral_negative(
            &input,
            &NeutralNegativeConfig {
                midtone_neutral_strength: 0.8,
                ..NeutralNegativeConfig::default()
            },
        )
        .unwrap();

        let before = mean_channel_spread(&no_neutral.image, 38, 26, 20, 12);
        let after = mean_channel_spread(&neutral.image, 38, 26, 20, 12);

        assert!(neutral.report.neutral_candidate_count > 0);
        assert!(after <= before + 1.0e-6);
    }

    #[test]
    fn region_negative_uses_unexposed_base_and_image_luma() {
        let input = synthetic_density_negative(120, 80);
        let unexposed_region = [0.0, 0.0, 0.05, 1.0];
        let image_region = [0.12, 0.12, 0.76, 0.76];
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::from_unexposed_region(image_region, unexposed_region),
        )
        .unwrap();

        assert!(result
            .image
            .data()
            .iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value)));
        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::Roi
        );
        assert!(result.report.base_rgb[0] > result.report.base_rgb[1]);
        assert!(result.report.base_rgb[1] > result.report.base_rgb[2]);
        assert!(result.report.base_luminance > 0.5);
        assert!(result.report.black_rgb.unwrap().iter().all(|v| *v == 0.0));
        assert!(result.report.base_rgb_after_black_correction.is_some());
        assert!(result.report.unexposed_valid_pixel_count.unwrap() >= MIN_REGION_PIXELS);
        assert!(result.report.image_valid_pixel_count.unwrap() >= MIN_REGION_PIXELS);
        assert!(result.report.image_mean_luma.unwrap().is_finite());
        assert!(result.report.inv_roi_mean_luma.unwrap() > 0.0);
        assert!(result.report.density_black.unwrap().is_finite());
        assert!(result.report.density_white.unwrap() > result.report.density_black.unwrap());
        assert!(
            result.report.density_range.unwrap()
                >= RegionDensitySettings::default().min_density_range
        );
        assert!(result
            .report
            .transmittance_percentiles
            .unwrap()
            .iter()
            .all(|value| value.is_finite()));
        assert!(result
            .report
            .density_percentiles
            .unwrap()
            .iter()
            .all(|value| value.is_finite()));
        let black_mean = mean_luma_for_image(
            &result.image,
            PixelRect::from_normalized(&input, unexposed_region, "test density base").unwrap(),
        )
        .unwrap();
        assert!(
            black_mean < 0.03,
            "unexposed film base density should map near black, got {black_mean}"
        );
        let image_rect = PixelRect::from_normalized(&input, image_region, "test image").unwrap();
        let left = luma(result.image.pixel(image_rect.x0 + 2, image_rect.y0 + 2));
        let right = luma(result.image.pixel(image_rect.x1 - 3, image_rect.y0 + 2));
        assert!(
            right > left,
            "higher density should map to brighter positive"
        );
        assert!(result.report.white_clip_percent.unwrap().is_finite());
        assert!(result.report.black_clip_percent.unwrap().is_finite());
    }

    #[test]
    fn region_negative_uses_manual_wb_sample_base_without_unexposed_rect() {
        let input = synthetic_density_negative(120, 80);
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.12, 0.12, 0.76, 0.76], [0.82, 0.54, 0.32]),
        )
        .unwrap();

        assert_eq!(
            result.report.base_estimation_method,
            FilmBaseEstimateMethod::ManualRgb
        );
        assert_eq!(result.report.base_rgb, [0.82, 0.54, 0.32]);
        assert!(result
            .image
            .data()
            .iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value)));
    }

    #[test]
    fn region_negative_simple_mode_is_backend_diagnostic_inversion() {
        let mut input = ImageBuffer::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                let pixel = match x % 4 {
                    0 => [0.0, 0.25, 1.0],
                    1 => [0.2, 0.5, 0.8],
                    2 => [0.4, 0.6, 0.7],
                    _ => [0.9, 1.2, f32::NAN],
                };
                input.pixel_mut(x, y).copy_from_slice(&pixel);
            }
        }
        let mut config = RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0]);
        config.density.inversion_mode = RegionInversionMode::Simple;

        let result = convert_region_negative(&input, &config).unwrap();

        assert_eq!(result.image.pixel(0, 0), &[1.0, 0.75, 0.0]);
        let middle = result.image.pixel(1, 0);
        assert!((middle[0] - 0.8).abs() < 1.0e-6);
        assert!((middle[1] - 0.5).abs() < 1.0e-6);
        assert!((middle[2] - 0.2).abs() < 1.0e-6);
        let noisy = result.image.pixel(3, 0);
        assert!((noisy[0] - 0.1).abs() < 1.0e-5);
        assert_eq!(noisy[1], 0.0);
        assert_eq!(noisy[2], 0.0);
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("Simple inversion mode")));
    }

    #[test]
    fn region_negative_v2_maps_log_density_to_positive_order() {
        let mut input = ImageBuffer::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                let density = 0.05 + 0.95 * (x as f32 / 15.0);
                let value = 10.0_f32.powf(-density);
                input
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value, value]);
            }
        }
        let config = RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0]);

        let result = convert_region_negative(&input, &config).unwrap();

        let left = luma(result.image.pixel(0, 0));
        let right = luma(result.image.pixel(15, 0));
        assert!(
            right > left,
            "higher negative density should map to a brighter positive value"
        );
        assert!(left < 0.05, "low density should map near black, got {left}");
        assert!(
            right > 0.95,
            "high density should map near white, got {right}"
        );
    }

    #[test]
    fn region_negative_default_per_channel_density_uses_each_channel_range() {
        let mut input = ImageBuffer::new(32, 4);
        for y in 0..4 {
            for x in 0..32 {
                let t = x as f32 / 31.0;
                let d_r = 0.12 + 0.42 * t;
                let d_g = 0.24 + 0.78 * t;
                let d_b = 0.16 + 0.72 * t;
                input.pixel_mut(x, y).copy_from_slice(&[
                    10.0_f32.powf(-d_r),
                    10.0_f32.powf(-d_g),
                    10.0_f32.powf(-d_b),
                ]);
            }
        }
        let mut shared = RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0]);
        shared.density.use_per_channel_density_range = false;
        let mut per_channel = shared;
        per_channel.density.use_per_channel_density_range = true;

        let common_luma_reference = common_luma_reference_mapping(&input, [1.0, 1.0, 1.0]);
        let forced_per_channel = convert_region_negative(&input, &shared).unwrap();
        let per_channel = convert_region_negative(&input, &per_channel).unwrap();
        let common_red_span = channel_span(&common_luma_reference, 0);
        let forced_red_span = channel_span(&forced_per_channel.image, 0);
        let per_channel_red_span = channel_span(&per_channel.image, 0);

        assert!(
            RegionDensitySettings::default().use_per_channel_density_range,
            "per-channel density range must be the default mode"
        );
        assert!(
            forced_red_span > common_red_span + 0.20,
            "production mapping should recover red density range even if the old common-luma toggle is false; common={common_red_span}, forced={forced_red_span}"
        );
        assert!(
            (forced_red_span - per_channel_red_span).abs() < 1.0e-6,
            "Density production output must use per-channel mapping consistently"
        );
    }

    #[test]
    fn invert_color_negative_density_separates_unclamped_linear_and_srgb_outputs() {
        let mut input = ImageBuffer::new(64, 4);
        for y in 0..4 {
            for x in 0..64 {
                let t = x as f32 / 63.0;
                let d = -0.20 + 1.40 * t;
                let value = 10.0_f32.powf(-d);
                input
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value * 0.9, value * 0.8]);
            }
        }

        let config = RegionNegativeConfig::new([0.15, 0.0, 0.70, 1.0], [1.0, 0.9, 0.8]);
        let result = invert_color_negative_density(&input, &config).unwrap();
        let legacy_result = convert_region_negative(&input, &config).unwrap();

        assert!(
            result
                .p_unclamped
                .data()
                .iter()
                .any(|value| *value < 0.0 || *value > 1.0),
            "unclamped diagnostic P must preserve out-of-range samples"
        );
        assert!(result
            .p_linear
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
        assert_eq!(result.final_srgb.color_space, ColorSpace::Srgb);
        assert!(result
            .final_srgb
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
        assert!(mean_abs_diff(&result.p_linear, &legacy_result.image) < 1.0e-6);
        assert!(result
            .p_linear
            .data()
            .iter()
            .zip(result.p_gamut_mapped.data())
            .all(|(_, rendered)| (0.0..=1.0).contains(rendered)));
        assert!(result
            .p_gamut_mapped
            .data()
            .iter()
            .zip(result.final_srgb.data())
            .any(|(linear, srgb)| *linear > 0.05 && *linear < 0.95 && srgb > linear));
        assert_eq!(
            result.diagnostics.render_preset.as_deref(),
            Some("standard")
        );
    }

    #[test]
    fn positive_render_neutral_preserves_linear_input_before_srgb() {
        let mut input = ImageBuffer::new(8, 1);
        for x in 0..8 {
            let t = x as f32 / 7.0;
            input.pixel_mut(x, 0).copy_from_slice(&[
                0.10 + t * 0.60,
                0.12 + t * 0.50,
                0.08 + t * 0.40,
            ]);
        }

        let render =
            render_positive_from_linear(&input, &PositiveRenderSettings::neutral()).unwrap();

        assert!(mean_abs_diff(&input, &render.p_gamut_mapped) < 1.0e-6);
        assert_eq!(render.final_srgb.color_space, ColorSpace::Srgb);
        assert!(render
            .final_srgb
            .data()
            .iter()
            .zip(input.data())
            .any(|(srgb, linear)| *linear > 0.05 && *linear < 0.95 && srgb > linear));
    }

    #[test]
    fn clean_room_render_presets_have_stable_labels_and_settings() {
        let presets = [
            RenderPreset::Neutral,
            RenderPreset::LinearFlat,
            RenderPreset::LinearDeep,
            RenderPreset::LabSoft,
            RenderPreset::Standard,
            RenderPreset::LabHard,
            RenderPreset::CinematicFlat,
            RenderPreset::CinematicRich,
            RenderPreset::Punchy,
        ];
        let labels: Vec<&str> = presets.iter().map(|preset| preset.label()).collect();

        assert_eq!(
            labels,
            vec![
                "neutral",
                "linear_flat",
                "linear_deep",
                "lab_soft",
                "standard",
                "lab_hard",
                "cinematic_flat",
                "cinematic_rich",
                "punchy",
            ]
        );

        for preset in presets {
            let settings = preset.settings();
            assert_eq!(settings.preset, preset);
            assert!(settings.render_contrast > 0.0);
            assert!(settings.render_saturation > 0.0);
        }
        assert_eq!(
            RenderPreset::LinearFlat.settings().tone_curve_mode,
            ToneCurveMode::None
        );
        assert!(
            RenderPreset::LabHard.settings().render_contrast
                > RenderPreset::LabSoft.settings().render_contrast
        );
        assert!(
            RenderPreset::CinematicRich.settings().render_saturation
                > RenderPreset::CinematicFlat.settings().render_saturation
        );
    }

    #[test]
    fn wb_density_policy_neutral_is_identity() {
        let mut image = ImageBuffer::new(2, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.60, 0.45, 0.30]);
        image.pixel_mut(1, 0).copy_from_slice(&[0.42, 0.42, 0.42]);
        let before = image.clone();

        apply_wb_density_policy(&mut image, WhiteBalanceDensityPolicy::NeutralDensity);

        assert_eq!(image.data(), before.data());
    }

    #[test]
    fn wb_density_policy_add_and_subtract_shift_luma_from_chroma() {
        let mut add = ImageBuffer::new(2, 1);
        add.pixel_mut(0, 0).copy_from_slice(&[0.70, 0.42, 0.24]);
        add.pixel_mut(1, 0).copy_from_slice(&[0.40, 0.40, 0.40]);
        let mut subtract = add.clone();
        let warm_before = luma(add.pixel(0, 0));
        let gray_before = luma(add.pixel(1, 0));
        let ratio_before = add.pixel(0, 0)[0] / add.pixel(0, 0)[2].max(EPS);

        apply_wb_density_policy(&mut add, WhiteBalanceDensityPolicy::AddDensity);
        apply_wb_density_policy(&mut subtract, WhiteBalanceDensityPolicy::SubtractDensity);

        assert!(luma(add.pixel(0, 0)) < warm_before);
        assert!(luma(subtract.pixel(0, 0)) > warm_before);
        assert!((luma(add.pixel(1, 0)) - gray_before).abs() < 1.0e-6);
        assert!((luma(subtract.pixel(1, 0)) - gray_before).abs() < 1.0e-6);

        let add_ratio = add.pixel(0, 0)[0] / add.pixel(0, 0)[2].max(EPS);
        let subtract_ratio = subtract.pixel(0, 0)[0] / subtract.pixel(0, 0)[2].max(EPS);
        assert!((add_ratio - ratio_before).abs() < 1.0e-5);
        assert!((subtract_ratio - ratio_before).abs() < 1.0e-5);
    }

    #[test]
    fn positive_render_saturation_preserves_luminance_and_increases_chroma() {
        let mut input = ImageBuffer::new(1, 1);
        input.pixel_mut(0, 0).copy_from_slice(&[0.60, 0.45, 0.30]);
        let mut settings = PositiveRenderSettings::neutral();
        settings.render_saturation = 1.4;

        let render = render_positive_from_linear(&input, &settings).unwrap();

        let before_y = luma(input.pixel(0, 0));
        let after_y = luma(render.p_saturated.pixel(0, 0));
        assert!((before_y - after_y).abs() < 1.0e-5);
        assert!(
            render.diagnostics.mean_chroma_after_saturation
                > render.diagnostics.mean_chroma_before_saturation
        );
    }

    #[test]
    fn positive_render_desaturate_to_fit_keeps_rgb_in_range() {
        let mut input = ImageBuffer::new(2, 1);
        input.pixel_mut(0, 0).copy_from_slice(&[1.25, 0.35, -0.10]);
        input.pixel_mut(1, 0).copy_from_slice(&[0.20, 0.40, 0.60]);
        let mut settings = PositiveRenderSettings::neutral();
        settings.gamut_mode = GamutMode::DesaturateToFit;

        let render = render_positive_from_linear(&input, &settings).unwrap();

        assert!(render
            .p_gamut_mapped
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
        assert!(render.diagnostics.percent_out_of_gamut_before_mapping > 0.0);
    }

    #[test]
    fn noise_reduction_off_is_identity() {
        let input = synthetic_color_noise_image(12, 8);

        let result = reduce_film_noise(&input, &FilmNoiseReductionSettings::off()).unwrap();

        assert!(mean_abs_diff(&input, &result.p_denoised) < 1.0e-7);
        assert!(!result.diagnostics.enabled);
    }

    #[test]
    fn chroma_noise_reduction_preserves_average_luminance() {
        let input = synthetic_color_noise_image(24, 16);
        let mut settings = FilmNoiseReductionSettings::chroma_light();
        settings.luma_denoise_strength = 0.0;
        settings.chroma_denoise_strength = 0.5;

        let result = reduce_film_noise(&input, &settings).unwrap();

        assert!(result
            .p_denoised
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
        assert!(mean_luma_delta(&input, &result.p_denoised) < 0.003);
        assert!(result.diagnostics.mean_abs_residual_chroma > 0.0);
    }

    #[test]
    fn noise_reduction_protects_edges_more_than_flat_color_noise() {
        let mut input = ImageBuffer::new(21, 9);
        for y in 0..9 {
            for x in 0..21 {
                let base = if x < 10 { 0.28 } else { 0.76 };
                let noise = if (x + y) % 2 == 0 { 0.08 } else { -0.08 };
                input.pixel_mut(x, y).copy_from_slice(&[
                    base + noise,
                    base - noise * 0.6,
                    base + noise * 0.2,
                ]);
            }
        }
        let mut settings = FilmNoiseReductionSettings::strong();
        settings.edge_protection = 3.0;

        let result = reduce_film_noise(&input, &settings).unwrap();

        let flat_delta = pixel_abs_delta(&input, &result.p_denoised, 4, 4);
        let edge_delta = pixel_abs_delta(&input, &result.p_denoised, 10, 4);
        assert!(
            flat_delta > edge_delta,
            "flat regions should receive stronger denoise than edges: flat={flat_delta}, edge={edge_delta}"
        );
    }

    #[test]
    fn region_negative_v2_continuous_contrast_expands_density_range() {
        let mut input = ImageBuffer::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                let density = 0.20 + 0.50 * (x as f32 / 15.0);
                let value = 10.0_f32.powf(-density);
                input
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value, value]);
            }
        }
        let mut normal = RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0]);
        normal.density.output_contrast = 1.0;
        let mut stretched = normal;
        stretched.density.output_contrast = 1.5;

        let normal_result = convert_region_negative(&input, &normal).unwrap();
        let stretched_result = convert_region_negative(&input, &stretched).unwrap();

        let normal_left = luma(normal_result.image.pixel(4, 0));
        let normal_right = luma(normal_result.image.pixel(11, 0));
        let stretched_left = luma(stretched_result.image.pixel(4, 0));
        let stretched_right = luma(stretched_result.image.pixel(11, 0));
        assert!(
            (stretched_left - stretched_right).abs() > (normal_left - normal_right).abs(),
            "continuous contrast should expand the output range around midpoint"
        );
    }

    #[test]
    fn region_negative_v2_ignores_legacy_stretch_k() {
        let mut input = ImageBuffer::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                let density = 0.15 + 0.65 * (x as f32 / 15.0);
                let value = 10.0_f32.powf(-density);
                input
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value, value]);
            }
        }
        let mut normal = RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 1.0]);
        normal.density.stretch_k = 1.0;
        let mut legacy_k = normal;
        legacy_k.density.stretch_k = 0.001;

        let normal_result = convert_region_negative(&input, &normal).unwrap();
        let legacy_result = convert_region_negative(&input, &legacy_k).unwrap();

        for (a, b) in normal_result
            .image
            .data()
            .iter()
            .zip(legacy_result.image.data())
        {
            assert!((a - b).abs() < 1.0e-6);
        }
    }

    #[test]
    fn region_negative_monochrome_mode_is_luma_only_diagnostic() {
        let input = synthetic_density_negative(96, 72);
        let mut config = RegionNegativeConfig::new([0.14, 0.14, 0.72, 0.72], [0.94, 0.62, 0.36]);
        config.density.inversion_mode = RegionInversionMode::Monochrome;

        let result = convert_region_negative(&input, &config).unwrap();

        for pixel in result.image.data().chunks_exact(3).take(64) {
            assert!((pixel[0] - pixel[1]).abs() < 1.0e-6);
            assert!((pixel[1] - pixel[2]).abs() < 1.0e-6);
        }
        let left = luma(result.image.pixel(18, 36));
        let right = luma(result.image.pixel(76, 36));
        assert!(right > left);
        assert_eq!(
            result.report.processing_mode.as_deref(),
            Some("monochrome_density")
        );
    }

    #[test]
    fn region_negative_raw_normalized_mode_does_not_need_film_base_or_invert() {
        let mut input = ImageBuffer::new(24, 16);
        for y in 0..16 {
            for x in 0..24 {
                let t = x as f32 / 23.0;
                input.pixel_mut(x, y).copy_from_slice(&[t, 0.25, 1.25]);
            }
        }
        let mut config = RegionNegativeConfig {
            image_region: [0.0, 0.0, 1.0, 1.0],
            ..RegionNegativeConfig::default()
        };
        config.density.inversion_mode = RegionInversionMode::RawNormalized;

        let result = convert_region_negative(&input, &config).unwrap();

        assert_eq!(result.image.pixel(0, 0)[0], 0.0);
        assert!((result.image.pixel(12, 0)[0] - input.pixel(12, 0)[0]).abs() < 1.0e-6);
        assert_eq!(result.image.pixel(23, 0)[2], 1.0);
        assert_eq!(
            result.report.processing_mode.as_deref(),
            Some("raw_normalized")
        );
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("no inversion")));
    }

    #[test]
    fn region_negative_density_range_uses_image_area_not_outer_borders() {
        let width = 64;
        let height = 48;
        let mut input = ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let pixel = input.pixel_mut(x, y);
                if (16..48).contains(&x) && (12..36).contains(&y) {
                    let density = 0.2 + 0.6 * ((x - 16) as f32 / 31.0);
                    let value = 10.0_f32.powf(-density);
                    pixel.copy_from_slice(&[value, value, value]);
                } else {
                    pixel.copy_from_slice(&[1.0e-6, 1.0e-6, 1.0e-6]);
                }
            }
        }
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.25, 0.25, 0.50, 0.50], [1.0, 1.0, 1.0]),
        )
        .unwrap();

        assert!(
            result.report.density_white.unwrap() < 1.0,
            "outer black frame must not inflate image-region white point"
        );
        assert!(result.report.density_range.unwrap() < 1.0);
    }

    #[test]
    fn region_negative_rejects_when_base_and_image_areas_overlap() {
        let input = synthetic_density_negative(96, 72);
        let err = convert_region_negative(
            &input,
            &RegionNegativeConfig::from_unexposed_region(
                [0.10, 0.10, 0.80, 0.80],
                [0.05, 0.05, 0.20, 0.20],
            ),
        )
        .unwrap_err();

        assert!(err.to_string().contains("overlap"));
    }

    #[test]
    fn region_negative_legacy_mode_is_separated_and_warned() {
        let input = synthetic_density_negative(96, 72);
        let mut config = RegionNegativeConfig::new([0.14, 0.14, 0.72, 0.72], [0.94, 0.62, 0.36]);
        config.density.inversion_mode = RegionInversionMode::LegacyFilmBase;
        config.density.stretch_k = 0.5;

        let result = convert_region_negative(&input, &config).unwrap();

        assert_eq!(
            result.report.processing_mode.as_deref(),
            Some("legacy_film_base")
        );
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("Legacy comparison mode")));
    }

    #[test]
    fn region_negative_warns_bad_manual_base_sample_instead_of_collapsing_range() {
        let input = synthetic_density_negative(120, 80);
        let image_region = [0.12, 0.12, 0.76, 0.76];
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new(image_region, [0.24, 0.18, 0.12]),
        )
        .unwrap();

        assert!(result.report.t_greater_than_one_rate.unwrap() > 0.0);
        assert!(result.report.density_negative_rate.unwrap() > 0.0);
        let image_rect = PixelRect::from_normalized(&input, image_region, "test image").unwrap();
        let mean = mean_luma_for_image(&result.image, image_rect).unwrap();
        assert!(
            (0.05..0.95).contains(&mean),
            "bad WB sample should not collapse the inversion to flat black or white, got {mean}"
        );
    }

    #[test]
    fn region_negative_uses_normalized_f32_not_direct_base_division() {
        let input = synthetic_density_negative(120, 80);
        let base = [0.94, 0.62, 0.36];
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.12, 0.12, 0.76, 0.76], base),
        )
        .unwrap();

        let x = 72;
        let y = 40;
        let source = input.pixel(x, y);
        let direct = [
            1.0 - source[0] / base[0],
            1.0 - source[1] / base[1],
            1.0 - source[2] / base[2],
        ];
        let mapped = result.image.pixel(x, y);

        assert!(
            (luma(mapped) - luma(&direct)).abs() > 0.02,
            "region inversion must use normalized f32 mapping, not direct 1 - signal/base"
        );
    }

    #[test]
    fn region_negative_uses_base_then_density_mapping() {
        let input = synthetic_density_negative(120, 80);
        let image_region = [0.12, 0.12, 0.76, 0.76];
        let base = [0.94, 0.62, 0.36];
        let result =
            convert_region_negative(&input, &RegionNegativeConfig::new(image_region, base))
                .unwrap();

        let base_pixel = result.image.pixel(1, 1);
        assert!(
            luma(base_pixel) < 0.03,
            "sampled unexposed base must become black after final inversion: {base_pixel:?}"
        );
        assert!(
            result.report.density_range.unwrap() > 0.05,
            "density mapping should derive a usable image-region range"
        );
        assert!(
            (0.10..=0.90).contains(&result.report.inv_roi_mean_luma.unwrap()),
            "positive image-region mean should stay in a usable display range"
        );
        assert!(
            result.report.white_clip_percent.unwrap() < 20.0,
            "density mapping should avoid heavy white clipping on synthetic data, got {:.2}%",
            result.report.white_clip_percent.unwrap()
        );
    }

    #[test]
    fn region_negative_reports_linear_float_debug_fields_for_u16_input() {
        let width = 80;
        let height = 60;
        let base = [52_000u16, 36_000u16, 22_000u16];
        let mut raw = vec![0u16; width as usize * height as usize * 3];
        for y in 0..height {
            for x in 0..width {
                let idx = (y as usize * width as usize + x as usize) * 3;
                if x < 10 {
                    raw[idx] = base[0];
                    raw[idx + 1] = base[1];
                    raw[idx + 2] = base[2];
                } else {
                    let t = (x - 10) as f32 / (width - 10).max(1) as f32;
                    let density = 0.28 + 0.52 * t;
                    raw[idx] = (base[0] as f32 * density).round() as u16;
                    raw[idx + 1] = (base[1] as f32 * density).round() as u16;
                    raw[idx + 2] = (base[2] as f32 * density).round() as u16;
                }
            }
        }
        let input = ImageBuffer::from_u16(&raw, width, height);
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::from_unexposed_region(
                [0.16, 0.10, 0.78, 0.80],
                [0.0, 0.0, 0.12, 1.0],
            ),
        )
        .unwrap();

        assert_eq!(result.report.input_bit_depth, Some(16));
        assert_eq!(
            result.report.internal_data_type.as_deref(),
            Some("f32 linear RGB")
        );
        assert_eq!(result.report.used_linear_rgb, Some(true));
        assert!(result.report.density_black.unwrap().is_finite());
        assert!(result.report.density_white.unwrap().is_finite());
        assert!(result.report.density_white.unwrap() > result.report.density_black.unwrap());
        assert!(
            result.report.density_range.unwrap()
                >= RegionDensitySettings::default().min_density_range
        );
        assert!(result.report.transmittance_percentiles.unwrap()[0].is_finite());
        assert!(result.report.density_percentiles.unwrap()[0].is_finite());
        assert!(result.report.image_mean_luma.unwrap().is_finite());
        assert!(result.report.final_lower_luma.unwrap().is_finite());
        assert!(
            result.report.luma_range.unwrap() >= RegionDensitySettings::default().min_density_range
        );
    }

    #[test]
    fn region_negative_keeps_rw2_input_in_float_domain() {
        let mut input = synthetic_density_negative(80, 60);
        input.metadata.source_path = Some(std::path::PathBuf::from("sample.rw2"));
        input.metadata.bit_depth = Some(16);

        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.12, 0.12, 0.76, 0.76], [0.94, 0.62, 0.36]),
        )
        .unwrap();

        assert!(result
            .image
            .data()
            .iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value)));
    }

    #[test]
    fn region_negative_requires_unexposed_region_or_manual_base() {
        let input = synthetic_density_negative(64, 48);
        let error = convert_region_negative(
            &input,
            &RegionNegativeConfig {
                image_region: [0.12, 0.12, 0.76, 0.76],
                ..RegionNegativeConfig::default()
            },
        )
        .unwrap_err();

        assert!(format!("{error}").contains("未露光フィルムベース領域"));
    }

    #[test]
    fn region_negative_warns_for_tiny_manual_base_channel() {
        let input = synthetic_density_negative(80, 60);
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.12, 0.12, 0.76, 0.76], [0.0, 0.54, 0.32]),
        )
        .unwrap();

        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("very small channel")));
    }

    #[test]
    fn region_negative_preserves_out_of_range_density_until_final_clip() {
        let width = 72;
        let height = 48;
        let base = [0.7, 0.55, 0.35];
        let mut input = ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let multiplier = if x < width / 2 { 1.08 } else { 0.42 };
                let pixel = input.pixel_mut(x, y);
                for channel in 0..3 {
                    pixel[channel] = base[channel] * multiplier;
                }
            }
        }

        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], base),
        )
        .unwrap();

        assert!(result.report.transmittance_percentiles.unwrap()[3] > 1.0);
        assert!(result.report.density_percentiles.unwrap()[0] < 0.0);
        assert!(result.report.t_greater_than_one_rate.unwrap() > 0.0);
        assert!(result.report.density_negative_rate.unwrap() > 0.0);
        assert!(result
            .image
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
    }

    #[test]
    fn region_negative_excludes_invalid_signal_from_density_range() {
        let width = 72;
        let height = 48;
        let base = [0.70, 0.55, 0.35];
        let mut input = ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let multiplier = 0.35 + 0.45 * (x as f32 / width as f32);
                let pixel = input.pixel_mut(x, y);
                for channel in 0..3 {
                    pixel[channel] = base[channel] * multiplier;
                }
            }
        }
        for y in 12..20 {
            for x in 12..20 {
                input.pixel_mut(x, y).copy_from_slice(&[0.0, 0.0, 0.0]);
            }
        }

        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.0, 0.0, 1.0, 1.0], base),
        )
        .unwrap();

        assert!(result.report.negative_or_zero_signal_rate.unwrap() > 0.0);
        assert!(
            result.report.density_white.unwrap() < 4.0,
            "invalid log-protected pixels must not inflate the density white point"
        );
        let damaged = result.image.pixel(14, 14);
        assert!(
            luma(damaged) < 0.05,
            "invalid non-positive signal should not become bright speckle: {damaged:?}"
        );
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("Non-positive sensor signal")));
        assert!(result
            .image
            .data()
            .iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value)));
    }

    #[test]
    fn region_negative_reports_density_input_stage_and_log10_diagnostics() {
        let mut input = synthetic_density_negative(120, 80);
        input.color_space = ColorSpace::LinearRec2020;
        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::from_unexposed_region(
                [0.12, 0.12, 0.76, 0.76],
                [0.0, 0.0, 0.05, 1.0],
            ),
        )
        .unwrap();

        assert_eq!(
            result.report.input_color_stage.as_deref(),
            Some("working_linear_rec2020_after_camera_transform")
        );
        assert_eq!(
            result.report.density_input_is_physical_sensor_linear,
            Some(false)
        );
        assert!(result
            .report
            .warnings
            .iter()
            .any(|warning| warning.contains("物理的妥当性")));
        assert!(result
            .report
            .transmittance_percentiles_per_channel
            .is_some());
        assert!(result.report.density_ln_percentiles_per_channel.is_some());
        assert!(result
            .report
            .density_log10_percentiles_per_channel
            .is_some());
        assert!(result.report.density_luma_log10_p5_p50_p95.is_some());
    }

    #[test]
    fn neutral_negative_preserves_linear_rec2020_stage_for_display_transform() {
        let mut input = synthetic_density_negative(64, 48);
        input.color_space = ColorSpace::LinearRec2020;

        let result = convert_neutral_negative(&input, &NeutralNegativeConfig::default()).unwrap();

        assert_eq!(result.image.color_space, ColorSpace::LinearRec2020);
        assert_eq!(
            result.report.input_color_stage.as_deref(),
            Some("working_linear_rec2020_after_camera_transform")
        );
    }

    #[test]
    fn region_negative_uses_optional_black_rgb_without_quantizing() {
        let width = 72;
        let height = 48;
        let base_signal = [0.70, 0.55, 0.35];
        let black = [0.02, 0.025, 0.03];
        let mut input = ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let multiplier = if x < 10 {
                    1.0
                } else {
                    0.30 + 0.50 * (x as f32 / width as f32)
                };
                let pixel = input.pixel_mut(x, y);
                for channel in 0..3 {
                    pixel[channel] = black[channel] + base_signal[channel] * multiplier;
                }
            }
        }
        let mut config = RegionNegativeConfig::new(
            [0.18, 0.10, 0.76, 0.80],
            [
                black[0] + base_signal[0],
                black[1] + base_signal[1],
                black[2] + base_signal[2],
            ],
        );
        config.density.black_rgb = Some(black);

        let result = convert_region_negative(&input, &config).unwrap();

        assert_eq!(result.report.black_rgb_source.as_deref(), Some("settings"));
        assert_eq!(result.report.black_rgb, Some(black));
        let corrected = result.report.base_rgb_after_black_correction.unwrap();
        for (actual, expected) in corrected.iter().zip(base_signal) {
            assert!((*actual - expected).abs() < 0.001);
        }
        assert!(result.report.negative_signal_percentiles.unwrap()[0].is_finite());
        assert!(result
            .image
            .data()
            .iter()
            .all(|value| value.is_finite() && (0.0..=1.0).contains(value)));
    }

    #[test]
    fn density_film_base_estimator_resists_dark_garbage() {
        let mut input = synthetic_density_negative(100, 70);
        for y in 0..20 {
            for x in 0..4 {
                input.pixel_mut(x, y).copy_from_slice(&[0.01, 0.01, 0.01]);
            }
        }

        let result = convert_region_negative(
            &input,
            &RegionNegativeConfig::from_unexposed_region(
                [0.15, 0.15, 0.70, 0.70],
                [0.0, 0.0, 0.10, 1.0],
            ),
        )
        .unwrap();

        assert!(result.report.base_luminance > 0.45);
        assert!(result.report.base_rgb[0] > result.report.base_rgb[1]);
        assert!(result.report.base_rgb[1] > result.report.base_rgb[2]);
    }

    #[test]
    fn region_negative_rejects_tiny_regions() {
        let input = synthetic_density_negative(64, 48);
        let error = convert_region_negative(
            &input,
            &RegionNegativeConfig::new([0.0, 0.0, 0.01, 0.01], [0.8, 0.5, 0.3]),
        )
        .unwrap_err();

        assert!(format!("{error}").contains("too small"));
    }
}
