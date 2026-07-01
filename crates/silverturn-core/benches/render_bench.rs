use criterion::{criterion_group, criterion_main, Criterion};
use silverturn_core::render::{
    EditRecipe, ExportResolution, ExportSpec, PreviewSpec, RawMeta, RawSensorKind, RenderEngine,
    RenderSourceProvider, RollProfile, SourceAsset, SourceFormat,
};
use silverturn_core::{reduce_film_noise, FilmNoiseReductionSettings, ImageBuffer};
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct BenchProvider {
    source: ImageBuffer,
}

impl RenderSourceProvider for BenchProvider {
    fn inspect_source(&self, path: &Path) -> silverturn_core::Result<SourceAsset> {
        Ok(SourceAsset {
            path: path.to_path_buf(),
            format: SourceFormat::Raw,
            width: self.source.width(),
            height: self.source.height(),
            revision_key: 11,
            raw_meta: Some(RawMeta {
                sensor_kind: RawSensorKind::Bayer,
                decoder_mode: "bench".to_string(),
                ..RawMeta::default()
            }),
        })
    }

    fn decode_source(&self, _asset: &SourceAsset) -> silverturn_core::Result<ImageBuffer> {
        Ok(self.source.clone())
    }

    fn decode_proxy(
        &self,
        _asset: &SourceAsset,
        preview_spec: &PreviewSpec,
    ) -> silverturn_core::Result<ImageBuffer> {
        Ok(self.source.downsample_to_max(preview_spec.max_proxy_dim))
    }
}

fn render_benchmarks(c: &mut Criterion) {
    let asset_path = PathBuf::from("bench_fixture.dng");
    let preview_spec = PreviewSpec::default();
    let roll_profile = RollProfile {
        film_base_rgb: Some([0.85, 0.65, 0.42]),
        ..RollProfile::default()
    };
    let recipe = EditRecipe {
        exposure_ev: 0.2,
        temp: 1.0,
        tint: -0.4,
        contrast: 0.15,
        flip_horizontal: false,
        rotation_quarter_turns: 0,
        crop_rect: None,
    };

    c.bench_function("render_preview_warm_proxy", |b| {
        b.iter(|| {
            let provider = BenchProvider {
                source: ImageBuffer::synthetic_negative(2200, 1600),
            };
            let mut engine = RenderEngine::new(provider);
            let asset = engine
                .inspect_source(asset_path.as_path())
                .expect("inspect");
            let _ = engine
                .render_preview(&asset, &roll_profile, &recipe, preview_spec)
                .expect("preview");
        });
    });

    c.bench_function("render_preview_hot_proxy_recipe_change", |b| {
        let provider = BenchProvider {
            source: ImageBuffer::synthetic_negative(2200, 1600),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(asset_path.as_path())
            .expect("inspect");
        let _ = engine
            .render_preview(&asset, &roll_profile, &recipe, preview_spec)
            .expect("warm preview");
        let hotter_recipe = EditRecipe {
            contrast: 0.25,
            ..recipe
        };

        b.iter(|| {
            let _ = engine
                .render_preview(&asset, &roll_profile, &hotter_recipe, preview_spec)
                .expect("preview");
        });
    });

    c.bench_function("export_replay_full_resolution", |b| {
        let provider = BenchProvider {
            source: ImageBuffer::synthetic_negative(2400, 1600),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(asset_path.as_path())
            .expect("inspect");

        b.iter(|| {
            let _ = engine
                .export_replay(
                    &asset,
                    &roll_profile,
                    &recipe,
                    ExportSpec::from_display_gamma(true),
                )
                .expect("export replay");
        });
    });

    c.bench_function("export_replay_medium_resolution", |b| {
        let provider = BenchProvider {
            source: ImageBuffer::synthetic_negative(2400, 1600),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(asset_path.as_path())
            .expect("inspect");
        let export_spec = ExportSpec {
            resolution: ExportResolution::Medium,
            ..ExportSpec::from_display_gamma(true)
        };

        b.iter(|| {
            let _ = engine
                .export_replay(&asset, &roll_profile, &recipe, export_spec)
                .expect("medium export replay");
        });
    });

    c.bench_function("film_noise_reduction_chroma_light_960x640", |b| {
        let input = ImageBuffer::synthetic_negative(960, 640);
        let settings = FilmNoiseReductionSettings::chroma_light();

        b.iter(|| {
            let _ = reduce_film_noise(&input, &settings).expect("noise reduction");
        });
    });
}

criterion_group!(benches, render_benchmarks);
criterion_main!(benches);
