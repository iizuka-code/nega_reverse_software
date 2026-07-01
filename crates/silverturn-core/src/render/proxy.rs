use crate::image::buffer::{ColorSpace, ImageBuffer};
use crate::render::types::RawSensorKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorProxyFallback {
    UnsupportedSensorLayout,
    MissingMosaicBuffer,
    EmptyActiveArea,
}

#[derive(Debug, Clone)]
pub enum SensorProxyResult {
    Generated(ImageBuffer),
    Fallback(SensorProxyFallback),
}

#[derive(Debug, Clone)]
pub struct BayerSensorProxySpec<'a> {
    pub sensor_kind: RawSensorKind,
    pub mosaic: &'a [u16],
    pub raw_width: u32,
    pub raw_height: u32,
    pub active_area: Option<[u32; 4]>,
    pub cfa_filters: Option<u32>,
    pub cdesc: Option<[u8; 4]>,
    pub black_level: [f32; 4],
    pub white_level: f32,
}

pub fn normalize_sensor_sample(sample: u16, black_level: f32, white_level: f32) -> f32 {
    let white_level = white_level.max(black_level + 1.0);
    ((sample as f32 - black_level) / (white_level - black_level)).clamp(0.0, 1.0)
}

pub fn build_bayer_sensor_proxy(spec: &BayerSensorProxySpec<'_>) -> SensorProxyResult {
    if spec.sensor_kind != RawSensorKind::Bayer {
        return SensorProxyResult::Fallback(SensorProxyFallback::UnsupportedSensorLayout);
    }

    let Some(filters) = spec.cfa_filters else {
        return SensorProxyResult::Fallback(SensorProxyFallback::UnsupportedSensorLayout);
    };

    let expected_len = spec.raw_width as usize * spec.raw_height as usize;
    if spec.mosaic.len() < expected_len {
        return SensorProxyResult::Fallback(SensorProxyFallback::MissingMosaicBuffer);
    }

    let [left, top, width, height] =
        spec.active_area
            .unwrap_or([0, 0, spec.raw_width, spec.raw_height]);
    let left = left.min(spec.raw_width);
    let top = top.min(spec.raw_height);
    let width = width.min(spec.raw_width.saturating_sub(left));
    let height = height.min(spec.raw_height.saturating_sub(top));

    if width < 2 || height < 2 {
        return SensorProxyResult::Fallback(SensorProxyFallback::EmptyActiveArea);
    }

    let proxy_width = width / 2;
    let proxy_height = height / 2;
    let cdesc = spec.cdesc.unwrap_or(*b"RGBG");
    let mut image = ImageBuffer::new(proxy_width, proxy_height);
    image.color_space = ColorSpace::LinearRgb;

    for out_y in 0..proxy_height {
        for out_x in 0..proxy_width {
            let mut sums = [0.0f32; 3];
            let mut counts = [0u32; 3];
            let mut luminance_sum = 0.0f32;
            let mut luminance_count = 0u32;

            for dy in 0..2 {
                for dx in 0..2 {
                    let src_x = left + out_x * 2 + dx;
                    let src_y = top + out_y * 2 + dy;
                    let raw_index = (src_y * spec.raw_width + src_x) as usize;
                    let cfa_index = bayer_color_index(filters, src_y, src_x);
                    let normalized = normalize_sensor_sample(
                        spec.mosaic[raw_index],
                        spec.black_level[cfa_index],
                        spec.white_level,
                    );
                    luminance_sum += normalized;
                    luminance_count += 1;

                    if let Some(channel) = rgb_channel_for_cfa(cfa_index, &cdesc) {
                        sums[channel] += normalized;
                        counts[channel] += 1;
                    }
                }
            }

            let fallback_value = if luminance_count == 0 {
                0.0
            } else {
                luminance_sum / luminance_count as f32
            };
            let pixel = image.pixel_mut(out_x, out_y);
            for channel in 0..3 {
                pixel[channel] = if counts[channel] > 0 {
                    sums[channel] / counts[channel] as f32
                } else {
                    fallback_value
                };
            }
        }
    }

    SensorProxyResult::Generated(image)
}

fn bayer_color_index(filters: u32, row: u32, col: u32) -> usize {
    ((filters >> ((((row << 1) & 14) + (col & 1)) << 1)) & 3) as usize
}

fn rgb_channel_for_cfa(cfa_index: usize, cdesc: &[u8; 4]) -> Option<usize> {
    let symbol = cdesc
        .get(cfa_index)
        .copied()
        .unwrap_or(b'?')
        .to_ascii_uppercase();
    match symbol {
        b'R' => Some(0),
        b'G' => Some(1),
        b'B' => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_filters(cell: [[u32; 2]; 2]) -> u32 {
        let mut filters = 0u32;
        for row in 0..8u32 {
            for col in 0..2u32 {
                let color = cell[(row as usize) & 1][(col as usize) & 1];
                let shift = ((((row << 1) & 14) + (col & 1)) << 1) as u32;
                filters |= color << shift;
            }
        }
        filters
    }

    #[test]
    fn sensor_normalization_applies_black_and_white_points() {
        assert_eq!(normalize_sensor_sample(128, 128.0, 4095.0), 0.0);
        assert!((normalize_sensor_sample(2111, 128.0, 4095.0) - 0.5).abs() < 0.001);
        assert_eq!(normalize_sensor_sample(5000, 128.0, 4095.0), 1.0);
    }

    #[test]
    fn bayer_proxy_builds_half_res_rgb_cells() {
        let filters = pack_filters([[0, 1], [1, 2]]);
        let mosaic = vec![
            1000, 2000, 1500, 2500, 2000, 3000, 2500, 3500, 1200, 2200, 1800, 2800, 2200, 3200,
            2800, 3800,
        ];
        let spec = BayerSensorProxySpec {
            sensor_kind: RawSensorKind::Bayer,
            mosaic: &mosaic,
            raw_width: 4,
            raw_height: 4,
            active_area: Some([0, 0, 4, 4]),
            cfa_filters: Some(filters),
            cdesc: Some(*b"RGBG"),
            black_level: [0.0; 4],
            white_level: 4000.0,
        };

        let SensorProxyResult::Generated(proxy) = build_bayer_sensor_proxy(&spec) else {
            panic!("proxy should be generated");
        };

        assert_eq!(proxy.width(), 2);
        assert_eq!(proxy.height(), 2);
        let first = proxy.pixel(0, 0);
        assert!((first[0] - 0.25).abs() < 0.001);
        assert!((first[1] - 0.5).abs() < 0.001);
        assert!((first[2] - 0.75).abs() < 0.001);
    }

    #[test]
    fn unsupported_sensor_layout_falls_back() {
        let spec = BayerSensorProxySpec {
            sensor_kind: RawSensorKind::XTrans,
            mosaic: &[0u16; 4],
            raw_width: 2,
            raw_height: 2,
            active_area: Some([0, 0, 2, 2]),
            cfa_filters: Some(0),
            cdesc: Some(*b"RGBG"),
            black_level: [0.0; 4],
            white_level: 1024.0,
        };

        let result = build_bayer_sensor_proxy(&spec);
        assert!(matches!(
            result,
            SensorProxyResult::Fallback(SensorProxyFallback::UnsupportedSensorLayout)
        ));
    }
}
