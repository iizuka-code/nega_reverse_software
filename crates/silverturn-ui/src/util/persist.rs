//! Persistent UI state.
//!
//! The state file is a tiny hand-rolled TOML-subset parser — it's enough
//! for the small persisted UI preferences we care about and avoids pulling
//! in the full `toml` crate just for the UI layer.

use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use silverturn_core::render::ExportResolution;
use silverturn_core::{CudaAdapterIdentity, GpuApiBackend};

use crate::app::types::{OutputFormats, ProxyResolution};
use crate::ui::theme::{FontConfig, UiLanguage, UiTheme};

#[derive(Debug)]
pub struct UiState {
    pub watch_folder: Option<PathBuf>,
    pub watch_enabled: bool,
    pub ui_language: UiLanguage,
    pub ui_theme: UiTheme,
    pub proxy_resolution: ProxyResolution,
    pub export_resolution: ExportResolution,
    pub save_formats: OutputFormats,
    pub gpu_backend: GpuApiBackend,
    pub gpu_backend_user_pinned: bool,
    pub selected_cuda_identity: Option<CudaAdapterIdentity>,
    /// Swappable font configuration (latin/jp families, custom file, scale).
    pub font: FontConfig,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            watch_folder: None,
            watch_enabled: false,
            ui_language: UiLanguage::default(),
            ui_theme: UiTheme::default(),
            proxy_resolution: ProxyResolution::default(),
            export_resolution: ExportResolution::default(),
            save_formats: OutputFormats::default(),
            gpu_backend: GpuApiBackend::D3d12,
            gpu_backend_user_pinned: false,
            selected_cuda_identity: None,
            font: FontConfig::default(),
        }
    }
}

/// Split a comma-separated family list into trimmed, non-empty names.
fn split_families(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

pub fn ui_state_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata)
            .join("SilverTurn")
            .join("ui_state.toml")
    } else {
        PathBuf::from("silverturn-ui-state.toml")
    }
}

pub fn load_ui_state() -> UiState {
    let path = ui_state_path();
    let Ok(text) = fs::read_to_string(path) else {
        return UiState::default();
    };

    parse_ui_state(&text)
}

pub fn save_ui_state(state: &UiState) {
    let path = ui_state_path();
    let Some(parent) = path.parent() else {
        return;
    };

    if fs::create_dir_all(parent).is_err() {
        return;
    }

    let _ = fs::write(path, serialize_ui_state(state));
}

