use crate::image::buffer::ImageBuffer;
use crate::SilverTurnError;
use serde::{Deserialize, Serialize};

/// Estimated film base color (per channel).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilmBase {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

/// Method used to remove the film base / orange mask.
///
/// Both approaches are valid hypotheses. Which one produces better results
/// depends on the scanner, film stock, and exposure. Real-world data should
/// drive the choice; neither is unconditionally "correct".
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BaseRemovalMethod {
    /// Division: `pixel[c] / base[c]`.
    /// Models the orange mask as a multiplicative bias in linear light.
    /// Film base pixels -> 1.0, scene pixels -> 0.0..1.0.
    #[default]
    Normalize,
    /// Subtraction: `pixel[c] - base[c]`.
    /// Models the orange mask as an additive bias (e.g., scanner black offset).
    /// Film base pixels -> 0.0, scene pixels -> negative (clamped to epsilon).
    Subtract,
}

/// Source used to determine the film base / orange mask reference.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum FilmBaseSource {
    /// Estimate the film base from a high percentile of bright pixels.
    #[default]
    AutoPercentile,
    /// Use an explicitly provided film base.
    Manual(FilmBase),
    /// Reserved future source: sample an eyedropper point.
    SamplePoint { x: u32, y: u32 },
    /// Reserved future source: sample a rectangular region.
    SampleRegion {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    /// Reserved future source: detect an inter-frame gap / leader.
    InterframeGap,
}

/// Configuration for film base estimation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FilmBaseConfig {
    /// Explicit source selection for film-base picking.
    pub source: FilmBaseSource,

    /// Percentile to use for statistical estimation (0.0-1.0).
    /// Default: 0.995 (99.5th percentile of negative = brightest = film base).
    pub percentile: f32,

    /// Legacy manual override compatibility path.
    ///
    /// New code should prefer `source = FilmBaseSource::Manual(...)`.
    pub manual_base: Option<FilmBase>,

    /// How to remove the film base from the image.
    pub method: BaseRemovalMethod,
}

impl Default for FilmBaseConfig {
    fn default() -> Self {
        Self {
            source: FilmBaseSource::default(),
            percentile: 0.995,
            manual_base: None,
            method: BaseRemovalMethod::default(),
        }
    }
}

/// Minimum value after base normalization to prevent division by zero.
pub const BASE_EPSILON: f32 = 1e-7;

/// Estimate film base using the configured source.
///
/// In a negative, the brightest pixels (highest linear values) correspond
/// to unexposed film, i.e. the pure film base + orange mask.
pub fn estimate_film_base(buf: &ImageBuffer, config: &FilmBaseConfig) -> crate::Result<FilmBase> {
    let source = match config.source {
        FilmBaseSource::AutoPercentile => {
            if let Some(base) = config.manual_base {
                FilmBaseSource::Manual(base)
            } else {
                FilmBaseSource::AutoPercentile
            }
        }
        other => other,
    };

    match source {
        FilmBaseSource::Manual(base) => return Ok(base),
        FilmBaseSource::AutoPercentile => {}
        FilmBaseSource::SamplePoint { .. }
        | FilmBaseSource::SampleRegion { .. }
        | FilmBaseSource::InterframeGap => {
            return Err(SilverTurnError::FilmBaseEstimation {
                reason: format!("film base source {:?} is not implemented yet", source),
            });
        }
    }

    let npixels = buf.pixel_count();
    if npixels == 0 {
        return Err(SilverTurnError::FilmBaseEstimation {
            reason: "empty image".into(),
        });
    }

    let data = buf.data();
    let mut r_vals: Vec<f32> = Vec::with_capacity(npixels);
    let mut g_vals: Vec<f32> = Vec::with_capacity(npixels);
    let mut b_vals: Vec<f32> = Vec::with_capacity(npixels);

    for chunk in data.chunks_exact(3) {
        r_vals.push(chunk[0]);
        g_vals.push(chunk[1]);
        b_vals.push(chunk[2]);
    }

    let percentile_idx = ((npixels as f32 * config.percentile) as usize).min(npixels - 1);

    r_vals.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    g_vals.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    b_vals.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());

    Ok(FilmBase {
        r: r_vals[percentile_idx],
        g: g_vals[percentile_idx],
        b: b_vals[percentile_idx],
    })
}

