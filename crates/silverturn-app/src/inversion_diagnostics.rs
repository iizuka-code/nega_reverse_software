use serde::{Deserialize, Serialize};
use serde_json::json;
use silverturn_core::{
    invert_color_negative_density, reduce_film_noise, render_positive_from_linear,
    run_gpu_full_density_pipeline, select_processing_backend, ColorSpace, CpuGpuCompareDiagnostics,
    FilmNoiseReductionSettings, GamutMode, GpuApiBackend, GpuMode, GpuPerformanceTimings,
    GpuSelectionConfig, GpuSelectionDiagnostics, ImageBuffer, NoisePreset, PositiveRenderSettings,
    RegionDensitySettings, RegionNegativeConfig, RenderPreset, TileHaloSetting, TileSizeSetting,
    ToneCurveMode, WhiteBalanceDensityPolicy,
};
use silverturn_io::{load_image, write_png_8bit_exact};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MIN_ROI_PIXELS: usize = 32;
const WARN_SMALL_ROI_PIXELS: usize = 300;
#[allow(dead_code)]
const MAX_DENSITY_FOR_LEVEL_ESTIMATION: f32 = 3.0;

pub type DynResult<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InversionDiagnosticsRequest {
    pub input: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub base_area: Option<RectArg>,
    pub image_area: Option<RectArg>,
    pub crop: Option<RectArg>,
    pub input_mode: Option<InputModeArg>,
    pub cfa_pattern: Option<CfaPatternArg>,
    pub channel_order: ChannelOrderArg,
    pub try_all_channel_orders: bool,
    pub black_level: LevelArg,
    pub white_level: LevelArg,
    pub bit_depth: BitDepthArg,
    pub epsilon: f32,
    pub black_percentile: f32,
    pub white_percentile: f32,
    pub exclude_areas: Vec<RectArg>,
    pub exclude_mask: Option<PathBuf>,
    pub save_float_arrays: bool,
    pub zip: bool,
    pub overwrite: bool,
    pub legacy_compare: bool,
    pub legacy_k: f32,
    pub render_preset: Option<String>,
    pub render_contrast: Option<f32>,
    pub render_saturation: Option<f32>,
    pub tone_curve: Option<String>,
    pub gamut_mode: Option<String>,
    pub wb_density_policy: Option<String>,
    pub noise_preset: Option<String>,
    pub luma_denoise_strength: Option<f32>,
    pub chroma_denoise_strength: Option<f32>,
    pub denoise_radius: Option<u32>,
    pub denoise_spatial_sigma: Option<f32>,
    pub denoise_range_sigma: Option<f32>,
    pub edge_protection: Option<f32>,
    pub gpu_mode: Option<String>,
    pub use_gpu_display: Option<bool>,
    pub use_gpu_processing: Option<bool>,
    pub use_gpu_export: Option<bool>,
    pub processing_backend: Option<String>,
    pub export_backend: Option<String>,
    pub display_backend: Option<String>,
    pub gpu_index: Option<usize>,
    pub prefer_high_performance_gpu: Option<bool>,
    pub force_gpu_name: Option<String>,
    pub compare_cpu_gpu: bool,
    pub gpu_dump_intermediates: bool,
    pub gpu_benchmark: bool,
    pub tile_size: Option<String>,
    pub tile_halo: Option<String>,
    pub config: Option<PathBuf>,
}

