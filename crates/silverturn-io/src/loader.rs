//! Unified image loader — dispatches to TIFF, RAW, or raster decoder based on file extension.

use silverturn_core::render::{ExportSpec, PreviewSpec, SourceAsset, SourceFormat};
use silverturn_core::SilverTurnError;
use silverturn_core::{GpuSelectionConfig, ImageBuffer};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageFormat {
    Tiff,
    Raw,
    Raster,
    Unknown(String),
}

const TIFF_EXTENSIONS: &[&str] = &["tif", "tiff"];
const RASTER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];
const RAW_EXTENSIONS: &[&str] = &[
    "dng", "arw", "cr2", "cr3", "nef", "raf", "rw2", "orf", "pef", "fff",
];

pub fn classify_format(path: &Path) -> ImageFormat {
    let ext = match path.extension() {
        Some(e) => e.to_string_lossy().to_lowercase(),
        None => return ImageFormat::Unknown(String::new()),
    };
    if TIFF_EXTENSIONS.contains(&ext.as_str()) {
        ImageFormat::Tiff
    } else if RASTER_EXTENSIONS.contains(&ext.as_str()) {
        ImageFormat::Raster
    } else if RAW_EXTENSIONS.contains(&ext.as_str()) {
        ImageFormat::Raw
    } else {
        ImageFormat::Unknown(ext)
    }
}

pub fn supported_extensions() -> Vec<&'static str> {
    let mut exts =
        Vec::with_capacity(TIFF_EXTENSIONS.len() + RASTER_EXTENSIONS.len() + RAW_EXTENSIONS.len());
    exts.extend_from_slice(TIFF_EXTENSIONS);
    exts.extend_from_slice(RASTER_EXTENSIONS);
    exts.extend_from_slice(RAW_EXTENSIONS);
    exts
}

pub fn load_image(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    match classify_format(path) {
        ImageFormat::Tiff => super::tiff::read_tiff_16bit(path),
        ImageFormat::Raster => super::raster::read_raster_image(path),
        ImageFormat::Raw => load_raw(path),
        ImageFormat::Unknown(ext) => Err(SilverTurnError::UnsupportedFormat {
            reason: format!("unrecognized extension: {:?}", ext),
        }),
    }
}

pub fn inspect_source(path: &Path) -> Result<SourceAsset, SilverTurnError> {
    match classify_format(path) {
        ImageFormat::Tiff => {
            let (width, height) = super::tiff::inspect_tiff_16bit(path)?;
            Ok(SourceAsset {
                path: path.to_path_buf(),
                format: SourceFormat::Tiff,
                width,
                height,
                revision_key: revision_key_for(path)?,
                raw_meta: None,
            })
        }
        ImageFormat::Raster => {
            let (width, height, _bits_per_channel) = super::raster::inspect_raster_image(path)?;
            Ok(SourceAsset {
                path: path.to_path_buf(),
                format: SourceFormat::Raster,
                width,
                height,
                revision_key: revision_key_for(path)?,
                raw_meta: None,
            })
        }
        ImageFormat::Raw => inspect_raw(path),
        ImageFormat::Unknown(ext) => Err(SilverTurnError::UnsupportedFormat {
            reason: format!("unrecognized extension: {:?}", ext),
        }),
    }
}

pub fn decode_source(asset: &SourceAsset) -> Result<ImageBuffer, SilverTurnError> {
    load_image(&asset.path)
}

pub fn decode_export_source(
    asset: &SourceAsset,
    export_spec: &ExportSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    match classify_format(&asset.path) {
        ImageFormat::Raw => decode_raw_export(&asset.path, export_spec),
        _ => decode_source(asset),
    }
}

pub fn decode_proxy(
    asset: &SourceAsset,
    preview_spec: &PreviewSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    decode_proxy_with_gpu(asset, preview_spec, None)
}

