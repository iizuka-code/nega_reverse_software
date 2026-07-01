use silverturn_core::ImageBuffer;
use silverturn_core::ImageMetadata;
use silverturn_core::SilverTurnError;
use std::fs::File;
use std::io::BufReader;
use std::io::BufWriter;
use std::path::Path;
use std::time::{Duration, Instant};
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::encoder::colortype::RGB16;
use tiff::encoder::TiffEncoder;

#[derive(Debug, Clone, Copy, Default)]
pub struct TiffWriteTimings {
    pub export_prep: Duration,
    pub encode: Duration,
}

pub fn inspect_tiff_16bit(path: &Path) -> Result<(u32, u32), SilverTurnError> {
    let file = File::open(path).map_err(SilverTurnError::Io)?;
    let reader = BufReader::new(file);
    let mut decoder = Decoder::new(reader).map_err(SilverTurnError::TiffDecode)?;
    decoder.dimensions().map_err(SilverTurnError::TiffDecode)
}

pub fn read_tiff_16bit(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    let file = File::open(path).map_err(SilverTurnError::Io)?;
    let reader = BufReader::new(file);
    let mut decoder = Decoder::new(reader).map_err(SilverTurnError::TiffDecode)?;

    let (width, height) = decoder.dimensions().map_err(SilverTurnError::TiffDecode)?;
    decoder = decoder.with_limits(tiff_decode_limits(width, height)?);
    let result = decoder.read_image().map_err(SilverTurnError::TiffDecode)?;

    let u16_data = match result {
        DecodingResult::U16(data) => data,
        _ => {
            return Err(SilverTurnError::UnsupportedFormat {
                reason: "expected 16-bit TIFF, got different bit depth".into(),
            });
        }
    };

    let expected_len = width as usize * height as usize * 3;
    if u16_data.len() != expected_len {
        return Err(SilverTurnError::InvalidDimensions {
            width,
            height,
            reason: format!(
                "expected {} samples ({}x{}x3), got {}",
                expected_len,
                width,
                height,
                u16_data.len()
            ),
        });
    }

    let mut buf = ImageBuffer::from_u16(&u16_data, width, height);
    buf.metadata = ImageMetadata {
        source_path: Some(path.to_path_buf()),
        bit_depth: Some(16),
        ..Default::default()
    };
    Ok(buf)
}

fn tiff_decode_limits(width: u32, height: u32) -> Result<Limits, SilverTurnError> {
    const SAMPLES_PER_PIXEL: u64 = 3;
    const BYTES_PER_SAMPLE: u64 = 2;

    let decoded_bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(SAMPLES_PER_PIXEL))
        .and_then(|samples| samples.checked_mul(BYTES_PER_SAMPLE))
        .ok_or_else(|| SilverTurnError::InvalidDimensions {
            width,
            height,
            reason: "decoded TIFF size overflow".into(),
        })?;

    let decoded_bytes: usize =
        usize::try_from(decoded_bytes).map_err(|_| SilverTurnError::InvalidDimensions {
            width,
            height,
            reason: "decoded TIFF size exceeds platform limits".into(),
        })?;

    let mut limits = Limits::default();
    limits.decoding_buffer_size = limits.decoding_buffer_size.max(decoded_bytes);
    limits.intermediate_buffer_size = limits.intermediate_buffer_size.max(decoded_bytes);
    Ok(limits)
}

pub fn write_tiff_16bit(buf: &ImageBuffer, path: &Path) -> Result<(), SilverTurnError> {
    write_tiff_16bit_with_timings(buf, path).map(|_| ())
}

pub fn write_tiff_16bit_with_timings(
    buf: &ImageBuffer,
    path: &Path,
) -> Result<TiffWriteTimings, SilverTurnError> {
    let file = File::create(path).map_err(SilverTurnError::Io)?;
    let writer = BufWriter::new(file);
    let mut encoder = TiffEncoder::new(writer).map_err(SilverTurnError::TiffEncode)?;

    let prep_start = Instant::now();
    let u16_data = buf.to_u16();
    let export_prep = prep_start.elapsed();

    let encode_start = Instant::now();
    encoder
        .write_image::<RGB16>(buf.width(), buf.height(), &u16_data)
        .map_err(SilverTurnError::TiffEncode)?;
    let encode = encode_start.elapsed();

    Ok(TiffWriteTimings {
        export_prep,
        encode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_tiff_roundtrip() {
        let dir = std::env::temp_dir().join("silverturn_test_tiff");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("roundtrip_test.tiff");

        let mut buf = ImageBuffer::new(8, 8);
        for (i, v) in buf.data_mut().iter_mut().enumerate() {
            *v = (i as f32) / (8.0 * 8.0 * 3.0);
        }

        write_tiff_16bit(&buf, &path).expect("write failed");
        let loaded = read_tiff_16bit(&path).expect("read failed");
        assert_eq!(loaded.width(), 8);
        assert_eq!(loaded.height(), 8);

        for (orig, loaded) in buf.data().iter().zip(loaded.data().iter()) {
            assert!(
                (orig - loaded).abs() < 0.001,
                "roundtrip error: {} vs {}",
                orig,
                loaded
            );
        }

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_tiff_decode_limits_keep_defaults_for_small_images() {
        let defaults = Limits::default();
        let limits = tiff_decode_limits(8, 8).expect("limits should compute");
        assert_eq!(limits.decoding_buffer_size, defaults.decoding_buffer_size);
        assert_eq!(
            limits.intermediate_buffer_size,
            defaults.intermediate_buffer_size
        );
    }

    #[test]
    fn test_tiff_decode_limits_grow_for_large_images() {
        let limits = tiff_decode_limits(10_000, 10_000).expect("limits should compute");
        let expected = 10_000usize * 10_000usize * 3usize * 2usize;
        assert_eq!(limits.decoding_buffer_size, expected);
        assert_eq!(limits.intermediate_buffer_size, expected);
    }
}
