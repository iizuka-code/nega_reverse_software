//! File system helpers: scanning, watch-folder jobs, output filename construction.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::app::types::SaveFormat;

pub const DEFAULT_OUTPUT_DIR_NAME: &str = "silverturn-output";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchNameStyle {
    Positive,
    SourceStem,
    BakedSingle,
}

impl BatchNameStyle {
    pub fn to_backend(self) -> silverturn_app::BackendNameStyle {
        match self {
            BatchNameStyle::Positive => silverturn_app::BackendNameStyle::Positive,
            BatchNameStyle::SourceStem => silverturn_app::BackendNameStyle::SourceStem,
            BatchNameStyle::BakedSingle => silverturn_app::BackendNameStyle::BakedSingle,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WatchFolderJob {
    pub folder: PathBuf,
    pub files: Vec<PathBuf>,
    pub display_name: String,
    pub detected_key: u128,
    pub exported: bool,
}

pub fn supported_open_extensions() -> &'static [&'static str] {
    #[cfg(feature = "raw")]
    {
        &[
            "tif", "tiff", "png", "jpg", "jpeg", "dng", "rw2", "fff", "arw", "cr2", "cr3", "nef",
            "raf", "orf", "pef",
        ]
    }

    #[cfg(not(feature = "raw"))]
    {
        &["tif", "tiff", "png", "jpg", "jpeg"]
    }
}

pub fn is_supported_input(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };

    supported_open_extensions()
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
}

pub fn scan_supported_files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let entries = fs::read_dir(folder)
        .map_err(|err| format!("Failed to read {}: {}", folder.display(), err))?;

    for entry in entries {
        let entry =
            entry.map_err(|err| format!("Failed to inspect {}: {}", folder.display(), err))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("Failed to inspect {}: {}", entry.path().display(), err))?;
        if file_type.is_file() {
            let path = entry.path();
            if is_supported_input(&path) {
                files.push(path);
            }
        }
    }

    files.sort_by_cached_key(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_lowercase())
            .unwrap_or_else(|| path.display().to_string().to_lowercase())
    });

    Ok(files)
}

pub fn scan_watch_folder_jobs(
    watch_root: &Path,
    output_root: Option<&Path>,
) -> Result<Vec<WatchFolderJob>, String> {
    let mut jobs = Vec::new();
    let entries = fs::read_dir(watch_root)
        .map_err(|err| format!("Failed to read {}: {}", watch_root.display(), err))?;

    for entry in entries {
        let entry =
            entry.map_err(|err| format!("Failed to inspect {}: {}", watch_root.display(), err))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("Failed to inspect {}: {}", entry.path().display(), err))?;
        if !file_type.is_dir() {
            continue;
        }

        let folder = entry.path();
        let files = scan_supported_files(&folder)?;
        if files.is_empty() {
            continue;
        }

        let exported = output_root
            .map(|root| watch_job_output_exists(&files, &baked_folder_output_dir(root, &folder)))
            .unwrap_or(false);

        jobs.push(WatchFolderJob {
            display_name: short_display_name(&folder),
            detected_key: path_detected_key(&folder),
            folder,
            files,
            exported,
        });
    }

    jobs.sort_by(|left, right| {
        left.detected_key.cmp(&right.detected_key).then_with(|| {
            left.display_name
                .to_lowercase()
                .cmp(&right.display_name.to_lowercase())
        })
    });
    Ok(jobs)
}

pub fn path_detected_key(path: &Path) -> u128 {
    fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.created().or_else(|_| metadata.modified()).ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_millis())
                .unwrap_or(0)
        })
}

pub fn path_modified_key(path: &Path) -> u128 {
    fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

pub fn watch_job_output_exists(files: &[PathBuf], output_dir: &Path) -> bool {
    output_dir.is_dir()
        && files
            .iter()
            .all(|source| output_exists_for_source_stem(source, output_dir))
}

pub fn output_exists_for_source_stem(source: &Path, output_dir: &Path) -> bool {
    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");

    ["tiff", "png", "jpg"]
        .iter()
        .any(|extension| output_dir.join(format!("{stem}.{extension}")).is_file())
}

pub fn baked_folder_output_dir(output_root: &Path, source_folder: &Path) -> PathBuf {
    let folder_name = source_folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("silverturn_folder");
    output_root.join(format!("{folder_name}_baked"))
}

pub fn suggested_output_dir_for(input: &Path) -> PathBuf {
    if input.is_dir() {
        input.join(DEFAULT_OUTPUT_DIR_NAME)
    } else {
        input
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(DEFAULT_OUTPUT_DIR_NAME)
    }
}

pub fn build_output_file_name_with_style(
    input_path: &Path,
    format: SaveFormat,
    name_style: BatchNameStyle,
) -> String {
    match name_style {
        BatchNameStyle::Positive => build_positive_output_file_name(input_path, format),
        BatchNameStyle::SourceStem => build_source_stem_output_file_name(input_path, format),
        BatchNameStyle::BakedSingle => build_baked_single_file_name(input_path, format),
    }
}

fn build_positive_output_file_name(input_path: &Path, format: SaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    let output_ext = format.extension();

    let source_ext = input_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(normalized_extension);

    if let Some(source_ext) = source_ext {
        if source_ext != output_ext {
            return format!("{}_{}_positive.{}", stem, source_ext, output_ext);
        }
    }

    format!("{}_positive.{}", stem, output_ext)
}

fn build_source_stem_output_file_name(input_path: &Path, format: SaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    format!("{stem}.{}", format.extension())
}

fn build_baked_single_file_name(input_path: &Path, format: SaveFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("silverturn_output");
    format!("{stem}_baked.{}", format.extension())
}

fn normalized_extension(extension: &str) -> String {
    match extension.to_ascii_lowercase().as_str() {
        "jpeg" => "jpg".to_string(),
        "tif" => "tiff".to_string(),
        other => other.to_string(),
    }
}

pub fn short_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_string())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn ordered_paths_around_current(files: &[PathBuf], current_index: usize) -> Vec<PathBuf> {
    if files.is_empty() {
        return Vec::new();
    }

    let mut ordered = Vec::with_capacity(files.len());
    ordered.push(files[current_index.min(files.len() - 1)].clone());
    for step in 1..files.len() {
        if let Some(index) = current_index.checked_add(step) {
            if index < files.len() {
                ordered.push(files[index].clone());
            }
        }
        if let Some(index) = current_index.checked_sub(step) {
            ordered.push(files[index].clone());
        }
        if ordered.len() >= files.len() {
            break;
        }
    }
    ordered
}