pub fn parse_ui_state(text: &str) -> UiState {
    let mut state = UiState::default();
    let mut cuda_name: Option<String> = None;
    let mut cuda_ordinal: Option<i32> = None;
    let mut cuda_uuid: Option<String> = None;
    let mut cuda_luid: Option<String> = None;
    let mut cuda_device_node_mask: Option<u32> = None;
    let mut cuda_total_memory_bytes: Option<u64> = None;
    let mut saw_gpu_backend_pin = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };

        match key.trim() {
            "watch_enabled" => {
                let value = value.trim();
                if value.eq_ignore_ascii_case("true") {
                    state.watch_enabled = true;
                } else if value.eq_ignore_ascii_case("false") {
                    state.watch_enabled = false;
                }
            }
            "watch_folder" => {
                let Some(folder) = parse_ui_state_string(value) else {
                    continue;
                };
                if !folder.is_empty() {
                    state.watch_folder = Some(PathBuf::from(folder));
                }
            }
            "ui_language" => {
                let Some(language) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(UiLanguage::from_config_value)
                else {
                    continue;
                };
                state.ui_language = language;
            }
            "ui_theme" => {
                let Some(theme) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(UiTheme::from_config_value)
                else {
                    continue;
                };
                state.ui_theme = theme;
            }
            "proxy_resolution" => {
                let Some(resolution) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(ProxyResolution::from_config_value)
                else {
                    continue;
                };
                state.proxy_resolution = resolution;
            }
            "export_resolution" => {
                let Some(resolution) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(ExportResolution::from_config_value)
                else {
                    continue;
                };
                state.export_resolution = resolution;
            }
            "save_formats" => {
                let Some(formats) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(OutputFormats::from_config_value)
                else {
                    continue;
                };
                state.save_formats = formats;
            }
            "gpu_backend" => {
                let Some(backend) = parse_ui_state_string(value)
                    .as_deref()
                    .and_then(|value| GpuApiBackend::from_str(value).ok())
                else {
                    continue;
                };
                if matches!(backend, GpuApiBackend::D3d12 | GpuApiBackend::Cuda) {
                    state.gpu_backend = backend;
                }
            }
            "gpu_backend_user_pinned" => {
                saw_gpu_backend_pin = true;
                let value = value.trim();
                if value.eq_ignore_ascii_case("true") {
                    state.gpu_backend_user_pinned = true;
                } else if value.eq_ignore_ascii_case("false") {
                    state.gpu_backend_user_pinned = false;
                }
            }
            "cuda_name" => {
                cuda_name = parse_ui_state_string(value).filter(|value| !value.is_empty());
            }
            "cuda_ordinal" => {
                cuda_ordinal = parse_i32(value);
            }
            "cuda_uuid" => {
                cuda_uuid = parse_ui_state_string(value).filter(|value| !value.is_empty());
            }
            "cuda_luid" => {
                cuda_luid = parse_ui_state_string(value).filter(|value| !value.is_empty());
            }
            "cuda_device_node_mask" => {
                cuda_device_node_mask = parse_u32(value);
            }
            "cuda_total_memory_bytes" => {
                cuda_total_memory_bytes = parse_u64(value);
            }
            "font_latin" => {
                if let Some(text) = parse_ui_state_string(value) {
                    let families = split_families(&text);
                    if !families.is_empty() {
                        state.font.latin_families = families;
                    }
                }
            }
            "font_jp" => {
                if let Some(text) = parse_ui_state_string(value) {
                    let families = split_families(&text);
                    if !families.is_empty() {
                        state.font.jp_families = families;
                    }
                }
            }
            "font_custom_path" => {
                if let Some(text) = parse_ui_state_string(value) {
                    state.font.custom_font_path = if text.is_empty() {
                        None
                    } else {
                        Some(PathBuf::from(text))
                    };
                }
            }
            "ui_scale" => {
                if let Ok(scale) = value.trim().parse::<f32>() {
                    state.font.ui_scale = scale.clamp(FontConfig::MIN_SCALE, FontConfig::MAX_SCALE);
                }
            }
            _ => {}
        }
    }

    if state.watch_folder.is_none() {
        state.watch_enabled = false;
    }
    if let (Some(name), Some(ordinal)) = (cuda_name, cuda_ordinal) {
        state.selected_cuda_identity = Some(CudaAdapterIdentity {
            name,
            ordinal,
            uuid: cuda_uuid,
            luid: cuda_luid,
            device_node_mask: cuda_device_node_mask,
            total_memory_bytes: cuda_total_memory_bytes,
        });
    }
    if !saw_gpu_backend_pin
        && state.gpu_backend == GpuApiBackend::Cuda
        && state.selected_cuda_identity.is_some()
    {
        state.gpu_backend_user_pinned = true;
    }

    state
}

