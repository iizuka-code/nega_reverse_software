mod backend;
mod image_store;
mod inversion_diagnostics;

pub use backend::{
    render_export_image, BackendCommand, BackendEvent, BackendNameStyle, BackendProgressStage,
    BackendSaveFormat, BackendSnapshot, ProcessingBackend,
};
pub use image_store::{ImageId, ImageRecord, ImageStore};
pub use inversion_diagnostics::{
    run_inversion_diagnostics, BitDepthArg as DiagnosticBitDepth,
    CfaPatternArg as DiagnosticCfaPattern, ChannelOrderArg as DiagnosticChannelOrder,
    InputModeArg as DiagnosticInputMode, InversionDiagnosticsRequest, LevelArg as DiagnosticLevel,
    Pack4Channel as DiagnosticPack4Channel, RectArg as DiagnosticRect,
};

use silverturn_core::pipeline::{convert_with_options, DiagnosticOptions};
use silverturn_core::render::{
    ExportColorMetadata, ExportOutputTransform, ExportReplayResult, ExportSpec, PreviewResult,
    PreviewSpec, PreviewTileRequest, RollProfile,
};
use silverturn_core::{convert, ConversionConfig, ConversionResult, ImageBuffer, SilverTurnError};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use silverturn_dataset::{
    ArtifactRef, DatasetEvent, DatasetEventKind, ExportRecordedEvent, ExportSummary,
    SessionStartedEvent, SourceImageRef,
};
pub use silverturn_dataset::{DatasetMode, DatasetSink};
use silverturn_io::{write_jpeg_8bit_exact, write_png_8bit_exact, write_tiff_16bit_with_timings};

/// Minimal application-owned integration context.
///
/// Sidecar concerns such as dataset logging live here so they do not leak into
/// `silverturn-core`. The dataset sink is optional and disabled by default.
#[derive(Default, Clone)]
pub struct AppContext {
    pub dataset_sink: Option<Arc<dyn DatasetSink>>,
}

/// Minimal parameters for emitting a session-start event through the optional
/// dataset sidecar sink.
#[derive(Debug, Clone)]
pub struct SessionStartInfo {
    pub event_id: String,
    pub session_id: String,
    pub created_at_utc: String,
    pub mode: DatasetMode,
    pub operator_id: Option<String>,
    pub scanner_id: Option<String>,
    pub scanner_setup_id: Option<String>,
    pub app_version: Option<String>,
    pub notes: Option<String>,
}

/// Minimal parameters for emitting an export-recorded event through the
/// optional dataset sidecar sink.
#[derive(Debug, Clone)]
pub struct ExportRecordInfo {
    pub event_id: String,
    pub session_id: String,
    pub created_at_utc: String,
    pub mode: DatasetMode,
    pub image_id: Option<String>,
    pub source_image: SourceImageRef,
    pub output_path: String,
    pub format: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportImageFormat {
    Tiff,
    Png,
    Jpeg,
}

#[derive(Debug, Clone, Default)]
pub struct ExportWriteArtifacts {
    pub color_metadata_sidecar: Option<std::path::PathBuf>,
    pub export_prep: Duration,
    pub encode: Duration,
    pub color_metadata: Duration,
}

impl AppContext {
    /// Best-effort dataset sidecar emission for session start.
    ///
    /// If no sink is configured, this is a no-op. If a sink exists but writing
    /// fails, the error is intentionally ignored so normal app behavior remains
    /// unchanged.
    pub fn record_session_started(&self, info: &SessionStartInfo) {
        let Some(sink) = &self.dataset_sink else {
            return;
        };

        let event = DatasetEvent {
            schema_version: 1,
            event_id: info.event_id.clone(),
            session_id: info.session_id.clone(),
            created_at_utc: info.created_at_utc.clone(),
            mode: info.mode.clone(),
            image_id: None,
            kind: DatasetEventKind::SessionStarted(SessionStartedEvent {
                operator_id: info.operator_id.clone(),
                scanner_id: info.scanner_id.clone(),
                scanner_setup_id: info.scanner_setup_id.clone(),
                app_version: info.app_version.clone(),
                notes: info.notes.clone(),
            }),
        };

        let _ = sink.record_event(&event);
    }

