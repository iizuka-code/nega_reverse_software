//! `ImageBuffer` → egui `ColorImage` conversion, and preview downsampling.

use eframe::egui::ColorImage;
use silverturn_core::{ColorSpace, ImageBuffer};

use super::color::linear_to_srgb;

pub fn color_image_from_buffer(image: &ImageBuffer) -> ColorImage {
    let pixels: Vec<u8> = image
        .data()
        .iter()
        .map(|&value| {
            let encoded = if image.color_space == ColorSpace::Srgb {
                value
            } else {
                linear_to_srgb(value)
            };
            (encoded.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        })
        .collect();

    log_display_upload_layout(image, &pixels);
    ColorImage::from_rgb([image.width() as usize, image.height() as usize], &pixels)
}

fn log_display_upload_layout(image: &ImageBuffer, pixels: &[u8]) {
    if !display_pixel_debug_enabled() {
        return;
    }
    let (min_value, max_value) = image
        .data()
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .fold(
            (f32::INFINITY, f32::NEG_INFINITY),
            |(min_value, max_value), value| (min_value.min(value), max_value.max(value)),
        );
    let (min_byte, max_byte) = pixels
        .iter()
        .copied()
        .fold((u8::MAX, u8::MIN), |(min_value, max_value), value| {
            (min_value.min(value), max_value.max(value))
        });
    let source_top_left = sample_source_rgba(image, 0, 0);
    let source_center = sample_source_rgba(image, image.width() / 2, image.height() / 2);
    let source_bottom_right = sample_source_rgba(
        image,
        image.width().saturating_sub(1),
        image.height().saturating_sub(1),
    );
    let top_left = sample_rgb8_as_rgba(pixels, image.width(), image.height(), 0, 0);
    let center = sample_rgb8_as_rgba(
        pixels,
        image.width(),
        image.height(),
        image.width() / 2,
        image.height() / 2,
    );
    let bottom_right = sample_rgb8_as_rgba(
        pixels,
        image.width(),
        image.height(),
        image.width().saturating_sub(1),
        image.height().saturating_sub(1),
    );
    eprintln!(
        "silverturn::display_pixels stage=display_upload width={} height={} channels=3 dtype=u8 value_min={} value_max={} stride_pixels=3 bytes_per_row={} texture_format=egui::ColorImage_RGB8 color_space={:?} top_left={:?} center={:?} bottom_right={:?} source_dtype=f32 source_value_min={} source_value_max={} source_top_left={:?} source_center={:?} source_bottom_right={:?}",
        image.width(),
        image.height(),
        min_byte,
        max_byte,
        image.width() as usize * 3,
        image.color_space,
        top_left,
        center,
        bottom_right,
        finite_or_zero(min_value),
        finite_or_zero(max_value),
        source_top_left,
        source_center,
        source_bottom_right
    );
}

fn display_pixel_debug_enabled() -> bool {
    std::env::var("SILVERTURN_GPU_PIXEL_DEBUG")
        .ok()
        .map(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

fn sample_source_rgba(image: &ImageBuffer, x: u32, y: u32) -> [f32; 4] {
    if image.width() == 0 || image.height() == 0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let pixel = image.pixel(x.min(image.width() - 1), y.min(image.height() - 1));
    [pixel[0], pixel[1], pixel[2], 1.0]
}

fn sample_rgb8_as_rgba(pixels: &[u8], width: u32, height: u32, x: u32, y: u32) -> [u8; 4] {
    if width == 0 || height == 0 || pixels.is_empty() {
        return [0, 0, 0, 255];
    }
    let x = x.min(width - 1);
    let y = y.min(height - 1);
    let idx = ((y as usize * width as usize) + x as usize) * 3;
    if idx + 2 >= pixels.len() {
        return [0, 0, 0, 255];
    }
    [pixels[idx], pixels[idx + 1], pixels[idx + 2], 255]
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

pub fn preview_image(image: &ImageBuffer, max_dim: u32) -> ImageBuffer {
    let largest = image.width().max(image.height());
    if largest <= max_dim {
        return image.clone();
    }

    let factor = largest.div_ceil(max_dim).max(1);
    image.downsample(factor)
}

#[allow(dead_code)]
pub fn flip_horizontal_in_place(image: &mut ImageBuffer) {
    let width = image.width() as usize;
    let height = image.height() as usize;
    let data = image.data_mut();

    for y in 0..height {
        for left_x in 0..(width / 2) {
            let right_x = width - 1 - left_x;
            let left_idx = (y * width + left_x) * 3;
            let right_idx = (y * width + right_x) * 3;
            for channel in 0..3 {
                data.swap(left_idx + channel, right_idx + channel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_horizontal_swaps_columns() {
        let mut image = ImageBuffer::new(2, 1);
        image
            .data_mut()
            .copy_from_slice(&[1.0, 0.1, 0.2, 0.3, 0.4, 0.5]);

        flip_horizontal_in_place(&mut image);

        assert_eq!(image.data(), &[0.3, 0.4, 0.5, 1.0, 0.1, 0.2]);
    }
}