pub fn serialize_ui_state(state: &UiState) -> String {
    let mut text = format!(
        "watch_enabled = {}\n",
        if state.watch_enabled { "true" } else { "false" }
    );

    if let Some(folder) = &state.watch_folder {
        text.push_str("watch_folder = \"");
        text.push_str(&escape_ui_state_string(folder.to_string_lossy().as_ref()));
        text.push_str("\"\n");
    }

    text.push_str("ui_language = \"");
    text.push_str(state.ui_language.as_config_value());
    text.push_str("\"\n");
    text.push_str("ui_theme = \"");
    text.push_str(state.ui_theme.as_config_value());
    text.push_str("\"\n");
    text.push_str("proxy_resolution = \"");
    text.push_str(state.proxy_resolution.as_config_value());
    text.push_str("\"\n");
    text.push_str("export_resolution = \"");
    text.push_str(&state.export_resolution.as_config_value());
    text.push_str("\"\n");
    text.push_str("save_formats = \"");
    text.push_str(&state.save_formats.as_config_value());
    text.push_str("\"\n");
    text.push_str("gpu_backend = \"");
    text.push_str(state.gpu_backend.label());
    text.push_str("\"\n");
    text.push_str("gpu_backend_user_pinned = ");
    text.push_str(if state.gpu_backend_user_pinned {
        "true"
    } else {
        "false"
    });
    text.push('\n');
    if let Some(identity) = &state.selected_cuda_identity {
        text.push_str("cuda_name = \"");
        text.push_str(&escape_ui_state_string(&identity.name));
        text.push_str("\"\n");
        text.push_str("cuda_ordinal = ");
        text.push_str(&identity.ordinal.to_string());
        text.push('\n');
        if let Some(uuid) = &identity.uuid {
            text.push_str("cuda_uuid = \"");
            text.push_str(&escape_ui_state_string(uuid));
            text.push_str("\"\n");
        }
        if let Some(luid) = &identity.luid {
            text.push_str("cuda_luid = \"");
            text.push_str(&escape_ui_state_string(luid));
            text.push_str("\"\n");
        }
        if let Some(mask) = identity.device_node_mask {
            text.push_str("cuda_device_node_mask = ");
            text.push_str(&mask.to_string());
            text.push('\n');
        }
        if let Some(total) = identity.total_memory_bytes {
            text.push_str("cuda_total_memory_bytes = ");
            text.push_str(&total.to_string());
            text.push('\n');
        }
    }

    text.push_str("font_latin = \"");
    text.push_str(&escape_ui_state_string(
        &state.font.latin_families.join(","),
    ));
    text.push_str("\"\n");
    text.push_str("font_jp = \"");
    text.push_str(&escape_ui_state_string(&state.font.jp_families.join(",")));
    text.push_str("\"\n");
    if let Some(path) = &state.font.custom_font_path {
        text.push_str("font_custom_path = \"");
        text.push_str(&escape_ui_state_string(path.to_string_lossy().as_ref()));
        text.push_str("\"\n");
    }
    text.push_str("ui_scale = ");
    text.push_str(&format!("{:.3}", state.font.clamped_scale()));
    text.push('\n');

    text
}

fn parse_i32(value: &str) -> Option<i32> {
    value.trim().parse::<i32>().ok()
}

fn parse_u32(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok()
}

fn parse_u64(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok()
}

fn parse_ui_state_string(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }

    if !(trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2) {
        return Some(trimmed.to_string());
    }

    let mut parsed = String::new();
    let mut chars = trimmed[1..trimmed.len() - 1].chars();

    while let Some(ch) = chars.next() {
        if ch != '\\' {
            parsed.push(ch);
            continue;
        }

        let escaped = chars.next()?;
        match escaped {
            '\\' => parsed.push('\\'),
            '"' => parsed.push('"'),
            'n' => parsed.push('\n'),
            'r' => parsed.push('\r'),
            't' => parsed.push('\t'),
            other => parsed.push(other),
        }
    }

    Some(parsed)
}

