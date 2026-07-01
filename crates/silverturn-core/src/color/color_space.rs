/// sRGB gamma: linear → sRGB transfer function (per channel).
#[inline]
pub fn linear_to_srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// sRGB inverse gamma: sRGB → linear (per channel).
#[inline]
pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_srgb_roundtrip() {
        for i in 0..=100 {
            let linear = i as f32 / 100.0;
            let srgb = linear_to_srgb(linear);
            let back = srgb_to_linear(srgb);
            assert!(
                (linear - back).abs() < 1e-5,
                "roundtrip failed for {}: srgb={}, back={}",
                linear,
                srgb,
                back
            );
        }
    }

    #[test]
    fn test_srgb_endpoints() {
        assert!((linear_to_srgb(0.0)).abs() < 1e-7);
        assert!((linear_to_srgb(1.0) - 1.0).abs() < 1e-5);
    }
}
