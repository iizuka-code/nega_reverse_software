use crate::image::buffer::ImageBuffer;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Configuration for automatic exposure correction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExposureConfig {
    /// Percentile for black point (e.g., 0.001 = 0.1%).
    pub black_percentile: f32,
    /// Percentile for white point (e.g., 0.999 = 99.9%).
    pub white_percentile: f32,
}

impl Default for ExposureConfig {
    fn default() -> Self {
        Self {
            black_percentile: 0.001,
            white_percentile: 0.999,
        }
    }
}

/// Computed exposure parameters.
#[derive(Debug, Clone)]
pub struct ExposureParams {
    pub black_point: f32,
    pub white_point: f32,
    pub scale: f32,
    pub offset: f32,
}

/// Compute exposure parameters from the image luminance distribution.
///
/// Uses a percentile-based approach on luminance values for robustness
/// against outliers (hot pixels, deep shadows).
pub fn compute_exposure_params(buf: &ImageBuffer, config: &ExposureConfig) -> ExposureParams {
    let data = buf.data();
    let npixels = buf.pixel_count();

    // Compute luminance for each pixel
    let mut luminance: Vec<f32> = Vec::with_capacity(npixels);
    for chunk in data.chunks_exact(3) {
        let l = 0.2126 * chunk[0] + 0.7152 * chunk[1] + 0.0722 * chunk[2];
        luminance.push(l);
    }

    luminance.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());

    let black_idx = ((npixels as f32 * config.black_percentile) as usize).min(npixels - 1);
    let white_idx = ((npixels as f32 * config.white_percentile) as usize).min(npixels - 1);

    let black_point = luminance[black_idx];
    let white_point = luminance[white_idx];

    let range = (white_point - black_point).max(1e-7);
    let scale = 1.0 / range;
    let offset = -black_point * scale;

    ExposureParams {
        black_point,
        white_point,
        scale,
        offset,
    }
}

/// Apply auto-exposure correction.
///
/// Uses **logarithmic mapping** from [black_point, white_point] → [0.0, 1.0].
/// After 1/x inversion the value distribution is heavily right-skewed
/// (most scene tones cluster near 1.0 while highlights extend to 50+).
/// A log curve compresses highlights and expands shadows, producing a
/// perceptually balanced result — equivalent to density-domain processing
/// used in professional film scanners.
///
/// All channels share the same log parameters (derived from luminance
/// percentiles) to preserve color balance.
pub fn auto_expose(buf: &mut ImageBuffer, config: &ExposureConfig) {
    let params = compute_exposure_params(buf, config);
    let ln_bp = params.black_point.max(1e-7).ln();
    let ln_range = (params.white_point.max(1e-7).ln() - ln_bp).max(1e-7);
    let inv_ln_range = 1.0 / ln_range;

    buf.par_rows_mut().for_each(|row| {
        for v in row.iter_mut() {
            *v = ((*v).max(1e-7).ln() - ln_bp)
                .mul_add(inv_ln_range, 0.0)
                .clamp(0.0, 1.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_expose_gray_ramp() {
        let mut buf = ImageBuffer::new(100, 1);
        // Linear ramp 0.1 to 1.0
        for x in 0..100u32 {
            let val = 0.1 + (x as f32 / 100.0) * 0.9;
            let px = buf.pixel_mut(x, 0);
            px[0] = val;
            px[1] = val;
            px[2] = val;
        }

        auto_expose(&mut buf, &ExposureConfig::default());

        // After auto-expose, the range should be roughly [0, 1]
        let min_val = buf.data().iter().cloned().fold(f32::INFINITY, f32::min);
        let max_val = buf.data().iter().cloned().fold(f32::NEG_INFINITY, f32::max);

        assert!(min_val < 0.05, "min should be near 0, got {}", min_val);
        assert!(max_val > 0.95, "max should be near 1, got {}", max_val);
    }

    #[test]
    fn test_exposure_params() {
        let mut buf = ImageBuffer::new(1000, 1);
        // Uniform ramp
        for x in 0..1000u32 {
            let val = x as f32 / 999.0;
            let px = buf.pixel_mut(x, 0);
            px[0] = val;
            px[1] = val;
            px[2] = val;
        }

        let config = ExposureConfig {
            black_percentile: 0.01,
            white_percentile: 0.99,
        };
        let params = compute_exposure_params(&buf, &config);

        assert!(params.black_point > 0.0);
        assert!(params.white_point < 1.0);
        assert!(params.scale > 1.0); // range is narrower than [0,1]
    }
}