/// Remove film base using the configured method.
pub fn remove_film_base(buf: &mut ImageBuffer, base: &FilmBase, method: BaseRemovalMethod) {
    match method {
        BaseRemovalMethod::Normalize => normalize_film_base(buf, base),
        BaseRemovalMethod::Subtract => subtract_film_base(buf, base),
    }
}

/// Normalize out the film base by per-channel division.
///
/// Models the orange mask as a multiplicative bias in linear light:
///   scan_value[c] = scene_transmittance[c] * film_base[c]
///
/// To remove it: normalized[c] = scan_value[c] / film_base[c]
///
/// After normalization:
///   - Film base pixels -> 1.0 (fully transparent / unexposed)
///   - Scene pixels -> 0.0..1.0 (proportional to transmittance)
pub fn normalize_film_base(buf: &mut ImageBuffer, base: &FilmBase) {
    use rayon::prelude::*;
    let inv_r = 1.0 / base.r.max(BASE_EPSILON);
    let inv_g = 1.0 / base.g.max(BASE_EPSILON);
    let inv_b = 1.0 / base.b.max(BASE_EPSILON);

    buf.par_rows_mut().for_each(|row| {
        for chunk in row.chunks_exact_mut(3) {
            chunk[0] = (chunk[0] * inv_r).max(BASE_EPSILON);
            chunk[1] = (chunk[1] * inv_g).max(BASE_EPSILON);
            chunk[2] = (chunk[2] * inv_b).max(BASE_EPSILON);
        }
    });
}