    /// Best-effort dataset sidecar emission for successful export.
    ///
    /// If no sink is configured, this is a no-op. If a sink exists but writing
    /// fails, the error is intentionally ignored so normal app behavior remains
    /// unchanged.
    pub fn record_exported(&self, info: &ExportRecordInfo) {
        let Some(sink) = &self.dataset_sink else {
            return;
        };

        let event = DatasetEvent {
            schema_version: 1,
            event_id: info.event_id.clone(),
            session_id: info.session_id.clone(),
            created_at_utc: info.created_at_utc.clone(),
            mode: info.mode.clone(),
            image_id: info.image_id.clone(),
            kind: DatasetEventKind::ExportRecorded(ExportRecordedEvent {
                source_image: info.source_image.clone(),
                export: ExportSummary {
                    export_id: None,
                    output_path: info.output_path.clone(),
                    format: info.format.clone(),
                    success: true,
                    artifact_refs: Vec::<ArtifactRef>::new(),
                },
            }),
        };

        let _ = sink.record_event(&event);
    }
}

/// Load an image through the application boundary.
pub fn load_image(path: &Path) -> Result<ImageBuffer, SilverTurnError> {
    silverturn_io::load_image(path)
}

/// Process an already-loaded image through the application boundary.
pub fn process_image(
    input: &ImageBuffer,
    config: &ConversionConfig,
    enable_diagnostics: bool,
) -> Result<ConversionResult, SilverTurnError> {
    if enable_diagnostics {
        convert(input, config)
    } else {
        convert_with_options(
            input,
            config,
            DiagnosticOptions {
                enable_diagnostics: false,
            },
        )
    }
}

/// Export an image as 16-bit TIFF through the application boundary.
pub fn export_tiff_16bit(image: &ImageBuffer, path: &Path) -> Result<(), SilverTurnError> {
    silverturn_io::write_tiff_16bit(image, path)
}

pub fn render_source_preview_image(
    input_path: &Path,
    preview_spec: PreviewSpec,
) -> Result<PreviewResult, SilverTurnError> {
    let provider = backend::IoRenderSourceProvider;
    let mut engine = silverturn_core::render::RenderEngine::new(provider);
    engine.set_gpu_selection_config(backend::default_gpu_processing_config());
    let asset = engine.inspect_source(input_path)?;
    engine.render_source_preview_with_tiles(&asset, preview_spec, PreviewTileRequest::full_frame())
}
pub fn render_preview_image(
    input_path: &Path,
    roll_profile: &RollProfile,
    recipe: &silverturn_core::render::EditRecipe,
    preview_spec: PreviewSpec,
) -> Result<PreviewResult, SilverTurnError> {
    let provider = backend::IoRenderSourceProvider;
    let mut engine = silverturn_core::render::RenderEngine::new(provider);
    engine.set_gpu_selection_config(backend::default_gpu_processing_config());
    let asset = engine.inspect_source(input_path)?;
    engine.render_preview_with_tiles(
        &asset,
        roll_profile,
        recipe,
        preview_spec,
        PreviewTileRequest::full_frame(),
    )
}

pub fn write_preview_png(image: &ImageBuffer, path: &Path) -> Result<(), SilverTurnError> {
    silverturn_io::write_png_8bit_exact(image, path)
}

pub fn write_export_result(
    result: &ExportReplayResult,
    path: &Path,
    format: ExportImageFormat,
    export_spec: &ExportSpec,
) -> Result<ExportWriteArtifacts, SilverTurnError> {
    let mut artifacts = ExportWriteArtifacts::default();

    match format {
        ExportImageFormat::Tiff => {
            let timings = write_tiff_16bit_with_timings(&result.image, path)?;
            artifacts.export_prep = timings.export_prep;
            artifacts.encode = timings.encode;
        }
        ExportImageFormat::Png => {
            let encode_start = Instant::now();
            write_png_8bit_exact(&result.image, path)?;
            artifacts.encode = encode_start.elapsed();
        }
        ExportImageFormat::Jpeg => {
            let encode_start = Instant::now();
            write_jpeg_8bit_exact(&result.image, path, export_spec.jpeg_quality.clamp(1, 100))?;
            artifacts.encode = encode_start.elapsed();
        }
    }

    if export_spec.color_metadata == ExportColorMetadata::SidecarJson {
        let metadata_start = Instant::now();
        let sidecar_path = path.with_extension(format!(
            "{}.json",
            path.extension()
                .and_then(|value| value.to_str())
                .unwrap_or("color")
        ));
        std::fs::write(
            &sidecar_path,
            export_color_metadata_json(result, export_spec),
        )
        .map_err(SilverTurnError::Io)?;
        artifacts.color_metadata = metadata_start.elapsed();
        artifacts.color_metadata_sidecar = Some(sidecar_path);
    }

    Ok(artifacts)
}

fn export_color_metadata_json(result: &ExportReplayResult, export_spec: &ExportSpec) -> String {
    let profile_label = result
        .color_profile
        .as_ref()
        .map(|profile| profile.label.as_str())
        .unwrap_or("unlabeled");
    let transform = match result.output_transform {
        ExportOutputTransform::DisplaySrgb => "display_srgb",
        ExportOutputTransform::LinearRec2020 => "linear_rec2020",
    };
    let embedded = result
        .color_profile
        .as_ref()
        .map(|profile| profile.embedded_in_output)
        .unwrap_or(false);

    format!(
        concat!(
            "{{\n",
            "  \"source_path\": \"{}\",\n",
            "  \"output_transform\": \"{}\",\n",
            "  \"color_profile\": \"{}\",\n",
            "  \"embedded_in_output\": {},\n",
            "  \"color_metadata_mode\": \"{}\",\n",
            "  \"high_quality_decode\": {},\n",
            "  \"resolution\": \"{}\",\n",
            "  \"jpeg_quality\": {}\n",
            "}}\n"
        ),
        escape_json_string(result.asset.path.to_string_lossy().as_ref()),
        transform,
        escape_json_string(profile_label),
        if embedded { "true" } else { "false" },
        match export_spec.color_metadata {
            ExportColorMetadata::None => "none",
            ExportColorMetadata::SidecarJson => "sidecar_json",
        },
        if export_spec.high_quality_decode {
            "true"
        } else {
            "false"
        },
        export_spec.resolution.as_config_value(),
        export_spec.jpeg_quality.clamp(1, 100)
    )
}

fn escape_json_string(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => output.push_str("\\\\"),
            '"' => output.push_str("\\\""),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            other => output.push(other),
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use silverturn_core::pipeline::ConversionStageTimings;
    use silverturn_core::render::{
        ExportColorProfile, ExportResolution, RenderStatistics, SourceAsset, SourceFormat,
    };
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn export_color_metadata_json_is_deterministic() {
        let result = sample_export_result();
        let spec = ExportSpec {
            output_transform: ExportOutputTransform::DisplaySrgb,
            color_metadata: ExportColorMetadata::SidecarJson,
            high_quality_decode: true,
            resolution: ExportResolution::Original,
            jpeg_quality: 82,
        };

        let json = export_color_metadata_json(&result, &spec);

        assert_eq!(
            json,
            concat!(
                "{\n",
                "  \"source_path\": \"fixtures\\\\roll01\\\\frame01.dng\",\n",
                "  \"output_transform\": \"display_srgb\",\n",
                "  \"color_profile\": \"sRGB IEC61966-2.1\",\n",
                "  \"embedded_in_output\": false,\n",
                "  \"color_metadata_mode\": \"sidecar_json\",\n",
                "  \"high_quality_decode\": true,\n",
                "  \"resolution\": \"original\",\n",
                "  \"jpeg_quality\": 82\n",
                "}\n"
            )
        );
    }

    #[test]
    fn write_export_result_writes_sidecar_next_to_output() {
        let temp_root = std::env::temp_dir().join(unique_name("silverturn_export_sidecar"));
        std::fs::create_dir_all(&temp_root).expect("temp root");
        let output_path = temp_root.join("frame01.png");
        let result = sample_export_result();
        let spec = ExportSpec {
            output_transform: ExportOutputTransform::DisplaySrgb,
            color_metadata: ExportColorMetadata::SidecarJson,
            high_quality_decode: false,
            resolution: ExportResolution::Custom {
                width: 1600,
                height: 1200,
            },
            jpeg_quality: 77,
        };

        let artifacts = write_export_result(&result, &output_path, ExportImageFormat::Png, &spec)
            .expect("write export");
        let sidecar_path = output_path.with_extension("png.json");
        let sidecar = std::fs::read_to_string(&sidecar_path).expect("read sidecar");

        assert_eq!(
            artifacts.color_metadata_sidecar.as_deref(),
            Some(sidecar_path.as_path())
        );
        assert!(output_path.exists());
        assert!(sidecar.contains("\"output_transform\": \"display_srgb\""));
        assert!(sidecar.contains("\"high_quality_decode\": false"));
        assert!(sidecar.contains("\"resolution\": \"custom:1600x1200\""));
        assert!(sidecar.contains("\"jpeg_quality\": 77"));

        let _ = std::fs::remove_dir_all(temp_root);
    }

    fn sample_export_result() -> ExportReplayResult {
        ExportReplayResult {
            asset: SourceAsset {
                path: PathBuf::from("fixtures\\roll01\\frame01.dng"),
                format: SourceFormat::Raw,
                width: 4,
                height: 2,
                revision_key: 99,
                raw_meta: None,
            },
            image: ImageBuffer::synthetic_negative(4, 2),
            output_transform: ExportOutputTransform::DisplaySrgb,
            color_profile: Some(ExportColorProfile {
                label: "sRGB IEC61966-2.1".to_string(),
                embedded_in_output: false,
            }),
            statistics: RenderStatistics {
                metrics: None,
                histogram: vec![1, 3, 2],
                neutral_negative_report: None,
            },
            timings: ConversionStageTimings::default(),
        }
    }

    fn unique_name(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        PathBuf::from(format!("{}_{}", prefix, nanos))
    }
}
