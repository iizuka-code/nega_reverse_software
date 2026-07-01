use silverturn_app::{
    BackendCommand, BackendEvent, BackendNameStyle, BackendProgressStage, BackendSaveFormat,
    ProcessingBackend,
};
use silverturn_core::render::{
    EditRecipe, ExportSpec, PreviewSpec, PreviewTileRequest, RollProfile,
};
use silverturn_core::{GpuApiBackend, GpuMode, GpuSelectionConfig, ImageBuffer};
use silverturn_io::write_png_8bit;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[test]
fn backend_open_asset_reports_progress_then_preview_ready() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_flow"));
    std::fs::create_dir_all(&temp_root).expect("temp root");
    let input_path = temp_root.join("input.png");

    let mut buffer = ImageBuffer::new(32, 24);
    for (index, value) in buffer.data_mut().iter_mut().enumerate() {
        *value = (index % 255) as f32 / 255.0;
    }
    write_png_8bit(&buffer, &input_path).expect("write fixture");

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::OpenAsset {
            request_id: 1,
            path: input_path.clone(),
            roll_profile: RollProfile::default(),
            recipe: EditRecipe::default(),
            preview_spec: PreviewSpec::default(),
            tile_request: PreviewTileRequest::default(),
        })
        .expect("submit open");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::PreviewReady { request_id, .. } if *request_id == 1
                )
            })
        },
        Duration::from_secs(5),
    );

    assert!(
        events.iter().any(|event| matches!(
            event,
            BackendEvent::Progress {
                request_id,
                stage: BackendProgressStage::InspectingSource | BackendProgressStage::DecodingProxy,
                ..
            } if *request_id == 1
        )),
        "progress event did not arrive"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            BackendEvent::PreviewReady { request_id, .. } if *request_id == 1
        )),
        "preview event did not arrive"
    );

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn backend_open_source_preview_does_not_run_processing_preview() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_source_preview"));
    std::fs::create_dir_all(&temp_root).expect("temp root");
    let input_path = temp_root.join("source.png");

    let mut buffer = ImageBuffer::new(32, 24);
    let width = buffer.width() as f32;
    let height = buffer.height() as f32;
    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            buffer
                .pixel_mut(x, y)
                .copy_from_slice(&[x as f32 / width, y as f32 / height, 0.25]);
        }
    }
    write_png_8bit(&buffer, &input_path).expect("write fixture");

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::OpenSourcePreview {
            request_id: 2,
            path: input_path.clone(),
            preview_spec: PreviewSpec {
                max_proxy_dim: 64,
                max_preview_dim: 64,
                ..PreviewSpec::default()
            },
            tile_request: PreviewTileRequest::default(),
        })
        .expect("submit source preview");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::PreviewReady { request_id, .. } if *request_id == 2
                )
            })
        },
        Duration::from_secs(5),
    );

    assert!(events.iter().any(|event| matches!(
        event,
        BackendEvent::Progress {
            request_id,
            stage: BackendProgressStage::DecodingSourcePreview,
            ..
        } if *request_id == 2
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        BackendEvent::Progress {
            request_id,
            stage: BackendProgressStage::ProcessingPreview,
            ..
        } if *request_id == 2
    )));
    let statistics = events
        .iter()
        .find_map(|event| match event {
            BackendEvent::PreviewReady {
                request_id,
                statistics,
                ..
            } if *request_id == 2 => Some(statistics),
            _ => None,
        })
        .expect("preview statistics");
    assert!(statistics.neutral_negative_report.is_none());

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn backend_prefetch_neighbors_generates_thumbnail_for_every_submitted_path() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_prefetch_all"));
    std::fs::create_dir_all(&temp_root).expect("temp root");
    let mut paths = Vec::new();
    for index in 0..4 {
        let input_path = temp_root.join(format!("frame{index:02}.png"));
        let mut buffer = ImageBuffer::new(16, 12);
        for (sample_index, value) in buffer.data_mut().iter_mut().enumerate() {
            *value = ((sample_index + index) % 255) as f32 / 255.0;
        }
        write_png_8bit(&buffer, &input_path).expect("write fixture");
        paths.push(input_path);
    }

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::PrefetchNeighbors {
            content_id: 4,
            paths: paths.clone(),
            roll_profile: RollProfile::default(),
            recipe: EditRecipe::default(),
            preview_spec: PreviewSpec::default(),
            tile_request: PreviewTileRequest::default(),
            thumbnail_max_dim: 64,
        })
        .expect("submit prefetch");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::ThumbnailsFinished { content_id } if *content_id == 4
                )
            })
        },
        Duration::from_secs(5),
    );

    let thumbnail_paths: std::collections::HashSet<PathBuf> = events
        .iter()
        .filter_map(|event| match event {
            BackendEvent::ThumbnailReady {
                content_id, path, ..
            } if *content_id == 4 => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(thumbnail_paths.len(), paths.len(), "events: {events:?}");
    for path in paths {
        assert!(
            thumbnail_paths.contains(&path),
            "missing {}",
            path.display()
        );
    }

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn backend_prefetch_processed_generates_processed_thumbnail_for_every_path() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_prefetch_processed"));
    std::fs::create_dir_all(&temp_root).expect("temp root");
    let mut paths = Vec::new();
    for index in 0..3 {
        let input_path = temp_root.join(format!("negative{index:02}.png"));
        let mut buffer = ImageBuffer::synthetic_negative(20, 14);
        for value in buffer.data_mut().iter_mut() {
            *value = (*value * (1.0 - index as f32 * 0.05)).clamp(0.0, 1.0);
        }
        write_png_8bit(&buffer, &input_path).expect("write fixture");
        paths.push(input_path);
    }

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::PrefetchProcessed {
            content_id: 5,
            paths: paths.clone(),
            roll_profile: RollProfile::neutral_density_default(),
            recipe: EditRecipe::default(),
            preview_spec: PreviewSpec::default(),
            tile_request: PreviewTileRequest::default(),
            thumbnail_max_dim: 64,
        })
        .expect("submit processed prefetch");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::ThumbnailsFinished { content_id } if *content_id == 5
                )
            })
        },
        Duration::from_secs(5),
    );

    let thumbnail_paths: std::collections::HashSet<PathBuf> = events
        .iter()
        .filter_map(|event| match event {
            BackendEvent::ProcessedThumbnailReady {
                content_id, path, ..
            } if *content_id == 5 => Some(path.clone()),
            _ => None,
        })
        .collect();
    let preview_paths: std::collections::HashSet<PathBuf> = events
        .iter()
        .filter_map(|event| match event {
            BackendEvent::ProcessedPreviewReady {
                content_id,
                path,
                display_image,
                thumbnail,
                ..
            } if *content_id == 5 => {
                assert!(display_image.width() >= thumbnail.width());
                assert!(display_image.height() >= thumbnail.height());
                Some(path.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(thumbnail_paths.len(), paths.len(), "events: {events:?}");
    assert_eq!(preview_paths.len(), paths.len(), "events: {events:?}");
    for path in paths {
        assert!(
            thumbnail_paths.contains(&path),
            "missing {}",
            path.display()
        );
        assert!(
            preview_paths.contains(&path),
            "missing processed preview {}",
            path.display()
        );
    }

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn backend_queue_export_honors_cancellation_before_first_file() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_export_cancel"));
    let input_dir = temp_root.join("input");
    let output_dir = temp_root.join("output");
    std::fs::create_dir_all(&input_dir).expect("input dir");
    std::fs::create_dir_all(&output_dir).expect("output dir");

    for index in 0..2 {
        let input_path = input_dir.join(format!("frame{:02}.png", index + 1));
        let mut buffer = ImageBuffer::new(24, 16);
        for (sample_index, value) in buffer.data_mut().iter_mut().enumerate() {
            *value = ((sample_index + index) % 255) as f32 / 255.0;
        }
        write_png_8bit(&buffer, &input_path).expect("write fixture");
    }

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::Cancel { request_id: 77 })
        .expect("submit cancel");
    backend
        .submit(BackendCommand::QueueExport {
            request_id: 77,
            files: vec![input_dir.join("frame02.png"), input_dir.join("frame01.png")],
            output_dir: output_dir.clone(),
            roll_profile: RollProfile::default(),
            recipe: EditRecipe::default(),
            export_spec: ExportSpec::default(),
            format: BackendSaveFormat::Png,
            name_style: BackendNameStyle::Positive,
        })
        .expect("submit export");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::ExportFinished { request_id, .. } if *request_id == 77
                )
            })
        },
        Duration::from_secs(5),
    );

    assert!(events.iter().any(|event| matches!(
        event,
        BackendEvent::Progress {
            request_id,
            stage: BackendProgressStage::Cancelled,
            ..
        } if *request_id == 77
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        BackendEvent::ExportFinished {
            request_id,
            exported: 0,
            total: 2,
            cancelled: true,
            ..
        } if *request_id == 77
    )));
    assert!(std::fs::read_dir(&output_dir)
        .expect("output dir readable")
        .next()
        .is_none());

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn backend_white_balance_sample_returns_delta_from_source_path() {
    let temp_root = std::env::temp_dir().join(unique_name("silverturn_backend_wb_sample"));
    std::fs::create_dir_all(&temp_root).expect("temp root");
    let input_path = temp_root.join("input.png");

    let mut buffer = ImageBuffer::new(32, 24);
    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            let fx = x as f32 / (buffer.width() - 1) as f32;
            let fy = y as f32 / (buffer.height() - 1) as f32;
            buffer.pixel_mut(x, y).copy_from_slice(&[
                0.25 + 0.50 * fx,
                0.30 + 0.45 * fy,
                0.35 + 0.40 * ((fx + fy) * 0.5),
            ]);
        }
    }
    write_png_8bit(&buffer, &input_path).expect("write fixture");

    let backend = ProcessingBackend::new();
    backend
        .submit(BackendCommand::SampleWhiteBalance {
            request_id: 19,
            path: input_path.clone(),
            roll_profile: RollProfile::default(),
            recipe: EditRecipe::default(),
            export_spec: ExportSpec::default(),
            normalized_x: 0.5,
            normalized_y: 0.5,
            radius: 2,
            axis_scale: 0.1,
        })
        .expect("submit wb sample");

    let events = wait_for_events(
        &backend,
        |events| {
            events.iter().any(|event| {
                matches!(
                    event,
                    BackendEvent::WhiteBalanceSampled { request_id, .. } if *request_id == 19
                )
            })
        },
        Duration::from_secs(5),
    );

    assert!(events.iter().any(|event| matches!(
        event,
        BackendEvent::Progress {
            request_id,
            stage: BackendProgressStage::SamplingWhiteBalance,
            ..
        } if *request_id == 19
    )));
    assert!(
        events.iter().any(|event| matches!(
            event,
            BackendEvent::WhiteBalanceSampled {
                request_id,
                delta_temp,
                delta_tint,
                ..
            } if *request_id == 19 && delta_temp.is_finite() && delta_tint.is_finite()
        )),
        "events: {events:?}"
    );

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn configure_gpu_reaches_preview_and_export_workers() {
    let backend = ProcessingBackend::new();
    let config = GpuSelectionConfig {
        gpu_mode: GpuMode::Custom,
        processing_backend: GpuApiBackend::D3d12,
        export_backend: GpuApiBackend::D3d12,
        display_backend: GpuApiBackend::D3d12,
        force_gpu_name: Some("NVIDIA".to_string()),
        ..GpuSelectionConfig::default()
    };

    backend
        .submit(BackendCommand::ConfigureGpu {
            config: Some(config.clone()),
        })
        .expect("submit configure gpu");

    let events = wait_for_events(
        &backend,
        |events| {
            let workers: std::collections::HashSet<&str> = events
                .iter()
                .filter_map(|event| match event {
                    BackendEvent::GpuConfigured {
                        worker,
                        config: seen,
                    } if seen.as_ref() == Some(&config) => Some(worker.as_str()),
                    _ => None,
                })
                .collect();
            workers.contains("preview") && workers.contains("export")
        },
        Duration::from_secs(5),
    );

    let workers: std::collections::HashSet<&str> = events
        .iter()
        .filter_map(|event| match event {
            BackendEvent::GpuConfigured {
                worker,
                config: seen,
            } if seen.as_ref() == Some(&config) => Some(worker.as_str()),
            _ => None,
        })
        .collect();
    assert!(workers.contains("preview"), "events: {events:?}");
    assert!(workers.contains("export"), "events: {events:?}");
}

fn wait_for_events(
    backend: &ProcessingBackend,
    done: impl Fn(&[BackendEvent]) -> bool,
    timeout: Duration,
) -> Vec<BackendEvent> {
    let deadline = std::time::Instant::now() + timeout;
    let mut events = Vec::new();
    while std::time::Instant::now() < deadline {
        let polled = backend.poll();
        if !polled.is_empty() {
            events.extend(polled);
            if done(&events) {
                return events;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    events
}

fn unique_name(prefix: &str) -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    PathBuf::from(format!("{}_{}", prefix, now))
}