pub fn decode_proxy_with_gpu(
    asset: &SourceAsset,
    preview_spec: &PreviewSpec,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ImageBuffer, SilverTurnError> {
    match classify_format(&asset.path) {
        ImageFormat::Raw => decode_raw_proxy_with_gpu(&asset.path, preview_spec, gpu_config),
        _ => decode_source(asset).map(|image| image.downsample_to_max(preview_spec.max_proxy_dim)),
    }
}

pub(crate) fn revision_key_for(path: &Path) -> Result<u128, SilverTurnError> {
    let metadata = std::fs::metadata(path).map_err(SilverTurnError::Io)?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    modified.hash(&mut hasher);
    let high = hasher.finish() as u128;

    let mut second = DefaultHasher::new();
    modified.hash(&mut second);
    metadata.len().rotate_left(13).hash(&mut second);
    path.extension()
        .map(|value| value.to_string_lossy().to_string())
        .hash(&mut second);
    let low = second.finish() as u128;
    Ok((high << 64) | low)
}

#[cfg(feature = "raw")]
fn inspect_raw(path: &Path) -> Result<SourceAsset, SilverTurnError> {
    super::raw::inspect_raw_source(path)
}

#[cfg(not(feature = "raw"))]
fn inspect_raw(_path: &Path) -> Result<SourceAsset, SilverTurnError> {
    Err(SilverTurnError::UnsupportedFormat {
        reason: "RAW support not compiled (enable the 'raw' feature)".into(),
    })
}

#[cfg(feature = "raw")]
fn load_raw(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    super::raw::read_raw_to_linear_rgb(path)
}

#[cfg(not(feature = "raw"))]
fn load_raw(_path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    Err(SilverTurnError::UnsupportedFormat {
        reason: "RAW support not compiled (enable the 'raw' feature)".into(),
    })
}

#[cfg(feature = "raw")]
fn decode_raw_proxy_with_gpu(
    path: &Path,
    preview_spec: &PreviewSpec,
    gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ImageBuffer, SilverTurnError> {
    super::raw::decode_raw_proxy_with_gpu(path, preview_spec, gpu_config)
}

#[cfg(feature = "raw")]
fn decode_raw_export(
    path: &Path,
    export_spec: &ExportSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    super::raw::decode_raw_export(path, export_spec)
}

#[cfg(not(feature = "raw"))]
fn decode_raw_proxy_with_gpu(
    _path: &Path,
    _preview_spec: &PreviewSpec,
    _gpu_config: Option<&GpuSelectionConfig>,
) -> Result<ImageBuffer, SilverTurnError> {
    Err(SilverTurnError::UnsupportedFormat {
        reason: "RAW support not compiled (enable the 'raw' feature)".into(),
    })
}

#[cfg(not(feature = "raw"))]
fn decode_raw_export(
    _path: &Path,
    _export_spec: &ExportSpec,
) -> Result<ImageBuffer, SilverTurnError> {
    Err(SilverTurnError::UnsupportedFormat {
        reason: "RAW support not compiled (enable the 'raw' feature)".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_classify_tiff() {
        assert_eq!(classify_format(&PathBuf::from("a.tif")), ImageFormat::Tiff);
        assert_eq!(classify_format(&PathBuf::from("a.TIFF")), ImageFormat::Tiff);
    }

    #[test]
    fn test_classify_raw() {
        for ext in &[
            "dng", "arw", "cr2", "cr3", "nef", "raf", "rw2", "orf", "pef", "fff",
        ] {
            let p = PathBuf::from(format!("photo.{}", ext));
            assert_eq!(classify_format(&p), ImageFormat::Raw, "failed for {}", ext);
        }
    }

    #[test]
    fn requested_camera_raw_extensions_are_supported_case_insensitively() {
        for ext in &["ARW", "CR3", "CR2", "NEF", "RAF", "ORF", "DNG"] {
            let p = PathBuf::from(format!("photo.{}", ext));
            assert_eq!(classify_format(&p), ImageFormat::Raw, "failed for {}", ext);
        }
    }

    #[test]
    fn test_classify_raster() {
        for ext in &["jpg", "jpeg", "png"] {
            let p = PathBuf::from(format!("photo.{}", ext));
            assert_eq!(
                classify_format(&p),
                ImageFormat::Raster,
                "failed for {}",
                ext
            );
        }
        assert_eq!(
            classify_format(&PathBuf::from("photo.JPEG")),
            ImageFormat::Raster
        );
    }

    #[test]
    fn test_classify_unknown() {
        assert_eq!(
            classify_format(&PathBuf::from("photo.gif")),
            ImageFormat::Unknown("gif".into())
        );
        assert_eq!(
            classify_format(&PathBuf::from("noext")),
            ImageFormat::Unknown(String::new())
        );
    }

    #[test]
    fn test_supported_extensions_contains_basics() {
        let exts = supported_extensions();
        assert!(exts.contains(&"tif"));
        assert!(exts.contains(&"tiff"));
        assert!(exts.contains(&"jpg"));
        assert!(exts.contains(&"png"));
        for ext in &[
            "arw", "cr3", "cr2", "nef", "raf", "orf", "dng", "rw2", "fff",
        ] {
            assert!(
                exts.contains(ext),
                "supported extension list is missing {ext}"
            );
        }
    }

    #[test]
    fn test_load_unknown_extension_errors() {
        let result = load_image(&PathBuf::from("/tmp/fake.xyz"));
        assert!(result.is_err());
        let msg = format!("{}", result.unwrap_err());
        assert!(msg.contains("unrecognized extension"));
    }

    #[test]
    fn test_revision_key_is_stable_for_same_file_metadata() {
        let file_name = format!("silverturn_revision_{}.txt", std::process::id());
        let path = std::env::temp_dir().join(file_name);
        std::fs::write(&path, b"revision").expect("temp file");

        let first = revision_key_for(&path).expect("key");
        let second = revision_key_for(&path).expect("key");

        assert_eq!(first, second);
        let _ = std::fs::remove_file(path);
    }
}
