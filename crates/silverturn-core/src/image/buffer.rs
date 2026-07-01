use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Color space tag for an ImageBuffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    /// Raw sensor / scanner data, linear light
    LinearRgb,
    /// Backend working-space linear preview/export representation
    LinearRec2020,
    /// sRGB with gamma transfer function
    Srgb,
}

/// Metadata extracted from the source file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImageMetadata {
    pub source_path: Option<PathBuf>,
    pub bit_depth: Option<u16>,
    pub decoder_mode: Option<String>,
}

/// Core image buffer: contiguous f32 pixels in [R, G, B, R, G, B, ...] order.
///
/// All pipeline stages operate on this type. Internal representation is always
/// linear-light f32 to avoid quantization artifacts across multi-step processing.
#[derive(Clone)]
pub struct ImageBuffer {
    width: u32,
    height: u32,
    /// Length = width * height * 3
    data: Vec<f32>,
    pub color_space: ColorSpace,
    pub metadata: ImageMetadata,
}

impl ImageBuffer {
    /// Create a new black image.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0.0; (width as usize) * (height as usize) * 3],
            color_space: ColorSpace::LinearRgb,
            metadata: ImageMetadata::default(),
        }
    }

    /// Create from a u16 slice, normalizing to [0.0, 1.0].
    /// Expects `raw.len() == width * height * 3`.
    pub fn from_u16(raw: &[u16], width: u32, height: u32) -> Self {
        assert_eq!(
            raw.len(),
            (width as usize) * (height as usize) * 3,
            "u16 slice length mismatch: expected {}, got {}",
            (width as usize) * (height as usize) * 3,
            raw.len()
        );
        let data: Vec<f32> = raw.iter().map(|&v| v as f32 / 65535.0).collect();
        Self {
            width,
            height,
            data,
            color_space: ColorSpace::LinearRgb,
            metadata: ImageMetadata {
                bit_depth: Some(16),
                ..Default::default()
            },
        }
    }

    /// Create from a u8 slice, normalizing to [0.0, 1.0].
    /// Expects `raw.len() == width * height * 3`.
    pub fn from_u8(raw: &[u8], width: u32, height: u32) -> Self {
        assert_eq!(
            raw.len(),
            (width as usize) * (height as usize) * 3,
            "u8 slice length mismatch: expected {}, got {}",
            (width as usize) * (height as usize) * 3,
            raw.len()
        );
        let data: Vec<f32> = raw.iter().map(|&v| v as f32 / 255.0).collect();
        Self {
            width,
            height,
            data,
            color_space: ColorSpace::LinearRgb,
            metadata: ImageMetadata {
                bit_depth: Some(8),
                ..Default::default()
            },
        }
    }

    /// Create a synthetic negative for testing/benchmarks.
    ///
    /// Simulates an orange-masked color negative with:
    /// - A 5% border of pure film base (simulating the unexposed rebate)
    /// - An inner scene region with densities ranging from 20% to 70% of base
    ///
    /// Film base values: R=0.85, G=0.65, B=0.42 (typical orange mask).
    pub fn synthetic_negative(width: u32, height: u32) -> Self {
        let npixels = (width as usize) * (height as usize);
        let mut data = vec![0.0f32; npixels * 3];

        let base_r: f32 = 0.85;
        let base_g: f32 = 0.65;
        let base_b: f32 = 0.42;

        let border = (width.min(height) as f32 * 0.05).max(1.0) as usize;

        for y in 0..height as usize {
            for x in 0..width as usize {
                let idx = (y * width as usize + x) * 3;
                let is_border = x < border
                    || x >= width as usize - border
                    || y < border
                    || y >= height as usize - border;

                if is_border {
                    // Pure film base (unexposed border)
                    data[idx] = base_r;
                    data[idx + 1] = base_g;
                    data[idx + 2] = base_b;
                } else {
                    // Scene content: gradient from 20% to 70% of base
                    let inner_w = (width as usize - 2 * border) as f32;
                    let t = (x - border) as f32 / inner_w; // 0..1
                    let density = 0.20 + t * 0.50; // 0.20..0.70
                    data[idx] = base_r * density;
                    data[idx + 1] = base_g * density;
                    data[idx + 2] = base_b * density;
                }
            }
        }
        Self {
            width,
            height,
            data,
            color_space: ColorSpace::LinearRgb,
            metadata: ImageMetadata::default(),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn data(&self) -> &[f32] {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut [f32] {
        &mut self.data
    }

    /// Number of pixels (width * height).
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Get a single pixel as &[f32; 3].
    pub fn pixel(&self, x: u32, y: u32) -> &[f32] {
        let idx = (y as usize * self.width as usize + x as usize) * 3;
        &self.data[idx..idx + 3]
    }

    /// Get a mutable pixel as &mut [f32].
    pub fn pixel_mut(&mut self, x: u32, y: u32) -> &mut [f32] {
        let w = self.width as usize;
        let idx = (y as usize * w + x as usize) * 3;
        &mut self.data[idx..idx + 3]
    }

    /// Iterate over rows as &[f32] slices (each row = width * 3 floats).
    pub fn rows(&self) -> impl Iterator<Item = &[f32]> {
        self.data.chunks_exact(self.width as usize * 3)
    }

    /// Parallel mutable row chunks for rayon processing.
    /// Each chunk is one row (width * 3 floats).
    pub fn par_rows_mut(&mut self) -> rayon::slice::ChunksMut<'_, f32> {
        let row_len = self.width as usize * 3;
        self.data.par_chunks_mut(row_len)
    }

    /// Convert f32 [0.0, 1.0] to u16 [0, 65535] with clamping.
    pub fn to_u16(&self) -> Vec<u16> {
        self.data
            .par_iter()
            .map(|&v| (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16)
            .collect()
    }

    /// Convert f32 [0.0, 1.0] to u8 [0, 255] with clamping.
    pub fn to_u8(&self) -> Vec<u8> {
        self.data
            .par_iter()
            .map(|&v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            .collect()
    }

    /// Fast box-filter downsample by an integer factor.
    pub fn downsample(&self, factor: u32) -> Self {
        assert!(factor >= 1);
        if factor == 1 {
            return self.clone();
        }
        let new_w = self.width / factor;
        let new_h = self.height / factor;
        let mut out = ImageBuffer::new(new_w, new_h);
        let f = factor as usize;
        let area = (f * f) as f32;
        let w = self.width as usize;

        out.data
            .par_chunks_mut(new_w as usize * 3)
            .enumerate()
            .for_each(|(ny, row)| {
                for nx in 0..new_w as usize {
                    let mut sum = [0.0f32; 3];
                    for dy in 0..f {
                        for dx in 0..f {
                            let sy = ny * f + dy;
                            let sx = nx * f + dx;
                            let idx = (sy * w + sx) * 3;
                            sum[0] += self.data[idx];
                            sum[1] += self.data[idx + 1];
                            sum[2] += self.data[idx + 2];
                        }
                    }
                    let oidx = nx * 3;
                    row[oidx] = sum[0] / area;
                    row[oidx + 1] = sum[1] / area;
                    row[oidx + 2] = sum[2] / area;
                }
            });
        out.color_space = self.color_space;
        out.metadata = self.metadata.clone();
        out
    }

    /// Downsample to fit inside the requested maximum dimension.
    pub fn downsample_to_max(&self, max_dim: u32) -> Self {
        if max_dim == 0 {
            return ImageBuffer::new(0, 0);
        }

        let largest = self.width.max(self.height);
        if largest <= max_dim {
            return self.clone();
        }

        let factor = largest.div_ceil(max_dim).max(1);
        self.downsample(factor)
    }

    /// Bilinear resize to an exact output size.
    pub fn resize_to(&self, new_width: u32, new_height: u32) -> Self {
        if new_width == 0 || new_height == 0 {
            return ImageBuffer::new(0, 0);
        }
        if self.width == new_width && self.height == new_height {
            return self.clone();
        }
        if self.width == 0 || self.height == 0 {
            return ImageBuffer::new(new_width, new_height);
        }

        let mut out = ImageBuffer::new(new_width, new_height);
        out.color_space = self.color_space;
        out.metadata = self.metadata.clone();

        let src_w = self.width as usize;
        let src_h = self.height as usize;
        let dst_w = new_width as usize;
        let dst_h = new_height as usize;
        let scale_x = if dst_w > 1 {
            (src_w.saturating_sub(1)) as f32 / (dst_w - 1) as f32
        } else {
            0.0
        };
        let scale_y = if dst_h > 1 {
            (src_h.saturating_sub(1)) as f32 / (dst_h - 1) as f32
        } else {
            0.0
        };

        out.data
            .par_chunks_mut(dst_w * 3)
            .enumerate()
            .for_each(|(y, row)| {
                let src_y = y as f32 * scale_y;
                let y0 = src_y.floor() as usize;
                let y1 = (y0 + 1).min(src_h - 1);
                let fy = src_y - y0 as f32;
                for x in 0..dst_w {
                    let src_x = x as f32 * scale_x;
                    let x0 = src_x.floor() as usize;
                    let x1 = (x0 + 1).min(src_w - 1);
                    let fx = src_x - x0 as f32;
                    for channel in 0..3 {
                        let p00 = self.data[(y0 * src_w + x0) * 3 + channel];
                        let p10 = self.data[(y0 * src_w + x1) * 3 + channel];
                        let p01 = self.data[(y1 * src_w + x0) * 3 + channel];
                        let p11 = self.data[(y1 * src_w + x1) * 3 + channel];
                        let top = p00 + (p10 - p00) * fx;
                        let bottom = p01 + (p11 - p01) * fx;
                        row[x * 3 + channel] = top + (bottom - top) * fy;
                    }
                }
            });
        out
    }

    /// Copy a rectangular tile from the buffer.
    pub fn tile(&self, origin_x: u32, origin_y: u32, tile_width: u32, tile_height: u32) -> Self {
        let clamped_x = origin_x.min(self.width);
        let clamped_y = origin_y.min(self.height);
        let end_x = origin_x.saturating_add(tile_width).min(self.width);
        let end_y = origin_y.saturating_add(tile_height).min(self.height);
        let width = end_x.saturating_sub(clamped_x);
        let height = end_y.saturating_sub(clamped_y);
        let mut out = ImageBuffer::new(width, height);
        out.color_space = self.color_space;
        out.metadata = self.metadata.clone();

        if width == 0 || height == 0 {
            return out;
        }

        let src_width = self.width as usize;
        let dst_width = width as usize;

        for row in 0..height as usize {
            let src_row = clamped_y as usize + row;
            let src_start = (src_row * src_width + clamped_x as usize) * 3;
            let src_end = src_start + dst_width * 3;
            let dst_start = row * dst_width * 3;
            let dst_end = dst_start + dst_width * 3;
            out.data[dst_start..dst_end].copy_from_slice(&self.data[src_start..src_end]);
        }

        out
    }

    /// Estimated memory usage in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.data.len() * std::mem::size_of::<f32>()
    }
}

impl std::fmt::Debug for ImageBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageBuffer")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("color_space", &self.color_space)
            .field("memory_mb", &(self.memory_bytes() as f64 / 1_048_576.0))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_creates_black_image() {
        let buf = ImageBuffer::new(10, 10);
        assert_eq!(buf.width(), 10);
        assert_eq!(buf.height(), 10);
        assert_eq!(buf.data().len(), 300);
        assert!(buf.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn test_from_u16_roundtrip() {
        let u16_data: Vec<u16> = (0..300).map(|i| (i * 218) as u16).collect();
        let buf = ImageBuffer::from_u16(&u16_data, 10, 10);
        let back = buf.to_u16();
        for (original, converted) in u16_data.iter().zip(back.iter()) {
            assert!(
                (*original as i32 - *converted as i32).unsigned_abs() <= 1,
                "u16 roundtrip error: {} vs {}",
                original,
                converted
            );
        }
    }

    #[test]
    fn test_from_u8_roundtrip() {
        let u8_data: Vec<u8> = (0..300).map(|i| (i % 256) as u8).collect();
        let buf = ImageBuffer::from_u8(&u8_data, 10, 10);
        let back = buf.to_u8();
        assert_eq!(u8_data, back);
    }

    #[test]
    fn test_pixel_access() {
        let mut buf = ImageBuffer::new(4, 4);
        let px = buf.pixel_mut(2, 3);
        px[0] = 1.0;
        px[1] = 0.5;
        px[2] = 0.25;
        let px = buf.pixel(2, 3);
        assert_eq!(px, &[1.0, 0.5, 0.25]);
    }

    #[test]
    fn test_downsample() {
        // 4x4 uniform image
        let mut buf = ImageBuffer::new(4, 4);
        for v in buf.data_mut().iter_mut() {
            *v = 0.5;
        }
        let small = buf.downsample(2);
        assert_eq!(small.width(), 2);
        assert_eq!(small.height(), 2);
        for &v in small.data() {
            assert!((v - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn test_to_u16_clamps() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = -0.5; // below zero
        buf.data_mut()[1] = 1.5; // above one
        buf.data_mut()[2] = 0.5; // normal
        let u16s = buf.to_u16();
        assert_eq!(u16s[0], 0);
        assert_eq!(u16s[1], 65535);
        assert!((u16s[2] as i32 - 32768).unsigned_abs() <= 1);
    }

    #[test]
    fn test_to_u8_clamps() {
        let mut buf = ImageBuffer::new(1, 1);
        buf.data_mut()[0] = -0.5;
        buf.data_mut()[1] = 1.5;
        buf.data_mut()[2] = 0.5;
        let u8s = buf.to_u8();
        assert_eq!(u8s[0], 0);
        assert_eq!(u8s[1], 255);
        assert_eq!(u8s[2], 128);
    }

    #[test]
    fn test_downsample_to_max_limits_largest_dimension() {
        let buf = ImageBuffer::new(4200, 2100);
        let small = buf.downsample_to_max(1400);
        assert_eq!(small.width(), 1400);
        assert_eq!(small.height(), 700);
    }

    #[test]
    fn test_resize_to_exact_dimensions() {
        let image = ImageBuffer::synthetic_negative(8, 6);
        let resized = image.resize_to(4, 3);

        assert_eq!(resized.width(), 4);
        assert_eq!(resized.height(), 3);
        assert_eq!(resized.color_space, image.color_space);
        assert!(resized.data().iter().all(|value| value.is_finite()));
    }

    #[test]
    fn test_tile_crops_requested_region() {
        let mut buf = ImageBuffer::new(4, 4);
        for (index, value) in buf.data_mut().iter_mut().enumerate() {
            *value = index as f32;
        }

        let tile = buf.tile(1, 1, 2, 2);
        assert_eq!(tile.width(), 2);
        assert_eq!(tile.height(), 2);
        assert_eq!(tile.pixel(0, 0), buf.pixel(1, 1));
        assert_eq!(tile.pixel(1, 1), buf.pixel(2, 2));
    }

    #[test]
    fn test_synthetic_negative() {
        let buf = ImageBuffer::synthetic_negative(100, 100);
        assert_eq!(buf.pixel_count(), 10000);
        // R channel should be higher than G, G higher than B (orange mask)
        let px = buf.pixel(50, 50);
        assert!(px[0] > px[1], "R should be > G");
        assert!(px[1] > px[2], "G should be > B");
    }
}