impl Default for InversionDiagnosticsRequest {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            base_area: None,
            image_area: None,
            crop: None,
            input_mode: Some(InputModeArg::RgbLinear),
            cfa_pattern: None,
            channel_order: ChannelOrderArg::default(),
            try_all_channel_orders: false,
            black_level: LevelArg::Auto,
            white_level: LevelArg::Auto,
            bit_depth: BitDepthArg::Auto,
            epsilon: 1.0e-6,
            black_percentile: 0.5,
            white_percentile: 99.5,
            exclude_areas: Vec::new(),
            exclude_mask: None,
            save_float_arrays: false,
            zip: false,
            overwrite: false,
            legacy_compare: false,
            legacy_k: 1.0,
            render_preset: None,
            render_contrast: None,
            render_saturation: None,
            tone_curve: None,
            gamut_mode: None,
            wb_density_policy: None,
            noise_preset: None,
            luma_denoise_strength: None,
            chroma_denoise_strength: None,
            denoise_radius: None,
            denoise_spatial_sigma: None,
            denoise_range_sigma: None,
            edge_protection: None,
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
            compare_cpu_gpu: false,
            gpu_dump_intermediates: false,
            gpu_benchmark: false,
            tile_size: None,
            tile_halo: None,
            config: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectArg {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputModeArg {
    Bayer,
    Pack4,
    RgbLinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CfaPatternArg {
    RGGB,
    BGGR,
    GRBG,
    GBRG,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelOrderArg(pub [Pack4Channel; 4]);

impl Default for ChannelOrderArg {
    fn default() -> Self {
        Self([
            Pack4Channel::R,
            Pack4Channel::G1,
            Pack4Channel::G2,
            Pack4Channel::B,
        ])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pack4Channel {
    R,
    G1,
    G2,
    B,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LevelArg {
    Auto,
    Values(Vec<f32>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitDepthArg {
    Auto,
    Bits(u16),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConfigFile {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    base_area: Option<RectArg>,
    image_area: Option<RectArg>,
    crop: Option<RectArg>,
    input_mode: Option<InputModeArg>,
    cfa_pattern: Option<CfaPatternArg>,
    channel_order: Option<ChannelOrderArg>,
    try_all_channel_orders: Option<bool>,
    black_level: Option<LevelArg>,
    white_level: Option<LevelArg>,
    bit_depth: Option<BitDepthArg>,
    epsilon: Option<f32>,
    black_percentile: Option<f32>,
    white_percentile: Option<f32>,
    exclude_areas: Option<Vec<RectArg>>,
    exclude_mask: Option<PathBuf>,
    save_float_arrays: Option<bool>,
    zip: Option<bool>,
    overwrite: Option<bool>,
    legacy_compare: Option<bool>,
    legacy_k: Option<f32>,
    render_preset: Option<String>,
    render_contrast: Option<f32>,
    render_saturation: Option<f32>,
    tone_curve: Option<String>,
    gamut_mode: Option<String>,
    wb_density_policy: Option<String>,
    noise_preset: Option<String>,
    luma_denoise_strength: Option<f32>,
    chroma_denoise_strength: Option<f32>,
    denoise_radius: Option<u32>,
    denoise_spatial_sigma: Option<f32>,
    denoise_range_sigma: Option<f32>,
    edge_protection: Option<f32>,
    gpu_mode: Option<String>,
    use_gpu_display: Option<bool>,
    use_gpu_processing: Option<bool>,
    use_gpu_export: Option<bool>,
    processing_backend: Option<String>,
    export_backend: Option<String>,
    display_backend: Option<String>,
    gpu_index: Option<usize>,
    prefer_high_performance_gpu: Option<bool>,
    force_gpu_name: Option<String>,
    compare_cpu_gpu: Option<bool>,
    gpu_dump_intermediates: Option<bool>,
    gpu_benchmark: Option<bool>,
    tile_size: Option<String>,
    tile_halo: Option<String>,
}

#[derive(Debug, Clone)]
struct EffectiveArgs {
    input: PathBuf,
    output: PathBuf,
    base_area: RectArg,
    image_area: RectArg,
    crop: Option<RectArg>,
    input_mode: InputModeArg,
    cfa_pattern: Option<CfaPatternArg>,
    channel_order: ChannelOrderArg,
    try_all_channel_orders: bool,
    black_level: LevelArg,
    white_level: LevelArg,
    bit_depth: BitDepthArg,
    epsilon: f32,
    black_percentile: f32,
    white_percentile: f32,
    exclude_areas: Vec<RectArg>,
    exclude_mask: Option<PathBuf>,
    save_float_arrays: bool,
    zip: bool,
    overwrite: bool,
    legacy_compare: bool,
    legacy_k: f32,
    render_settings: PositiveRenderSettings,
    wb_density_policy: WhiteBalanceDensityPolicy,
    noise_settings: FilmNoiseReductionSettings,
    gpu_config: GpuSelectionConfig,
    compare_cpu_gpu: bool,
    gpu_dump_intermediates: bool,
    gpu_benchmark: bool,
    config: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, Copy)]
struct Levels {
    black: [f32; 3],
    white: [f32; 3],
    black_source: &'static str,
    white_source: &'static str,
    bit_depth: u16,
    bit_depth_source: &'static str,
}

#[derive(Debug, Clone)]
struct ExcludeMask {
    width: u32,
    data: Vec<bool>,
}

#[derive(Debug, Clone)]
struct DiagnosticArrays {
    s: ImageBuffer,
    t: ImageBuffer,
    d: ImageBuffer,
    y: ImageBuffer,
    p_unclipped: ImageBuffer,
    p: ImageBuffer,
    p_denoised: ImageBuffer,
    p_tone: ImageBuffer,
    p_saturated: ImageBuffer,
    p_gamut_mapped: ImageBuffer,
    clip_warning: ImageBuffer,
    roi_overlay: ImageBuffer,
}

#[derive(Debug, Clone, Serialize)]
struct ChannelStats {
    min: f32,
    p0_1: f32,
    p0_5: f32,
    p1: f32,
    p5: f32,
    median: f32,
    p95: f32,
    p99: f32,
    p99_5: f32,
    p99_9: f32,
    max: f32,
    mean: f32,
    std: f32,
}

#[derive(Debug, Clone, Serialize)]
struct PerChannelStats {
    r: ChannelStats,
    g: ChannelStats,
    b: ChannelStats,
}

#[derive(Debug, Clone, Serialize)]
struct DiagnosticsJson {
    input: serde_json::Value,
    levels: serde_json::Value,
    raw_stats: serde_json::Value,
    s_stats: serde_json::Value,
    base: serde_json::Value,
    t_stats: serde_json::Value,
    d_stats: serde_json::Value,
    y_stats: serde_json::Value,
    tone: serde_json::Value,
    noise_reduction: serde_json::Value,
    render: serde_json::Value,
    gpu: serde_json::Value,
    performance: serde_json::Value,
    cpu_gpu_compare: serde_json::Value,
    processing_flags: serde_json::Value,
    preview_rendering: serde_json::Value,
    warnings: Vec<String>,
    fatal_errors: Vec<String>,
}

pub fn run_inversion_diagnostics(cli_args: InversionDiagnosticsRequest) -> DynResult<()> {
    let total_start = Instant::now();
    let mut performance = GpuPerformanceTimings::default();
    let args = effective_args(cli_args)?;
    prepare_output_dir(&args.output, args.overwrite)?;

    let mut warnings = Vec::new();
    if args.gpu_dump_intermediates {
        warnings.push(
            "gpu-dump-intermediates was requested, but phase 1 uses CPU intermediates only."
                .to_string(),
        );
    }
    if args.gpu_benchmark {
        warnings.push(
            "gpu-benchmark was requested; phase 1 records CPU reference timings only.".to_string(),
        );
    }
    let load_start = Instant::now();
    let source = load_image(&args.input)?;
    performance.load_ms = duration_ms(load_start.elapsed());
    performance.decode_ms = performance.load_ms;
    let input_width = source.width();
    let input_height = source.height();
    let gpu_diagnostics = select_processing_backend(
        &args.gpu_config,
        input_width,
        input_height,
        args.noise_settings.denoise_radius,
    );
    if gpu_diagnostics.fallback_used {
        warnings.push(gpu_diagnostics.fallback_reason.clone());
    }
    let crop_abs = args.crop.unwrap_or(RectArg {
        x: 0,
        y: 0,
        width: input_width,
        height: input_height,
    });
    let crop_abs = validate_rect(crop_abs, input_width, input_height, "crop")?;
    let cropped = crop_image(&source, crop_abs);

    if args.input_mode != InputModeArg::RgbLinear {
        warnings.push(format!(
            "Requested input-mode={:?}, but this CLI uses the existing loader output, which is demosaiced RGB f32. CFA/pack4 diagnostics are logged as requested metadata only.",
            args.input_mode
        ));
    }

    let base_rect = local_rect(args.base_area, crop_abs, "base-area")?;
    let image_rect = local_rect(args.image_area, crop_abs, "image-area")?;
    let exclude_rects: Vec<Rect> = args
        .exclude_areas
        .iter()
        .map(|rect| local_rect(*rect, crop_abs, "exclude-area"))
        .collect::<Result<_, _>>()?;
    let exclude_mask = build_exclude_mask(
        cropped.width(),
        cropped.height(),
        &exclude_rects,
        args.exclude_mask.as_deref(),
        &mut warnings,
    )?;

    validate_region_relationships(base_rect, image_rect, &exclude_mask, &mut warnings)?;

    let levels = resolve_levels(&source, &args)?;
    if levels
        .white
        .iter()
        .zip(levels.black.iter())
        .any(|(white, black)| white <= black)
    {
        return Err("white_level <= black_level".into());
    }

    let raw_stats = count_raw_level_events(&cropped, &levels);
    let normalize_start = Instant::now();
    let s = normalize_black_white(&cropped, &levels);
    performance.normalize_ms = duration_ms(normalize_start.elapsed());
    let s_stats = count_s_events(&s);
    let base_start = Instant::now();
    let base = estimate_base_median(&s, base_rect, &exclude_mask)?;
    performance.base_estimation_ms = duration_ms(base_start.elapsed());
    if base.pixel_count < WARN_SMALL_ROI_PIXELS {
        warnings.push(format!(
            "base-area has only {} valid pixels; use at least several hundred pixels when possible.",
            base.pixel_count
        ));
    }
    if base
        .rgb
        .iter()
        .any(|value| !value.is_finite() || *value <= args.epsilon)
    {
        return Err("base-area produced an invalid or near-zero base channel".into());
    }
    if base.mad.iter().any(|value| *value > 0.08) {
        warnings.push("base-area variation is high; black frame, sprocket hole, dust, or image content may be mixed in.".to_string());
    }

    let mut core_config = RegionNegativeConfig::new(
        normalized_region(image_rect, s.width(), s.height()),
        base.rgb,
    );
    core_config.density.density_black_percentile = args.black_percentile;
    core_config.density.density_white_percentile = args.white_percentile;
    core_config.density.use_per_channel_density_range = true;
    core_config.density.render_preset = args.render_settings.preset;
    core_config.density.render_contrast = args.render_settings.render_contrast;
    core_config.density.render_saturation = args.render_settings.render_saturation;
    core_config.density.tone_curve_mode = args.render_settings.tone_curve_mode;
    core_config.density.gamut_mode = args.render_settings.gamut_mode;
    core_config.density.output_transfer = args.render_settings.output_transfer;
    core_config.density.wb_density_policy = args.wb_density_policy;
    core_config.density.noise_preset = args.noise_settings.preset;
    core_config.density.luma_denoise_strength = args.noise_settings.luma_denoise_strength;
    core_config.density.chroma_denoise_strength = args.noise_settings.chroma_denoise_strength;
    core_config.density.denoise_radius = args.noise_settings.denoise_radius;
    core_config.density.denoise_spatial_sigma = args.noise_settings.denoise_spatial_sigma;
    core_config.density.denoise_range_sigma = args.noise_settings.denoise_range_sigma;
    core_config.density.edge_protection = args.noise_settings.edge_protection;
    let core = invert_color_negative_density(&s, &core_config)?;
    performance.density_log_ms = core.timings.density_log_ms;
    performance.density_mapping_ms = core.timings.density_mapping_ms;
    performance.noise_reduction_ms = core.timings.noise_reduction_ms;
    performance.render_ms = core.timings.render_ms;
    performance.srgb_encode_ms = 0;

    let t = core.t;
    let t_stats = count_t_events(&t);
    if t_stats.t_le_zero_ratio > 1.0 {
        warnings.push(format!(
            "T<=0 is high ({:.2}%). Check black level and base-area.",
            t_stats.t_le_zero_ratio
        ));
    }
    if t_stats.t_gt_one_ratio > 20.0 {
        warnings.push(format!(
            "T>1 is high ({:.2}%). The base sample may be too dark or illumination is uneven.",
            t_stats.t_gt_one_ratio
        ));
    }

    let d = core.d;
    let base_d_median = median_rgb_for_rect(&d, base_rect, &exclude_mask)?;
    if base_d_median
        .iter()
        .copied()
        .map(f32::abs)
        .fold(0.0, f32::max)
        > 0.08
    {
        warnings.push(format!(
            "base-area D median is not near zero: R {:.3}, G {:.3}, B {:.3}.",
            base_d_median[0], base_d_median[1], base_d_median[2]
        ));
    }

    let y = compute_luma_image(&d);
    let percentile_start = Instant::now();
    let y_values = values_for_rect(&y, image_rect, &exclude_mask, 0)?;
    let black_point = percentile(y_values.clone(), args.black_percentile);
    let white_point = percentile(y_values.clone(), args.white_percentile);
    performance.percentile_ms = duration_ms(percentile_start.elapsed());
    if white_point <= black_point {
        return Err("black_point >= white_point".into());
    }
    if white_point - black_point < 0.05 {
        warnings
            .push("D-luma black/white range is very small; image-area may be wrong.".to_string());
    }
    let channel_range = ChannelDensityRange {
        black: core.diagnostics.per_channel_black_points,
        white: core.diagnostics.per_channel_white_points,
    };
    let p_unclipped = core.p_unclamped;
    let p = core.p_linear;
    let p_denoised = core.p_denoised;
    let p_tone = core.p_tone;
    let p_saturated = core.p_saturated;
    let p_gamut_mapped = core.p_gamut_mapped;
    let final_srgb = core.final_srgb;
    warnings.extend(core.noise_diagnostics.warnings.clone());
    warnings.extend(core.render_diagnostics.warnings.clone());
    let clip = clip_stats_for_rect(&p_unclipped, image_rect, &exclude_mask);
    if clip.white_clip_ratio > 10.0 {
        warnings.push(format!(
            "white clipping is high ({:.2}%). Check image-area and white percentile.",
            clip.white_clip_ratio
        ));
    }
    if clip.black_clip_ratio > 10.0 {
        warnings.push(format!(
            "black clipping is high ({:.2}%). Check image-area and black percentile.",
            clip.black_clip_ratio
        ));
    }

    let clip_warning = build_clip_warning_image(&cropped, &levels, &t, &p_unclipped);
    let roi_overlay = build_roi_overlay(&s, base_rect, image_rect, &exclude_rects);
    let arrays = DiagnosticArrays {
        s,
        t,
        d,
        y,
        p_unclipped,
        p,
        p_denoised,
        p_tone,
        p_saturated,
        p_gamut_mapped,
        clip_warning,
        roi_overlay,
    };
    let cpu_gpu_compare = run_cpu_gpu_density_compare(
        &args,
        &arrays.s,
        &arrays.d,
        &arrays.p,
        &arrays.p_denoised,
        &arrays.p_gamut_mapped,
        &final_srgb,
        channel_range,
        base.rgb,
        core_config.density,
        &mut warnings,
    );

    let encode_start = Instant::now();
    write_png_8bit_exact(
        &display_passthrough(&arrays.s),
        &args.output.join("01_raw_normalized_S.png"),
    )?;
    write_png_8bit_exact(
        &display_passthrough(&arrays.t),
        &args.output.join("02_base_corrected_T.png"),
    )?;
    let d_display = display_from_range(&arrays.d, black_point, white_point);
    write_png_8bit_exact(&d_display, &args.output.join("03_density_D.png"))?;
    let y_display = display_from_range(&arrays.y, black_point, white_point);
    write_png_8bit_exact(&y_display, &args.output.join("04_mono_Y.png"))?;
    let common_luma_preview = map_density_to_positive(&arrays.d, black_point, white_point).1;
    write_png_8bit_exact(
        &common_luma_preview,
        &args.output.join("05_preview_P_common_luma_reference.png"),
    )?;
    write_png_8bit_exact(
        &arrays.clip_warning,
        &args.output.join("06_clip_warning.png"),
    )?;
    write_png_8bit_exact(&arrays.roi_overlay, &args.output.join("07_roi_overlay.png"))?;
    write_png_8bit_exact(
        &arrays.p,
        &args
            .output
            .join("08_preview_per_channel_density_balance.png"),
    )?;
    write_png_8bit_exact(&final_srgb, &args.output.join("11_final_srgb.png"))?;
    let neutral_render =
        render_positive_from_linear(&arrays.p_denoised, &PositiveRenderSettings::neutral())?;
    let mut contrast_only = PositiveRenderSettings::standard();
    contrast_only.render_saturation = 1.0;
    let contrast_render = render_positive_from_linear(&arrays.p_denoised, &contrast_only)?;
    let mut saturation_only = PositiveRenderSettings::neutral();
    saturation_only.render_saturation = PositiveRenderSettings::standard().render_saturation;
    saturation_only.gamut_mode = GamutMode::DesaturateToFit;
    let saturation_render = render_positive_from_linear(&arrays.p_denoised, &saturation_only)?;
    let standard_render =
        render_positive_from_linear(&arrays.p_denoised, &PositiveRenderSettings::standard())?;
    let punchy_render =
        render_positive_from_linear(&arrays.p_denoised, &PositiveRenderSettings::punchy())?;
    write_png_8bit_exact(
        &neutral_render.final_srgb,
        &args.output.join("12_render_neutral_srgb.png"),
    )?;
    write_png_8bit_exact(
        &contrast_render.final_srgb,
        &args.output.join("13_render_contrast_only_srgb.png"),
    )?;
    write_png_8bit_exact(
        &saturation_render.final_srgb,
        &args.output.join("14_render_saturation_only_srgb.png"),
    )?;
    write_png_8bit_exact(
        &standard_render.final_srgb,
        &args.output.join("15_render_standard_srgb.png"),
    )?;
    write_png_8bit_exact(
        &punchy_render.final_srgb,
        &args.output.join("16_render_punchy_srgb.png"),
    )?;
    write_png_8bit_exact(
        &build_gamut_warning_image(&arrays.p_saturated),
        &args.output.join("17_gamut_warning.png"),
    )?;
    write_noise_diagnostics_images(&args.output, &arrays.p, &args.noise_settings)?;

    if args.save_float_arrays {
        write_float_arrays(&args.output, &arrays)?;
    }

    if args.legacy_compare {
        write_legacy_compare(&args, &arrays.s, base.rgb, image_rect)?;
        warnings.push("Legacy comparison was enabled. It is verification-only and not the recommended density path.".to_string());
    }
    if args.try_all_channel_orders {
        write_pack4_order_comparison(&args.output)?;
        warnings.push("try-all-channel-orders wrote placeholder pack4 order logs; current loader input is RGB f32, not raw pack4 planes.".to_string());
    }
    performance.encode_output_ms = duration_ms(encode_start.elapsed());
    performance.download_or_copy_ms = 0;
    performance.upload_ms = 0;
    performance.total_ms = duration_ms(total_start.elapsed());

    let diagnostics = build_diagnostics_json(
        &args,
        &source,
        &cropped,
        crop_abs,
        base_rect,
        image_rect,
        &exclude_rects,
        levels,
        raw_stats,
        s_stats,
        base,
        &arrays,
        base_d_median,
        black_point,
        white_point,
        channel_range,
        clip,
        gpu_diagnostics,
        performance,
        cpu_gpu_compare,
        warnings.clone(),
    );
    write_json(&args.output.join("diagnostics.json"), &diagnostics)?;
    write_json(
        &args.output.join("settings.json"),
        &settings_json(&args, levels, crop_abs),
    )?;
    write_report(&args.output.join("report.md"), &diagnostics)?;

    if args.zip {
        let zip_path = args.output.with_extension("zip");
        write_stored_zip(&args.output, &zip_path)?;
    }

    Ok(())
}

fn effective_args(cli: InversionDiagnosticsRequest) -> DynResult<EffectiveArgs> {
    let config = if let Some(path) = cli.config.as_ref() {
        let file = File::open(path)?;
        Some(serde_json::from_reader::<_, ConfigFile>(file)?)
    } else {
        None
    };
    let cfg = config.as_ref();
    let required = |name: &str| format!("missing required --{name} or config.{name}");
    let render_settings = resolve_render_settings(&cli, cfg)?;
    let wb_density_policy = resolve_wb_density_policy(&cli, cfg)?;
    let noise_settings = resolve_noise_settings(&cli, cfg)?;
    let gpu_config = resolve_gpu_config(&cli, cfg)?;
    Ok(EffectiveArgs {
        input: cli
            .input
            .or_else(|| cfg.and_then(|c| c.input.clone()))
            .ok_or_else(|| required("input"))?,
        output: cli
            .output
            .or_else(|| cfg.and_then(|c| c.output.clone()))
            .ok_or_else(|| required("output"))?,
        base_area: cli
            .base_area
            .or_else(|| cfg.and_then(|c| c.base_area))
            .ok_or_else(|| required("base-area"))?,
        image_area: cli
            .image_area
            .or_else(|| cfg.and_then(|c| c.image_area))
            .ok_or_else(|| required("image-area"))?,
        crop: cli.crop.or_else(|| cfg.and_then(|c| c.crop)),
        input_mode: cli
            .input_mode
            .or_else(|| cfg.and_then(|c| c.input_mode))
            .unwrap_or(InputModeArg::RgbLinear),
        cfa_pattern: cli.cfa_pattern.or_else(|| cfg.and_then(|c| c.cfa_pattern)),
        channel_order: cli
            .channel_order
            .clone()
            .or_else_config(cfg.and_then(|c| c.channel_order.clone())),
        try_all_channel_orders: cli.try_all_channel_orders
            || cfg.and_then(|c| c.try_all_channel_orders).unwrap_or(false),
        black_level: prefer_level(cli.black_level, cfg.and_then(|c| c.black_level.clone())),
        white_level: prefer_level(cli.white_level, cfg.and_then(|c| c.white_level.clone())),
        bit_depth: prefer_bit_depth(cli.bit_depth, cfg.and_then(|c| c.bit_depth.clone())),
        epsilon: if (cli.epsilon - 1.0e-6).abs() > f32::EPSILON {
            cli.epsilon
        } else {
            cfg.and_then(|c| c.epsilon).unwrap_or(cli.epsilon)
        },
        black_percentile: if (cli.black_percentile - 0.5).abs() > f32::EPSILON {
            cli.black_percentile
        } else {
            cfg.and_then(|c| c.black_percentile)
                .unwrap_or(cli.black_percentile)
        },
        white_percentile: if (cli.white_percentile - 99.5).abs() > f32::EPSILON {
            cli.white_percentile
        } else {
            cfg.and_then(|c| c.white_percentile)
                .unwrap_or(cli.white_percentile)
        },
        exclude_areas: if !cli.exclude_areas.is_empty() {
            cli.exclude_areas
        } else {
            cfg.and_then(|c| c.exclude_areas.clone())
                .unwrap_or_default()
        },
        exclude_mask: cli
            .exclude_mask
            .or_else(|| cfg.and_then(|c| c.exclude_mask.clone())),
        save_float_arrays: cli.save_float_arrays
            || cfg.and_then(|c| c.save_float_arrays).unwrap_or(false),
        zip: cli.zip || cfg.and_then(|c| c.zip).unwrap_or(false),
        overwrite: cli.overwrite || cfg.and_then(|c| c.overwrite).unwrap_or(false),
        legacy_compare: cli.legacy_compare || cfg.and_then(|c| c.legacy_compare).unwrap_or(false),
        legacy_k: if (cli.legacy_k - 1.0).abs() > f32::EPSILON {
            cli.legacy_k
        } else {
            cfg.and_then(|c| c.legacy_k).unwrap_or(cli.legacy_k)
        },
        render_settings,
        wb_density_policy,
        noise_settings,
        gpu_config,
        compare_cpu_gpu: cli.compare_cpu_gpu
            || cfg.and_then(|c| c.compare_cpu_gpu).unwrap_or(false),
        gpu_dump_intermediates: cli.gpu_dump_intermediates
            || cfg.and_then(|c| c.gpu_dump_intermediates).unwrap_or(false),
        gpu_benchmark: cli.gpu_benchmark || cfg.and_then(|c| c.gpu_benchmark).unwrap_or(false),
        config: cli.config,
    })
}

fn resolve_render_settings(
    cli: &InversionDiagnosticsRequest,
    cfg: Option<&ConfigFile>,
) -> DynResult<PositiveRenderSettings> {
    let preset = cli
        .render_preset
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.render_preset.as_deref()))
        .map(parse_render_preset)
        .transpose()?
        .unwrap_or(RenderPreset::Standard);
    let mut settings = preset.settings();
    if let Some(value) = cli
        .render_contrast
        .or_else(|| cfg.and_then(|c| c.render_contrast))
    {
        settings.render_contrast = value;
    }
    if let Some(value) = cli
        .render_saturation
        .or_else(|| cfg.and_then(|c| c.render_saturation))
    {
        settings.render_saturation = value;
    }
    if let Some(value) = cli
        .tone_curve
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.tone_curve.as_deref()))
    {
        settings.tone_curve_mode = parse_tone_curve(value)?;
    }
    if let Some(value) = cli
        .gamut_mode
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.gamut_mode.as_deref()))
    {
        settings.gamut_mode = parse_gamut_mode(value)?;
    }
    Ok(settings)
}

fn parse_render_preset(value: &str) -> DynResult<RenderPreset> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "neutral" => Ok(RenderPreset::Neutral),
        "linear_flat" => Ok(RenderPreset::LinearFlat),
        "linear_deep" => Ok(RenderPreset::LinearDeep),
        "lab_soft" => Ok(RenderPreset::LabSoft),
        "standard" => Ok(RenderPreset::Standard),
        "lab_hard" => Ok(RenderPreset::LabHard),
        "cinematic_flat" => Ok(RenderPreset::CinematicFlat),
        "cinematic_rich" => Ok(RenderPreset::CinematicRich),
        "punchy" => Ok(RenderPreset::Punchy),
        _ => Err(format!("invalid render preset: {value}").into()),
    }
}

fn parse_tone_curve(value: &str) -> DynResult<ToneCurveMode> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "none" => Ok(ToneCurveMode::None),
        "linear_contrast" => Ok(ToneCurveMode::LinearContrast),
        "logit_s_curve" => Ok(ToneCurveMode::LogitSCurve),
        _ => Err(format!("invalid tone curve: {value}").into()),
    }
}

