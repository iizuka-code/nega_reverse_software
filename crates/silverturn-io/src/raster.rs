use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GenericImageView, RgbImage};
use rayon::prelude::*;
use silverturn_core::color::color_space::{linear_to_srgb, srgb_to_linear};
use silverturn_core::{ImageBuffer, ImageMetadata, SilverTurnError};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterImageFormat {
    Png,
    Jpeg,
}

pub fn inspect_raster_image(path: &Path) -> Result<(u32, u32, u16), SilverTurnError> {
    let (width, height) =
        image::image_dimensions(path).map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to inspect {}: {}", path.display(), err),
        })?;
    let color = image::open(path)
        .map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to inspect {}: {}", path.display(), err),
        })?
        .color();
    let bits_per_channel = color.bits_per_pixel() / u16::from(color.channel_count());
    Ok((width, height, bits_per_channel.max(8)))
}

pub fn read_raster_image(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    let decoded = image::open(path).map_err(|err| SilverTurnError::ImageCodec {
        reason: format!("failed to decode {}: {}", path.display(), err),
    })?;

    let (width, height) = decoded.dimensions();
    let color = decoded.color();
    let bits_per_channel = color.bits_per_pixel() / u16::from(color.channel_count());

    let mut buf = if bits_per_channel > 8 {
        let rgb = decoded.into_rgb16();
        ImageBuffer::from_u16(rgb.as_raw(), width, height)
    } else {
        let rgb = decoded.into_rgb8();
        ImageBuffer::from_u8(rgb.as_raw(), width, height)
    };
    for value in buf.data_mut().iter_mut() {
        *value = srgb_to_linear(*value);
    }
    buf.metadata = ImageMetadata {
        source_path: Some(path.to_path_buf()),
        bit_depth: Some(bits_per_channel.max(8)),
        ..Default::default()
    };
    Ok(buf)
}

pub fn write_png_8bit(buf: &ImageBuffer, path: &Path) -> Result<(), SilverTurnError> {
    let dynamic = buffer_to_dynamic_rgb8(buf)?;
    dynamic
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to write PNG {}: {}", path.display(), err),
        })
}

pub fn write_jpeg_8bit(buf: &ImageBuffer, path: &Path, quality: u8) -> Result<(), SilverTurnError> {
    let dynamic = buffer_to_dynamic_rgb8(buf)?;
    let file = File::create(path).map_err(SilverTurnError::Io)?;
    let writer = BufWriter::new(file);
    let mut encoder = JpegEncoder::new_with_quality(writer, quality);
    encoder
        .encode_image(&dynamic)
        .map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to write JPEG {}: {}", path.display(), err),
        })
}

pub fn write_png_8bit_exact(buf: &ImageBuffer, path: &Path) -> Result<(), SilverTurnError> {
    let dynamic = buffer_to_dynamic_rgb8_exact(buf)?;
    dynamic
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to write PNG {}: {}", path.display(), err),
        })
}

pub fn write_jpeg_8bit_exact(
    buf: &ImageBuffer,
    path: &Path,
    quality: u8,
) -> Result<(), SilverTurnError> {
    let dynamic = buffer_to_dynamic_rgb8_exact(buf)?;
    let file = File::create(path).map_err(SilverTurnError::Io)?;
    let writer = BufWriter::new(file);
    let mut encoder = JpegEncoder::new_with_quality(writer, quality);
    encoder
        .encode_image(&dynamic)
        .map_err(|err| SilverTurnError::ImageCodec {
            reason: format!("failed to write JPEG {}: {}", path.display(), err),
        })
}

pub fn write_raster_image(
    buf: &ImageBuffer,
    path: &Path,
    format: RasterImageFormat,
) -> Result<(), SilverTurnError> {
    match format {
        RasterImageFormat::Png => write_png_8bit(buf, path),
        RasterImageFormat::Jpeg => write_jpeg_8bit(buf, path, 95),
    }
}

fn buffer_to_dynamic_rgb8(buf: &ImageBuffer) -> Result<DynamicImage, SilverTurnError> {
    let encoded: Vec<u8> = buf
        .data()
        .par_iter()
        .map(|&value| {
            let encoded = if buf.color_space == silverturn_core::ColorSpace::Srgb {
                value
            } else {
                linear_to_srgb(value)
            };
            (encoded.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        })
        .collect();
    let rgb = RgbImage::from_raw(buf.width(), buf.height(), encoded).ok_or_else(|| {
        SilverTurnError::InvalidDimensions {
            width: buf.width(),
            height: buf.height(),
            reason: "failed to assemble RGB8 raster image".into(),
        }
    })?;
    Ok(DynamicImage::ImageRgb8(rgb))
}

fn buffer_to_dynamic_rgb8_exact(buf: &ImageBuffer) -> Result<DynamicImage, SilverTurnError> {
    let encoded = buf.to_u8();
    let rgb = RgbImage::from_raw(buf.width(), buf.height(), encoded).ok_or_else(|| {
        SilverTurnError::InvalidDimensions {
            width: buf.width(),
            height: buf.height(),
            reason: "failed to assemble RGB8 raster image".into(),
        }
    })?;
    Ok(DynamicImage::ImageRgb8(rgb))
}