fn escape_ui_state_string(value: &str) -> String {
    let mut escaped = String::new();

    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            other => escaped.push(other),
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_state_round_trip_preserves_watch_folder() {
        let state = UiState {
            watch_folder: Some(PathBuf::from(r"C:\watch folder\scan_01.dng")),
            watch_enabled: true,
            ui_language: UiLanguage::Japanese,
            ui_theme: UiTheme::Light,
            proxy_resolution: ProxyResolution::P720,
            export_resolution: ExportResolution::High,
            save_formats: OutputFormats {
                png: true,
                jpeg: true,
                tiff: false,
            },
            gpu_backend: GpuApiBackend::Cuda,
            gpu_backend_user_pinned: true,
            selected_cuda_identity: Some(CudaAdapterIdentity {
                name: "NVIDIA GeForce RTX 3070 Laptop GPU".to_string(),
                ordinal: 0,
                uuid: Some("7d67b47e-576c-ce3b-6694-1b81d91a8508".to_string()),
                luid: Some("00000000:00018EA1".to_string()),
                device_node_mask: Some(1),
                total_memory_bytes: Some(8588886016),
            }),
            font: FontConfig::default(),
        };

        let parsed = parse_ui_state(&serialize_ui_state(&state));

        assert_eq!(parsed.watch_folder, state.watch_folder);
        assert!(parsed.watch_enabled);
        assert_eq!(parsed.ui_language, UiLanguage::Japanese);
        assert_eq!(parsed.ui_theme, UiTheme::Light);
        assert_eq!(parsed.proxy_resolution, ProxyResolution::P720);
        assert_eq!(parsed.export_resolution, ExportResolution::High);
        assert_eq!(parsed.save_formats, state.save_formats);
        assert_eq!(parsed.gpu_backend, GpuApiBackend::Cuda);
        assert!(parsed.gpu_backend_user_pinned);
        assert_eq!(parsed.selected_cuda_identity, state.selected_cuda_identity);
    }

    #[test]
    fn ui_state_round_trip_preserves_font_config() {
        let mut state = UiState::default();
        state.font = FontConfig {
            latin_families: vec!["Inter".to_string(), "Segoe UI".to_string()],
            jp_families: vec!["Noto Sans JP".to_string()],
            custom_font_path: Some(PathBuf::from(r"C:\fonts\MyFont.ttf")),
            ui_scale: 1.25,
        };

        let parsed = parse_ui_state(&serialize_ui_state(&state));

        assert_eq!(parsed.font.latin_families, state.font.latin_families);
        assert_eq!(parsed.font.jp_families, state.font.jp_families);
        assert_eq!(parsed.font.custom_font_path, state.font.custom_font_path);
        assert!((parsed.font.ui_scale - 1.25).abs() < 1e-3);
    }

    #[test]
    fn ui_scale_is_clamped_on_parse() {
        let parsed = parse_ui_state("ui_scale = 9.0\n");
        assert!((parsed.font.ui_scale - FontConfig::MAX_SCALE).abs() < 1e-3);
    }

    #[test]
    fn ui_state_migrates_legacy_cuda_identity_to_pinned_backend() {
        let parsed = parse_ui_state(
            r#"
gpu_backend = "cuda"
cuda_name = "NVIDIA GeForce RTX 3070 Laptop GPU"
cuda_ordinal = 0
cuda_uuid = "cuda-uuid"
cuda_total_memory_bytes = 8588886016
"#,
        );

        assert_eq!(parsed.gpu_backend, GpuApiBackend::Cuda);
        assert!(parsed.gpu_backend_user_pinned);
        assert_eq!(
            parsed
                .selected_cuda_identity
                .as_ref()
                .and_then(|identity| identity.uuid.as_deref()),
            Some("cuda-uuid")
        );
    }

    #[test]
    fn ui_state_disables_watch_without_folder() {
        let parsed = parse_ui_state("watch_enabled = true\n");

        assert_eq!(parsed.watch_folder, None);
        assert!(!parsed.watch_enabled);
        assert_eq!(parsed.ui_theme, UiTheme::Dark);
        assert_eq!(parsed.proxy_resolution, ProxyResolution::Auto);
        assert_eq!(parsed.export_resolution, ExportResolution::Original);
    }
}