#[allow(dead_code)]
pub fn window_paths_around_current(
    files: &[PathBuf],
    current_index: usize,
    radius: usize,
) -> Vec<PathBuf> {
    if files.is_empty() {
        return Vec::new();
    }

    let start = current_index.saturating_sub(radius);
    let end = (current_index + radius + 1).min(files.len());
    ordered_paths_around_current(&files[start..end], current_index - start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be after unix epoch")
            .as_nanos();
        env::temp_dir().join(format!(
            "silverturn-ui-{name}-{}-{timestamp}",
            std::process::id()
        ))
    }

    #[test]
    fn output_filename_adds_source_extension_when_needed() {
        assert_eq!(
            build_output_file_name_with_style(
                Path::new("scan.dng"),
                SaveFormat::Tiff,
                BatchNameStyle::Positive
            ),
            "scan_dng_positive.tiff"
        );
        assert_eq!(
            build_output_file_name_with_style(
                Path::new("scan.jpeg"),
                SaveFormat::Jpeg,
                BatchNameStyle::Positive
            ),
            "scan_positive.jpg"
        );
        assert_eq!(
            build_output_file_name_with_style(
                Path::new("scan.tif"),
                SaveFormat::Tiff,
                BatchNameStyle::Positive
            ),
            "scan_positive.tiff"
        );
        assert_eq!(
            build_output_file_name_with_style(
                Path::new("scan.dng"),
                SaveFormat::Jpeg,
                BatchNameStyle::SourceStem
            ),
            "scan.jpg"
        );
        assert_eq!(
            build_output_file_name_with_style(
                Path::new("scan.dng"),
                SaveFormat::Jpeg,
                BatchNameStyle::BakedSingle
            ),
            "scan_baked.jpg"
        );
    }

    #[test]
    fn ordered_paths_prioritize_current_then_neighbors() {
        let files = vec![
            PathBuf::from("a.dng"),
            PathBuf::from("b.dng"),
            PathBuf::from("c.dng"),
            PathBuf::from("d.dng"),
        ];

        let ordered = ordered_paths_around_current(&files, 1);

        assert_eq!(
            ordered,
            vec![
                PathBuf::from("b.dng"),
                PathBuf::from("c.dng"),
                PathBuf::from("a.dng"),
                PathBuf::from("d.dng"),
            ]
        );
    }

    #[test]
    fn ordered_paths_covers_all_loaded_files_for_background_preload() {
        let files = vec![
            PathBuf::from("a.rw2"),
            PathBuf::from("b.fff"),
            PathBuf::from("c.dng"),
            PathBuf::from("d.tif"),
            PathBuf::from("e.jpg"),
        ];

        let ordered = ordered_paths_around_current(&files, 3);

        assert_eq!(ordered.len(), files.len());
        for path in &files {
            assert!(
                ordered.contains(path),
                "background source preview queue missed {}",
                path.display()
            );
        }
    }

    #[test]
    fn window_paths_limit_to_neighbor_radius() {
        let files = vec![
            PathBuf::from("a.dng"),
            PathBuf::from("b.dng"),
            PathBuf::from("c.dng"),
            PathBuf::from("d.dng"),
            PathBuf::from("e.dng"),
        ];

        let ordered = window_paths_around_current(&files, 2, 1);

        assert_eq!(
            ordered,
            vec![
                PathBuf::from("c.dng"),
                PathBuf::from("d.dng"),
                PathBuf::from("b.dng"),
            ]
        );
    }

    #[cfg(feature = "raw")]
    #[test]
    fn raw_build_lists_requested_camera_raw_extensions_in_open_filter() {
        let extensions = supported_open_extensions();
        for ext in &[
            "arw", "cr3", "cr2", "nef", "raf", "orf", "dng", "rw2", "fff",
        ] {
            assert!(extensions.contains(ext), "raw open filter is missing {ext}");
        }
    }

    #[test]
    fn watch_scan_ignores_root_level_images() {
        let root = unique_temp_dir("watch-scan");
        let child = root.join("roll-a");
        fs::create_dir_all(&child).expect("test folder should be created");
        fs::write(root.join("ignore.jpg"), b"root").expect("root image should be created");
        fs::write(child.join("keep.jpg"), b"child").expect("child image should be created");

        let jobs =
            scan_watch_folder_jobs(&root, None).expect("watch scan should discover folder jobs");

        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].folder, child);
        assert_eq!(jobs[0].files, vec![root.join("roll-a").join("keep.jpg")]);

        let _ = fs::remove_dir_all(&root);
    }
}
