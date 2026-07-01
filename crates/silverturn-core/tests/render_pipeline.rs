use silverturn_core::render::{
    CloneOperation, EditRecipe, ExportSpec, HealOperation, OperationId, PreviewSpec,
    PreviewTileRequest, RawMeta, RawSensorKind, RenderChange, RenderEngine, RenderSourceProvider,
    RollProfile, SourceAsset, SourceFormat,
};
use silverturn_core::ImageBuffer;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone)]
struct CountingProvider {
    source: ImageBuffer,
    asset: SourceAsset,
    full_decode_calls: Arc<AtomicUsize>,
    export_decode_calls: Arc<AtomicUsize>,
    proxy_decode_calls: Arc<AtomicUsize>,
}

impl RenderSourceProvider for CountingProvider {
    fn inspect_source(&self, _path: &Path) -> silverturn_core::Result<SourceAsset> {
        Ok(self.asset.clone())
    }

    fn decode_source(&self, _asset: &SourceAsset) -> silverturn_core::Result<ImageBuffer> {
        self.full_decode_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.source.clone())
    }

    fn decode_export_source(
        &self,
        _asset: &SourceAsset,
        _export_spec: &ExportSpec,
    ) -> silverturn_core::Result<ImageBuffer> {
        self.export_decode_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.source.clone())
    }

    fn decode_proxy(
        &self,
        _asset: &SourceAsset,
        preview_spec: &PreviewSpec,
    ) -> silverturn_core::Result<ImageBuffer> {
        self.proxy_decode_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.source.downsample_to_max(preview_spec.max_proxy_dim))
    }
}

fn sample_asset(decoder_mode: &str) -> SourceAsset {
    SourceAsset {
        path: PathBuf::from("fixture.dng"),
        format: SourceFormat::Raw,
        width: 2048,
        height: 1365,
        revision_key: 7,
        raw_meta: Some(RawMeta {
            sensor_kind: RawSensorKind::Bayer,
            cfa: Some("RGBG".to_string()),
            cfa_filters: Some(0x9494_9494),
            black_level: [64.0, 64.0, 64.0, 64.0],
            white_level: 4095.0,
            active_area: Some([8, 8, 2032, 1349]),
            camera_to_rgb: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            decoder_mode: decoder_mode.to_string(),
            ..RawMeta::default()
        }),
    }
}

fn mean_abs_diff(lhs: &ImageBuffer, rhs: &ImageBuffer) -> f32 {
    assert_eq!(lhs.width(), rhs.width());
    assert_eq!(lhs.height(), rhs.height());
    assert_eq!(lhs.data().len(), rhs.data().len());

    lhs.data()
        .iter()
        .zip(rhs.data().iter())
        .map(|(left, right)| (left - right).abs())
        .sum::<f32>()
        / lhs.data().len() as f32
}