fn parse_gamut_mode(value: &str) -> DynResult<GamutMode> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "clip" => Ok(GamutMode::Clip),
        "desaturate_to_fit" => Ok(GamutMode::DesaturateToFit),
        _ => Err(format!("invalid gamut mode: {value}").into()),
    }
}

fn resolve_wb_density_policy(
    cli: &InversionDiagnosticsRequest,
    cfg: Option<&ConfigFile>,
) -> DynResult<WhiteBalanceDensityPolicy> {
    cli.wb_density_policy
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.wb_density_policy.as_deref()))
        .map(parse_wb_density_policy)
        .transpose()
        .map(|value| value.unwrap_or(WhiteBalanceDensityPolicy::NeutralDensity))
}

fn parse_wb_density_policy(value: &str) -> DynResult<WhiteBalanceDensityPolicy> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "neutral_density" => Ok(WhiteBalanceDensityPolicy::NeutralDensity),
        "add_density" => Ok(WhiteBalanceDensityPolicy::AddDensity),
        "subtract_density" => Ok(WhiteBalanceDensityPolicy::SubtractDensity),
        _ => Err(format!("invalid WB density policy: {value}").into()),
    }
}

fn resolve_noise_settings(
    cli: &InversionDiagnosticsRequest,
    cfg: Option<&ConfigFile>,
) -> DynResult<FilmNoiseReductionSettings> {
    let preset = cli
        .noise_preset
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.noise_preset.as_deref()))
        .map(parse_noise_preset)
        .transpose()?
        .unwrap_or(NoisePreset::ChromaLight);
    let mut settings = preset.settings();
    if let Some(value) = cli
        .luma_denoise_strength
        .or_else(|| cfg.and_then(|c| c.luma_denoise_strength))
    {
        settings.luma_denoise_strength = value;
    }
    if let Some(value) = cli
        .chroma_denoise_strength
        .or_else(|| cfg.and_then(|c| c.chroma_denoise_strength))
    {
        settings.chroma_denoise_strength = value;
    }
    if let Some(value) = cli
        .denoise_radius
        .or_else(|| cfg.and_then(|c| c.denoise_radius))
    {
        settings.denoise_radius = value;
    }
    if let Some(value) = cli
        .denoise_spatial_sigma
        .or_else(|| cfg.and_then(|c| c.denoise_spatial_sigma))
    {
        settings.denoise_spatial_sigma = value;
    }
    if let Some(value) = cli
        .denoise_range_sigma
        .or_else(|| cfg.and_then(|c| c.denoise_range_sigma))
    {
        settings.denoise_range_sigma = value;
    }
    if let Some(value) = cli
        .edge_protection
        .or_else(|| cfg.and_then(|c| c.edge_protection))
    {
        settings.edge_protection = value;
    }
    Ok(settings)
}

fn resolve_gpu_config(
    cli: &InversionDiagnosticsRequest,
    cfg: Option<&ConfigFile>,
) -> DynResult<GpuSelectionConfig> {
    let default = GpuSelectionConfig::default();
    let gpu_mode = cli
        .gpu_mode
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.gpu_mode.as_deref()))
        .map(str::parse::<GpuMode>)
        .transpose()?
        .unwrap_or(default.gpu_mode);
    let processing_backend = cli
        .processing_backend
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.processing_backend.as_deref()))
        .map(str::parse::<GpuApiBackend>)
        .transpose()?
        .unwrap_or(default.processing_backend);
    let export_backend = cli
        .export_backend
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.export_backend.as_deref()))
        .map(str::parse::<GpuApiBackend>)
        .transpose()?
        .unwrap_or(default.export_backend);
    let display_backend = cli
        .display_backend
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.display_backend.as_deref()))
        .map(str::parse::<GpuApiBackend>)
        .transpose()?
        .unwrap_or(default.display_backend);
    let tile_size = cli
        .tile_size
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.tile_size.as_deref()))
        .map(str::parse::<TileSizeSetting>)
        .transpose()?
        .unwrap_or(default.tile_size);
    let tile_halo = cli
        .tile_halo
        .as_deref()
        .or_else(|| cfg.and_then(|c| c.tile_halo.as_deref()))
        .map(str::parse::<TileHaloSetting>)
        .transpose()?
        .unwrap_or(default.tile_halo);

    Ok(GpuSelectionConfig {
        gpu_mode,
        use_gpu_display: cli
            .use_gpu_display
            .or_else(|| cfg.and_then(|c| c.use_gpu_display))
            .unwrap_or(default.use_gpu_display),
        use_gpu_processing: cli
            .use_gpu_processing
            .or_else(|| cfg.and_then(|c| c.use_gpu_processing))
            .unwrap_or(default.use_gpu_processing),
        use_gpu_export: cli
            .use_gpu_export
            .or_else(|| cfg.and_then(|c| c.use_gpu_export))
            .unwrap_or(default.use_gpu_export),
        debug_gpu_identity: default.debug_gpu_identity,
        processing_backend,
        export_backend,
        display_backend,
        gpu_index: cli.gpu_index.or_else(|| cfg.and_then(|c| c.gpu_index)),
        selected_d3d12_identity: default.selected_d3d12_identity,
        selected_cuda_identity: default.selected_cuda_identity,
        prefer_high_performance_gpu: cli
            .prefer_high_performance_gpu
            .or_else(|| cfg.and_then(|c| c.prefer_high_performance_gpu))
            .unwrap_or(default.prefer_high_performance_gpu),
        force_gpu_name: cli
            .force_gpu_name
            .clone()
            .or_else(|| cfg.and_then(|c| c.force_gpu_name.clone())),
        tile_size,
        tile_halo,
    })
}

fn parse_noise_preset(value: &str) -> DynResult<NoisePreset> {
    match value.to_ascii_lowercase().replace('-', "_").as_str() {
        "off" => Ok(NoisePreset::Off),
        "chroma_light" => Ok(NoisePreset::ChromaLight),
        "standard" => Ok(NoisePreset::Standard),
        "strong" => Ok(NoisePreset::Strong),
        _ => Err(format!("invalid noise preset: {value}").into()),
    }
}

trait ConfigChoice {
    fn or_else_config(self, fallback: Option<Self>) -> Self
    where
        Self: Sized;
}

impl ConfigChoice for ChannelOrderArg {
    fn or_else_config(self, fallback: Option<Self>) -> Self {
        if self.0
            == [
                Pack4Channel::R,
                Pack4Channel::G1,
                Pack4Channel::G2,
                Pack4Channel::B,
            ]
        {
            fallback.unwrap_or(self)
        } else {
            self
        }
    }
}

fn prefer_level(cli: LevelArg, config: Option<LevelArg>) -> LevelArg {
    match (&cli, config) {
        (LevelArg::Auto, Some(value)) => value,
        _ => cli,
    }
}

fn prefer_bit_depth(cli: BitDepthArg, config: Option<BitDepthArg>) -> BitDepthArg {
    match (&cli, config) {
        (BitDepthArg::Auto, Some(value)) => value,
        _ => cli,
    }
}

fn prepare_output_dir(path: &Path, overwrite: bool) -> DynResult<()> {
    if path.exists() {
        if !overwrite {
            return Err(format!(
                "output directory already exists: {} (use --overwrite)",
                path.display()
            )
            .into());
        }
        fs::remove_dir_all(path)?;
    }
    fs::create_dir_all(path)?;
    Ok(())
}

fn validate_rect(rect: RectArg, width: u32, height: u32, label: &str) -> DynResult<RectArg> {
    if rect.width == 0 || rect.height == 0 {
        return Err(format!("{label} width/height must be greater than zero").into());
    }
    if rect.x >= width
        || rect.y >= height
        || rect.x.saturating_add(rect.width) > width
        || rect.y.saturating_add(rect.height) > height
    {
        return Err(format!("{label} is outside image bounds").into());
    }
    Ok(rect)
}

fn local_rect(rect: RectArg, crop: RectArg, label: &str) -> DynResult<Rect> {
    let crop_x1 = crop.x.saturating_add(crop.width);
    let crop_y1 = crop.y.saturating_add(crop.height);
    let rect_x1 = rect.x.saturating_add(rect.width);
    let rect_y1 = rect.y.saturating_add(rect.height);
    if rect.x < crop.x || rect.y < crop.y || rect_x1 > crop_x1 || rect_y1 > crop_y1 {
        return Err(format!("{label} is outside crop").into());
    }
    Ok(Rect {
        x: rect.x - crop.x,
        y: rect.y - crop.y,
        width: rect.width,
        height: rect.height,
    })
}

fn normalized_region(rect: Rect, width: u32, height: u32) -> [f32; 4] {
    [
        rect.x as f32 / width.max(1) as f32,
        rect.y as f32 / height.max(1) as f32,
        rect.width as f32 / width.max(1) as f32,
        rect.height as f32 / height.max(1) as f32,
    ]
}

fn crop_image(input: &ImageBuffer, crop: RectArg) -> ImageBuffer {
    let mut output = ImageBuffer::new(crop.width, crop.height);
    for y in 0..crop.height {
        for x in 0..crop.width {
            let source = input.pixel(crop.x + x, crop.y + y);
            output.pixel_mut(x, y).copy_from_slice(source);
        }
    }
    output.color_space = input.color_space;
    output.metadata = input.metadata.clone();
    output
}

fn build_exclude_mask(
    width: u32,
    height: u32,
    rects: &[Rect],
    mask_path: Option<&Path>,
    warnings: &mut Vec<String>,
) -> DynResult<ExcludeMask> {
    let mut data = vec![false; width as usize * height as usize];
    for rect in rects {
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                data[y as usize * width as usize + x as usize] = true;
            }
        }
    }
    if let Some(path) = mask_path {
        let mask = load_image(path)?;
        if mask.width() != width || mask.height() != height {
            warnings.push(
                "exclude-mask dimensions do not match cropped image; mask ignored.".to_string(),
            );
        } else {
            for y in 0..height {
                for x in 0..width {
                    if luma(mask.pixel(x, y)) > 0.5 {
                        data[y as usize * width as usize + x as usize] = true;
                    }
                }
            }
        }
    }
    Ok(ExcludeMask { width, data })
}