/// Remove film base by per-channel subtraction.
///
/// Models the orange mask as an additive bias:
///   scan_value[c] = scene_signal[c] + film_base[c]
///
/// To remove it: corrected[c] = scan_value[c] - film_base[c]
///
/// After subtraction:
///   - Film base pixels -> epsilon (clamped above zero)
///   - Scene pixels -> residual signal (may need rescaling)
pub fn subtract_film_base(buf: &mut ImageBuffer, base: &FilmBase) {
    use rayon::prelude::*;
    let base_r = base.r;
    let base_g = base.g;
    let base_b = base.b;

    buf.par_rows_mut().for_each(|row| {
        for chunk in row.chunks_exact_mut(3) {
            chunk[0] = (chunk[0] - base_r).max(BASE_EPSILON);
            chunk[1] = (chunk[1] - base_g).max(BASE_EPSILON);
            chunk[2] = (chunk[2] - base_b).max(BASE_EPSILON);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_estimate_film_base_synthetic() {
        let buf = ImageBuffer::synthetic_negative(100, 100);
        let config = FilmBaseConfig::default();
        let base = estimate_film_base(&buf, &config).unwrap();

        assert!(base.r > base.g, "R base should exceed G base");
        assert!(base.g > base.b, "G base should exceed B base");
    }

    #[test]
    fn test_manual_source_uses_provided_base() {
        let buf = ImageBuffer::new(0, 0);
        let config = FilmBaseConfig {
            source: FilmBaseSource::Manual(FilmBase {
                r: 0.5,
                g: 0.3,
                b: 0.1,
            }),
            percentile: 0.123,
            manual_base: None,
            ..Default::default()
        };
        let base = estimate_film_base(&buf, &config).unwrap();
        assert_eq!(
            base,
            FilmBase {
                r: 0.5,
                g: 0.3,
                b: 0.1
            }
        );
    }

    #[test]
    fn test_legacy_manual_override_compatibility() {
        let buf = ImageBuffer::new(0, 0);
        let config = FilmBaseConfig {
            manual_base: Some(FilmBase {
                r: 0.6,
                g: 0.4,
                b: 0.2,
            }),
            ..Default::default()
        };
        let base = estimate_film_base(&buf, &config).unwrap();
        assert_eq!(
            base,
            FilmBase {
                r: 0.6,
                g: 0.4,
                b: 0.2
            }
        );
    }

    #[test]
    fn test_normalize_film_base() {
        let mut buf = ImageBuffer::new(2, 2);
        for chunk in buf.data_mut().chunks_exact_mut(3) {
            chunk[0] = 0.4;
            chunk[1] = 0.3;
            chunk[2] = 0.2;
        }
        let base = FilmBase {
            r: 0.8,
            g: 0.6,
            b: 0.4,
        };
        normalize_film_base(&mut buf, &base);
        for chunk in buf.data().chunks_exact(3) {
            assert!((chunk[0] - 0.5).abs() < 1e-5, "R: {}", chunk[0]);
            assert!((chunk[1] - 0.5).abs() < 1e-5, "G: {}", chunk[1]);
            assert!((chunk[2] - 0.5).abs() < 1e-5, "B: {}", chunk[2]);
        }
    }

    #[test]
    fn test_subtract_film_base() {
        let mut buf = ImageBuffer::new(2, 2);
        for chunk in buf.data_mut().chunks_exact_mut(3) {
            chunk[0] = 0.9;
            chunk[1] = 0.7;
            chunk[2] = 0.5;
        }
        let base = FilmBase {
            r: 0.8,
            g: 0.6,
            b: 0.4,
        };
        subtract_film_base(&mut buf, &base);
        for chunk in buf.data().chunks_exact(3) {
            assert!((chunk[0] - 0.1).abs() < 1e-5, "R: {}", chunk[0]);
            assert!((chunk[1] - 0.1).abs() < 1e-5, "G: {}", chunk[1]);
            assert!((chunk[2] - 0.1).abs() < 1e-5, "B: {}", chunk[2]);
        }
    }

    #[test]
    fn test_subtract_clamps_to_epsilon() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.3;
        buf.data_mut()[1] = 0.3;
        buf.data_mut()[2] = 0.3;
        let base = FilmBase {
            r: 0.8,
            g: 0.6,
            b: 0.4,
        };
        subtract_film_base(&mut buf, &base);
        for &v in buf.data() {
            assert!(v > 0.0, "should be positive, got {}", v);
            assert!(v <= BASE_EPSILON * 2.0, "should be near epsilon, got {}", v);
        }
    }

    #[test]
    fn test_remove_dispatches_normalize() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.4;
        buf.data_mut()[1] = 0.3;
        buf.data_mut()[2] = 0.2;
        let base = FilmBase {
            r: 0.8,
            g: 0.6,
            b: 0.4,
        };
        remove_film_base(&mut buf, &base, BaseRemovalMethod::Normalize);
        assert!((buf.data()[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn test_remove_dispatches_subtract() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.9;
        buf.data_mut()[1] = 0.7;
        buf.data_mut()[2] = 0.5;
        let base = FilmBase {
            r: 0.8,
            g: 0.6,
            b: 0.4,
        };
        remove_film_base(&mut buf, &base, BaseRemovalMethod::Subtract);
        assert!((buf.data()[0] - 0.1).abs() < 1e-5);
    }

    #[test]
    fn test_normalize_base_pixels_become_one() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.85;
        buf.data_mut()[1] = 0.65;
        buf.data_mut()[2] = 0.42;
        let base = FilmBase {
            r: 0.85,
            g: 0.65,
            b: 0.42,
        };
        normalize_film_base(&mut buf, &base);
        for &v in buf.data() {
            assert!(
                (v - 1.0).abs() < 1e-5,
                "base pixel should become 1.0, got {}",
                v
            );
        }
    }
}