fn u16_image_hash(image: &ImageBuffer) -> u64 {
    image
        .to_u16()
        .into_iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, sample| {
            (hash ^ sample as u64).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

fn sample_clone_operation(id: u64) -> CloneOperation {
    CloneOperation {
        id: OperationId(id),
        enabled: true,
        image_id: Some(1),
        stroke_id: None,
        stroke_index: None,
        target_x: 0.62,
        target_y: 0.48,
        source_x: 0.28,
        source_y: 0.48,
        radius: 0.09,
        feather: 0.4,
        opacity: 0.85,
        algorithm_version: 1,
    }
}

fn sample_heal_operation(id: u64) -> HealOperation {
    HealOperation {
        id: OperationId(id),
        enabled: true,
        image_id: Some(1),
        stroke_id: None,
        stroke_index: None,
        target_x: 0.38,
        target_y: 0.55,
        source_x: 0.68,
        source_y: 0.55,
        radius: 0.07,
        feather: 0.5,
        opacity: 0.7,
        algorithm_version: 1,
    }
}

#[test]
fn inspect_source_preserves_raw_metadata_for_import_flow() {
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(1024, 768),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut engine = RenderEngine::new(provider);

    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");

    let raw_meta = asset.raw_meta.expect("raw metadata should exist");
    assert_eq!(raw_meta.sensor_kind, RawSensorKind::Bayer);
    assert_eq!(raw_meta.cfa.as_deref(), Some("RGBG"));
    assert_eq!(raw_meta.cfa_filters, Some(0x9494_9494));
    assert_eq!(raw_meta.active_area, Some([8, 8, 2032, 1349]));
}

#[test]
fn preview_render_reuses_proxy_cache_until_source_is_invalidated() {
    let proxy_decode_calls = Arc::new(AtomicUsize::new(0));
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(2200, 1600),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: proxy_decode_calls.clone(),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");

    for _ in 0..2 {
        let preview = engine
            .render_preview(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec::default(),
            )
            .expect("preview");
        assert!(preview.display_image.width() <= PreviewSpec::default().max_preview_dim);
    }

    assert_eq!(proxy_decode_calls.load(Ordering::SeqCst), 1);

    engine.invalidate_source_revision(asset.revision_key);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");
    let _ = engine
        .render_preview(
            &asset,
            &RollProfile::default(),
            &EditRecipe::default(),
            PreviewSpec::default(),
        )
        .expect("preview after invalidation");

    assert_eq!(proxy_decode_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn decoder_mode_participates_in_proxy_cache_identity() {
    let proxy_decode_calls = Arc::new(AtomicUsize::new(0));
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(1800, 1200),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: proxy_decode_calls.clone(),
    };
    let mut engine = RenderEngine::new(provider.clone());
    let first_asset = provider.asset.clone();
    let mut second_asset = provider.asset.clone();
    second_asset
        .raw_meta
        .as_mut()
        .expect("raw meta")
        .decoder_mode = "libraw_processed_rgb_xtrans".to_string();

    let _ = engine
        .render_preview(
            &first_asset,
            &RollProfile::default(),
            &EditRecipe::default(),
            PreviewSpec::default(),
        )
        .expect("first preview");
    let _ = engine
        .render_preview(
            &second_asset,
            &RollProfile::default(),
            &EditRecipe::default(),
            PreviewSpec::default(),
        )
        .expect("second preview");

    assert_eq!(proxy_decode_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn geometry_invalidation_keeps_upstream_proxy_and_color_stages_reusable() {
    let proxy_decode_calls = Arc::new(AtomicUsize::new(0));
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(1800, 1200),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: proxy_decode_calls.clone(),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");

    let recipe = EditRecipe::default();
    let _ = engine
        .render_preview_with_tiles(
            &asset,
            &RollProfile::default(),
            &recipe,
            PreviewSpec::default(),
            PreviewTileRequest {
                mip_level: 0,
                visible_tiles: vec![(0, 0)],
                neighbor_radius: 1,
            },
        )
        .expect("warm preview");
    let warm_stage_cache_len = engine.stage_cache_len();

    engine.invalidate_for_change(asset.revision_key, RenderChange::Geometry);

    let geometry_recipe = EditRecipe {
        flip_horizontal: true,
        ..EditRecipe::default()
    };
    let _ = engine
        .render_preview_with_tiles(
            &asset,
            &RollProfile::default(),
            &geometry_recipe,
            PreviewSpec::default(),
            PreviewTileRequest {
                mip_level: 0,
                visible_tiles: vec![(0, 0)],
                neighbor_radius: 1,
            },
        )
        .expect("preview after geometry invalidation");

    assert_eq!(proxy_decode_calls.load(Ordering::SeqCst), 1);
    assert!(engine.stage_cache_len() >= warm_stage_cache_len.saturating_sub(3));
}

#[test]
fn export_replay_uses_original_source_decode_path_not_proxy_cache() {
    let proxy_decode_calls = Arc::new(AtomicUsize::new(0));
    let full_decode_calls = Arc::new(AtomicUsize::new(0));
    let export_decode_calls = Arc::new(AtomicUsize::new(0));
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(1600, 1200),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: full_decode_calls.clone(),
        export_decode_calls: export_decode_calls.clone(),
        proxy_decode_calls: proxy_decode_calls.clone(),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");

    let _ = engine
        .render_preview(
            &asset,
            &RollProfile::default(),
            &EditRecipe::default(),
            PreviewSpec::default(),
        )
        .expect("preview");
    let _ = engine
        .export_replay(
            &asset,
            &RollProfile::default(),
            &EditRecipe::default(),
            ExportSpec::from_display_gamma(true),
        )
        .expect("export");

    assert_eq!(proxy_decode_calls.load(Ordering::SeqCst), 1);
    assert_eq!(full_decode_calls.load(Ordering::SeqCst), 0);
    assert_eq!(export_decode_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn preview_and_full_export_remain_close_at_matched_preview_size() {
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(2400, 1600),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");
    let roll_profile = RollProfile {
        film_base_rgb: Some([0.82, 0.64, 0.41]),
        dmin: Some(0.06),
        dmax: Some(0.96),
        ..RollProfile::default()
    };
    let recipe = EditRecipe {
        exposure_ev: 0.3,
        temp: 0.8,
        tint: -0.25,
        contrast: 0.18,
        ..EditRecipe::default()
    };
    let preview_spec = PreviewSpec {
        max_proxy_dim: 1024,
        max_preview_dim: 768,
        display_gamma: true,
        ..PreviewSpec::default()
    };

    let preview = engine
        .render_preview_with_tiles(
            &asset,
            &roll_profile,
            &recipe,
            preview_spec,
            PreviewTileRequest {
                mip_level: 0,
                visible_tiles: vec![(0, 0), (1, 0), (0, 1), (1, 1)],
                neighbor_radius: 0,
            },
        )
        .expect("preview");
    let export = engine
        .export_replay(
            &asset,
            &roll_profile,
            &recipe,
            ExportSpec::from_display_gamma(true),
        )
        .expect("export");
    let matched_preview_dim = preview
        .display_image
        .width()
        .max(preview.display_image.height());
    let export_downsampled = export.image.downsample_to_max(matched_preview_dim);

    assert_eq!(preview.display_image.width(), export_downsampled.width());
    assert_eq!(preview.display_image.height(), export_downsampled.height());
    assert!(mean_abs_diff(&preview.display_image, &export_downsampled) < 0.045);
}

#[test]
fn retouch_preview_and_export_remain_close_at_matched_preview_size() {
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(640, 426),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");
    let recipe = EditRecipe {
        clone_operations: vec![sample_clone_operation(41)],
        heal_operations: vec![sample_heal_operation(42)],
        ..EditRecipe::default()
    };
    let preview_spec = PreviewSpec {
        max_proxy_dim: 1024,
        max_preview_dim: 1024,
        display_gamma: true,
        ..PreviewSpec::default()
    };

    let preview = engine
        .render_preview(
            &asset,
            &RollProfile::passthrough_preview(),
            &recipe,
            preview_spec,
        )
        .expect("preview");
    let export = engine
        .export_replay(
            &asset,
            &RollProfile::passthrough_preview(),
            &recipe,
            ExportSpec::from_display_gamma(true),
        )
        .expect("export");

    assert_eq!(preview.display_image.width(), export.image.width());
    assert_eq!(preview.display_image.height(), export.image.height());
    assert!(mean_abs_diff(&preview.display_image, &export.image) < 0.01);
}

#[test]
fn disabled_retouch_operations_are_skipped_in_preview_and_export() {
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(320, 214),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");
    let mut disabled_clone = sample_clone_operation(51);
    disabled_clone.enabled = false;
    let mut disabled_heal = sample_heal_operation(52);
    disabled_heal.enabled = false;
    let recipe = EditRecipe {
        clone_operations: vec![disabled_clone],
        heal_operations: vec![disabled_heal],
        ..EditRecipe::default()
    };
    let preview_spec = PreviewSpec {
        max_proxy_dim: 512,
        max_preview_dim: 512,
        display_gamma: true,
        ..PreviewSpec::default()
    };

    let baseline_preview = engine
        .render_preview(
            &asset,
            &RollProfile::passthrough_preview(),
            &EditRecipe::default(),
            preview_spec,
        )
        .expect("baseline preview");
    let retouched_preview = engine
        .render_preview(
            &asset,
            &RollProfile::passthrough_preview(),
            &recipe,
            preview_spec,
        )
        .expect("retouched preview");
    let baseline_export = engine
        .export_replay(
            &asset,
            &RollProfile::passthrough_preview(),
            &EditRecipe::default(),
            ExportSpec::from_display_gamma(true),
        )
        .expect("baseline export");
    let retouched_export = engine
        .export_replay(
            &asset,
            &RollProfile::passthrough_preview(),
            &recipe,
            ExportSpec::from_display_gamma(true),
        )
        .expect("retouched export");

    assert_eq!(
        u16_image_hash(&baseline_preview.display_image),
        u16_image_hash(&retouched_preview.display_image)
    );
    assert_eq!(
        u16_image_hash(&baseline_export.image),
        u16_image_hash(&retouched_export.image)
    );
}

#[test]
fn export_color_regression_hash_is_stable() {
    let provider = CountingProvider {
        source: ImageBuffer::synthetic_negative(96, 64),
        asset: sample_asset("bayer_cell_rgb_half"),
        full_decode_calls: Arc::new(AtomicUsize::new(0)),
        export_decode_calls: Arc::new(AtomicUsize::new(0)),
        proxy_decode_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut engine = RenderEngine::new(provider);
    let asset = engine
        .inspect_source(PathBuf::from("fixture.dng").as_path())
        .expect("inspect");
    let roll_profile = RollProfile {
        film_base_rgb: Some([0.8, 0.62, 0.45]),
        dmin: Some(0.03),
        dmax: Some(0.98),
        ..RollProfile::default()
    };
    let recipe = EditRecipe {
        exposure_ev: 0.15,
        temp: 0.5,
        tint: -0.2,
        contrast: 0.12,
        flip_horizontal: true,
        ..EditRecipe::default()
    };

    let export = engine
        .export_replay(
            &asset,
            &roll_profile,
            &recipe,
            ExportSpec::from_display_gamma(true),
        )
        .expect("export");

    // This hash includes the intentional Linear Rec.2020 -> display sRGB
    // primary conversion before the sRGB transfer curve.
    assert_eq!(u16_image_hash(&export.image), 9072287469685814605);
}