fn validate_region_relationships(
    base: Rect,
    image: Rect,
    exclude: &ExcludeMask,
    warnings: &mut Vec<String>,
) -> DynResult<()> {
    if rect_pixel_count(base) < WARN_SMALL_ROI_PIXELS {
        warnings.push("base-area is small; estimate may be unstable.".to_string());
    }
    if rect_pixel_count(image) < WARN_SMALL_ROI_PIXELS {
        warnings.push("image-area is small; tone percentiles may be unstable.".to_string());
    }
    if rects_overlap(base, image) {
        return Err("base-area and image-area overlap; choose separate regions".into());
    }
    let image_excluded = excluded_ratio(image, exclude);
    if image_excluded > 40.0 {
        warnings.push(format!(
            "image-area is heavily excluded ({image_excluded:.2}%). Check ROI and exclude masks."
        ));
    }
    Ok(())
}

fn resolve_levels(input: &ImageBuffer, args: &EffectiveArgs) -> DynResult<Levels> {
    let (bit_depth, bit_depth_source) = match args.bit_depth {
        BitDepthArg::Bits(bits) => (bits, "manual"),
        BitDepthArg::Auto => (
            input.metadata.bit_depth.unwrap_or(16),
            "metadata_or_default",
        ),
    };
    let black = resolve_level(&args.black_level, bit_depth, [0.0; 3]);
    let white = resolve_level(&args.white_level, bit_depth, [1.0; 3]);
    Ok(Levels {
        black,
        white,
        black_source: if matches!(args.black_level, LevelArg::Auto) {
            "default"
        } else {
            "manual"
        },
        white_source: if matches!(args.white_level, LevelArg::Auto) {
            "default"
        } else {
            "manual"
        },
        bit_depth,
        bit_depth_source,
    })
}

