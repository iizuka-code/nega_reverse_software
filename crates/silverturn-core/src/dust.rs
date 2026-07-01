use crate::image::buffer::ImageBuffer;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DustPolarity {
    Dark,
    Bright,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DustSpot {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub area: u32,
    pub confidence: f32,
    pub polarity: DustPolarity,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct DustDetectionConfig {
    pub neighborhood_radius: u32,
    pub difference_threshold: f32,
    pub zscore_threshold: f32,
    pub max_background_stddev: f32,
    pub min_component_area: u32,
    pub max_component_area: u32,
    pub mask_padding: u32,
}

impl Default for DustDetectionConfig {
    fn default() -> Self {
        Self {
            neighborhood_radius: 3,
            difference_threshold: 0.10,
            zscore_threshold: 1.8,
            max_background_stddev: 0.25,
            min_component_area: 1,
            max_component_area: 96,
            mask_padding: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DustDetectionResult {
    pub width: u32,
    pub height: u32,
    pub config: DustDetectionConfig,
    pub spots: Vec<DustSpot>,
    pub candidate_pixels: u32,
    pub masked_pixels: u32,
    #[serde(skip)]
    pub mask_pixels: Vec<u8>,
}

impl DustDetectionResult {
    pub fn coverage_ratio(&self) -> f32 {
        let total = (self.width as usize).saturating_mul(self.height as usize);
        if total == 0 {
            0.0
        } else {
            self.masked_pixels as f32 / total as f32
        }
    }

    pub fn to_mask_image(&self) -> ImageBuffer {
        let mut out = ImageBuffer::new(self.width, self.height);
        for (mask, chunk) in self
            .mask_pixels
            .iter()
            .zip(out.data_mut().chunks_exact_mut(3))
        {
            let value = if *mask == 0 { 0.0 } else { 1.0 };
            chunk[0] = value;
            chunk[1] = value;
            chunk[2] = value;
        }
        out
    }
}

#[derive(Debug, Clone, Copy)]
struct CandidatePixel {
    polarity: DustPolarity,
    score: f32,
}

pub fn detect_dust(image: &ImageBuffer, config: &DustDetectionConfig) -> DustDetectionResult {
    let width = image.width();
    let height = image.height();
    let pixel_count = image.pixel_count();

    if pixel_count == 0 {
        return DustDetectionResult {
            width,
            height,
            config: *config,
            spots: Vec::new(),
            candidate_pixels: 0,
            masked_pixels: 0,
            mask_pixels: Vec::new(),
        };
    }

    let stride = width as usize + 1;
    let integral_len = stride * (height as usize + 1);
    let mut integral = vec![0.0f32; integral_len];
    let mut integral_sq = vec![0.0f32; integral_len];

    for y in 0..height as usize {
        let mut row_sum = 0.0f32;
        let mut row_sum_sq = 0.0f32;
        for x in 0..width as usize {
            let idx = (y * width as usize + x) * 3;
            let luma = luminance_from_data(image.data(), idx);
            row_sum += luma;
            row_sum_sq += luma * luma;

            let out_idx = (y + 1) * stride + (x + 1);
            integral[out_idx] = integral[y * stride + (x + 1)] + row_sum;
            integral_sq[out_idx] = integral_sq[y * stride + (x + 1)] + row_sum_sq;
        }
    }

    let mut candidates = vec![None; pixel_count];
    let mut candidate_pixels = 0u32;

    for y in 0..height {
        for x in 0..width {
            let x0 = x.saturating_sub(config.neighborhood_radius);
            let y0 = y.saturating_sub(config.neighborhood_radius);
            let x1 = (x + config.neighborhood_radius).min(width - 1);
            let y1 = (y + config.neighborhood_radius).min(height - 1);

            let count = (x1 - x0 + 1) * (y1 - y0 + 1);
            if count <= 1 {
                continue;
            }

            let sum = region_sum(&integral, stride, x0, y0, x1, y1);
            let sum_sq = region_sum(&integral_sq, stride, x0, y0, x1, y1);
            let center = luminance(image.pixel(x, y));
            let neighbor_count = (count - 1) as f32;
            let mean = (sum - center) / neighbor_count;
            let mean_sq = (sum_sq - center * center) / neighbor_count;
            let variance = (mean_sq - mean * mean).max(0.0);
            let stddev = variance.sqrt();
            let delta = center - mean;
            let abs_delta = delta.abs();
            let score = abs_delta / (stddev + 1.0e-3);

            if abs_delta < config.difference_threshold
                || score < config.zscore_threshold
                || stddev > config.max_background_stddev
            {
                continue;
            }

            let polarity = if delta < 0.0 {
                DustPolarity::Dark
            } else {
                DustPolarity::Bright
            };
            let index = y as usize * width as usize + x as usize;
            candidates[index] = Some(CandidatePixel { polarity, score });
            candidate_pixels += 1;
        }
    }

    let mut visited = vec![false; pixel_count];
    let mut mask_pixels = vec![0u8; pixel_count];
    let mut masked_pixels = 0u32;
    let mut spots = Vec::new();

    for start in 0..pixel_count {
        let Some(seed) = candidates[start] else {
            continue;
        };
        if visited[start] {
            continue;
        }

        let mut queue = VecDeque::new();
        let mut component_pixels = Vec::new();
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut area = 0u32;
        let mut score_sum = 0.0f32;

        visited[start] = true;
        queue.push_back(start);

        while let Some(index) = queue.pop_front() {
            let Some(candidate) = candidates[index] else {
                continue;
            };

            let x = (index % width as usize) as u32;
            let y = (index / width as usize) as u32;
            component_pixels.push((x, y));
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            area += 1;
            score_sum += candidate.score;

            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let neighbor_index = ny as usize * width as usize + nx as usize;
                    if visited[neighbor_index] {
                        continue;
                    }
                    let Some(neighbor) = candidates[neighbor_index] else {
                        continue;
                    };
                    if neighbor.polarity != seed.polarity {
                        continue;
                    }
                    visited[neighbor_index] = true;
                    queue.push_back(neighbor_index);
                }
            }
        }

        if area < config.min_component_area || area > config.max_component_area {
            continue;
        }

        let confidence =
            ((score_sum / area as f32) / (config.zscore_threshold * 2.0)).clamp(0.0, 1.0);
        spots.push(DustSpot {
            x: min_x,
            y: min_y,
            width: max_x - min_x + 1,
            height: max_y - min_y + 1,
            area,
            confidence,
            polarity: seed.polarity,
        });

        for (x, y) in component_pixels {
            let pad = config.mask_padding;
            let x_start = x.saturating_sub(pad);
            let y_start = y.saturating_sub(pad);
            let x_end = (x + pad).min(width - 1);
            let y_end = (y + pad).min(height - 1);

            for mask_y in y_start..=y_end {
                for mask_x in x_start..=x_end {
                    let mask_index = mask_y as usize * width as usize + mask_x as usize;
                    if mask_pixels[mask_index] == 0 {
                        mask_pixels[mask_index] = 1;
                        masked_pixels += 1;
                    }
                }
            }
        }
    }

    DustDetectionResult {
        width,
        height,
        config: *config,
        spots,
        candidate_pixels,
        masked_pixels,
        mask_pixels,
    }
}

fn luminance(pixel: &[f32]) -> f32 {
    pixel[0] * 0.2126 + pixel[1] * 0.7152 + pixel[2] * 0.0722
}

fn luminance_from_data(data: &[f32], index: usize) -> f32 {
    data[index] * 0.2126 + data[index + 1] * 0.7152 + data[index + 2] * 0.0722
}

fn region_sum(integral: &[f32], stride: usize, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let x0 = x0 as usize;
    let y0 = y0 as usize;
    let x1 = x1 as usize + 1;
    let y1 = y1 as usize + 1;

    integral[y1 * stride + x1] + integral[y0 * stride + x0]
        - integral[y0 * stride + x1]
        - integral[y1 * stride + x0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_image(width: u32, height: u32, value: f32) -> ImageBuffer {
        let mut image = ImageBuffer::new(width, height);
        for channel in image.data_mut().iter_mut() {
            *channel = value;
        }
        image
    }

    fn fill_rect(image: &mut ImageBuffer, x0: u32, y0: u32, width: u32, height: u32, value: f32) {
        for y in y0..(y0 + height) {
            for x in x0..(x0 + width) {
                let pixel = image.pixel_mut(x, y);
                pixel[0] = value;
                pixel[1] = value;
                pixel[2] = value;
            }
        }
    }

    #[test]
    fn detects_dark_dust_patch() {
        let mut image = solid_image(32, 32, 0.5);
        fill_rect(&mut image, 14, 14, 3, 3, 0.02);

        let result = detect_dust(&image, &DustDetectionConfig::default());

        assert_eq!(result.spots.len(), 1);
        let spot = &result.spots[0];
        assert_eq!(spot.polarity, DustPolarity::Dark);
        assert!(spot.x <= 14 && spot.x + spot.width >= 17);
        assert!(spot.y <= 14 && spot.y + spot.height >= 17);
        assert!(result.masked_pixels > 0);
        assert!(result.coverage_ratio() > 0.0);
    }

    #[test]
    fn detects_bright_dust_patch() {
        let mut image = solid_image(32, 32, 0.3);
        fill_rect(&mut image, 10, 12, 2, 2, 0.95);

        let result = detect_dust(&image, &DustDetectionConfig::default());

        assert_eq!(result.spots.len(), 1);
        assert_eq!(result.spots[0].polarity, DustPolarity::Bright);
    }

    #[test]
    fn smooth_gradient_does_not_create_false_positive_spots() {
        let mut image = ImageBuffer::new(64, 64);
        for y in 0..image.height() {
            for x in 0..image.width() {
                let value = 0.2 + 0.6 * (x as f32 / (image.width() - 1) as f32);
                let pixel = image.pixel_mut(x, y);
                pixel[0] = value;
                pixel[1] = value;
                pixel[2] = value;
            }
        }

        let result = detect_dust(&image, &DustDetectionConfig::default());

        assert!(result.spots.is_empty());
        assert_eq!(result.masked_pixels, 0);
    }

    #[test]
    fn mask_image_is_binary_rgb() {
        let mut image = solid_image(16, 16, 0.5);
        fill_rect(&mut image, 7, 7, 1, 1, 0.0);

        let result = detect_dust(&image, &DustDetectionConfig::default());
        let mask = result.to_mask_image();

        for value in mask.data() {
            assert!(*value == 0.0 || *value == 1.0);
        }
    }
}
