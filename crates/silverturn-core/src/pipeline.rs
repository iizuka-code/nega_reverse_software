use crate::color::exposure::{auto_expose, ExposureConfig};
use crate::color::film_base::{estimate_film_base, remove_film_base, FilmBaseConfig};
use crate::color::inversion::{invert_negative, InversionConfig};
use crate::color::white_balance::{apply_white_balance, WhiteBalanceConfig};
use crate::editing::EditingConfig;
use crate::image::buffer::ImageBuffer;
use crate::metrics::quality::{compute_metrics, ConversionMetrics};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Full conversion configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConversionConfig {
    pub film_base: FilmBaseConfig,
    pub inversion: InversionConfig,
    pub exposure: ExposureConfig,
    pub white_balance: WhiteBalanceConfig,
    pub editing: EditingConfig,
    pub tuning: PipelineTuningConfig,
}

/// Result of a single image conversion.
pub struct ConversionResult {
    pub image: ImageBuffer,
    pub metrics: Option<ConversionMetrics>,
    pub timings: ConversionStageTimings,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DiagnosticOptions {
    pub enable_diagnostics: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ConversionStageTimings {
    pub prep_ms: Duration,
    pub inversion_cap_ms: Duration,
    pub auto_expose_ms: Duration,
    pub white_balance_ms: Duration,
    pub metrics_ms: Duration,
    pub other_ms: Duration,
    pub total_ms: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PipelineTuningConfig {
    pub pre_inversion_floor: f32,
    pub post_inversion_cap: f32,
    pub wb_adjust_axis_scale: f32,
    pub contrast_pivot: f32,
}

impl Default for PipelineTuningConfig {
    fn default() -> Self {
        Self {
            pre_inversion_floor: 0.02,
            post_inversion_cap: 100.0,
            wb_adjust_axis_scale: 0.1,
            contrast_pivot: 0.5,
        }
    }
}

/// Maximum value allowed after 1/x inversion.
///
/// Border pixels (near-zero in linear scan) produce extreme values after
/// `1/x` (e.g. 1e-7 -> 10^7). Capping at 100 preserves ~6.6 stops of
/// useful dynamic range while preventing outliers from dominating
/// auto-exposure percentile computation.
/// Reserved insertion point for future editing-layer exposure trim.
///
/// The stage remains private to the pipeline so editing can be activated in
/// place without adding app/CLI wiring. `None` and `Some(ev=0.0)` are both
/// strict no-ops.
fn apply_exposure_adjust(buf: &mut ImageBuffer, adjust: Option<crate::editing::ExposureAdjust>) {
    let Some(adjust) = adjust else {
        return;
    };

    let multiplier = 2.0_f32.powf(adjust.ev);
    if multiplier == 1.0 {
        return;
    }

    for value in buf.data_mut().iter_mut() {
        *value *= multiplier;
    }
}

/// Reserved insertion point for future editing-layer white-balance trim.
///
/// This is intentionally separate from conversion-stage `apply_white_balance`,
/// which still owns normalization of the positive working image before
/// editing-layer controls run. The temp/tint math here is a small internal
/// editing model, not a promise of Lightroom-style semantics.
fn apply_white_balance_adjust(
    buf: &mut ImageBuffer,
    adjust: Option<crate::editing::WhiteBalanceAdjust>,
    tuning: &PipelineTuningConfig,
) {
    let Some(adjust) = adjust else {
        return;
    };

    let temp_mult = 2.0_f32.powf(adjust.temp * tuning.wb_adjust_axis_scale);
    let tint_rb_mult = 2.0_f32.powf(adjust.tint * tuning.wb_adjust_axis_scale * 0.5);
    let tint_g_mult = 2.0_f32.powf(-adjust.tint * tuning.wb_adjust_axis_scale);

    if temp_mult == 1.0 && tint_rb_mult == 1.0 && tint_g_mult == 1.0 {
        return;
    }

    for chunk in buf.data_mut().chunks_exact_mut(3) {
        chunk[0] *= temp_mult * tint_rb_mult;
        chunk[1] *= tint_g_mult;
        chunk[2] *= (1.0 / temp_mult) * tint_rb_mult;
    }
}

/// Reserved insertion point for future editing-layer global contrast.
///
/// This is a minimal global contrast model around a fixed neutral pivot.
/// Metrics stay downstream of all v1 editing-layer stages.
fn apply_contrast_adjust(
    buf: &mut ImageBuffer,
    adjust: Option<crate::editing::ContrastAdjust>,
    tuning: &PipelineTuningConfig,
) {
    let Some(adjust) = adjust else {
        return;
    };

    let scale = (1.0 + adjust.amount).max(0.0);
    if scale == 1.0 {
        return;
    }

    for value in buf.data_mut().iter_mut() {
        *value = (*value - tuning.contrast_pivot) * scale + tuning.contrast_pivot;
    }
}

/// Log per-channel min / max / mean and out-of-[0,1] percentage.
fn log_stage_stats(stage: &str, buf: &ImageBuffer) {
    let data = buf.data();
    let npixels = buf.pixel_count();
    if npixels == 0 {
        tracing::debug!(stage, "empty buffer");
        return;
    }

    let (mut min_r, mut min_g, mut min_b) = (f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let (mut max_r, mut max_g, mut max_b) =
        (f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let (mut sum_r, mut sum_g, mut sum_b) = (0.0f64, 0.0f64, 0.0f64);
    let mut out_of_range = 0usize;

    for chunk in data.chunks_exact(3) {
        let (r, g, b) = (chunk[0], chunk[1], chunk[2]);
        min_r = min_r.min(r);
        max_r = max_r.max(r);
        min_g = min_g.min(g);
        max_g = max_g.max(g);
        min_b = min_b.min(b);
        max_b = max_b.max(b);
        sum_r += r as f64;
        sum_g += g as f64;
        sum_b += b as f64;
        if !(0.0..=1.0).contains(&r) || !(0.0..=1.0).contains(&g) || !(0.0..=1.0).contains(&b) {
            out_of_range += 1;
        }
    }

    let n = npixels as f64;
    tracing::debug!(
        stage,
        r_min = min_r,
        r_max = max_r,
        r_mean = (sum_r / n) as f32,
        g_min = min_g,
        g_max = max_g,
        g_mean = (sum_g / n) as f32,
        b_min = min_b,
        b_max = max_b,
        b_mean = (sum_b / n) as f32,
        out_of_01_pct = (out_of_range as f64 / n * 100.0) as f32,
        "pipeline stage stats"
    );
}

/// Convert a film negative to a positive.
///
/// Pipeline: prep -> inversion/cap -> auto-exposure -> ExposureAdjust ->
/// conversion-stage white-balance normalization -> WhiteBalanceAdjust ->
/// ContrastAdjust -> metrics.
pub fn convert(input: &ImageBuffer, config: &ConversionConfig) -> crate::Result<ConversionResult> {
    convert_with_options(
        input,
        config,
        DiagnosticOptions {
            enable_diagnostics: true,
        },
    )
}

pub fn convert_with_options(
    input: &ImageBuffer,
    config: &ConversionConfig,
    options: DiagnosticOptions,
) -> crate::Result<ConversionResult> {
    let total_start = Instant::now();
    let mut buf = input.clone();
    if options.enable_diagnostics {
        log_stage_stats("0_input", &buf);
    }

    let mut timings = ConversionStageTimings::default();

    // Stage 1: Prep / film base estimation & removal.
    let stage_start = Instant::now();
    let film_base = estimate_film_base(&buf, &config.film_base)?;
    tracing::debug!(?film_base, method = ?config.film_base.method, "estimated film base");
    remove_film_base(&mut buf, &film_base, config.film_base.method);
    if options.enable_diagnostics {
        log_stage_stats("1_base_removed", &buf);
    }

    // Stage 1.5: Floor near-zero pixels to film base before inversion.
    // Scanner borders / film holder -> pixel value ~= 0 -> epsilon after base
    // removal. Without this floor, 1/epsilon -> millions, dominating auto-
    // exposure. Setting them to 1.0 (= film base) makes them the deepest
    // shadow in the positive, which is physically correct for unexposed areas.
    for v in buf.data_mut().iter_mut() {
        if *v < config.tuning.pre_inversion_floor {
            *v = 1.0;
        }
    }
    timings.prep_ms = stage_start.elapsed();
    if options.enable_diagnostics {
        log_stage_stats("1.5_floored", &buf);
    }

    // Stage 2: Inversion / cap.
    let stage_start = Instant::now();
    invert_negative(&mut buf, &config.inversion);
    if options.enable_diagnostics {
        log_stage_stats("2_inverted", &buf);
    }

    // Stage 2.5: Safety cap for extreme post-inversion values.
    for v in buf.data_mut().iter_mut() {
        *v = v.min(config.tuning.post_inversion_cap);
    }
    timings.inversion_cap_ms = stage_start.elapsed();
    if options.enable_diagnostics {
        log_stage_stats("2.5_capped", &buf);
    }

    // Stage 3: Auto-exposure
    let stage_start = Instant::now();
    auto_expose(&mut buf, &config.exposure);
    timings.auto_expose_ms = stage_start.elapsed();
    if options.enable_diagnostics {
        log_stage_stats("3_auto_exposed", &buf);
    }

    // Future editing-layer seam: ExposureAdjust belongs after the conversion
    // foundation baseline has been established and before later edit stages.
    apply_exposure_adjust(&mut buf, config.editing.exposure);

    // Stage 4: White balance
    let stage_start = Instant::now();
    // This remains conversion-stage normalization, not the future editing-
    // layer WhiteBalanceAdjust global trim.
    apply_white_balance(&mut buf, &config.white_balance);
    apply_white_balance_adjust(&mut buf, config.editing.white_balance, &config.tuning);
    timings.white_balance_ms = stage_start.elapsed();
    if options.enable_diagnostics {
        log_stage_stats("4_white_balanced", &buf);
    }

    // Future editing-layer seam: ContrastAdjust is the global contrast stage,
    // and metrics remain downstream of all v1 editing stages.
    apply_contrast_adjust(&mut buf, config.editing.contrast, &config.tuning);

    // Stage 5: Compute quality metrics
    let stage_start = Instant::now();
    let metrics = if options.enable_diagnostics {
        let metrics = compute_metrics(&buf);
        tracing::debug!(?metrics, "conversion metrics");
        Some(metrics)
    } else {
        None
    };
    timings.metrics_ms = stage_start.elapsed();
    timings.total_ms = total_start.elapsed();
    let accounted = timings.prep_ms
        + timings.inversion_cap_ms
        + timings.auto_expose_ms
        + timings.white_balance_ms
        + timings.metrics_ms;
    timings.other_ms = timings.total_ms.checked_sub(accounted).unwrap_or_default();

    Ok(ConversionResult {
        image: buf,
        metrics,
        timings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::film_base::{FilmBase, FilmBaseSource};
    use crate::editing::{ContrastAdjust, EditingConfig, ExposureAdjust, WhiteBalanceAdjust};

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1.0e-6
    }

    #[test]
    fn test_full_pipeline_synthetic() {
        let input = ImageBuffer::synthetic_negative(100, 100);
        let config = ConversionConfig::default();
        let result = convert(&input, &config).expect("pipeline should succeed");

        // Output should be in [0, 1] range
        for &v in result.image.data() {
            assert!(v >= 0.0 && v <= 1.0, "pixel out of range: {}", v);
        }

        // Metrics should be reasonable.
        // The synthetic has ~19% border pixels which correctly become black (clipped at 0.0)
        // in the positive, so we allow up to 25% clipping.
        let metrics = result.metrics.as_ref().expect("metrics should be computed");
        assert!(
            metrics.clipping_rate_r < 0.25,
            "too much R clipping: {}",
            metrics.clipping_rate_r
        );
        assert!(
            metrics.mean_luminance > 0.1 && metrics.mean_luminance < 0.9,
            "mean luminance out of range: {}",
            metrics.mean_luminance
        );
        assert!(result.timings.total_ms >= result.timings.prep_ms);
    }

    #[test]
    fn test_pipeline_subtract_method() {
        use crate::color::film_base::BaseRemovalMethod;
        let input = ImageBuffer::synthetic_negative(100, 100);
        let config = ConversionConfig {
            film_base: FilmBaseConfig {
                method: BaseRemovalMethod::Subtract,
                ..Default::default()
            },
            ..Default::default()
        };
        let result = convert(&input, &config).expect("pipeline with subtract should succeed");

        // Output should be in [0, 1] range
        for &v in result.image.data() {
            assert!(v >= 0.0 && v <= 1.0, "pixel out of range: {}", v);
        }
        assert!(result.timings.total_ms >= result.timings.inversion_cap_ms);
    }

    #[test]
    fn test_pipeline_with_custom_config() {
        let input = ImageBuffer::synthetic_negative(50, 50);
        let config = ConversionConfig {
            exposure: ExposureConfig {
                black_percentile: 0.01,
                white_percentile: 0.99,
            },
            white_balance: WhiteBalanceConfig {
                red_mult: 1.2,
                blue_mult: 0.9,
            },
            ..Default::default()
        };
        let result = convert(&input, &config).expect("pipeline should succeed");
        assert!(result.image.pixel_count() == 2500);
        assert!(result.timings.total_ms >= result.timings.auto_expose_ms);
    }

    #[test]
    fn test_pipeline_without_diagnostics_keeps_timings_and_skips_metrics() {
        let input = ImageBuffer::synthetic_negative(32, 32);
        let config = ConversionConfig::default();
        let result = convert_with_options(
            &input,
            &config,
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("pipeline without diagnostics should succeed");

        assert!(result.metrics.is_none());
        assert!(result.timings.total_ms >= result.timings.metrics_ms);
    }

    #[test]
    fn test_exposure_adjust_none_leaves_behavior_unchanged() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let explicit_none = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    exposure: None,
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with explicit None exposure should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(explicit_none.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_exposure_adjust_zero_ev_is_neutral() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let neutral = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    exposure: Some(ExposureAdjust { ev: 0.0 }),
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with neutral exposure should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(neutral.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_exposure_adjust_positive_ev_increases_values() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.25;
        buf.data_mut()[1] = 0.5;
        buf.data_mut()[2] = 0.75;

        apply_exposure_adjust(&mut buf, Some(ExposureAdjust { ev: 1.0 }));

        assert!(approx_eq(buf.data()[0], 0.5));
        assert!(approx_eq(buf.data()[1], 1.0));
        assert!(approx_eq(buf.data()[2], 1.5));
    }

    #[test]
    fn test_exposure_adjust_negative_ev_decreases_values() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.25;
        buf.data_mut()[1] = 0.5;
        buf.data_mut()[2] = 0.75;

        apply_exposure_adjust(&mut buf, Some(ExposureAdjust { ev: -1.0 }));

        assert!(approx_eq(buf.data()[0], 0.125));
        assert!(approx_eq(buf.data()[1], 0.25));
        assert!(approx_eq(buf.data()[2], 0.375));
    }

    #[test]
    fn test_white_balance_adjust_none_leaves_behavior_unchanged() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let explicit_none = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    white_balance: None,
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with explicit None white balance should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(explicit_none.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_white_balance_adjust_zero_values_are_neutral() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let neutral = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    white_balance: Some(WhiteBalanceAdjust {
                        temp: 0.0,
                        tint: 0.0,
                    }),
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with neutral white balance should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(neutral.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_white_balance_adjust_positive_temp_warms_buffer() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 1.0;
        buf.data_mut()[1] = 1.0;
        buf.data_mut()[2] = 1.0;

        apply_white_balance_adjust(
            &mut buf,
            Some(WhiteBalanceAdjust {
                temp: 1.0,
                tint: 0.0,
            }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] > 1.0);
        assert!(approx_eq(buf.data()[1], 1.0));
        assert!(buf.data()[2] < 1.0);
    }

    #[test]
    fn test_white_balance_adjust_negative_temp_cools_buffer() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 1.0;
        buf.data_mut()[1] = 1.0;
        buf.data_mut()[2] = 1.0;

        apply_white_balance_adjust(
            &mut buf,
            Some(WhiteBalanceAdjust {
                temp: -1.0,
                tint: 0.0,
            }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] < 1.0);
        assert!(approx_eq(buf.data()[1], 1.0));
        assert!(buf.data()[2] > 1.0);
    }

    #[test]
    fn test_white_balance_adjust_positive_tint_shifts_magenta_direction() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 1.0;
        buf.data_mut()[1] = 1.0;
        buf.data_mut()[2] = 1.0;

        apply_white_balance_adjust(
            &mut buf,
            Some(WhiteBalanceAdjust {
                temp: 0.0,
                tint: 1.0,
            }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] > 1.0);
        assert!(buf.data()[1] < 1.0);
        assert!(buf.data()[2] > 1.0);
    }

    #[test]
    fn test_white_balance_adjust_negative_tint_shifts_green_direction() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 1.0;
        buf.data_mut()[1] = 1.0;
        buf.data_mut()[2] = 1.0;

        apply_white_balance_adjust(
            &mut buf,
            Some(WhiteBalanceAdjust {
                temp: 0.0,
                tint: -1.0,
            }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] < 1.0);
        assert!(buf.data()[1] > 1.0);
        assert!(buf.data()[2] < 1.0);
    }

    #[test]
    fn test_contrast_adjust_remains_noop() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let explicit_none = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    contrast: None,
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with explicit None contrast should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(explicit_none.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_contrast_adjust_zero_amount_is_neutral() {
        let input = ImageBuffer::synthetic_negative(32, 32);

        let baseline = convert_with_options(
            &input,
            &ConversionConfig::default(),
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline conversion should succeed");

        let contrast = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    contrast: Some(ContrastAdjust { amount: 0.0 }),
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("conversion with contrast placeholder should succeed");

        for (left, right) in baseline
            .image
            .data()
            .iter()
            .zip(contrast.image.data().iter())
        {
            assert!(approx_eq(*left, *right));
        }
    }

    #[test]
    fn test_contrast_adjust_positive_amount_pushes_values_away_from_pivot() {
        let mut buf = ImageBuffer::new(2, 1);
        buf.data_mut()[0] = 0.25;
        buf.data_mut()[1] = 0.50;
        buf.data_mut()[2] = 0.75;
        buf.data_mut()[3] = 0.40;
        buf.data_mut()[4] = 0.50;
        buf.data_mut()[5] = 0.60;

        apply_contrast_adjust(
            &mut buf,
            Some(ContrastAdjust { amount: 0.5 }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] < 0.25);
        assert!(approx_eq(buf.data()[1], 0.50));
        assert!(buf.data()[2] > 0.75);
        assert!(buf.data()[3] < 0.40);
        assert!(approx_eq(buf.data()[4], 0.50));
        assert!(buf.data()[5] > 0.60);
    }

    #[test]
    fn test_contrast_adjust_negative_amount_pulls_values_toward_pivot() {
        let mut buf = ImageBuffer::new(2, 1);
        buf.data_mut()[0] = 0.25;
        buf.data_mut()[1] = 0.50;
        buf.data_mut()[2] = 0.75;
        buf.data_mut()[3] = 0.40;
        buf.data_mut()[4] = 0.50;
        buf.data_mut()[5] = 0.60;

        apply_contrast_adjust(
            &mut buf,
            Some(ContrastAdjust { amount: -0.5 }),
            &PipelineTuningConfig::default(),
        );

        assert!(buf.data()[0] > 0.25);
        assert!(approx_eq(buf.data()[1], 0.50));
        assert!(buf.data()[2] < 0.75);
        assert!(buf.data()[3] > 0.40);
        assert!(approx_eq(buf.data()[4], 0.50));
        assert!(buf.data()[5] < 0.60);
    }

    #[test]
    fn test_default_tuning_values_match_previous_constants() {
        let tuning = PipelineTuningConfig::default();

        assert!(approx_eq(tuning.pre_inversion_floor, 0.02));
        assert!(approx_eq(tuning.post_inversion_cap, 100.0));
        assert!(approx_eq(tuning.wb_adjust_axis_scale, 0.1));
        assert!(approx_eq(tuning.contrast_pivot, 0.5));
    }

    #[test]
    fn test_changing_tuning_values_affects_pipeline_behavior() {
        let input = ImageBuffer::synthetic_negative(32, 32);
        let baseline = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    contrast: Some(ContrastAdjust { amount: 0.5 }),
                    ..EditingConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("baseline contrast conversion should succeed");

        let tuned = convert_with_options(
            &input,
            &ConversionConfig {
                editing: EditingConfig {
                    contrast: Some(ContrastAdjust { amount: 0.5 }),
                    ..EditingConfig::default()
                },
                tuning: PipelineTuningConfig {
                    contrast_pivot: 0.2,
                    ..PipelineTuningConfig::default()
                },
                ..ConversionConfig::default()
            },
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
        .expect("tuned contrast conversion should succeed");

        let any_diff = baseline
            .image
            .data()
            .iter()
            .zip(tuned.image.data().iter())
            .any(|(left, right)| !approx_eq(*left, *right));
        assert!(any_diff, "custom tuning should change pipeline output");
    }

    #[test]
    fn test_default_behavior_uses_auto_percentile_source_and_default_tuning() {
        let config = ConversionConfig::default();

        assert_eq!(config.film_base.source, FilmBaseSource::AutoPercentile);
        assert!(config.film_base.manual_base.is_none());
        assert_eq!(config.tuning, PipelineTuningConfig::default());
    }

    #[test]
    fn test_manual_film_base_source_uses_provided_base() {
        let input = ImageBuffer::new(0, 0);
        let config = ConversionConfig {
            film_base: FilmBaseConfig {
                source: FilmBaseSource::Manual(FilmBase {
                    r: 0.5,
                    g: 0.3,
                    b: 0.1,
                }),
                percentile: 0.123,
                manual_base: None,
                ..FilmBaseConfig::default()
            },
            ..ConversionConfig::default()
        };

        let base = estimate_film_base(&input, &config.film_base).expect("manual base should win");
        assert_eq!(
            base,
            FilmBase {
                r: 0.5,
                g: 0.3,
                b: 0.1
            }
        );
    }
}