fn resolve_level(spec: &LevelArg, bit_depth: u16, default: [f32; 3]) -> [f32; 3] {
    match spec {
        LevelArg::Auto => default,
        LevelArg::Values(values) => {
            let max_code = ((1u32 << bit_depth.min(16)) - 1) as f32;
            let normalize = |value: f32| if value > 1.0 { value / max_code } else { value };
            match values.len() {
                1 => [normalize(values[0]); 3],
                3 | 4 => [
                    normalize(values[0]),
                    normalize(values[1]),
                    normalize(values[2]),
                ],
                _ => default,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
struct RawStats {
    count_raw_le_black: usize,
    count_raw_ge_white: usize,
}

fn count_raw_level_events(input: &ImageBuffer, levels: &Levels) -> RawStats {
    let mut low = 0usize;
    let mut high = 0usize;
    for pixel in input.data().chunks_exact(3) {
        for (channel, value) in pixel.iter().enumerate() {
            if *value <= levels.black[channel] {
                low += 1;
            }
            if *value >= levels.white[channel] {
                high += 1;
            }
        }
    }
    RawStats {
        count_raw_le_black: low,
        count_raw_ge_white: high,
    }
}

fn normalize_black_white(input: &ImageBuffer, levels: &Levels) -> ImageBuffer {
    let mut output = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            target[channel] = (source[channel] - levels.black[channel])
                / (levels.white[channel] - levels.black[channel]);
        }
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

#[derive(Debug, Clone, Copy, Serialize)]
struct SStats {
    count_s_lt_0: usize,
    count_s_gt_1: usize,
    count_nan: usize,
    count_inf: usize,
}

fn count_s_events(input: &ImageBuffer) -> SStats {
    let mut stats = SStats {
        count_s_lt_0: 0,
        count_s_gt_1: 0,
        count_nan: 0,
        count_inf: 0,
    };
    for value in input.data() {
        if value.is_nan() {
            stats.count_nan += 1;
        } else if value.is_infinite() {
            stats.count_inf += 1;
        } else {
            if *value < 0.0 {
                stats.count_s_lt_0 += 1;
            }
            if *value > 1.0 {
                stats.count_s_gt_1 += 1;
            }
        }
    }
    stats
}

#[derive(Debug, Clone, Copy, Serialize)]
struct BaseEstimate {
    rgb: [f32; 3],
    mad: [f32; 3],
    pixel_count: usize,
}

fn estimate_base_median(
    input: &ImageBuffer,
    rect: Rect,
    exclude: &ExcludeMask,
) -> DynResult<BaseEstimate> {
    let mut channels = rect_channel_values(input, rect, exclude)?;
    let pixel_count = channels[0].len();
    if pixel_count < MIN_ROI_PIXELS {
        return Err("base-area has too few usable pixels".into());
    }
    let rgb = [
        percentile(std::mem::take(&mut channels[0]), 50.0),
        percentile(std::mem::take(&mut channels[1]), 50.0),
        percentile(std::mem::take(&mut channels[2]), 50.0),
    ];
    let values = rect_channel_values(input, rect, exclude)?;
    let mad = [
        median_absolute_deviation(values[0].clone(), rgb[0]),
        median_absolute_deviation(values[1].clone(), rgb[1]),
        median_absolute_deviation(values[2].clone(), rgb[2]),
    ];
    Ok(BaseEstimate {
        rgb,
        mad,
        pixel_count,
    })
}

#[allow(dead_code)]
fn compute_transmittance(input: &ImageBuffer, base: [f32; 3]) -> ImageBuffer {
    let mut output = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            target[channel] = source[channel] / base[channel];
        }
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

#[derive(Debug, Clone, Copy, Serialize)]
struct TStats {
    count_t_le_0: usize,
    count_t_gt_1: usize,
    count_nan: usize,
    count_inf: usize,
    t_le_zero_ratio: f32,
    t_gt_one_ratio: f32,
}

fn count_t_events(input: &ImageBuffer) -> TStats {
    let mut stats = TStats {
        count_t_le_0: 0,
        count_t_gt_1: 0,
        count_nan: 0,
        count_inf: 0,
        t_le_zero_ratio: 0.0,
        t_gt_one_ratio: 0.0,
    };
    let mut finite_count = 0usize;
    for value in input.data() {
        if value.is_nan() {
            stats.count_nan += 1;
        } else if value.is_infinite() {
            stats.count_inf += 1;
        } else {
            finite_count += 1;
            if *value <= 0.0 {
                stats.count_t_le_0 += 1;
            }
            if *value > 1.0 {
                stats.count_t_gt_1 += 1;
            }
        }
    }
    stats.t_le_zero_ratio = stats.count_t_le_0 as f32 * 100.0 / finite_count.max(1) as f32;
    stats.t_gt_one_ratio = stats.count_t_gt_1 as f32 * 100.0 / finite_count.max(1) as f32;
    stats
}

#[allow(dead_code)]
fn compute_density_log10(input: &ImageBuffer, epsilon: f32) -> ImageBuffer {
    let eps = epsilon.max(1.0e-12);
    let mut output = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let value = source[channel];
            target[channel] = if value.is_finite() {
                -value.max(eps).log10()
            } else {
                f32::NAN
            };
        }
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

fn compute_luma_image(input: &ImageBuffer) -> ImageBuffer {
    let mut output = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(output.data_mut().chunks_exact_mut(3))
    {
        let y = luma(source);
        target.copy_from_slice(&[y, y, y]);
    }
    output.color_space = ColorSpace::LinearRgb;
    output.metadata = input.metadata.clone();
    output
}

fn map_density_to_positive(
    input: &ImageBuffer,
    black: f32,
    white: f32,
) -> (ImageBuffer, ImageBuffer) {
    let mut unclipped = ImageBuffer::new(input.width(), input.height());
    let mut clipped = ImageBuffer::new(input.width(), input.height());
    let range = (white - black).max(1.0e-12);
    for ((source, target_unclipped), target_clipped) in input
        .data()
        .chunks_exact(3)
        .zip(unclipped.data_mut().chunks_exact_mut(3))
        .zip(clipped.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let value = (source[channel] - black) / range;
            target_unclipped[channel] = value;
            target_clipped[channel] = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    unclipped.color_space = ColorSpace::LinearRgb;
    clipped.color_space = ColorSpace::LinearRgb;
    (unclipped, clipped)
}

#[derive(Debug, Clone, Copy, Serialize)]
struct ChannelDensityRange {
    black: [f32; 3],
    white: [f32; 3],
}

#[allow(dead_code)]
fn density_channel_ranges(
    input: &ImageBuffer,
    rect: Rect,
    exclude: &ExcludeMask,
    args: &EffectiveArgs,
) -> DynResult<ChannelDensityRange> {
    let mut channels = [
        Vec::with_capacity(rect_pixel_count(rect)),
        Vec::with_capacity(rect_pixel_count(rect)),
        Vec::with_capacity(rect_pixel_count(rect)),
    ];
    for_each_rect_pixel(rect, |x, y| {
        if is_excluded(exclude, x, y) {
            return;
        }
        let pixel = input.pixel(x, y);
        for channel in 0..3 {
            let value = pixel[channel];
            if valid_density_level_sample(value) {
                channels[channel].push(value);
            }
        }
    });

    let mut black = [0.0; 3];
    let mut white = [0.0; 3];
    for channel in 0..3 {
        if channels[channel].len() < MIN_ROI_PIXELS {
            return Err("image-area does not contain enough valid density samples".into());
        }
        black[channel] = percentile(channels[channel].clone(), args.black_percentile);
        white[channel] = percentile(channels[channel].clone(), args.white_percentile);
        if white[channel] - black[channel] < 0.05 {
            white[channel] = black[channel] + 0.05;
        }
    }
    Ok(ChannelDensityRange { black, white })
}

#[allow(dead_code)]
fn map_density_to_positive_per_channel(
    input: &ImageBuffer,
    range: ChannelDensityRange,
) -> (ImageBuffer, ImageBuffer) {
    let mut unclipped = ImageBuffer::new(input.width(), input.height());
    let mut clipped = ImageBuffer::new(input.width(), input.height());
    for ((source, target_unclipped), target_clipped) in input
        .data()
        .chunks_exact(3)
        .zip(unclipped.data_mut().chunks_exact_mut(3))
        .zip(clipped.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let density_range = (range.white[channel] - range.black[channel]).max(1.0e-12);
            let value = (source[channel] - range.black[channel]) / density_range;
            target_unclipped[channel] = value;
            target_clipped[channel] = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    unclipped.color_space = ColorSpace::LinearRgb;
    clipped.color_space = ColorSpace::LinearRgb;
    (unclipped, clipped)
}

fn run_cpu_gpu_density_compare(
    args: &EffectiveArgs,
    source: &ImageBuffer,
    density: &ImageBuffer,
    cpu_p_linear: &ImageBuffer,
    cpu_p_denoised: &ImageBuffer,
    cpu_p_gamut_mapped: &ImageBuffer,
    cpu_final_srgb: &ImageBuffer,
    range: ChannelDensityRange,
    base_rgb: [f32; 3],
    density_settings: RegionDensitySettings,
    warnings: &mut Vec<String>,
) -> CpuGpuCompareDiagnostics {
    if !args.compare_cpu_gpu {
        return CpuGpuCompareDiagnostics::default();
    }
    let compare_dir = args.output.join("gpu_compare");
    if let Err(err) = fs::create_dir_all(&compare_dir) {
        warnings.push(format!(
            "CPU/GPU compare skipped: failed to create gpu_compare folder: {err}"
        ));
        return skipped_cpu_gpu_compare(format!("failed to create gpu_compare folder: {err}"));
    }
    let gpu = match run_gpu_full_density_pipeline(
        &args.gpu_config,
        source,
        [0.0, 0.0, 0.0],
        base_rgb,
        [
            density_settings.red_density_gain.clamp(0.25, 4.0),
            density_settings.green_density_gain.clamp(0.25, 4.0),
            density_settings.blue_density_gain.clamp(0.25, 4.0),
        ],
        density_settings.chroma_density_gain.clamp(0.5, 2.0),
        range.black,
        range.white,
        args.epsilon,
        &args.noise_settings,
        &args.render_settings,
    ) {
        Ok(value) => value,
        Err(err) => {
            warnings.push(format!("CPU/GPU compare skipped: {err}"));
            return skipped_cpu_gpu_compare(err);
        }
    };

    let d_stats = diff_stats(density, &gpu.density);
    let d_diff_image = build_abs_diff_image(density, &gpu.density, 32.0);
    if let Err(err) = write_png_8bit_exact(density, &compare_dir.join("cpu_D.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&gpu.density, &compare_dir.join("gpu_D.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&d_diff_image, &compare_dir.join("diff_D.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }

    let stats = diff_stats(cpu_p_linear, &gpu.p_linear);
    let diff_image = build_abs_diff_image(cpu_p_linear, &gpu.p_linear, 32.0);
    if let Err(err) = write_png_8bit_exact(cpu_p_linear, &compare_dir.join("cpu_P_linear.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&gpu.p_linear, &compare_dir.join("gpu_P_linear.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&diff_image, &compare_dir.join("diff_P_linear.png")) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }

    let noise_stats = diff_stats(cpu_p_denoised, &gpu.p_denoised);
    let noise_diff_image = build_abs_diff_image(cpu_p_denoised, &gpu.p_denoised, 32.0);
    if let Err(err) = write_png_8bit_exact(cpu_p_denoised, &compare_dir.join("cpu_P_denoised.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&gpu.p_denoised, &compare_dir.join("gpu_P_denoised.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) =
        write_png_8bit_exact(&noise_diff_image, &compare_dir.join("diff_P_denoised.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }

    let gamut_stats = diff_stats(cpu_p_gamut_mapped, &gpu.p_gamut_mapped);
    let gamut_diff_image = build_abs_diff_image(cpu_p_gamut_mapped, &gpu.p_gamut_mapped, 32.0);
    if let Err(err) = write_png_8bit_exact(
        cpu_p_gamut_mapped,
        &compare_dir.join("cpu_P_gamut_mapped.png"),
    ) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(
        &gpu.p_gamut_mapped,
        &compare_dir.join("gpu_P_gamut_mapped.png"),
    ) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(
        &gamut_diff_image,
        &compare_dir.join("diff_P_gamut_mapped.png"),
    ) {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }

    let final_stats = diff_stats(cpu_final_srgb, &gpu.final_srgb);
    let final_diff_image = build_abs_diff_image(cpu_final_srgb, &gpu.final_srgb, 32.0);
    if let Err(err) = write_png_8bit_exact(cpu_final_srgb, &compare_dir.join("cpu_final_srgb.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) = write_png_8bit_exact(&gpu.final_srgb, &compare_dir.join("gpu_final_srgb.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }
    if let Err(err) =
        write_png_8bit_exact(&final_diff_image, &compare_dir.join("diff_final_srgb.png"))
    {
        warnings.push(format!("CPU/GPU compare image write failed: {err}"));
    }

    let passed = d_stats.mean_abs_error <= 1.0e-5
        && d_stats.max_abs_error <= 1.0e-4
        && stats.mean_abs_error <= 1.0e-5
        && stats.max_abs_error <= 1.0e-4
        && noise_stats.mean_abs_error <= 5.0e-4
        && noise_stats.max_abs_error <= 2.0e-2
        && gamut_stats.mean_abs_error <= 5.0e-4
        && gamut_stats.max_abs_error <= 2.0e-2
        && final_stats.mean_abs_error <= 1.0e-4
        && final_stats.max_abs_error <= 2.0e-2;
    if !passed {
        warnings.push(format!(
            "CPU/GPU diff exceeded tolerance: D mean {:.8}, max {:.8}; P_linear mean {:.8}, max {:.8}; P_denoised mean {:.8}, max {:.8}; P_gamut_mapped mean {:.8}, max {:.8}; final_srgb mean {:.8}, max {:.8}.",
            d_stats.mean_abs_error,
            d_stats.max_abs_error,
            stats.mean_abs_error,
            stats.max_abs_error,
            noise_stats.mean_abs_error,
            noise_stats.max_abs_error,
            gamut_stats.mean_abs_error,
            gamut_stats.max_abs_error,
            final_stats.mean_abs_error,
            final_stats.max_abs_error
        ));
    }

    CpuGpuCompareDiagnostics {
        enabled: true,
        compared_stage: "D_normalize_base_log_P_linear_noise_render_single_dispatch_chain"
            .to_string(),
        backend: "d3d12".to_string(),
        adapter_name: gpu.device.name,
        mean_abs_error_final: final_stats.mean_abs_error,
        max_abs_error_final: final_stats.max_abs_error,
        p99_9_abs_error_final: final_stats.p99_9_abs_error,
        mean_abs_error_p_linear: stats.mean_abs_error,
        max_abs_error_p_linear: stats.max_abs_error,
        p99_9_abs_error_p_linear: stats.p99_9_abs_error,
        mean_abs_error_p_denoised: noise_stats.mean_abs_error,
        max_abs_error_p_denoised: noise_stats.max_abs_error,
        p99_9_abs_error_p_denoised: noise_stats.p99_9_abs_error,
        mean_abs_error_p_gamut_mapped: gamut_stats.mean_abs_error,
        max_abs_error_p_gamut_mapped: gamut_stats.max_abs_error,
        p99_9_abs_error_p_gamut_mapped: gamut_stats.p99_9_abs_error,
        mean_abs_error_d: d_stats.mean_abs_error,
        max_abs_error_d: d_stats.max_abs_error,
        passed,
        skipped_reason: None,
    }
}

fn skipped_cpu_gpu_compare(reason: String) -> CpuGpuCompareDiagnostics {
    CpuGpuCompareDiagnostics {
        enabled: true,
        compared_stage: "D_normalize_base_log_P_linear_noise_render_single_dispatch_chain"
            .to_string(),
        passed: true,
        skipped_reason: Some(reason),
        ..CpuGpuCompareDiagnostics::default()
    }
}

fn diff_stats(expected: &ImageBuffer, actual: &ImageBuffer) -> ImageDiffStats {
    if expected.width() != actual.width() || expected.height() != actual.height() {
        return ImageDiffStats {
            mean_abs_error: f32::INFINITY,
            max_abs_error: f32::INFINITY,
            p99_9_abs_error: f32::INFINITY,
        };
    }
    let mut errors: Vec<f32> = expected
        .data()
        .iter()
        .zip(actual.data().iter())
        .map(|(lhs, rhs)| (lhs - rhs).abs())
        .collect();
    errors.sort_by(|a, b| a.total_cmp(b));
    let sum: f32 = errors.iter().sum();
    let mean_abs_error = if errors.is_empty() {
        0.0
    } else {
        sum / errors.len() as f32
    };
    let max_abs_error = errors.last().copied().unwrap_or(0.0);
    let p99_9_index = if errors.is_empty() {
        0
    } else {
        ((errors.len() - 1) as f32 * 0.999).round() as usize
    };
    ImageDiffStats {
        mean_abs_error,
        max_abs_error,
        p99_9_abs_error: errors.get(p99_9_index).copied().unwrap_or(0.0),
    }
}

fn build_abs_diff_image(expected: &ImageBuffer, actual: &ImageBuffer, scale: f32) -> ImageBuffer {
    let mut out = ImageBuffer::new(expected.width(), expected.height());
    for ((lhs, rhs), target) in expected
        .data()
        .chunks_exact(3)
        .zip(actual.data().chunks_exact(3))
        .zip(out.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            target[channel] = ((lhs[channel] - rhs[channel]).abs() * scale).clamp(0.0, 1.0);
        }
    }
    out.color_space = ColorSpace::LinearRgb;
    out.metadata = expected.metadata.clone();
    out
}

#[allow(dead_code)]
fn valid_density_level_sample(value: f32) -> bool {
    value.is_finite() && value < MAX_DENSITY_FOR_LEVEL_ESTIMATION
}

#[derive(Debug, Clone, Copy, Serialize)]
struct ClipStats {
    black_clip_ratio: f32,
    white_clip_ratio: f32,
}

#[derive(Debug, Clone, Copy)]
struct ImageDiffStats {
    mean_abs_error: f32,
    max_abs_error: f32,
    p99_9_abs_error: f32,
}

fn clip_stats_for_rect(input: &ImageBuffer, rect: Rect, exclude: &ExcludeMask) -> ClipStats {
    let mut total = 0usize;
    let mut black = 0usize;
    let mut white = 0usize;
    for_each_rect_pixel(rect, |x, y| {
        if is_excluded(exclude, x, y) {
            return;
        }
        total += 1;
        let pixel = input.pixel(x, y);
        if pixel.iter().any(|value| *value < 0.0) {
            black += 1;
        }
        if pixel.iter().any(|value| *value > 1.0) {
            white += 1;
        }
    });
    ClipStats {
        black_clip_ratio: black as f32 * 100.0 / total.max(1) as f32,
        white_clip_ratio: white as f32 * 100.0 / total.max(1) as f32,
    }
}

fn build_clip_warning_image(
    raw: &ImageBuffer,
    levels: &Levels,
    t: &ImageBuffer,
    p: &ImageBuffer,
) -> ImageBuffer {
    let mut out = ImageBuffer::new(raw.width(), raw.height());
    for idx in 0..raw.pixel_count() {
        let r = &raw.data()[idx * 3..idx * 3 + 3];
        let tv = &t.data()[idx * 3..idx * 3 + 3];
        let pv = &p.data()[idx * 3..idx * 3 + 3];
        let color = if r.iter().enumerate().any(|(c, v)| *v <= levels.black[c]) {
            [0.0, 0.0, 1.0]
        } else if r.iter().enumerate().any(|(c, v)| *v >= levels.white[c]) {
            [1.0, 1.0, 1.0]
        } else if tv.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            [1.0, 0.0, 1.0]
        } else if tv.iter().any(|v| *v > 1.0) {
            [1.0, 1.0, 0.0]
        } else if pv.iter().any(|v| *v < 0.0) {
            [0.0, 1.0, 1.0]
        } else if pv.iter().any(|v| *v > 1.0) {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 0.0]
        };
        out.data_mut()[idx * 3..idx * 3 + 3].copy_from_slice(&color);
    }
    out.color_space = ColorSpace::LinearRgb;
    out
}

fn build_gamut_warning_image(input: &ImageBuffer) -> ImageBuffer {
    let mut out = ImageBuffer::new(input.width(), input.height());
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(out.data_mut().chunks_exact_mut(3))
    {
        let low = source
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0);
        let high = source
            .iter()
            .any(|value| !value.is_finite() || *value > 1.0);
        let color = match (low, high) {
            (true, true) => [1.0, 0.0, 1.0],
            (true, false) => [0.0, 0.4, 1.0],
            (false, true) => [1.0, 0.2, 0.0],
            (false, false) => [0.0, 0.0, 0.0],
        };
        target.copy_from_slice(&color);
    }
    out.color_space = ColorSpace::LinearRgb;
    out
}

fn write_noise_diagnostics_images(
    output: &Path,
    p_linear: &ImageBuffer,
    active_settings: &FilmNoiseReductionSettings,
) -> DynResult<()> {
    let off = reduce_film_noise(p_linear, &FilmNoiseReductionSettings::off())?;
    let off_render =
        render_positive_from_linear(&off.p_denoised, &PositiveRenderSettings::neutral())?;
    write_png_8bit_exact(&off_render.final_srgb, &output.join("18_noise_off.png"))?;

    let mut chroma_only = *active_settings;
    chroma_only.preset = NoisePreset::ChromaLight;
    chroma_only.luma_denoise_strength = 0.0;
    if chroma_only.chroma_denoise_strength <= 0.0 {
        chroma_only.chroma_denoise_strength =
            FilmNoiseReductionSettings::chroma_light().chroma_denoise_strength;
    }
    if chroma_only.denoise_radius == 0 {
        chroma_only.denoise_radius = 2;
    }
    let chroma = reduce_film_noise(p_linear, &chroma_only)?;
    let chroma_render =
        render_positive_from_linear(&chroma.p_denoised, &PositiveRenderSettings::neutral())?;
    write_png_8bit_exact(
        &chroma_render.final_srgb,
        &output.join("19_chroma_denoise_only.png"),
    )?;

    let mut luma_only = *active_settings;
    luma_only.preset = NoisePreset::Standard;
    if luma_only.luma_denoise_strength <= 0.0 {
        luma_only.luma_denoise_strength =
            FilmNoiseReductionSettings::standard().luma_denoise_strength;
    }
    luma_only.chroma_denoise_strength = 0.0;
    if luma_only.denoise_radius == 0 {
        luma_only.denoise_radius = 2;
    }
    let luma = reduce_film_noise(p_linear, &luma_only)?;
    let luma_render =
        render_positive_from_linear(&luma.p_denoised, &PositiveRenderSettings::neutral())?;
    write_png_8bit_exact(
        &luma_render.final_srgb,
        &output.join("20_luma_denoise_only.png"),
    )?;

    let standard = reduce_film_noise(p_linear, &FilmNoiseReductionSettings::standard())?;
    let standard_render =
        render_positive_from_linear(&standard.p_denoised, &PositiveRenderSettings::neutral())?;
    write_png_8bit_exact(
        &standard_render.final_srgb,
        &output.join("21_noise_standard.png"),
    )?;
    write_png_8bit_exact(
        &build_noise_residual_amplified(p_linear, &standard.p_denoised, 8.0),
        &output.join("22_noise_residual_amplified.png"),
    )?;
    write_png_8bit_exact(
        &build_noise_mask_strength(p_linear, active_settings),
        &output.join("23_noise_mask_strength.png"),
    )?;
    Ok(())
}

fn build_noise_residual_amplified(
    before: &ImageBuffer,
    after: &ImageBuffer,
    gain: f32,
) -> ImageBuffer {
    let mut out = ImageBuffer::new(before.width(), before.height());
    for ((a, b), target) in before
        .data()
        .chunks_exact(3)
        .zip(after.data().chunks_exact(3))
        .zip(out.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            target[channel] = (0.5 + (a[channel] - b[channel]) * gain).clamp(0.0, 1.0);
        }
    }
    out.color_space = ColorSpace::Srgb;
    out
}

fn build_noise_mask_strength(
    input: &ImageBuffer,
    settings: &FilmNoiseReductionSettings,
) -> ImageBuffer {
    let width = input.width() as usize;
    let height = input.height() as usize;
    let luma_plane: Vec<f32> = input.data().chunks_exact(3).map(luma).collect();
    let mut out = ImageBuffer::new(input.width(), input.height());
    for y in 0..height {
        for x in 0..width {
            let grad = luma_gradient_for_plane(&luma_plane, width, height, x, y);
            let flatness =
                (1.0 / (1.0 + settings.edge_protection.max(0.0) * grad * 24.0)).clamp(0.0, 1.0);
            out.pixel_mut(x as u32, y as u32)
                .copy_from_slice(&[flatness, flatness, flatness]);
        }
    }
    out.color_space = ColorSpace::Srgb;
    out
}

fn luma_gradient_for_plane(
    luma_plane: &[f32],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
) -> f32 {
    let xm = x.saturating_sub(1);
    let xp = (x + 1).min(width.saturating_sub(1));
    let ym = y.saturating_sub(1);
    let yp = (y + 1).min(height.saturating_sub(1));
    let dx = luma_plane[y * width + xp] - luma_plane[y * width + xm];
    let dy = luma_plane[yp * width + x] - luma_plane[ym * width + x];
    (dx * dx + dy * dy).sqrt()
}

fn build_roi_overlay(
    input: &ImageBuffer,
    base: Rect,
    image: Rect,
    excludes: &[Rect],
) -> ImageBuffer {
    let mut out = display_passthrough(input);
    draw_rect(&mut out, image, [0.0, 1.0, 0.0]);
    draw_rect(&mut out, base, [1.0, 0.8, 0.0]);
    for rect in excludes {
        draw_rect(&mut out, *rect, [1.0, 0.0, 0.0]);
    }
    out
}

fn display_passthrough(input: &ImageBuffer) -> ImageBuffer {
    let mut out = input.clone();
    out.color_space = ColorSpace::Srgb;
    for value in out.data_mut() {
        *value = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    out
}

fn display_from_range(input: &ImageBuffer, black: f32, white: f32) -> ImageBuffer {
    let mut out = ImageBuffer::new(input.width(), input.height());
    let range = (white - black).max(1.0e-12);
    for (source, target) in input
        .data()
        .chunks_exact(3)
        .zip(out.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            let value = (source[channel] - black) / range;
            target[channel] = if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    out.color_space = ColorSpace::Srgb;
    out
}

fn draw_rect(image: &mut ImageBuffer, rect: Rect, color: [f32; 3]) {
    let x1 = (rect.x + rect.width).min(image.width());
    let y1 = (rect.y + rect.height).min(image.height());
    for x in rect.x..x1 {
        image.pixel_mut(x, rect.y).copy_from_slice(&color);
        image
            .pixel_mut(x, y1.saturating_sub(1))
            .copy_from_slice(&color);
    }
    for y in rect.y..y1 {
        image.pixel_mut(rect.x, y).copy_from_slice(&color);
        image
            .pixel_mut(x1.saturating_sub(1), y)
            .copy_from_slice(&color);
    }
}

fn write_float_arrays(output: &Path, arrays: &DiagnosticArrays) -> DynResult<()> {
    write_f32_file(&output.join("S.f32"), arrays.s.data())?;
    write_f32_file(&output.join("T.f32"), arrays.t.data())?;
    write_f32_file(&output.join("D.f32"), arrays.d.data())?;
    write_f32_file(&output.join("Y.f32"), arrays.y.data())?;
    write_f32_file(&output.join("P_unclamped.f32"), arrays.p_unclipped.data())?;
    write_f32_file(&output.join("P_linear.f32"), arrays.p.data())?;
    write_f32_file(&output.join("P_denoised.f32"), arrays.p_denoised.data())?;
    write_f32_file(&output.join("P_tone.f32"), arrays.p_tone.data())?;
    write_f32_file(&output.join("P_saturated.f32"), arrays.p_saturated.data())?;
    write_f32_file(
        &output.join("P_gamut_mapped.f32"),
        arrays.p_gamut_mapped.data(),
    )?;
    write_json(
        &output.join("arrays_metadata.json"),
        &json!({
            "format": "raw little-endian f32",
            "shape_rgb": [arrays.s.height(), arrays.s.width(), 3],
            "shape_y": [arrays.y.height(), arrays.y.width(), 3],
            "files": [
                "S.f32",
                "T.f32",
                "D.f32",
                "Y.f32",
                "P_unclamped.f32",
                "P_linear.f32",
                "P_denoised.f32",
                "P_tone.f32",
                "P_saturated.f32",
                "P_gamut_mapped.f32"
            ]
        }),
    )
}

fn write_f32_file(path: &Path, values: &[f32]) -> DynResult<()> {
    let mut file = BufWriter::new(File::create(path)?);
    for value in values {
        file.write_all(&value.to_le_bytes())?;
    }
    Ok(())
}

fn write_legacy_compare(
    args: &EffectiveArgs,
    s: &ImageBuffer,
    base: [f32; 3],
    image_rect: Rect,
) -> DynResult<()> {
    let mut legacy = ImageBuffer::new(s.width(), s.height());
    for (source, target) in s
        .data()
        .chunks_exact(3)
        .zip(legacy.data_mut().chunks_exact_mut(3))
    {
        for channel in 0..3 {
            target[channel] = 1.0 - source[channel] / base[channel].max(1.0e-6);
        }
    }
    let mean = mean_luma_for_rect(&legacy, image_rect);
    let offset = 0.5 - mean;
    for value in legacy.data_mut() {
        let delta = *value + offset - 0.5;
        let factor = if delta >= 0.0 {
            args.legacy_k
        } else {
            1.0 / args.legacy_k.max(1.0e-6)
        };
        *value = 0.5 + delta * factor;
    }
    let display = display_passthrough(&legacy);
    write_png_8bit_exact(&display, &args.output.join("legacy_preview.png"))?;
    write_json(
        &args.output.join("legacy_diagnostics.json"),
        &json!({
            "legacy_compare": true,
            "legacy_k": args.legacy_k,
            "warning": "Verification-only legacy path. Mean adjustment, K stretching, and simple max-minus inversion are not the recommended density method."
        }),
    )
}

fn write_pack4_order_comparison(output: &Path) -> DynResult<()> {
    let orders = all_pack4_orders();
    let rows: Vec<_> = orders
        .into_iter()
        .map(|order| json!({ "channel_order": format_channel_order(&order), "status": "not_evaluated_rgb_loader_output" }))
        .collect();
    write_json(&output.join("pack4_channel_order_diagnostics.json"), &rows)
}

fn build_diagnostics_json(
    args: &EffectiveArgs,
    source: &ImageBuffer,
    cropped: &ImageBuffer,
    crop_abs: RectArg,
    base_rect: Rect,
    image_rect: Rect,
    exclude_rects: &[Rect],
    levels: Levels,
    raw_stats: RawStats,
    s_stats: SStats,
    base: BaseEstimate,
    arrays: &DiagnosticArrays,
    base_d_median: [f32; 3],
    black_point: f32,
    white_point: f32,
    channel_range: ChannelDensityRange,
    clip: ClipStats,
    gpu_diagnostics: GpuSelectionDiagnostics,
    performance: GpuPerformanceTimings,
    cpu_gpu_compare: CpuGpuCompareDiagnostics,
    warnings: Vec<String>,
) -> DiagnosticsJson {
    let fatal_errors = Vec::new();
    let frame_rect = Rect {
        x: 0,
        y: 0,
        width: cropped.width(),
        height: cropped.height(),
    };
    let empty_mask = ExcludeMask {
        width: cropped.width(),
        data: vec![false; cropped.pixel_count()],
    };
    let frame_clip = clip_stats_for_rect(&arrays.p_unclipped, frame_rect, &empty_mask);
    let global_clip = frame_clip;
    DiagnosticsJson {
        input: json!({
            "input_path": args.input,
            "width": source.width(),
            "height": source.height(),
            "bit_depth": levels.bit_depth,
            "bit_depth_source": levels.bit_depth_source,
            "input_mode": args.input_mode,
            "cfa_pattern_requested": args.cfa_pattern,
            "cfa_pattern_effective": effective_cfa(args.cfa_pattern, crop_abs),
            "channel_order": format_channel_order(&args.channel_order),
            "crop": rect_arg_json(crop_abs),
            "base_area_input": rect_arg_json(args.base_area),
            "image_area_input": rect_arg_json(args.image_area),
            "base_area_crop_relative": rect_json(base_rect),
            "image_area_crop_relative": rect_json(image_rect),
            "exclude_areas": exclude_rects.iter().map(|r| rect_json(*r)).collect::<Vec<_>>(),
            "config": args.config,
        }),
        levels: json!({
            "black_level": rgb_json(levels.black),
            "white_level": rgb_json(levels.white),
            "source": {
                "black_level": levels.black_source,
                "white_level": levels.white_source,
            }
        }),
        raw_stats: json!({
            "per_channel": per_channel_stats(cropped),
            "count_raw_le_black": raw_stats.count_raw_le_black,
            "count_raw_ge_white": raw_stats.count_raw_ge_white,
        }),
        s_stats: json!({
            "per_channel": per_channel_stats(&arrays.s),
            "count_S_lt_0": s_stats.count_s_lt_0,
            "count_S_gt_1": s_stats.count_s_gt_1,
            "count_nan": s_stats.count_nan,
            "count_inf": s_stats.count_inf,
        }),
        base: json!({
            "method": "median",
            "R": base.rgb[0],
            "G": base.rgb[1],
            "B": base.rgb[2],
            "pixel_count": base.pixel_count,
            "mad": rgb_json(base.mad),
            "warnings": [],
        }),
        t_stats: json!({
            "per_channel": per_channel_stats(&arrays.t),
            "count_T_le_0": count_t_events(&arrays.t).count_t_le_0,
            "count_T_gt_1": count_t_events(&arrays.t).count_t_gt_1,
            "count_nan": count_t_events(&arrays.t).count_nan,
            "count_inf": count_t_events(&arrays.t).count_inf,
        }),
        d_stats: json!({
            "per_channel": per_channel_stats(&arrays.d),
            "base_area_D_median": rgb_json(base_d_median),
            "count_nan": arrays.d.data().iter().filter(|v| v.is_nan()).count(),
            "count_inf": arrays.d.data().iter().filter(|v| v.is_infinite()).count(),
        }),
        y_stats: json!(single_channel_stats(values_from_channel(&arrays.y, 0))),
        tone: json!({
            "density_level_mode": "per_channel",
            "black_percentile": args.black_percentile,
            "white_percentile": args.white_percentile,
            "common_luma_black_point": black_point,
            "common_luma_white_point": white_point,
            "per_channel_black_points": rgb_json(channel_range.black),
            "per_channel_white_points": rgb_json(channel_range.white),
            "image_area_black_clip_ratio": clip.black_clip_ratio,
            "image_area_white_clip_ratio": clip.white_clip_ratio,
            "black_clip_ratio": clip.black_clip_ratio,
            "white_clip_ratio": clip.white_clip_ratio,
            "frame_crop_black_clip_ratio": frame_clip.black_clip_ratio,
            "frame_crop_white_clip_ratio": frame_clip.white_clip_ratio,
            "global_black_clip_ratio": global_clip.black_clip_ratio,
            "global_white_clip_ratio": global_clip.white_clip_ratio,
        }),
        noise_reduction: json!({
            "enabled": args.noise_settings.denoise_radius > 0
                && (args.noise_settings.luma_denoise_strength > 0.0
                    || args.noise_settings.chroma_denoise_strength > 0.0),
            "preset": args.noise_settings.preset.label(),
            "stage": "after_P_linear_before_render",
            "luma_denoise_strength": args.noise_settings.luma_denoise_strength,
            "chroma_denoise_strength": args.noise_settings.chroma_denoise_strength,
            "denoise_radius": args.noise_settings.denoise_radius,
            "denoise_spatial_sigma": args.noise_settings.denoise_spatial_sigma,
            "denoise_range_sigma": args.noise_settings.denoise_range_sigma,
            "edge_protection": args.noise_settings.edge_protection,
            "mean_abs_residual_luma": mean_abs_luma_delta(&arrays.p, &arrays.p_denoised),
            "mean_abs_residual_chroma": mean_abs_chroma_delta(&arrays.p, &arrays.p_denoised),
            "max_abs_residual": max_abs_delta(&arrays.p, &arrays.p_denoised),
            "percent_pixels_changed_more_than_0_02": percent_pixels_changed(&arrays.p, &arrays.p_denoised, 0.02),
        }),
        render: json!({
            "preset": args.render_settings.preset.label(),
            "tone_curve": args.render_settings.tone_curve_mode.label(),
            "render_contrast": args.render_settings.render_contrast,
            "render_saturation": args.render_settings.render_saturation,
            "gamut_mode": args.render_settings.gamut_mode.label(),
            "output_transfer": args.render_settings.output_transfer.label(),
            "percent_out_of_gamut_before_mapping": render_out_of_gamut_percent(&arrays.p_saturated),
            "percent_desaturated_by_gamut_mapping": null,
            "mean_luminance_before_tone": mean_luma_image(&arrays.p),
            "mean_luminance_after_tone": mean_luma_image(&arrays.p_tone),
            "mean_chroma_before_saturation": mean_chroma_image(&arrays.p_tone),
            "mean_chroma_after_saturation": mean_chroma_image(&arrays.p_saturated),
        }),
        gpu: json!(gpu_diagnostics),
        performance: json!(performance),
        cpu_gpu_compare: json!(cpu_gpu_compare),
        processing_flags: json!({
            "density_inversion": true,
            "final_inversion_applied": false,
            "legacy_compare": args.legacy_compare,
            "legacy_k": if args.legacy_compare { Some(args.legacy_k) } else { None },
            "auto_white_balance": false,
            "gray_world": false,
            "color_matrix": false,
            "tone_curve": args.render_settings.tone_curve_mode != ToneCurveMode::None,
        }),
        preview_rendering: json!({
            "S": {"file": "01_raw_normalized_S.png", "display": "clamp 0..1 only"},
            "T": {"file": "02_base_corrected_T.png", "display": "clamp 0..1 only; T>1 is logged separately"},
            "D": {"file": "03_density_D.png", "display": "mapped through image-area D-luma black/white points"},
            "Y": {"file": "04_mono_Y.png", "display": "mapped through image-area D-luma black/white points"},
            "P_common_luma_reference": {"file": "05_preview_P_common_luma_reference.png", "display": "old shared-luma reference", "used_for_final": false},
            "P_per_channel": {"file": "08_preview_per_channel_density_balance.png", "display": "per-channel density mapping"},
            "final_srgb": {"file": "11_final_srgb.png", "display": "per-channel candidate with sRGB display encoding"},
            "render_neutral": {"file": "12_render_neutral_srgb.png", "display": "neutral render baseline after selected denoise"},
            "render_contrast_only": {"file": "13_render_contrast_only_srgb.png", "display": "tone curve only after selected denoise"},
            "render_saturation_only": {"file": "14_render_saturation_only_srgb.png", "display": "saturation only after selected denoise"},
            "render_standard": {"file": "15_render_standard_srgb.png", "display": "standard render preset after selected denoise"},
            "render_punchy": {"file": "16_render_punchy_srgb.png", "display": "punchy render preset after selected denoise"},
            "gamut_warning": {"file": "17_gamut_warning.png", "display": "out-of-gamut before mapping"},
            "noise_off": {"file": "18_noise_off.png", "display": "no denoise baseline"},
            "chroma_denoise_only": {"file": "19_chroma_denoise_only.png", "display": "chroma denoise only"},
            "luma_denoise_only": {"file": "20_luma_denoise_only.png", "display": "luma denoise only"},
            "noise_standard": {"file": "21_noise_standard.png", "display": "standard noise preset"},
            "noise_residual": {"file": "22_noise_residual_amplified.png", "display": "amplified P_linear - P_denoised"},
            "noise_mask_strength": {"file": "23_noise_mask_strength.png", "display": "flatness-based denoise strength"},
        }),
        warnings,
        fatal_errors,
    }
}

fn settings_json(args: &EffectiveArgs, levels: Levels, crop: RectArg) -> serde_json::Value {
    json!({
        "input": args.input,
        "output": args.output,
        "base_area": args.base_area,
        "image_area": args.image_area,
        "crop": crop,
        "input_mode": args.input_mode,
        "cfa_pattern": args.cfa_pattern,
        "channel_order": format_channel_order(&args.channel_order),
        "try_all_channel_orders": args.try_all_channel_orders,
        "black_level": rgb_json(levels.black),
        "white_level": rgb_json(levels.white),
        "bit_depth": levels.bit_depth,
        "epsilon": args.epsilon,
        "black_percentile": args.black_percentile,
        "white_percentile": args.white_percentile,
        "render_preset": args.render_settings.preset.label(),
        "render_contrast": args.render_settings.render_contrast,
        "render_saturation": args.render_settings.render_saturation,
        "tone_curve": args.render_settings.tone_curve_mode.label(),
        "gamut_mode": args.render_settings.gamut_mode.label(),
        "wb_density_policy": args.wb_density_policy.label(),
        "noise_preset": args.noise_settings.preset.label(),
        "luma_denoise_strength": args.noise_settings.luma_denoise_strength,
        "chroma_denoise_strength": args.noise_settings.chroma_denoise_strength,
        "denoise_radius": args.noise_settings.denoise_radius,
        "denoise_spatial_sigma": args.noise_settings.denoise_spatial_sigma,
        "denoise_range_sigma": args.noise_settings.denoise_range_sigma,
        "edge_protection": args.noise_settings.edge_protection,
        "gpu": args.gpu_config,
        "compare_cpu_gpu": args.compare_cpu_gpu,
        "gpu_dump_intermediates": args.gpu_dump_intermediates,
        "gpu_benchmark": args.gpu_benchmark,
        "exclude_areas": args.exclude_areas,
        "exclude_mask": args.exclude_mask,
        "save_float_arrays": args.save_float_arrays,
        "zip": args.zip,
        "overwrite": args.overwrite,
        "legacy_compare": args.legacy_compare,
        "legacy_k": args.legacy_k,
    })
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> DynResult<()> {
    let file = File::create(path)?;
    serde_json::to_writer_pretty(BufWriter::new(file), value)?;
    Ok(())
}

fn write_report(path: &Path, diagnostics: &DiagnosticsJson) -> DynResult<()> {
    let mut file = BufWriter::new(File::create(path)?);
    writeln!(file, "# SilverTurn inversion diagnostics")?;
    writeln!(file)?;
    writeln!(file, "## Summary")?;
    writeln!(
        file,
        "- Main method: `T = S / base`, `D = -log10(T)`, then per-channel image-area density percentile mapping."
    )?;
    writeln!(file, "- Final inversion applied: `false`.")?;
    writeln!(
        file,
        "- Auto WB / gray-world / color matrix: disabled. Final render uses the configured luminance-preserving tone/saturation stage."
    )?;
    writeln!(file)?;
    writeln!(file, "## Warnings")?;
    if diagnostics.warnings.is_empty() {
        writeln!(file, "- None")?;
    } else {
        for warning in &diagnostics.warnings {
            writeln!(file, "- {warning}")?;
        }
    }
    writeln!(file)?;
    writeln!(file, "## Next checks")?;
    writeln!(file, "- If `01_raw_normalized_S.png` is not an orange-ish negative, check loader/levels/channel order.")?;
    writeln!(
        file,
        "- If `03_density_D.png` has reversed brightness, check base-area and T/D sign."
    )?;
    writeln!(
        file,
        "- If `04_mono_Y.png` is broken, this is not a color-correction problem."
    )?;
    writeln!(file, "- `05_preview_P_common_luma_reference.png` is kept only as a comparison for the old shared-luma mapping.")?;
    writeln!(file, "- If `08_preview_per_channel_density_balance.png` clips heavily, inspect image-area percentiles and ROI contamination.")?;
    writeln!(file, "- Compare `12_render_neutral_srgb.png` through `16_render_punchy_srgb.png` to separate denoised density mapping quality from final render taste.")?;
    writeln!(file, "- Compare `18_noise_off.png` through `23_noise_mask_strength.png` to separate chroma noise cleanup from detail loss.")?;
    Ok(())
}

fn write_stored_zip(folder: &Path, zip_path: &Path) -> DynResult<()> {
    let mut entries = Vec::new();
    collect_files(folder, folder, &mut entries)?;
    let mut out = BufWriter::new(File::create(zip_path)?);
    let mut central = Vec::new();
    let mut offset = 0u32;

    for (name, path) in entries {
        let data = fs::read(path)?;
        let crc = crc32(&data);
        let name_bytes = name.as_bytes();
        let local_offset = offset;
        write_u32(&mut out, 0x04034b50)?;
        write_u16(&mut out, 20)?;
        write_u16(&mut out, 0)?;
        write_u16(&mut out, 0)?;
        write_u16(&mut out, 0)?;
        write_u16(&mut out, 0)?;
        write_u32(&mut out, crc)?;
        write_u32(&mut out, data.len() as u32)?;
        write_u32(&mut out, data.len() as u32)?;
        write_u16(&mut out, name_bytes.len() as u16)?;
        write_u16(&mut out, 0)?;
        out.write_all(name_bytes)?;
        out.write_all(&data)?;
        offset += 30 + name_bytes.len() as u32 + data.len() as u32;

        let mut record = Vec::new();
        write_u32(&mut record, 0x02014b50)?;
        write_u16(&mut record, 20)?;
        write_u16(&mut record, 20)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u32(&mut record, crc)?;
        write_u32(&mut record, data.len() as u32)?;
        write_u32(&mut record, data.len() as u32)?;
        write_u16(&mut record, name_bytes.len() as u16)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u16(&mut record, 0)?;
        write_u32(&mut record, 0)?;
        write_u32(&mut record, local_offset)?;
        record.extend_from_slice(name_bytes);
        central.extend_from_slice(&record);
    }

    let central_offset = offset;
    out.write_all(&central)?;
    write_u32(&mut out, 0x06054b50)?;
    write_u16(&mut out, 0)?;
    write_u16(&mut out, 0)?;
    write_u16(&mut out, entries_count(folder)?)?;
    write_u16(&mut out, entries_count(folder)?)?;
    write_u32(&mut out, central.len() as u32)?;
    write_u32(&mut out, central_offset)?;
    write_u16(&mut out, 0)?;
    Ok(())
}

fn collect_files(root: &Path, current: &Path, out: &mut Vec<(String, PathBuf)>) -> DynResult<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else {
            let name = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((name, path));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(())
}

fn entries_count(folder: &Path) -> DynResult<u16> {
    let mut entries = Vec::new();
    collect_files(folder, folder, &mut entries)?;
    Ok(entries.len() as u16)
}

fn write_u16(writer: &mut impl Write, value: u16) -> DynResult<()> {
    writer.write_all(&value.to_le_bytes())?;
    Ok(())
}

fn write_u32(writer: &mut impl Write, value: u32) -> DynResult<()> {
    writer.write_all(&value.to_le_bytes())?;
    Ok(())
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn per_channel_stats(image: &ImageBuffer) -> PerChannelStats {
    PerChannelStats {
        r: single_channel_stats(values_from_channel(image, 0)),
        g: single_channel_stats(values_from_channel(image, 1)),
        b: single_channel_stats(values_from_channel(image, 2)),
    }
}

fn values_from_channel(image: &ImageBuffer, channel: usize) -> Vec<f32> {
    image
        .data()
        .chunks_exact(3)
        .filter_map(|pixel| pixel[channel].is_finite().then_some(pixel[channel]))
        .collect()
}

fn single_channel_stats(values: Vec<f32>) -> ChannelStats {
    if values.is_empty() {
        return ChannelStats {
            min: 0.0,
            p0_1: 0.0,
            p0_5: 0.0,
            p1: 0.0,
            p5: 0.0,
            median: 0.0,
            p95: 0.0,
            p99: 0.0,
            p99_5: 0.0,
            p99_9: 0.0,
            max: 0.0,
            mean: 0.0,
            std: 0.0,
        };
    }
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let variance = values
        .iter()
        .map(|value| (*value - mean).powi(2))
        .sum::<f32>()
        / values.len() as f32;
    ChannelStats {
        min: percentile(values.clone(), 0.0),
        p0_1: percentile(values.clone(), 0.1),
        p0_5: percentile(values.clone(), 0.5),
        p1: percentile(values.clone(), 1.0),
        p5: percentile(values.clone(), 5.0),
        median: percentile(values.clone(), 50.0),
        p95: percentile(values.clone(), 95.0),
        p99: percentile(values.clone(), 99.0),
        p99_5: percentile(values.clone(), 99.5),
        p99_9: percentile(values.clone(), 99.9),
        max: percentile(values.clone(), 100.0),
        mean,
        std: variance.sqrt(),
    }
}

fn rect_channel_values(
    input: &ImageBuffer,
    rect: Rect,
    exclude: &ExcludeMask,
) -> DynResult<[Vec<f32>; 3]> {
    let mut channels = [Vec::new(), Vec::new(), Vec::new()];
    for_each_rect_pixel(rect, |x, y| {
        if is_excluded(exclude, x, y) {
            return;
        }
        let pixel = input.pixel(x, y);
        for channel in 0..3 {
            if pixel[channel].is_finite() {
                channels[channel].push(pixel[channel]);
            }
        }
    });
    if channels.iter().any(|values| values.len() < MIN_ROI_PIXELS) {
        return Err("ROI has too few finite pixels after exclusions".into());
    }
    Ok(channels)
}

fn median_rgb_for_rect(
    input: &ImageBuffer,
    rect: Rect,
    exclude: &ExcludeMask,
) -> DynResult<[f32; 3]> {
    let mut channels = rect_channel_values(input, rect, exclude)?;
    Ok([
        percentile(std::mem::take(&mut channels[0]), 50.0),
        percentile(std::mem::take(&mut channels[1]), 50.0),
        percentile(std::mem::take(&mut channels[2]), 50.0),
    ])
}

fn values_for_rect(
    input: &ImageBuffer,
    rect: Rect,
    exclude: &ExcludeMask,
    channel: usize,
) -> DynResult<Vec<f32>> {
    let mut values = Vec::new();
    for_each_rect_pixel(rect, |x, y| {
        if is_excluded(exclude, x, y) {
            return;
        }
        let value = input.pixel(x, y)[channel];
        if value.is_finite() {
            values.push(value);
        }
    });
    if values.len() < MIN_ROI_PIXELS {
        return Err("ROI has too few finite pixels after exclusions".into());
    }
    Ok(values)
}

fn mean_luma_for_rect(input: &ImageBuffer, rect: Rect) -> f32 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for_each_rect_pixel(rect, |x, y| {
        sum += luma(input.pixel(x, y));
        count += 1;
    });
    sum / count.max(1) as f32
}

fn mean_luma_image(input: &ImageBuffer) -> f32 {
    input.data().chunks_exact(3).map(luma).sum::<f32>() / input.pixel_count().max(1) as f32
}

fn mean_chroma_image(input: &ImageBuffer) -> f32 {
    input
        .data()
        .chunks_exact(3)
        .map(|pixel| {
            let y = luma(pixel);
            ((pixel[0] - y).powi(2) + (pixel[1] - y).powi(2) + (pixel[2] - y).powi(2)).sqrt()
        })
        .sum::<f32>()
        / input.pixel_count().max(1) as f32
}

fn render_out_of_gamut_percent(input: &ImageBuffer) -> f32 {
    let count = input
        .data()
        .chunks_exact(3)
        .filter(|pixel| {
            pixel
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
        })
        .count();
    count as f32 * 100.0 / input.pixel_count().max(1) as f32
}

fn mean_abs_luma_delta(before: &ImageBuffer, after: &ImageBuffer) -> f32 {
    before
        .data()
        .chunks_exact(3)
        .zip(after.data().chunks_exact(3))
        .map(|(a, b)| (luma(a) - luma(b)).abs())
        .sum::<f32>()
        / before.pixel_count().max(1) as f32
}

fn mean_abs_chroma_delta(before: &ImageBuffer, after: &ImageBuffer) -> f32 {
    before
        .data()
        .chunks_exact(3)
        .zip(after.data().chunks_exact(3))
        .map(|(a, b)| {
            let ya = luma(a);
            let yb = luma(b);
            (0..3)
                .map(|channel| ((a[channel] - ya) - (b[channel] - yb)).abs())
                .sum::<f32>()
        })
        .sum::<f32>()
        / (before.pixel_count().max(1) as f32 * 3.0)
}

fn max_abs_delta(before: &ImageBuffer, after: &ImageBuffer) -> f32 {
    before
        .data()
        .iter()
        .zip(after.data())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

fn percent_pixels_changed(before: &ImageBuffer, after: &ImageBuffer, threshold: f32) -> f32 {
    let count = before
        .data()
        .chunks_exact(3)
        .zip(after.data().chunks_exact(3))
        .filter(|(a, b)| (0..3).any(|channel| (a[channel] - b[channel]).abs() > threshold))
        .count();
    count as f32 * 100.0 / before.pixel_count().max(1) as f32
}

fn median_absolute_deviation(values: Vec<f32>, median: f32) -> f32 {
    percentile(
        values
            .into_iter()
            .map(|value| (value - median).abs())
            .collect(),
        50.0,
    )
}

fn percentile(mut values: Vec<f32>, p: f32) -> f32 {
    values.retain(|value| value.is_finite());
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let rank = (p.clamp(0.0, 100.0) / 100.0) * (values.len() - 1) as f32;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    if lo == hi {
        values[lo]
    } else {
        let t = rank - lo as f32;
        values[lo] * (1.0 - t) + values[hi] * t
    }
}

fn luma(pixel: &[f32]) -> f32 {
    0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2]
}

fn for_each_rect_pixel(rect: Rect, mut f: impl FnMut(u32, u32)) {
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            f(x, y);
        }
    }
}

fn is_excluded(mask: &ExcludeMask, x: u32, y: u32) -> bool {
    mask.data[y as usize * mask.width as usize + x as usize]
}

fn rect_pixel_count(rect: Rect) -> usize {
    rect.width as usize * rect.height as usize
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
}

fn excluded_ratio(rect: Rect, mask: &ExcludeMask) -> f32 {
    let mut total = 0usize;
    let mut excluded = 0usize;
    for_each_rect_pixel(rect, |x, y| {
        total += 1;
        if is_excluded(mask, x, y) {
            excluded += 1;
        }
    });
    excluded as f32 * 100.0 / total.max(1) as f32
}

fn rect_json(rect: Rect) -> serde_json::Value {
    json!([rect.x, rect.y, rect.width, rect.height])
}

fn rect_arg_json(rect: RectArg) -> serde_json::Value {
    json!([rect.x, rect.y, rect.width, rect.height])
}

fn rgb_json(values: [f32; 3]) -> serde_json::Value {
    json!({ "R": values[0], "G": values[1], "B": values[2] })
}

fn effective_cfa(pattern: Option<CfaPatternArg>, crop: RectArg) -> Option<String> {
    pattern.map(|pattern| {
        let mut text = format!("{pattern:?}");
        if crop.x % 2 == 1 || crop.y % 2 == 1 {
            text.push_str("_crop_offset_requires_reinterpretation");
        }
        text
    })
}

fn format_channel_order(order: &ChannelOrderArg) -> String {
    order
        .0
        .iter()
        .map(|channel| match channel {
            Pack4Channel::R => "R",
            Pack4Channel::G1 => "G1",
            Pack4Channel::G2 => "G2",
            Pack4Channel::B => "B",
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn all_pack4_orders() -> Vec<ChannelOrderArg> {
    let channels = [
        Pack4Channel::R,
        Pack4Channel::G1,
        Pack4Channel::G2,
        Pack4Channel::B,
    ];
    let mut out = Vec::new();
    for &a in &channels {
        for &b in &channels {
            for &c in &channels {
                for &d in &channels {
                    let arr = [a, b, c, d];
                    let mut sorted = arr;
                    sorted.sort_by_key(|channel| match channel {
                        Pack4Channel::R => 0,
                        Pack4Channel::G1 => 1,
                        Pack4Channel::G2 => 2,
                        Pack4Channel::B => 3,
                    });
                    if sorted == channels {
                        out.push(ChannelOrderArg(arr));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use silverturn_core::list_available_gpus;
    use silverturn_io::write_tiff_16bit;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn density_math_maps_known_transmittance_values() {
        let mut t = ImageBuffer::new(3, 1);
        t.pixel_mut(0, 0).copy_from_slice(&[1.0, 1.0, 1.0]);
        t.pixel_mut(1, 0).copy_from_slice(&[0.1, 0.1, 0.1]);
        t.pixel_mut(2, 0).copy_from_slice(&[0.01, 0.01, 0.01]);
        let d = compute_density_log10(&t, 1.0e-6);
        assert!((d.pixel(0, 0)[0] - 0.0).abs() < 1.0e-6);
        assert!((d.pixel(1, 0)[0] - 1.0).abs() < 1.0e-6);
        assert!((d.pixel(2, 0)[0] - 2.0).abs() < 1.0e-6);
    }

    #[test]
    fn inversion_diagnostics_writes_required_files_and_zip() {
        let root = unique_temp_dir("silverturn_diag_app");
        fs::create_dir_all(&root).unwrap();
        let input = root.join("input.tiff");
        let output = root.join("case01");
        let image = ImageBuffer::synthetic_negative(80, 60);
        write_tiff_16bit(&image, &input).unwrap();

        let args = InversionDiagnosticsRequest {
            input: Some(input),
            output: Some(output.clone()),
            base_area: Some(RectArg {
                x: 0,
                y: 0,
                width: 8,
                height: 60,
            }),
            image_area: Some(RectArg {
                x: 12,
                y: 10,
                width: 56,
                height: 40,
            }),
            crop: None,
            input_mode: Some(InputModeArg::RgbLinear),
            cfa_pattern: None,
            channel_order: ChannelOrderArg::default(),
            try_all_channel_orders: false,
            black_level: LevelArg::Auto,
            white_level: LevelArg::Auto,
            bit_depth: BitDepthArg::Auto,
            epsilon: 1.0e-6,
            black_percentile: 0.5,
            white_percentile: 99.5,
            exclude_areas: Vec::new(),
            exclude_mask: None,
            save_float_arrays: true,
            zip: true,
            overwrite: false,
            legacy_compare: true,
            legacy_k: 1.0,
            render_preset: None,
            render_contrast: None,
            render_saturation: None,
            tone_curve: None,
            gamut_mode: None,
            wb_density_policy: None,
            noise_preset: None,
            luma_denoise_strength: None,
            chroma_denoise_strength: None,
            denoise_radius: None,
            denoise_spatial_sigma: None,
            denoise_range_sigma: None,
            edge_protection: None,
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

        run_inversion_diagnostics(args).unwrap();

        for name in [
            "diagnostics.json",
            "settings.json",
            "report.md",
            "01_raw_normalized_S.png",
            "02_base_corrected_T.png",
            "03_density_D.png",
            "04_mono_Y.png",
            "05_preview_P_common_luma_reference.png",
            "06_clip_warning.png",
            "07_roi_overlay.png",
            "08_preview_per_channel_density_balance.png",
            "11_final_srgb.png",
            "12_render_neutral_srgb.png",
            "13_render_contrast_only_srgb.png",
            "14_render_saturation_only_srgb.png",
            "15_render_standard_srgb.png",
            "16_render_punchy_srgb.png",
            "17_gamut_warning.png",
            "18_noise_off.png",
            "19_chroma_denoise_only.png",
            "20_luma_denoise_only.png",
            "21_noise_standard.png",
            "22_noise_residual_amplified.png",
            "23_noise_mask_strength.png",
            "S.f32",
            "T.f32",
            "D.f32",
            "Y.f32",
            "P_unclamped.f32",
            "P_linear.f32",
            "P_denoised.f32",
            "P_tone.f32",
            "P_saturated.f32",
            "P_gamut_mapped.f32",
            "arrays_metadata.json",
            "legacy_preview.png",
            "legacy_diagnostics.json",
        ] {
            assert!(output.join(name).exists(), "missing {name}");
        }
        assert!(output.with_extension("zip").exists());
        let diag: serde_json::Value =
            serde_json::from_reader(File::open(output.join("diagnostics.json")).unwrap()).unwrap();
        assert_eq!(diag["processing_flags"]["final_inversion_applied"], false);
        assert_eq!(diag["processing_flags"]["density_inversion"], true);
        let expected_backend = if list_available_gpus()
            .iter()
            .any(|device| device.api_backend == GpuApiBackend::D3d12)
        {
            "d3d12"
        } else {
            "cpu"
        };
        assert_eq!(diag["gpu"]["processing_backend"], expected_backend);
        assert_eq!(diag["cpu_gpu_compare"]["enabled"], true);
        if diag["cpu_gpu_compare"]["skipped_reason"].is_null() {
            assert_eq!(
                diag["cpu_gpu_compare"]["compared_stage"],
                "D_normalize_base_log_P_linear_noise_render_single_dispatch_chain"
            );
            assert_eq!(diag["cpu_gpu_compare"]["backend"], "d3d12");
            assert!(
                diag["cpu_gpu_compare"]["max_abs_error_p_linear"]
                    .as_f64()
                    .unwrap()
                    <= 1.0e-4
            );
            assert!(
                diag["cpu_gpu_compare"]["max_abs_error_p_denoised"]
                    .as_f64()
                    .unwrap()
                    <= 2.0e-2
            );
            assert!(
                diag["cpu_gpu_compare"]["max_abs_error_p_gamut_mapped"]
                    .as_f64()
                    .unwrap()
                    <= 2.0e-2
            );
            assert!(
                diag["cpu_gpu_compare"]["max_abs_error_final"]
                    .as_f64()
                    .unwrap()
                    <= 2.0e-2
            );
            for name in [
                "gpu_compare/cpu_P_linear.png",
                "gpu_compare/gpu_P_linear.png",
                "gpu_compare/diff_P_linear.png",
                "gpu_compare/cpu_P_denoised.png",
                "gpu_compare/gpu_P_denoised.png",
                "gpu_compare/diff_P_denoised.png",
                "gpu_compare/cpu_P_gamut_mapped.png",
                "gpu_compare/gpu_P_gamut_mapped.png",
                "gpu_compare/diff_P_gamut_mapped.png",
                "gpu_compare/cpu_final_srgb.png",
                "gpu_compare/gpu_final_srgb.png",
                "gpu_compare/diff_final_srgb.png",
            ] {
                assert!(output.join(name).exists(), "missing {name}");
            }
        }
        assert!(diag["performance"]["total_ms"].as_u64().is_some());
        let settings: serde_json::Value =
            serde_json::from_reader(File::open(output.join("settings.json")).unwrap()).unwrap();
        assert!(
            (settings["epsilon"].as_f64().unwrap() - 1.0e-6).abs() < 1.0e-12,
            "epsilon should round-trip through settings.json"
        );

        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn diagnose_rejects_invalid_levels() {
        let root = unique_temp_dir("silverturn_diag_invalid_levels");
        fs::create_dir_all(&root).unwrap();
        let input = root.join("input.tiff");
        let output = root.join("case01");
        write_tiff_16bit(&ImageBuffer::synthetic_negative(64, 48), &input).unwrap();
        let args = InversionDiagnosticsRequest {
            input: Some(input),
            output: Some(output),
            base_area: Some(RectArg {
                x: 0,
                y: 0,
                width: 8,
                height: 48,
            }),
            image_area: Some(RectArg {
                x: 12,
                y: 8,
                width: 40,
                height: 32,
            }),
            crop: None,
            input_mode: Some(InputModeArg::RgbLinear),
            cfa_pattern: None,
            channel_order: ChannelOrderArg::default(),
            try_all_channel_orders: false,
            black_level: LevelArg::Values(vec![1.0]),
            white_level: LevelArg::Values(vec![0.0]),
            bit_depth: BitDepthArg::Auto,
            epsilon: 1.0e-6,
            black_percentile: 0.5,
            white_percentile: 99.5,
            exclude_areas: Vec::new(),
            exclude_mask: None,
            save_float_arrays: false,
            zip: false,
            overwrite: false,
            legacy_compare: false,
            legacy_k: 1.0,
            render_preset: None,
            render_contrast: None,
            render_saturation: None,
            tone_curve: None,
            gamut_mode: None,
            wb_density_policy: None,
            noise_preset: None,
            luma_denoise_strength: None,
            chroma_denoise_strength: None,
            denoise_radius: None,
            denoise_spatial_sigma: None,
            denoise_range_sigma: None,
            edge_protection: None,
            gpu_mode: Some("off".to_string()),
            use_gpu_display: None,
            use_gpu_processing: None,
            use_gpu_export: None,
            processing_backend: Some("cpu".to_string()),
            export_backend: Some("cpu".to_string()),
            display_backend: Some("cpu".to_string()),
            gpu_index: None,
            prefer_high_performance_gpu: None,
            force_gpu_name: None,
            compare_cpu_gpu: false,
            gpu_dump_intermediates: false,
            gpu_benchmark: false,
            tile_size: None,
            tile_halo: None,
            config: None,
        };
        let err = run_inversion_diagnostics(args).unwrap_err().to_string();
        assert!(err.contains("white_level <= black_level"));
        fs::remove_dir_all(root).ok();
    }

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("{prefix}_{stamp}"))
    }
}
