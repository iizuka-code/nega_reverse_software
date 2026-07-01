use crate::image::buffer::ImageBuffer;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// White balance configuration.
///
/// Multipliers for R and B channels (G is the reference at 1.0).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhiteBalanceConfig {
    /// Red channel multiplier. Default: 1.0 (neutral).
    pub red_mult: f32,
    /// Blue channel multiplier. Default: 1.0 (neutral).
    pub blue_mult: f32,
}

impl Default for WhiteBalanceConfig {
    fn default() -> Self {
        Self {
            red_mult: 1.0,
            blue_mult: 1.0,
        }
    }
}

/// Apply white balance multipliers.
///
/// `pixel[R] *= red_mult`, `pixel[B] *= blue_mult`, G unchanged.
pub fn apply_white_balance(buf: &mut ImageBuffer, config: &WhiteBalanceConfig) {
    if (config.red_mult - 1.0).abs() < 1e-7 && (config.blue_mult - 1.0).abs() < 1e-7 {
        return; // No-op for neutral WB
    }

    let r_mult = config.red_mult;
    let b_mult = config.blue_mult;

    buf.par_rows_mut().for_each(|row| {
        for chunk in row.chunks_exact_mut(3) {
            chunk[0] *= r_mult;
            chunk[2] *= b_mult;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_neutral_wb_is_noop() {
        let mut buf = ImageBuffer::new(4, 4);
        for v in buf.data_mut().iter_mut() {
            *v = 0.5;
        }
        let original = buf.data().to_vec();

        apply_white_balance(&mut buf, &WhiteBalanceConfig::default());

        assert_eq!(buf.data(), original.as_slice());
    }

    #[test]
    fn test_wb_multipliers() {
        let mut buf = ImageBuffer::new(1, 1);
        let data = buf.data_mut();
        data[0] = 0.5; // R
        data[1] = 0.5; // G
        data[2] = 0.5; // B

        apply_white_balance(
            &mut buf,
            &WhiteBalanceConfig {
                red_mult: 2.0,
                blue_mult: 0.5,
            },
        );

        let d = buf.data();
        assert!((d[0] - 1.0).abs() < 1e-6); // R * 2
        assert!((d[1] - 0.5).abs() < 1e-6); // G unchanged
        assert!((d[2] - 0.25).abs() < 1e-6); // B * 0.5
    }
}
