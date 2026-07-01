use crate::image::buffer::ImageBuffer;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Configuration for negative-to-positive inversion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InversionConfig {
    /// Minimum input value to prevent division by zero.
    pub epsilon: f32,
}

impl Default for InversionConfig {
    fn default() -> Self {
        Self { epsilon: 1e-7 }
    }
}

/// Invert a negative to positive: `out[c] = 1.0 / in[c]` per channel.
///
/// Operates in linear light. Input should have film base already subtracted.
/// Parallelized over rows via rayon.
pub fn invert_negative(buf: &mut ImageBuffer, config: &InversionConfig) {
    let eps = config.epsilon;
    buf.par_rows_mut().for_each(|row| {
        for v in row.iter_mut() {
            *v = 1.0 / v.max(eps);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invert_known_values() {
        let mut buf = ImageBuffer::new(1, 1);
        let data = buf.data_mut();
        data[0] = 0.5;
        data[1] = 0.25;
        data[2] = 0.125;

        invert_negative(&mut buf, &InversionConfig::default());

        let d = buf.data();
        assert!((d[0] - 2.0).abs() < 1e-6);
        assert!((d[1] - 4.0).abs() < 1e-6);
        assert!((d[2] - 8.0).abs() < 1e-6);
    }

    #[test]
    fn test_invert_self_inverse() {
        let mut buf = ImageBuffer::new(4, 4);
        // Fill with values that survive double inversion
        for (i, v) in buf.data_mut().iter_mut().enumerate() {
            *v = 0.1 + (i as f32) * 0.01;
        }
        let original = buf.data().to_vec();

        let config = InversionConfig::default();
        invert_negative(&mut buf, &config);
        invert_negative(&mut buf, &config);

        for (orig, result) in original.iter().zip(buf.data().iter()) {
            assert!(
                (orig - result).abs() < 1e-4,
                "self-inverse failed: {} vs {}",
                orig,
                result
            );
        }
    }

    #[test]
    fn test_invert_epsilon_handling() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = 0.0; // would cause div by zero
        buf.data_mut()[1] = -1.0; // negative
        buf.data_mut()[2] = 1e-10; // very small

        invert_negative(&mut buf, &InversionConfig::default());

        let d = buf.data();
        assert!(d[0].is_finite());
        assert!(d[1].is_finite());
        assert!(d[2].is_finite());
    }
}
