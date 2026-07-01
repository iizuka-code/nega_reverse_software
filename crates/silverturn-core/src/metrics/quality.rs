use crate::image::buffer::ImageBuffer;
use crate::metrics::histogram::Histogram;
use serde::{Deserialize, Serialize};

/// Quality metrics computed from a converted positive image.
///
/// These metrics are used for:
/// 1. Golden test regression (did a code change break quality?)
/// 2. Sweet-spot WB search objective function (M1)
/// 3. User reporting (how good is this conversion?)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionMetrics {
    /// Fraction of R pixels at 0.0 or 1.0
    pub clipping_rate_r: f32,
    /// Fraction of G pixels at 0.0 or 1.0
    pub clipping_rate_g: f32,
    /// Fraction of B pixels at 0.0 or 1.0
    pub clipping_rate_b: f32,
    /// Luminance-based dynamic range in stops (log2)
    pub dynamic_range_stops: f32,
    /// Shannon entropy of the luminance histogram
    pub histogram_entropy: f32,
    /// Mean luminance
    pub mean_luminance: f32,
}

const CLIP_THRESHOLD_LOW: f32 = 1.0 / 65535.0;
const CLIP_THRESHOLD_HIGH: f32 = 1.0 - CLIP_THRESHOLD_LOW;

/// Compute quality metrics for a converted image.
pub fn compute_metrics(buf: &ImageBuffer) -> ConversionMetrics {
    let npixels = buf.pixel_count();
    if npixels == 0 {
        return ConversionMetrics {
            clipping_rate_r: 0.0,
            clipping_rate_g: 0.0,
            clipping_rate_b: 0.0,
            dynamic_range_stops: 0.0,
            histogram_entropy: 0.0,
            mean_luminance: 0.0,
        };
    }

    let data = buf.data();
    let mut clip_r = 0u64;
    let mut clip_g = 0u64;
    let mut clip_b = 0u64;
    let mut lum_sum = 0.0f64;
    let mut lum_min = f32::INFINITY;
    let mut lum_max = f32::NEG_INFINITY;
    let mut lum_hist = Histogram::new(4096);

    for chunk in data.chunks_exact(3) {
        let r = chunk[0];
        let g = chunk[1];
        let b = chunk[2];

        if r <= CLIP_THRESHOLD_LOW || r >= CLIP_THRESHOLD_HIGH {
            clip_r += 1;
        }
        if g <= CLIP_THRESHOLD_LOW || g >= CLIP_THRESHOLD_HIGH {
            clip_g += 1;
        }
        if b <= CLIP_THRESHOLD_LOW || b >= CLIP_THRESHOLD_HIGH {
            clip_b += 1;
        }

        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        lum_sum += lum as f64;
        lum_min = lum_min.min(lum);
        lum_max = lum_max.max(lum);
        lum_hist.add(lum);
    }

    let npf = npixels as f32;

    // Dynamic range: log2(max / min), avoiding division by zero
    let dr = if lum_min > 1e-7 && lum_max > lum_min {
        (lum_max / lum_min).log2()
    } else {
        0.0
    };

    ConversionMetrics {
        clipping_rate_r: clip_r as f32 / npf,
        clipping_rate_g: clip_g as f32 / npf,
        clipping_rate_b: clip_b as f32 / npf,
        dynamic_range_stops: dr,
        histogram_entropy: lum_hist.entropy(),
        mean_luminance: (lum_sum / npixels as f64) as f32,
    }
}

pub fn compute_luminance_histogram(buf: &ImageBuffer, bins: usize) -> Vec<u32> {
    if bins == 0 || buf.pixel_count() == 0 {
        return Vec::new();
    }

    let mut histogram = Histogram::new(bins);
    for chunk in buf.data().chunks_exact(3) {
        let lum = 0.2126 * chunk[0] + 0.7152 * chunk[1] + 0.0722 * chunk[2];
        histogram.add(lum);
    }

    histogram
        .bins()
        .iter()
        .map(|&count| count.min(u64::from(u32::MAX)) as u32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metrics_uniform_gray() {
        let mut buf = ImageBuffer::new(100, 100);
        for v in buf.data_mut().iter_mut() {
            *v = 0.5;
        }
        let m = compute_metrics(&buf);
        assert!(m.clipping_rate_r < 0.001);
        assert!(m.clipping_rate_g < 0.001);
        assert!(m.clipping_rate_b < 0.001);
        assert!((m.mean_luminance - 0.5).abs() < 0.01);
    }

    #[test]
    fn test_metrics_clipped_image() {
        let mut buf = ImageBuffer::new(10, 10);
        // All pixels at max
        for v in buf.data_mut().iter_mut() {
            *v = 1.0;
        }
        let m = compute_metrics(&buf);
        assert!(
            m.clipping_rate_r > 0.99,
            "all-white should clip: {}",
            m.clipping_rate_r
        );
    }

    #[test]
    fn histogram_uses_requested_bin_count() {
        let mut buf = ImageBuffer::new(2, 1);
        buf.data_mut()
            .copy_from_slice(&[0.1, 0.1, 0.1, 0.9, 0.9, 0.9]);

        let histogram = compute_luminance_histogram(&buf, 4);

        assert_eq!(histogram.len(), 4);
        assert_eq!(histogram.iter().sum::<u32>(), 2);
    }
}
