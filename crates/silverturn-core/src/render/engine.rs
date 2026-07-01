use crate::color::color_space::linear_to_srgb;
use crate::color::exposure::{auto_expose, ExposureConfig};
use crate::color::film_base::{
    estimate_film_base, remove_film_base, BaseRemovalMethod, FilmBase, FilmBaseConfig,
    FilmBaseSource,
};
use crate::color::inversion::{invert_negative, InversionConfig};
use crate::color::neutral_negative::{
    convert_neutral_negative_with_gpu, invert_color_negative_density,
    invert_color_negative_density_with_gpu, NeutralNegativeConfig, NeutralNegativeReport,
    RegionNegativeConfig, NEUTRAL_DENSITY_STOCK_MODEL, PASSTHROUGH_STOCK_MODEL,
    REGION_COLOR_NEGATIVE_STOCK_MODEL,
};
use crate::color::white_balance::{apply_white_balance, WhiteBalanceConfig};
use crate::gpu::{
    gpu_require_enabled, log_gpu_config_snapshot, log_gpu_fallback, run_gpu_display_srgb,
    GpuSelectionConfig,
};
use crate::metrics::quality::{compute_luminance_histogram, compute_metrics};
use crate::pipeline::{ConversionStageTimings, PipelineTuningConfig};
use crate::render::cache::TileCache;
use crate::render::dag::{invalidated_stages, schedule_tiles};
use crate::render::types::{
    CacheKey, EditRecipe, ExportColorProfile, ExportOutputTransform, ExportReplayResult,
    ExportResolution, ExportSpec, NonImageMarginPolicy, PreviewResult, PreviewSpec,
    PreviewTileRequest, RenderCancelCheck, RenderChange, RenderKind, RenderStage, RenderStatistics,
    RollProfile, SourceAsset, TilePriority, TileRenderSummary, WhiteBalanceSample,
};
use crate::{ColorSpace, ImageBuffer};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const PROXY_CACHE_LIMIT: usize = 32;
const OUTER_REBATE_EDGE_FRACTION: f32 = 0.04;
const DEFAULT_HISTOGRAM_BINS: usize = 256;
const LIBRAW_PROCESSED_RGB_DECODER_PREFIX: &str = "libraw_processed_rgb";
const LINEAR_SRGB_TO_REC2020: [[f32; 3]; 3] = [
    [0.6274039, 0.32928303, 0.04331307],
    [0.06909729, 0.9195404, 0.011362316],
    [0.016391438, 0.08801331, 0.89559525],
];
const REC2020_TO_LINEAR_SRGB: [[f32; 3]; 3] = [
    [1.660491, -0.5876411, -0.07284987],
    [-0.12455047, 1.1328999, -0.008349423],
    [-0.018150762, -0.1005789, 1.1187297],
];

struct RenderWorkingImage {
    image: Arc<ImageBuffer>,
    neutral_negative_report: Option<NeutralNegativeReport>,
}

pub trait RenderSourceProvider {
    fn inspect_source(&self, path: &Path) -> crate::Result<SourceAsset>;
    fn decode_source(&self, asset: &SourceAsset) -> crate::Result<ImageBuffer>;
    fn decode_export_source(
        &self,
        asset: &SourceAsset,
        export_spec: &ExportSpec,
    ) -> crate::Result<ImageBuffer> {
        let _ = export_spec;
        self.decode_source(asset)
    }
    fn decode_proxy(
        &self,
        asset: &SourceAsset,
        preview_spec: &PreviewSpec,
    ) -> crate::Result<ImageBuffer>;
    fn decode_proxy_with_gpu(
        &self,
        asset: &SourceAsset,
        preview_spec: &PreviewSpec,
        gpu_config: Option<&GpuSelectionConfig>,
    ) -> crate::Result<ImageBuffer> {
        let _ = gpu_config;
        self.decode_proxy(asset, preview_spec)
    }
}

pub struct RenderEngine<P> {
    provider: P,
    metadata_cache: HashMap<u128, SourceAsset>,
    proxy_cache: HashMap<(u128, u64, String), Arc<ImageBuffer>>,
    proxy_cache_order: VecDeque<(u128, u64, String)>,
    proxy_cache_limit: usize,
    stage_cache: TileCache,
    statistics_cache: HashMap<CacheKey, RenderStatistics>,
    neutral_report_cache: HashMap<CacheKey, NeutralNegativeReport>,
    tile_cache: TileCache,
    gpu_config: Option<GpuSelectionConfig>,
}

impl<P> RenderEngine<P>
where
    P: RenderSourceProvider,
{
    pub fn new(provider: P) -> Self {
        Self {
            provider,
            metadata_cache: HashMap::new(),
            proxy_cache: HashMap::new(),
            proxy_cache_order: VecDeque::new(),
            proxy_cache_limit: PROXY_CACHE_LIMIT,
            stage_cache: TileCache::new(512 * 1024 * 1024),
            statistics_cache: HashMap::new(),
            neutral_report_cache: HashMap::new(),
            tile_cache: TileCache::new(256 * 1024 * 1024),
            gpu_config: None,
        }
    }

    pub fn set_gpu_selection_config(&mut self, config: Option<GpuSelectionConfig>) {
        if self.gpu_config == config {
            return;
        }
        log_gpu_config_snapshot("RenderEngine::set_gpu_selection_config", config.as_ref());
        self.gpu_config = config;
        self.clear_render_caches();
    }

    pub fn clear_render_caches(&mut self) {
        self.stage_cache.clear();
        self.statistics_cache.clear();
        self.neutral_report_cache.clear();
        self.tile_cache.clear();
        self.proxy_cache.clear();
        self.proxy_cache_order.clear();
    }

    pub fn release_render_caches_for_source(&mut self, source_revision: u128) {
        self.proxy_cache
            .retain(|(revision, _, _), _| *revision != source_revision);
        self.proxy_cache_order
            .retain(|(revision, _, _)| *revision != source_revision);
        self.stage_cache
            .remove_matching(|key| key.source_revision == source_revision);
        self.tile_cache
            .remove_matching(|key| key.source_revision == source_revision);
        self.statistics_cache
            .retain(|key, _| key.source_revision != source_revision);
        self.neutral_report_cache
            .retain(|key, _| key.source_revision != source_revision);
    }

    pub fn inspect_source(&mut self, path: &Path) -> crate::Result<SourceAsset> {
        let asset = self.provider.inspect_source(path)?;
        self.metadata_cache
            .insert(asset.revision_key, asset.clone());
        Ok(asset)
    }

    pub fn render_preview(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
    ) -> crate::Result<PreviewResult> {
        self.render_preview_with_tiles(
            asset,
            roll_profile,
            recipe,
            preview_spec,
            PreviewTileRequest::default(),
        )
    }

    pub fn render_preview_with_tiles(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    ) -> crate::Result<PreviewResult> {
        self.render_preview_with_tiles_cancellable(
            asset,
            roll_profile,
            recipe,
            preview_spec,
            tile_request,
            None,
        )
    }

    pub fn render_preview_with_tiles_cancellable(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
        mut cancel_check: Option<&mut RenderCancelCheck<'_>>,
    ) -> crate::Result<PreviewResult> {
        let total_start = Instant::now();
        check_render_cancel(cancel_check.as_deref_mut())?;
        let proxy = self.proxy_working_image(asset, preview_spec)?;
        check_render_cancel(cancel_check.as_deref_mut())?;
        let mut timings = ConversionStageTimings::default();
        let working = self.render_working_image(
            asset,
            proxy.as_ref(),
            RenderKind::Proxy,
            roll_profile,
            recipe,
            true,
            &mut timings,
        )?;
        check_render_cancel(cancel_check.as_deref_mut())?;
        let statistics = self.cached_statistics(
            asset,
            roll_profile,
            recipe,
            working.image.as_ref(),
            working.neutral_negative_report.clone(),
            RenderKind::Proxy,
            true,
            &mut timings,
        );
        check_render_cancel(cancel_check.as_deref_mut())?;
        let display_start = Instant::now();
        let (display_image, tile_summary) = self.compose_preview_tiles_cancellable(
            asset,
            &working.image,
            roll_profile,
            recipe,
            preview_spec,
            &tile_request,
            cancel_check.as_deref_mut(),
        )?;
        timings.other_ms += display_start.elapsed();
        timings.total_ms = total_start.elapsed();
        let accounted = timings.prep_ms
            + timings.inversion_cap_ms
            + timings.auto_expose_ms
            + timings.white_balance_ms
            + timings.metrics_ms;
        timings.other_ms = timings.total_ms.checked_sub(accounted).unwrap_or_default();

        Ok(PreviewResult {
            asset: asset.clone(),
            working_image: working.image,
            display_image,
            statistics,
            tile_summary,
            timings,
        })
    }

    pub fn render_source_preview_with_tiles(
        &mut self,
        asset: &SourceAsset,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    ) -> crate::Result<PreviewResult> {
        let total_start = Instant::now();
        let proxy = self.source_proxy_image(asset, preview_spec)?;
        let display_start = Instant::now();
        let mut display_image = self.display_ready_clone_with_gpu(proxy.as_ref());
        display_image = display_image.downsample_to_max(preview_spec.max_preview_dim);
        let mut timings = ConversionStageTimings::default();
        timings.other_ms += display_start.elapsed();
        timings.total_ms = total_start.elapsed();
        let histogram = compute_luminance_histogram(&display_image, DEFAULT_HISTOGRAM_BINS);
        let tile_summary = TileRenderSummary {
            mip_level: tile_request.mip_level,
            visible_tiles: tile_request.visible_tiles.len(),
            neighbor_tiles: 0,
            prefetched_tiles: 0,
            rendered_tiles: 0,
            reused_tiles: 0,
        };

        Ok(PreviewResult {
            asset: asset.clone(),
            working_image: proxy,
            display_image,
            statistics: RenderStatistics {
                metrics: None,
                histogram,
                neutral_negative_report: None,
            },
            tile_summary,
            timings,
        })
    }

    pub fn render_source_preview(
        &mut self,
        asset: &SourceAsset,
        preview_spec: PreviewSpec,
    ) -> crate::Result<PreviewResult> {
        self.render_source_preview_with_tiles(asset, preview_spec, PreviewTileRequest::default())
    }

    pub fn prefetch_preview(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
    ) -> crate::Result<()> {
        self.prefetch_preview_with_tiles(
            asset,
            roll_profile,
            recipe,
            preview_spec,
            PreviewTileRequest::default(),
        )
    }

    pub fn prefetch_preview_with_tiles(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: PreviewTileRequest,
    ) -> crate::Result<()> {
        let _ = self.render_preview_with_tiles(
            asset,
            roll_profile,
            recipe,
            preview_spec,
            tile_request,
        )?;
        Ok(())
    }

    pub fn export_replay(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        export_spec: ExportSpec,
    ) -> crate::Result<ExportReplayResult> {
        let total_start = Instant::now();
        let decoded = self.provider.decode_export_source(asset, &export_spec)?;
        let mut timings = ConversionStageTimings::default();
        let working = self.render_working_image(
            asset,
            &decoded,
            RenderKind::Full,
            roll_profile,
            recipe,
            false,
            &mut timings,
        )?;
        let statistics = self.cached_statistics(
            asset,
            roll_profile,
            recipe,
            working.image.as_ref(),
            working.neutral_negative_report.clone(),
            RenderKind::Full,
            false,
            &mut timings,
        );
        let resized_working = resize_export_working_image_before_output_transform(
            working.image.as_ref(),
            export_spec.resolution,
        );
        let output_input = resized_working
            .as_ref()
            .unwrap_or_else(|| working.image.as_ref());
        let (image, color_profile) =
            self.apply_output_transform_with_gpu(output_input, export_spec);
        timings.total_ms = total_start.elapsed();
        let accounted = timings.prep_ms
            + timings.inversion_cap_ms
            + timings.auto_expose_ms
            + timings.white_balance_ms
            + timings.metrics_ms;
        timings.other_ms = timings.total_ms.checked_sub(accounted).unwrap_or_default();

        Ok(ExportReplayResult {
            asset: asset.clone(),
            image,
            output_transform: export_spec.output_transform,
            color_profile,
            statistics,
            timings,
        })
    }

    pub fn sample_white_balance_from_source(
        &mut self,
        asset: &SourceAsset,
        _roll_profile: &RollProfile,
        _recipe: &EditRecipe,
        export_spec: ExportSpec,
        normalized_x: f32,
        normalized_y: f32,
        radius: u32,
        axis_scale: f32,
    ) -> crate::Result<WhiteBalanceSample> {
        let decoded = self.provider.decode_export_source(asset, &export_spec)?;
        let mut timings = ConversionStageTimings::default();
        let sample_roll_profile = RollProfile::passthrough_preview();
        let sample_recipe = EditRecipe::default();
        let working = self.render_working_image(
            asset,
            &decoded,
            RenderKind::Full,
            &sample_roll_profile,
            &sample_recipe,
            false,
            &mut timings,
        )?;
        let sample = sample_average_rgb(working.image.as_ref(), normalized_x, normalized_y, radius)
            .ok_or_else(|| crate::SilverTurnError::Pipeline {
                reason: "white-balance sample is outside the rendered source".into(),
            })?;
        let (delta_temp, delta_tint) =
            wb_delta_from_sample(sample, axis_scale).ok_or_else(|| {
                crate::SilverTurnError::Pipeline {
                    reason: "sample a brighter neutral area for white balance".into(),
                }
            })?;

        Ok(WhiteBalanceSample {
            sample_rgb: sample,
            delta_temp,
            delta_tint,
        })
    }

    pub fn invalidate_source_revision(&mut self, source_revision: u128) {
        self.metadata_cache.remove(&source_revision);
        self.proxy_cache
            .retain(|(revision, _, _), _| *revision != source_revision);
        self.proxy_cache_order
            .retain(|(revision, _, _)| *revision != source_revision);
        self.stage_cache
            .remove_matching(|key| key.source_revision == source_revision);
        self.tile_cache
            .remove_matching(|key| key.source_revision == source_revision);
        self.statistics_cache
            .retain(|key, _| key.source_revision != source_revision);
        self.neutral_report_cache
            .retain(|key, _| key.source_revision != source_revision);
    }

    pub fn invalidate_for_change(&mut self, source_revision: u128, change: RenderChange) {
        if change == RenderChange::SourceRevision {
            self.invalidate_source_revision(source_revision);
            return;
        }

        let invalidated = invalidated_stages(change);
        self.stage_cache.remove_matching(|key| {
            key.source_revision == source_revision && invalidated.contains(&key.stage)
        });
        self.tile_cache.remove_matching(|key| {
            key.source_revision == source_revision && invalidated.contains(&key.stage)
        });
        self.statistics_cache.retain(|key, _| {
            !(key.source_revision == source_revision && invalidated.contains(&key.stage))
        });
        self.neutral_report_cache.retain(|key, _| {
            !(key.source_revision == source_revision && invalidated.contains(&key.stage))
        });

        if change == RenderChange::ProxySettings {
            self.proxy_cache
                .retain(|(revision, _, _), _| *revision != source_revision);
            self.proxy_cache_order
                .retain(|(revision, _, _)| *revision != source_revision);
        }
    }

    pub fn invalidate_roll_profile(&mut self, source_revision: u128, _roll_profile: &RollProfile) {
        self.invalidate_for_change(source_revision, RenderChange::RollProfile);
    }

    pub fn invalidate_recipe(&mut self, source_revision: u128, recipe: &EditRecipe) {
        let change = if recipe.geometry_hash() != EditRecipe::default().geometry_hash()
            && recipe.tone_hash() == EditRecipe::default().tone_hash()
        {
            RenderChange::Geometry
        } else {
            RenderChange::Tone
        };
        self.invalidate_for_change(source_revision, change);
    }

    pub fn tile_cache(&self) -> &TileCache {
        &self.tile_cache
    }

    pub fn stage_cache_len(&self) -> usize {
        self.stage_cache.len()
    }

    pub fn statistics_cache_len(&self) -> usize {
        self.statistics_cache.len()
    }

    pub fn proxy_cache_len(&self) -> usize {
        self.proxy_cache.len()
    }

    pub fn set_proxy_cache_limit(&mut self, max_entries: usize) {
        self.proxy_cache_limit = max_entries.max(1);
        self.trim_proxy_cache();
    }

    fn proxy_working_image(
        &mut self,
        asset: &SourceAsset,
        preview_spec: PreviewSpec,
    ) -> crate::Result<Arc<ImageBuffer>> {
        let decoder_mode = asset
            .raw_meta
            .as_ref()
            .map(|meta| meta.decoder_mode.clone())
            .unwrap_or_else(|| "raster".to_string());
        let key = (asset.revision_key, preview_spec.stable_hash(), decoder_mode);
        if let Some(proxy) = self.proxy_cache.get(&key).cloned() {
            self.touch_proxy_cache(&key);
            return Ok(proxy);
        }

        let proxy = Arc::new(self.provider.decode_proxy_with_gpu(
            asset,
            &preview_spec,
            self.gpu_config.as_ref(),
        )?);
        self.proxy_cache.insert(key.clone(), proxy.clone());
        self.touch_proxy_cache(&key);
        self.trim_proxy_cache();
        Ok(proxy)
    }

    fn source_proxy_image(
        &mut self,
        asset: &SourceAsset,
        preview_spec: PreviewSpec,
    ) -> crate::Result<Arc<ImageBuffer>> {
        let decoder_mode = asset
            .raw_meta
            .as_ref()
            .map(|meta| meta.decoder_mode.clone())
            .unwrap_or_else(|| "raster".to_string());
        let key = (asset.revision_key, preview_spec.stable_hash(), decoder_mode);
        if let Some(proxy) = self.proxy_cache.get(&key).cloned() {
            self.touch_proxy_cache(&key);
            return Ok(proxy);
        }

        let proxy = Arc::new(self.provider.decode_proxy_with_gpu(
            asset,
            &preview_spec,
            self.gpu_config.as_ref(),
        )?);
        self.proxy_cache.insert(key.clone(), proxy.clone());
        self.touch_proxy_cache(&key);
        self.trim_proxy_cache();
        Ok(proxy)
    }

    fn render_working_image(
        &mut self,
        asset: &SourceAsset,
        input: &ImageBuffer,
        render_kind: RenderKind,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        use_cache: bool,
        timings: &mut ConversionStageTimings,
    ) -> crate::Result<RenderWorkingImage> {
        let stage_start = Instant::now();
        let capture_wb = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::CaptureWhiteBalanced,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = input.clone();
                apply_capture_white_balance_stage(&mut image, asset, roll_profile);
                Ok(image)
            },
        )?;
        timings.prep_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let camera_transformed = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::CameraTransformed,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = capture_wb.as_ref().clone();
                apply_camera_transform_stage(&mut image, asset);
                Ok(image)
            },
        )?;
        timings.prep_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let working_space = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::WorkingSpace,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = camera_transformed.as_ref().clone();
                apply_working_space_stage(&mut image);
                Ok(image)
            },
        )?;
        timings.prep_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let roll_normalized = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::RollNormalized,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = working_space.as_ref().clone();
                apply_roll_normalization_stage(&mut image, roll_profile)?;
                Ok(image)
            },
        )?;
        timings.prep_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let (inverted, neutral_negative_report) = self.cached_inversion_stage(
            asset,
            render_kind,
            roll_profile,
            recipe,
            roll_normalized.as_ref(),
            use_cache,
        )?;
        timings.inversion_cap_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let tone_mapped = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::ToneMapped,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = inverted.as_ref().clone();
                if !uses_neutral_density_inversion(roll_profile)
                    && !uses_region_color_negative(roll_profile)
                    && !uses_passthrough(roll_profile)
                {
                    auto_expose(&mut image, &ExposureConfig::default());
                }
                Ok(image)
            },
        )?;
        timings.auto_expose_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let edited = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::Edited,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = tone_mapped.as_ref().clone();
                apply_edit_recipe_stage(&mut image, recipe, &PipelineTuningConfig::default());
                Ok(image)
            },
        )?;
        timings.white_balance_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let geometry = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::Geometry,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let image = apply_geometry_stage(edited.as_ref(), recipe);
                Ok(image)
            },
        )?;
        timings.other_ms += stage_start.elapsed();

        let stage_start = Instant::now();
        let retouched = self.cached_stage_image(
            stage_cache_key(
                asset,
                render_kind,
                RenderStage::Retouched,
                roll_profile,
                recipe,
                None,
                0,
                None,
            ),
            use_cache,
            || {
                let mut image = geometry.as_ref().clone();
                apply_retouch_operations_stage(&mut image, recipe);
                Ok(image)
            },
        )?;
        timings.other_ms += stage_start.elapsed();

        Ok(RenderWorkingImage {
            image: retouched,
            neutral_negative_report,
        })
    }

    fn cached_stage_image<F>(
        &mut self,
        key: CacheKey,
        use_cache: bool,
        build: F,
    ) -> crate::Result<Arc<ImageBuffer>>
    where
        F: FnOnce() -> crate::Result<ImageBuffer>,
    {
        if use_cache {
            if let Some(image) = self.stage_cache.get(&key) {
                return Ok(image);
            }
        }

        let image = Arc::new(build()?);
        if use_cache {
            self.stage_cache.insert(key, image.clone());
        }
        Ok(image)
    }

    fn cached_inversion_stage(
        &mut self,
        asset: &SourceAsset,
        render_kind: RenderKind,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        input: &ImageBuffer,
        use_cache: bool,
    ) -> crate::Result<(Arc<ImageBuffer>, Option<NeutralNegativeReport>)> {
        let key = stage_cache_key(
            asset,
            render_kind,
            RenderStage::Inverted,
            roll_profile,
            recipe,
            None,
            0,
            None,
        );

        if use_cache {
            if let Some(image) = self.stage_cache.get(&key) {
                return Ok((image, self.neutral_report_cache.get(&key).cloned()));
            }
        }

        let mut image = input.clone();
        let neutral_report =
            apply_inversion_stage_with_gpu(&mut image, roll_profile, self.gpu_config.as_ref())?;
        let image = Arc::new(image);
        if use_cache {
            self.stage_cache.insert(key, image.clone());
            if let Some(report) = neutral_report.as_ref() {
                self.neutral_report_cache.insert(key, report.clone());
            }
        }

        Ok((image, neutral_report))
    }

    fn cached_statistics(
        &mut self,
        asset: &SourceAsset,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        working: &ImageBuffer,
        neutral_negative_report: Option<NeutralNegativeReport>,
        render_kind: RenderKind,
        use_cache: bool,
        timings: &mut ConversionStageTimings,
    ) -> RenderStatistics {
        let key = stage_cache_key(
            asset,
            render_kind,
            RenderStage::Statistics,
            roll_profile,
            recipe,
            None,
            0,
            None,
        );
        if use_cache {
            if let Some(statistics) = self.statistics_cache.get(&key).cloned() {
                return statistics;
            }
        }

        let stage_start = Instant::now();
        let statistics = RenderStatistics {
            metrics: Some(compute_metrics(working)),
            histogram: compute_luminance_histogram(working, DEFAULT_HISTOGRAM_BINS),
            neutral_negative_report,
        };
        timings.metrics_ms += stage_start.elapsed();
        if use_cache {
            self.statistics_cache.insert(key, statistics.clone());
        }
        statistics
    }

    fn compose_preview_tiles_cancellable(
        &mut self,
        asset: &SourceAsset,
        working: &Arc<ImageBuffer>,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
        tile_request: &PreviewTileRequest,
        mut cancel_check: Option<&mut RenderCancelCheck<'_>>,
    ) -> crate::Result<(ImageBuffer, TileRenderSummary)> {
        check_render_cancel(cancel_check.as_deref_mut())?;
        let mip_image = self.display_mip_image(
            asset,
            working,
            roll_profile,
            recipe,
            preview_spec,
            tile_request.mip_level,
        );
        check_render_cancel(cancel_check.as_deref_mut())?;
        if preview_spec.tile_size == 0 {
            return Ok((
                mip_image.as_ref().clone(),
                TileRenderSummary {
                    mip_level: tile_request.mip_level,
                    visible_tiles: 1,
                    neighbor_tiles: 0,
                    prefetched_tiles: 0,
                    rendered_tiles: 1,
                    reused_tiles: 0,
                },
            ));
        }

        let tiles_x = mip_image.width().div_ceil(preview_spec.tile_size);
        let tiles_y = mip_image.height().div_ceil(preview_spec.tile_size);
        if tile_request.visible_tiles.is_empty() {
            return Ok((
                mip_image.as_ref().clone(),
                TileRenderSummary {
                    mip_level: tile_request.mip_level,
                    visible_tiles: (tiles_x as usize).saturating_mul(tiles_y as usize),
                    neighbor_tiles: 0,
                    prefetched_tiles: 0,
                    rendered_tiles: 0,
                    reused_tiles: 0,
                },
            ));
        }

        let scheduled = schedule_tiles(tiles_x, tiles_y, tile_request);
        let mut output = ImageBuffer::new(mip_image.width(), mip_image.height());
        output.color_space = mip_image.color_space;
        output.metadata = mip_image.metadata.clone();

        let mut summary = TileRenderSummary {
            mip_level: tile_request.mip_level,
            ..TileRenderSummary::default()
        };

        for scheduled_tile in scheduled {
            check_render_cancel(cancel_check.as_deref_mut())?;
            match scheduled_tile.priority {
                TilePriority::Visible => summary.visible_tiles += 1,
                TilePriority::Neighbor => summary.neighbor_tiles += 1,
                TilePriority::Prefetch => summary.prefetched_tiles += 1,
            }

            let tile_key = stage_cache_key(
                asset,
                RenderKind::Proxy,
                RenderStage::DisplayTile,
                roll_profile,
                recipe,
                Some(preview_spec),
                scheduled_tile.mip_level,
                Some(scheduled_tile.tile_xy),
            );
            let tile = if let Some(tile) = self.tile_cache.get(&tile_key) {
                summary.reused_tiles += 1;
                tile
            } else {
                let tile = Arc::new(mip_image.tile(
                    scheduled_tile.tile_xy.0 * preview_spec.tile_size,
                    scheduled_tile.tile_xy.1 * preview_spec.tile_size,
                    preview_spec.tile_size,
                    preview_spec.tile_size,
                ));
                self.tile_cache.insert(tile_key, tile.clone());
                summary.rendered_tiles += 1;
                tile
            };
            blit_tile(
                &mut output,
                tile.as_ref(),
                scheduled_tile.tile_xy.0 * preview_spec.tile_size,
                scheduled_tile.tile_xy.1 * preview_spec.tile_size,
            );
        }

        Ok((output, summary))
    }

    fn display_mip_image(
        &mut self,
        asset: &SourceAsset,
        working: &Arc<ImageBuffer>,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        preview_spec: PreviewSpec,
        mip_level: u8,
    ) -> Arc<ImageBuffer> {
        let key = stage_cache_key(
            asset,
            RenderKind::Proxy,
            RenderStage::DisplayMip,
            roll_profile,
            recipe,
            Some(preview_spec),
            mip_level,
            None,
        );
        if let Some(image) = self.stage_cache.get(&key) {
            return image;
        }

        let image = if mip_level == 0 {
            let display = if preview_spec.display_gamma {
                self.display_ready_clone_with_gpu(working.as_ref())
            } else {
                working.as_ref().clone()
            };
            display.downsample_to_max(preview_spec.max_preview_dim)
        } else {
            let parent = self.display_mip_image(
                asset,
                working,
                roll_profile,
                recipe,
                preview_spec,
                mip_level - 1,
            );
            downsample_half(parent.as_ref())
        };
        let image = Arc::new(image);
        self.stage_cache.insert(key, image.clone());
        image
    }

    fn touch_proxy_cache(&mut self, key: &(u128, u64, String)) {
        self.proxy_cache_order.retain(|candidate| candidate != key);
        self.proxy_cache_order.push_back(key.clone());
    }

    fn trim_proxy_cache(&mut self) {
        while self.proxy_cache.len() > self.proxy_cache_limit {
            let Some(oldest) = self.proxy_cache_order.pop_front() else {
                break;
            };
            self.proxy_cache.remove(&oldest);
        }
    }

    fn display_ready_clone_with_gpu(&self, image: &ImageBuffer) -> ImageBuffer {
        if image.color_space == ColorSpace::Srgb {
            return image.clone();
        }

        let Some(config) = self.gpu_config.as_ref() else {
            return display_ready_clone(image);
        };

        match run_gpu_display_srgb(config, image) {
            Ok(output) => output.final_srgb,
            Err(error) => {
                log_gpu_fallback(
                    "RenderEngine::display_ready_clone_with_gpu",
                    config.display_backend,
                    config.selected_d3d12_identity.as_ref(),
                    None,
                    &error,
                );
                if gpu_require_enabled() {
                    panic!("SILVERTURN_GPU_REQUIRE=1: D3D12 display transform failed: {error}");
                }
                display_ready_clone(image)
            }
        }
    }

    fn apply_output_transform_with_gpu(
        &self,
        image: &ImageBuffer,
        export_spec: ExportSpec,
    ) -> (ImageBuffer, Option<ExportColorProfile>) {
        match export_spec.output_transform {
            ExportOutputTransform::DisplaySrgb => (
                self.display_ready_clone_with_gpu(image),
                Some(ExportColorProfile {
                    label: "sRGB IEC61966-2.1".to_string(),
                    embedded_in_output: false,
                }),
            ),
            ExportOutputTransform::LinearRec2020 => {
                let mut out = image.clone();
                if out.color_space == ColorSpace::LinearRgb {
                    out.color_space = ColorSpace::LinearRec2020;
                }
                (
                    out,
                    Some(ExportColorProfile {
                        label: "Linear Rec.2020".to_string(),
                        embedded_in_output: false,
                    }),
                )
            }
        }
    }
}

fn resize_export_image(image: ImageBuffer, resolution: ExportResolution) -> ImageBuffer {
    let (target_width, target_height) =
        resolution.target_dimensions(image.width(), image.height(), image.width(), image.height());
    if target_width == image.width() && target_height == image.height() {
        image
    } else if matches!(resolution, ExportResolution::Medium)
        && image.width() >= 2
        && image.height() >= 2
        && target_width == image.width() / 2
        && target_height == image.height() / 2
    {
        image.downsample(2)
    } else {
        image.resize_to(target_width, target_height)
    }
}

fn resize_export_working_image_before_output_transform(
    image: &ImageBuffer,
    resolution: ExportResolution,
) -> Option<ImageBuffer> {
    let (target_width, target_height) =
        resolution.target_dimensions(image.width(), image.height(), image.width(), image.height());
    if target_width == image.width() && target_height == image.height() {
        None
    } else {
        Some(resize_export_image(image.clone(), resolution))
    }
}

fn stage_cache_key(
    asset: &SourceAsset,
    render_kind: RenderKind,
    stage: RenderStage,
    roll_profile: &RollProfile,
    recipe: &EditRecipe,
    preview_spec: Option<PreviewSpec>,
    mip_level: u8,
    tile_xy: Option<(u32, u32)>,
) -> CacheKey {
    let preview_hash = preview_spec
        .map(|spec| spec.stable_hash())
        .unwrap_or_default();
    let (roll_hash, recipe_hash) =
        stage_dependency_hashes(stage, roll_profile, recipe, preview_hash);
    CacheKey::from_hashes(
        asset.revision_key,
        render_kind,
        stage,
        roll_hash,
        recipe_hash,
        mip_level,
        tile_xy,
    )
}

fn stage_dependency_hashes(
    stage: RenderStage,
    roll_profile: &RollProfile,
    recipe: &EditRecipe,
    preview_hash: u64,
) -> (u64, u64) {
    match stage {
        RenderStage::Metadata | RenderStage::Decode | RenderStage::Proxy => (0, 0),
        RenderStage::CaptureWhiteBalanced => (roll_profile.capture_white_balance_hash(), 0),
        RenderStage::CameraTransformed
        | RenderStage::WorkingSpace
        | RenderStage::RollNormalized
        | RenderStage::Inverted
        | RenderStage::ToneMapped => (roll_profile.stable_hash(), 0),
        RenderStage::Edited => (roll_profile.stable_hash(), recipe.tone_hash()),
        RenderStage::Geometry => (roll_profile.stable_hash(), recipe.stable_hash()),
        RenderStage::Retouched | RenderStage::Statistics | RenderStage::ExportOutput => {
            (roll_profile.stable_hash(), recipe.stable_hash())
        }
        RenderStage::DisplayMip | RenderStage::DisplayTile => (
            mix_hash(&[roll_profile.stable_hash(), preview_hash]),
            mix_hash(&[recipe.stable_hash(), preview_hash]),
        ),
    }
}

fn mix_hash(values: &[u64]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for value in values {
        value.hash(&mut hasher);
    }
    hasher.finish()
}

fn apply_capture_white_balance_stage(
    image: &mut ImageBuffer,
    asset: &SourceAsset,
    roll_profile: &RollProfile,
) {
    if uses_libraw_processed_rgb(asset, image) {
        return;
    }

    let capture_wb = roll_profile
        .capture_wb_override
        .or_else(|| asset.raw_meta.as_ref().map(|raw_meta| raw_meta.capture_wb));
    let Some([red, green, blue]) = capture_wb else {
        return;
    };

    let green = if green.abs() < 1.0e-6 { 1.0 } else { green };
    apply_white_balance(
        image,
        &WhiteBalanceConfig {
            red_mult: red / green,
            blue_mult: blue / green,
        },
    );
}

fn apply_camera_transform_stage(image: &mut ImageBuffer, asset: &SourceAsset) {
    if uses_libraw_processed_rgb(asset, image) {
        for chunk in image.data_mut().chunks_exact_mut(3) {
            let rec2020 =
                mul_matrix3x3_vector(LINEAR_SRGB_TO_REC2020, [chunk[0], chunk[1], chunk[2]]);
            chunk[0] = rec2020[0];
            chunk[1] = rec2020[1];
            chunk[2] = rec2020[2];
        }
        image.color_space = ColorSpace::LinearRec2020;
        return;
    }

    let Some(matrix) = asset
        .raw_meta
        .as_ref()
        .and_then(|raw_meta| raw_meta.camera_to_rgb)
    else {
        image.color_space = ColorSpace::LinearRec2020;
        return;
    };

    for chunk in image.data_mut().chunks_exact_mut(3) {
        let camera_rgb = [chunk[0], chunk[1], chunk[2]];
        let linear_srgb = mul_matrix3x3_vector(matrix, camera_rgb);
        let rec2020 = mul_matrix3x3_vector(LINEAR_SRGB_TO_REC2020, linear_srgb);
        chunk[0] = rec2020[0];
        chunk[1] = rec2020[1];
        chunk[2] = rec2020[2];
    }
    image.color_space = ColorSpace::LinearRec2020;
}

fn apply_working_space_stage(image: &mut ImageBuffer) {
    if image.color_space == ColorSpace::LinearRgb {
        image.color_space = ColorSpace::LinearRec2020;
    }
}

fn apply_roll_normalization_stage(
    image: &mut ImageBuffer,
    roll_profile: &RollProfile,
) -> crate::Result<()> {
    if uses_passthrough(roll_profile) {
        return Ok(());
    }

    if uses_neutral_density_inversion(roll_profile) || uses_region_color_negative(roll_profile) {
        return Ok(());
    }

    let mut config = FilmBaseConfig {
        method: BaseRemovalMethod::Normalize,
        ..FilmBaseConfig::default()
    };
    if let Some([red, green, blue]) = roll_profile.film_base_rgb {
        let film_base = FilmBase {
            r: red,
            g: green,
            b: blue,
        };
        config.source = FilmBaseSource::Manual(film_base);
        config.manual_base = Some(film_base);
    }

    let film_base = estimate_film_base(image, &config)?;
    remove_film_base(image, &film_base, config.method);
    Ok(())
}

#[cfg(test)]
fn apply_inversion_stage(
    image: &mut ImageBuffer,
    roll_profile: &RollProfile,
) -> crate::Result<Option<NeutralNegativeReport>> {
    apply_inversion_stage_with_gpu(image, roll_profile, None)
}

fn apply_inversion_stage_with_gpu(
    image: &mut ImageBuffer,
    roll_profile: &RollProfile,
    gpu_config: Option<&GpuSelectionConfig>,
) -> crate::Result<Option<NeutralNegativeReport>> {
    if uses_passthrough(roll_profile) {
        return Ok(None);
    }

    if uses_neutral_density_inversion(roll_profile) {
        let result = convert_neutral_negative_with_gpu(
            image,
            &neutral_density_config(roll_profile),
            gpu_config,
        )?;
        *image = result.image;
        return Ok(Some(result.report));
    }

    if uses_region_color_negative(roll_profile) {
        let result = if gpu_config.is_some() {
            invert_color_negative_density_with_gpu(
                image,
                &region_negative_config(roll_profile)?,
                gpu_config,
            )?
        } else {
            invert_color_negative_density(image, &region_negative_config(roll_profile)?)?
        };
        let mut output = result.p_gamut_mapped;
        apply_non_image_margin_policy(&mut output, roll_profile);
        *image = output;
        return Ok(Some(result.diagnostics));
    }

    let tuning = PipelineTuningConfig::default();
    for value in image.data_mut().iter_mut() {
        if *value < tuning.pre_inversion_floor {
            *value = 1.0;
        }
    }
    invert_negative(image, &InversionConfig::default());
    for value in image.data_mut().iter_mut() {
        *value = value.min(tuning.post_inversion_cap);
    }
    Ok(None)
}

fn uses_neutral_density_inversion(roll_profile: &RollProfile) -> bool {
    roll_profile
        .stock_model
        .as_deref()
        .map(|model| model.eq_ignore_ascii_case(NEUTRAL_DENSITY_STOCK_MODEL))
        .unwrap_or(false)
}

fn uses_passthrough(roll_profile: &RollProfile) -> bool {
    roll_profile
        .stock_model
        .as_deref()
        .map(|model| model.eq_ignore_ascii_case(PASSTHROUGH_STOCK_MODEL))
        .unwrap_or(false)
}

fn uses_region_color_negative(roll_profile: &RollProfile) -> bool {
    roll_profile
        .stock_model
        .as_deref()
        .map(|model| model.eq_ignore_ascii_case(REGION_COLOR_NEGATIVE_STOCK_MODEL))
        .unwrap_or(false)
}

fn neutral_density_config(roll_profile: &RollProfile) -> NeutralNegativeConfig {
    NeutralNegativeConfig {
        base_rgb: roll_profile.film_base_rgb,
        ..NeutralNegativeConfig::default()
    }
}

fn region_negative_config(roll_profile: &RollProfile) -> crate::Result<RegionNegativeConfig> {
    let image_region =
        roll_profile
            .image_region
            .ok_or_else(|| crate::SilverTurnError::Pipeline {
                reason: "region-based inversion requires an image region".into(),
            })?;
    if let Some(base_rgb) = roll_profile.film_base_rgb {
        let mut config = RegionNegativeConfig::new(image_region, base_rgb);
        config.density = roll_profile.region_density;
        return Ok(config);
    }
    if let Some(unexposed_region) = roll_profile.unexposed_region {
        let mut config =
            RegionNegativeConfig::from_unexposed_region(image_region, unexposed_region);
        config.density = roll_profile.region_density;
        return Ok(config);
    }
    Err(crate::SilverTurnError::Pipeline {
        reason: "region-based inversion requires an unexposed film-base region or a film-base RGB sample".into(),
    })
}

fn apply_non_image_margin_policy(image: &mut ImageBuffer, roll_profile: &RollProfile) {
    let Some(image_region) = roll_profile.image_region else {
        return;
    };
    match roll_profile.non_image_margin_policy {
        NonImageMarginPolicy::SourceMargin => {
            stabilize_outer_rebate_highlights(image, image_region)
        }
        NonImageMarginPolicy::CropOut => {
            // CropOut is applied by the explicit geometry crop/export path. Keeping
            // dimensions stable here avoids preview texture jumps while still
            // excluding margins from statistics through `image_region`.
        }
        NonImageMarginPolicy::NeutralWhite => fill_margin_neutral_white(image, image_region),
    }
}

fn stabilize_outer_rebate_highlights(image: &mut ImageBuffer, image_region: [f32; 4]) {
    if image.width() == 0 || image.height() == 0 {
        return;
    }

    let width = image.width();
    let height = image.height();
    let x0 = (image_region[0].clamp(0.0, 1.0) * width as f32)
        .floor()
        .clamp(0.0, width as f32) as u32;
    let y0 = (image_region[1].clamp(0.0, 1.0) * height as f32)
        .floor()
        .clamp(0.0, height as f32) as u32;
    let x1 = ((image_region[0] + image_region[2]).clamp(0.0, 1.0) * width as f32)
        .ceil()
        .clamp(0.0, width as f32) as u32;
    let y1 = ((image_region[1] + image_region[3]).clamp(0.0, 1.0) * height as f32)
        .ceil()
        .clamp(0.0, height as f32) as u32;
    let edge = ((width.min(height) as f32 * OUTER_REBATE_EDGE_FRACTION).ceil() as u32).max(2);
    let edge_x = edge.min(width);
    let edge_y = edge.min(height);

    for y in 0..edge_y {
        for x in 0..width {
            stabilize_outer_rebate_pixel(image, x, y, x0, y0, x1, y1);
        }
    }

    for y in height.saturating_sub(edge_y)..height {
        for x in 0..width {
            stabilize_outer_rebate_pixel(image, x, y, x0, y0, x1, y1);
        }
    }

    let middle_y_end = height.saturating_sub(edge_y);
    for y in edge_y..middle_y_end {
        for x in 0..edge_x {
            stabilize_outer_rebate_pixel(image, x, y, x0, y0, x1, y1);
        }
        let right_start = width.saturating_sub(edge_x);
        if right_start > edge_x {
            for x in right_start..width {
                stabilize_outer_rebate_pixel(image, x, y, x0, y0, x1, y1);
            }
        }
    }
}

fn stabilize_outer_rebate_pixel(
    image: &mut ImageBuffer,
    x: u32,
    y: u32,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) {
    if x >= x0 && x < x1 && y >= y0 && y < y1 {
        return;
    }
    let pixel = image.pixel_mut(x, y);
    let max_channel = pixel[0].max(pixel[1]).max(pixel[2]);
    let pink_edge_cast =
        pixel[0] > pixel[1] + 0.12 && pixel[2] > pixel[1] + 0.12 && max_channel >= 0.65;
    let near_white_highlight = max_channel >= 0.94;
    if !pink_edge_cast && !near_white_highlight {
        return;
    }
    let neutral = max_channel.clamp(0.86, 1.0);
    pixel[0] = neutral;
    pixel[1] = neutral;
    pixel[2] = neutral;
}

fn fill_margin_neutral_white(image: &mut ImageBuffer, image_region: [f32; 4]) {
    if image.width() == 0 || image.height() == 0 {
        return;
    }
    let width = image.width();
    let height = image.height();
    let x0 = (image_region[0].clamp(0.0, 1.0) * width as f32)
        .floor()
        .clamp(0.0, width as f32) as u32;
    let y0 = (image_region[1].clamp(0.0, 1.0) * height as f32)
        .floor()
        .clamp(0.0, height as f32) as u32;
    let x1 = ((image_region[0] + image_region[2]).clamp(0.0, 1.0) * width as f32)
        .ceil()
        .clamp(0.0, width as f32) as u32;
    let y1 = ((image_region[1] + image_region[3]).clamp(0.0, 1.0) * height as f32)
        .ceil()
        .clamp(0.0, height as f32) as u32;
    for y in 0..height {
        for x in 0..width {
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                continue;
            }
            let pixel = image.pixel_mut(x, y);
            pixel[0] = 1.0;
            pixel[1] = 1.0;
            pixel[2] = 1.0;
        }
    }
}

fn apply_edit_recipe_stage(
    image: &mut ImageBuffer,
    recipe: &EditRecipe,
    tuning: &PipelineTuningConfig,
) {
    if recipe.exposure_ev != 0.0 {
        let multiplier = 2.0_f32.powf(recipe.exposure_ev);
        for value in image.data_mut().iter_mut() {
            *value *= multiplier;
        }
    }

    if recipe.temp != 0.0 || recipe.tint != 0.0 {
        let temp_mult = 2.0_f32.powf(recipe.temp * tuning.wb_adjust_axis_scale);
        let tint_rb_mult = 2.0_f32.powf(recipe.tint * tuning.wb_adjust_axis_scale * 0.5);
        let tint_g_mult = 2.0_f32.powf(-recipe.tint * tuning.wb_adjust_axis_scale);
        for chunk in image.data_mut().chunks_exact_mut(3) {
            chunk[0] *= temp_mult * tint_rb_mult;
            chunk[1] *= tint_g_mult;
            chunk[2] *= (1.0 / temp_mult) * tint_rb_mult;
        }
    }

    if recipe.contrast != 0.0 {
        let scale = (1.0 + recipe.contrast).max(0.0);
        for value in image.data_mut().iter_mut() {
            *value = (*value - tuning.contrast_pivot) * scale + tuning.contrast_pivot;
        }
    }

    apply_color_mix_matrix_stage(image, recipe.color_mix_matrix);
}

fn apply_color_mix_matrix_stage(image: &mut ImageBuffer, matrix: [[f32; 3]; 3]) {
    let matrix = normalized_color_mix_matrix(matrix);
    if matrix == crate::render::identity_color_mix_matrix() {
        return;
    }
    for chunk in image.data_mut().chunks_exact_mut(3) {
        let r = chunk[0];
        let g = chunk[1];
        let b = chunk[2];
        chunk[0] = (r * matrix[0][0] + g * matrix[1][0] + b * matrix[2][0]).max(0.0);
        chunk[1] = (r * matrix[0][1] + g * matrix[1][1] + b * matrix[2][1]).max(0.0);
        chunk[2] = (r * matrix[0][2] + g * matrix[1][2] + b * matrix[2][2]).max(0.0);
    }
}

fn normalized_color_mix_matrix(matrix: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut normalized = matrix;
    for (row_index, row) in normalized.iter_mut().enumerate() {
        for (col_index, value) in row.iter_mut().enumerate() {
            *value = if row_index == col_index {
                1.0
            } else if value.is_finite() {
                value.clamp(-1.0, 0.0)
            } else {
                0.0
            };
        }
    }
    normalized
}

fn apply_geometry_stage(image: &ImageBuffer, recipe: &EditRecipe) -> ImageBuffer {
    let mut out = image.clone();
    if recipe.flip_horizontal {
        flip_horizontal_in_place(&mut out);
    }

    let turns = recipe.rotation_quarter_turns.rem_euclid(4) as u32;
    if turns != 0 {
        out = rotate_quarter_turns(&out, turns);
    }

    if let Some(crop_rect) = recipe.crop_rect {
        out = crop_normalized(&out, crop_rect);
    }

    out
}

fn apply_retouch_operations_stage(image: &mut ImageBuffer, recipe: &EditRecipe) {
    for operation in &recipe.clone_operations {
        if !operation.enabled {
            continue;
        }
        apply_clone_operation(image, &operation.clone().normalized());
    }
    for operation in &recipe.heal_operations {
        if !operation.enabled {
            continue;
        }
        apply_heal_operation(image, &operation.clone().normalized());
    }
}

fn apply_clone_operation(image: &mut ImageBuffer, operation: &crate::render::CloneOperation) {
    if operation.opacity <= 0.0 || operation.radius <= 0.0 {
        return;
    }
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return;
    }

    let target_cx = operation.target_x * (width.saturating_sub(1)) as f32;
    let target_cy = operation.target_y * (height.saturating_sub(1)) as f32;
    let source_cx = operation.source_x * (width.saturating_sub(1)) as f32;
    let source_cy = operation.source_y * (height.saturating_sub(1)) as f32;
    let radius_px = (operation.radius * width.min(height) as f32).max(0.5);
    let feather = operation.feather.clamp(0.0, 1.0);
    let hard_radius = radius_px * (1.0 - feather);

    let min_x = (target_cx - radius_px).floor().max(0.0) as u32;
    let max_x = (target_cx + radius_px)
        .ceil()
        .min(width.saturating_sub(1) as f32) as u32;
    let min_y = (target_cy - radius_px).floor().max(0.0) as u32;
    let max_y = (target_cy + radius_px)
        .ceil()
        .min(height.saturating_sub(1) as f32) as u32;

    let source = image.clone();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - target_cx;
            let dy = y as f32 - target_cy;
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > radius_px {
                continue;
            }

            let feather_alpha = if feather <= 0.0 || distance <= hard_radius {
                1.0
            } else {
                let feather_span = (radius_px - hard_radius).max(1.0e-6);
                1.0 - ((distance - hard_radius) / feather_span).clamp(0.0, 1.0)
            };
            let alpha = (operation.opacity * feather_alpha).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }

            let sx = (source_cx + dx)
                .round()
                .clamp(0.0, width.saturating_sub(1) as f32) as u32;
            let sy = (source_cy + dy)
                .round()
                .clamp(0.0, height.saturating_sub(1) as f32) as u32;
            let sample = source.pixel(sx, sy);
            let sample_rgb = [sample[0], sample[1], sample[2]];
            let target = image.pixel_mut(x, y);
            target[0] = target[0] * (1.0 - alpha) + sample_rgb[0] * alpha;
            target[1] = target[1] * (1.0 - alpha) + sample_rgb[1] * alpha;
            target[2] = target[2] * (1.0 - alpha) + sample_rgb[2] * alpha;
        }
    }
}

fn apply_heal_operation(image: &mut ImageBuffer, operation: &crate::render::HealOperation) {
    if operation.opacity <= 0.0 || operation.radius <= 0.0 {
        return;
    }
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return;
    }

    let target_cx = operation.target_x * (width.saturating_sub(1)) as f32;
    let target_cy = operation.target_y * (height.saturating_sub(1)) as f32;
    let source_cx = operation.source_x * (width.saturating_sub(1)) as f32;
    let source_cy = operation.source_y * (height.saturating_sub(1)) as f32;
    let radius_px = (operation.radius * width.min(height) as f32).max(0.5);
    let feather = operation.feather.clamp(0.0, 1.0);
    let hard_radius = radius_px * (1.0 - feather);
    let blur_radius = (radius_px * 0.25).round().clamp(1.0, 12.0) as u32;

    let min_x = (target_cx - radius_px).floor().max(0.0) as u32;
    let max_x = (target_cx + radius_px)
        .ceil()
        .min(width.saturating_sub(1) as f32) as u32;
    let min_y = (target_cy - radius_px).floor().max(0.0) as u32;
    let max_y = (target_cy + radius_px)
        .ceil()
        .min(height.saturating_sub(1) as f32) as u32;

    let source = image.clone();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - target_cx;
            let dy = y as f32 - target_cy;
            let distance = (dx * dx + dy * dy).sqrt();
            if distance > radius_px {
                continue;
            }

            let feather_alpha = if feather <= 0.0 || distance <= hard_radius {
                1.0
            } else {
                let feather_span = (radius_px - hard_radius).max(1.0e-6);
                1.0 - ((distance - hard_radius) / feather_span).clamp(0.0, 1.0)
            };
            let alpha = (operation.opacity * feather_alpha).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }

            let sx = (source_cx + dx)
                .round()
                .clamp(0.0, width.saturating_sub(1) as f32) as u32;
            let sy = (source_cy + dy)
                .round()
                .clamp(0.0, height.saturating_sub(1) as f32) as u32;
            let source_sample = source.pixel(sx, sy);
            let source_base = average_rgb(&source, sx, sy, blur_radius);
            let target_base = average_rgb(&source, x, y, blur_radius);
            let target = image.pixel_mut(x, y);
            for channel in 0..3 {
                let detail = source_sample[channel] - source_base[channel];
                let healed = (target_base[channel] + detail).clamp(0.0, 1.0);
                target[channel] = target[channel] * (1.0 - alpha) + healed * alpha;
            }
        }
    }
}

fn average_rgb(image: &ImageBuffer, center_x: u32, center_y: u32, radius: u32) -> [f32; 3] {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return [0.0; 3];
    }
    let min_x = center_x.saturating_sub(radius);
    let min_y = center_y.saturating_sub(radius);
    let max_x = center_x.saturating_add(radius).min(width.saturating_sub(1));
    let max_y = center_y
        .saturating_add(radius)
        .min(height.saturating_sub(1));
    let mut sum = [0.0; 3];
    let mut count = 0.0f32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let pixel = image.pixel(x, y);
            sum[0] += pixel[0];
            sum[1] += pixel[1];
            sum[2] += pixel[2];
            count += 1.0;
        }
    }
    if count <= 0.0 {
        return [0.0; 3];
    }
    [sum[0] / count, sum[1] / count, sum[2] / count]
}

fn display_ready_clone(image: &ImageBuffer) -> ImageBuffer {
    if image.color_space == ColorSpace::Srgb {
        return image.clone();
    }

    let mut out = image.clone();
    for pixel in out.data_mut().chunks_exact_mut(3) {
        let linear_rgb = match image.color_space {
            ColorSpace::LinearRec2020 => {
                mul_matrix3x3_vector(REC2020_TO_LINEAR_SRGB, [pixel[0], pixel[1], pixel[2]])
            }
            _ => [pixel[0], pixel[1], pixel[2]],
        };
        pixel[0] = linear_to_srgb(linear_rgb[0]).clamp(0.0, 1.0);
        pixel[1] = linear_to_srgb(linear_rgb[1]).clamp(0.0, 1.0);
        pixel[2] = linear_to_srgb(linear_rgb[2]).clamp(0.0, 1.0);
    }
    out.color_space = ColorSpace::Srgb;
    out
}

fn flip_horizontal_in_place(image: &mut ImageBuffer) {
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

fn rotate_quarter_turns(image: &ImageBuffer, turns: u32) -> ImageBuffer {
    match turns % 4 {
        0 => image.clone(),
        1 => rotate_90_clockwise(image),
        2 => rotate_180(image),
        _ => rotate_270_clockwise(image),
    }
}

fn rotate_90_clockwise(image: &ImageBuffer) -> ImageBuffer {
    let mut out = ImageBuffer::new(image.height(), image.width());
    out.color_space = image.color_space;
    out.metadata = image.metadata.clone();

    for y in 0..image.height() {
        for x in 0..image.width() {
            let target_x = image.height() - 1 - y;
            let target_y = x;
            out.pixel_mut(target_x, target_y)
                .copy_from_slice(image.pixel(x, y));
        }
    }

    out
}

fn rotate_180(image: &ImageBuffer) -> ImageBuffer {
    let mut out = ImageBuffer::new(image.width(), image.height());
    out.color_space = image.color_space;
    out.metadata = image.metadata.clone();

    for y in 0..image.height() {
        for x in 0..image.width() {
            let target_x = image.width() - 1 - x;
            let target_y = image.height() - 1 - y;
            out.pixel_mut(target_x, target_y)
                .copy_from_slice(image.pixel(x, y));
        }
    }

    out
}

fn rotate_270_clockwise(image: &ImageBuffer) -> ImageBuffer {
    let mut out = ImageBuffer::new(image.height(), image.width());
    out.color_space = image.color_space;
    out.metadata = image.metadata.clone();

    for y in 0..image.height() {
        for x in 0..image.width() {
            let target_x = y;
            let target_y = image.width() - 1 - x;
            out.pixel_mut(target_x, target_y)
                .copy_from_slice(image.pixel(x, y));
        }
    }

    out
}

fn crop_normalized(image: &ImageBuffer, crop_rect: [f32; 4]) -> ImageBuffer {
    if image.width() == 0 || image.height() == 0 {
        return image.clone();
    }

    let origin_x = (crop_rect[0].clamp(0.0, 1.0) * image.width() as f32).floor() as u32;
    let origin_y = (crop_rect[1].clamp(0.0, 1.0) * image.height() as f32).floor() as u32;
    let end_x =
        ((crop_rect[0] + crop_rect[2]).clamp(0.0, 1.0) * image.width() as f32).ceil() as u32;
    let end_y =
        ((crop_rect[1] + crop_rect[3]).clamp(0.0, 1.0) * image.height() as f32).ceil() as u32;
    let width = end_x.saturating_sub(origin_x).max(1);
    let height = end_y.saturating_sub(origin_y).max(1);
    image.tile(origin_x, origin_y, width, height)
}

fn downsample_half(image: &ImageBuffer) -> ImageBuffer {
    if image.width() <= 1 && image.height() <= 1 {
        return image.clone();
    }

    let new_width = image.width().div_ceil(2).max(1);
    let new_height = image.height().div_ceil(2).max(1);
    let mut out = ImageBuffer::new(new_width, new_height);
    out.color_space = image.color_space;
    out.metadata = image.metadata.clone();

    for y in 0..new_height {
        for x in 0..new_width {
            let source_x = x * 2;
            let source_y = y * 2;
            let max_x = (source_x + 1).min(image.width() - 1);
            let max_y = (source_y + 1).min(image.height() - 1);
            let mut sum = [0.0f32; 3];
            let mut count = 0.0f32;

            for current_y in source_y..=max_y {
                for current_x in source_x..=max_x {
                    let pixel = image.pixel(current_x, current_y);
                    sum[0] += pixel[0];
                    sum[1] += pixel[1];
                    sum[2] += pixel[2];
                    count += 1.0;
                }
            }

            let pixel = out.pixel_mut(x, y);
            pixel[0] = sum[0] / count;
            pixel[1] = sum[1] / count;
            pixel[2] = sum[2] / count;
        }
    }

    out
}

fn blit_tile(output: &mut ImageBuffer, tile: &ImageBuffer, origin_x: u32, origin_y: u32) {
    for row in 0..tile.height() {
        for column in 0..tile.width() {
            if origin_x + column >= output.width() || origin_y + row >= output.height() {
                continue;
            }
            output
                .pixel_mut(origin_x + column, origin_y + row)
                .copy_from_slice(tile.pixel(column, row));
        }
    }
}

fn mul_matrix3x3_vector(matrix: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    [
        matrix[0][0] * vector[0] + matrix[0][1] * vector[1] + matrix[0][2] * vector[2],
        matrix[1][0] * vector[0] + matrix[1][1] * vector[1] + matrix[1][2] * vector[2],
        matrix[2][0] * vector[0] + matrix[2][1] * vector[1] + matrix[2][2] * vector[2],
    ]
}

fn uses_libraw_processed_rgb(asset: &SourceAsset, image: &ImageBuffer) -> bool {
    image
        .metadata
        .decoder_mode
        .as_deref()
        .or_else(|| {
            asset
                .raw_meta
                .as_ref()
                .map(|meta| meta.decoder_mode.as_str())
        })
        .map(|mode| mode.starts_with(LIBRAW_PROCESSED_RGB_DECODER_PREFIX))
        .unwrap_or(false)
}

fn sample_average_rgb(
    image: &ImageBuffer,
    normalized_x: f32,
    normalized_y: f32,
    radius: u32,
) -> Option<[f32; 3]> {
    if image.width() == 0 || image.height() == 0 {
        return None;
    }

    let max_x = image.width() - 1;
    let max_y = image.height() - 1;
    let center_x = (normalized_x.clamp(0.0, 1.0) * max_x as f32).round() as i32;
    let center_y = (normalized_y.clamp(0.0, 1.0) * max_y as f32).round() as i32;
    let radius = radius as i32;

    let mut sum = [0.0f32; 3];
    let mut count = 0u32;
    for y in (center_y - radius).max(0)..=(center_y + radius).min(max_y as i32) {
        for x in (center_x - radius).max(0)..=(center_x + radius).min(max_x as i32) {
            let pixel = image.pixel(x as u32, y as u32);
            sum[0] += pixel[0];
            sum[1] += pixel[1];
            sum[2] += pixel[2];
            count += 1;
        }
    }

    if count == 0 {
        None
    } else {
        let inv = 1.0 / count as f32;
        Some([sum[0] * inv, sum[1] * inv, sum[2] * inv])
    }
}

fn check_render_cancel(cancel_check: Option<&mut RenderCancelCheck<'_>>) -> crate::Result<()> {
    if let Some(check_cancelled) = cancel_check {
        if check_cancelled() {
            return Err(cancelled_render_error());
        }
    }
    Ok(())
}

fn cancelled_render_error() -> crate::SilverTurnError {
    crate::SilverTurnError::Pipeline {
        reason: "request cancelled".into(),
    }
}

fn wb_delta_from_sample(sample: [f32; 3], axis_scale: f32) -> Option<(f32, f32)> {
    if axis_scale <= 0.0 {
        return None;
    }

    let [r, g, b] = sample;
    if !(r.is_finite() && g.is_finite() && b.is_finite()) || r <= 0.0 || g <= 0.0 || b <= 0.0 {
        return None;
    }

    let neutral = (r * g * b).cbrt();
    if !neutral.is_finite() || neutral <= 0.0 {
        return None;
    }

    let warm_cool = (neutral / r).log2();
    let cool_warm = (neutral / b).log2();
    Some((
        (warm_cool - cool_warm) / (2.0 * axis_scale),
        (warm_cool + cool_warm) / axis_scale,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::neutral_negative::invert_color_negative_density;
    use crate::render::{RawMeta, RawSensorKind, SourceFormat};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone)]
    struct MockProvider {
        source: ImageBuffer,
        proxy_decodes: Arc<AtomicUsize>,
    }

    impl RenderSourceProvider for MockProvider {
        fn inspect_source(&self, path: &Path) -> crate::Result<SourceAsset> {
            Ok(SourceAsset {
                path: path.to_path_buf(),
                format: SourceFormat::Raw,
                width: self.source.width(),
                height: self.source.height(),
                revision_key: 42,
                raw_meta: Some(RawMeta {
                    sensor_kind: RawSensorKind::Bayer,
                    decoder_mode: "mock".to_string(),
                    camera_to_rgb: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
                    ..RawMeta::default()
                }),
            })
        }

        fn decode_source(&self, _asset: &SourceAsset) -> crate::Result<ImageBuffer> {
            Ok(self.source.clone())
        }

        fn decode_proxy(
            &self,
            _asset: &SourceAsset,
            preview_spec: &PreviewSpec,
        ) -> crate::Result<ImageBuffer> {
            self.proxy_decodes.fetch_add(1, Ordering::SeqCst);
            Ok(self.source.downsample_to_max(preview_spec.max_proxy_dim))
        }
    }

    fn mean_abs_diff(lhs: &ImageBuffer, rhs: &ImageBuffer) -> f32 {
        assert_eq!(lhs.width(), rhs.width());
        assert_eq!(lhs.height(), rhs.height());
        lhs.data()
            .iter()
            .zip(rhs.data())
            .map(|(left, right)| (left - right).abs())
            .sum::<f32>()
            / lhs.data().len() as f32
    }

    #[test]
    fn display_ready_gpu_disabled_matches_cpu_reference() {
        let engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(2, 1),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let mut image = ImageBuffer::new(2, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.25, 0.5, 0.75]);
        image
            .pixel_mut(1, 0)
            .copy_from_slice(&[-0.1, 1.2, f32::NAN]);
        image.color_space = ColorSpace::LinearRec2020;

        let display = engine.display_ready_clone_with_gpu(&image);
        let reference = display_ready_clone(&image);

        assert_eq!(display.color_space, ColorSpace::Srgb);
        assert_eq!(display.to_u16(), reference.to_u16());
    }

    #[test]
    fn color_mix_matrix_subtracts_cross_channels_in_edit_stage() {
        let mut image = ImageBuffer::new(1, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.8, 0.25, 0.1]);
        let recipe = EditRecipe {
            color_mix_matrix: [[1.0, -0.5, 0.0], [0.0, 1.0, -0.25], [-0.1, 0.0, 1.0]],
            ..EditRecipe::default()
        };

        apply_edit_recipe_stage(&mut image, &recipe, &PipelineTuningConfig::default());

        let pixel = image.pixel(0, 0);
        assert!((pixel[0] - 0.79).abs() < 0.0001);
        assert_eq!(pixel[1], 0.0);
        assert!((pixel[2] - 0.0375).abs() < 0.0001);
    }

    #[test]
    fn color_mix_matrix_normalizes_diag_and_off_diagonal_bounds() {
        let mut image = ImageBuffer::new(1, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.5, 0.25, 0.125]);
        let recipe = EditRecipe {
            color_mix_matrix: [[2.0, 0.4, f32::NAN], [-2.0, 3.0, -0.5], [0.2, -0.25, 4.0]],
            ..EditRecipe::default()
        };

        apply_edit_recipe_stage(&mut image, &recipe, &PipelineTuningConfig::default());

        let pixel = image.pixel(0, 0);
        assert!((pixel[0] - 0.25).abs() < 0.0001);
        assert!((pixel[1] - 0.21875).abs() < 0.0001);
        assert_eq!(pixel[2], 0.0);
    }

    #[test]
    fn preview_uses_proxy_downscale_and_populates_tile_summary() {
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(3200, 1800),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");

        let result = engine
            .render_preview_with_tiles(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec::default(),
                PreviewTileRequest {
                    mip_level: 0,
                    visible_tiles: vec![(0, 0)],
                    neighbor_radius: 1,
                },
            )
            .expect("preview render");

        assert!(result.working_image.width() <= PreviewSpec::default().max_proxy_dim);
        assert!(result.display_image.width() <= PreviewSpec::default().max_preview_dim);
        assert!(!result.statistics.histogram.is_empty());
        assert_eq!(result.tile_summary.visible_tiles, 1);
        assert!(result.tile_summary.rendered_tiles >= 1);
    }

    #[test]
    fn render_preview_with_tiles_cancel_check_stops_between_tiles() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(256, 256),
            proxy_decodes: proxy_decodes.clone(),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let mut checks = 0usize;
        let mut cancel_check = || {
            checks += 1;
            checks >= 7
        };

        let error = engine
            .render_preview_with_tiles_cancellable(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec {
                    max_proxy_dim: 128,
                    max_preview_dim: 128,
                    tile_size: 32,
                    display_gamma: true,
                },
                PreviewTileRequest {
                    mip_level: 0,
                    visible_tiles: vec![(0, 0), (1, 0), (0, 1), (1, 1)],
                    neighbor_radius: 0,
                },
                Some(&mut cancel_check),
            )
            .expect_err("render should stop when the cancel callback trips");

        assert!(error.to_string().contains("request cancelled"));
        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 1);
        assert!(checks >= 7);
    }

    #[test]
    fn full_frame_preview_returns_display_mip_without_tile_recomposition() {
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(640, 360),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");

        let result = engine
            .render_preview_with_tiles(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec {
                    max_proxy_dim: 640,
                    max_preview_dim: 640,
                    tile_size: 128,
                    display_gamma: true,
                },
                PreviewTileRequest::full_frame(),
            )
            .expect("preview render");

        assert_eq!(result.display_image.width(), 640);
        assert_eq!(result.display_image.height(), 360);
        assert_eq!(result.tile_summary.visible_tiles, 15);
        assert_eq!(result.tile_summary.rendered_tiles, 0);
        assert_eq!(result.tile_summary.reused_tiles, 0);
        assert_eq!(engine.tile_cache().len(), 0);
    }

    #[test]
    fn source_preview_preserves_proxy_without_inversion_or_correction() {
        let source = ImageBuffer::synthetic_negative(96, 64);
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let mut engine = RenderEngine::new(MockProvider {
            source: source.clone(),
            proxy_decodes: proxy_decodes.clone(),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.rw2").as_path())
            .expect("inspect");

        let preview = engine
            .render_source_preview(
                &asset,
                PreviewSpec {
                    max_proxy_dim: 96,
                    max_preview_dim: 96,
                    display_gamma: true,
                    tile_size: 0,
                },
            )
            .expect("source preview");

        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 1);
        assert_eq!(preview.working_image.to_u16(), source.to_u16());
        assert!(preview.statistics.neutral_negative_report.is_none());
    }

    #[test]
    fn source_preview_cache_reuses_decoded_proxy() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(128, 96),
            proxy_decodes: proxy_decodes.clone(),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.fff").as_path())
            .expect("inspect");
        let spec = PreviewSpec {
            max_proxy_dim: 64,
            max_preview_dim: 64,
            ..PreviewSpec::default()
        };

        let first = engine
            .render_source_preview(&asset, spec)
            .expect("first source preview");
        let second = engine
            .render_source_preview(&asset, spec)
            .expect("second source preview");

        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 1);
        assert_eq!(first.working_image.to_u16(), second.working_image.to_u16());
    }

    #[test]
    fn export_replay_reopens_full_source() {
        let source = ImageBuffer::synthetic_negative(120, 80);
        let mut engine = RenderEngine::new(MockProvider {
            source: source.clone(),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");

        let preview = engine
            .render_preview(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec {
                    max_proxy_dim: 32,
                    max_preview_dim: 32,
                    ..PreviewSpec::default()
                },
            )
            .expect("preview");
        let export = engine
            .export_replay(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                ExportSpec::default(),
            )
            .expect("export");

        assert!(preview.working_image.width() < export.image.width());
        assert_eq!(export.image.width(), source.width());
        assert_eq!(export.image.height(), source.height());
    }

    #[test]
    fn export_replay_resizes_to_requested_resolution() {
        let source = ImageBuffer::synthetic_negative(120, 80);
        let mut engine = RenderEngine::new(MockProvider {
            source: source.clone(),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let export = engine
            .export_replay(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                ExportSpec {
                    resolution: ExportResolution::Medium,
                    ..ExportSpec::default()
                },
            )
            .expect("export");

        assert_eq!(export.image.width(), 60);
        assert_eq!(export.image.height(), 40);
    }

    #[test]
    fn export_replay_resizes_to_custom_resolution() {
        let source = ImageBuffer::synthetic_negative(120, 80);
        let mut engine = RenderEngine::new(MockProvider {
            source: source.clone(),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let export = engine
            .export_replay(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                ExportSpec {
                    resolution: ExportResolution::Custom {
                        width: 31,
                        height: 17,
                    },
                    ..ExportSpec::default()
                },
            )
            .expect("export");

        assert_eq!(export.image.width(), 31);
        assert_eq!(export.image.height(), 17);
    }

    #[test]
    fn medium_export_resize_uses_fast_box_downsample() {
        let mut image = ImageBuffer::new(4, 2);
        for y in 0..2usize {
            for x in 0..4usize {
                let idx = (y * 4 + x) * 3;
                image.data_mut()[idx] = x as f32 + y as f32 * 10.0;
                image.data_mut()[idx + 1] = x as f32;
                image.data_mut()[idx + 2] = y as f32;
            }
        }

        let resized = resize_export_image(image, ExportResolution::Medium);

        assert_eq!(resized.width(), 2);
        assert_eq!(resized.height(), 1);
        assert_eq!(resized.pixel(0, 0), &[5.5, 0.5, 0.5]);
        assert_eq!(resized.pixel(1, 0), &[7.5, 2.5, 0.5]);
    }

    #[test]
    fn medium_export_resizes_linear_working_image_before_display_transform() {
        let mut image = ImageBuffer::new(4, 2);
        image.color_space = ColorSpace::LinearRgb;
        for y in 0..2 {
            for x in 0..4 {
                let value = if (x + y) % 2 == 0 { 0.0 } else { 1.0 };
                image
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value, value]);
            }
        }

        let resized =
            resize_export_working_image_before_output_transform(&image, ExportResolution::Medium)
                .expect("medium export should resize before output transform");
        let pre_transform = display_ready_clone(&resized);

        let transformed_first = display_ready_clone(&image);
        let old_order = resize_export_image(transformed_first, ExportResolution::Medium);

        assert_eq!(resized.width(), 2);
        assert_eq!(resized.height(), 1);
        assert_eq!(pre_transform.width(), old_order.width());
        assert_eq!(pre_transform.height(), old_order.height());
        assert!(
            pre_transform.pixel(0, 0)[0] > old_order.pixel(0, 0)[0] + 0.2,
            "linear resize must happen before display transform; pre={} old={}",
            pre_transform.pixel(0, 0)[0],
            old_order.pixel(0, 0)[0]
        );
    }

    #[test]
    fn white_balance_sampling_reopens_full_source_without_proxy() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(96, 64),
            proxy_decodes: proxy_decodes.clone(),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");

        let sample = engine
            .sample_white_balance_from_source(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                ExportSpec::default(),
                0.5,
                0.5,
                2,
                0.1,
            )
            .expect("wb sample");

        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 0);
        assert!(sample.sample_rgb.iter().all(|value| value.is_finite()));
        assert!(sample.delta_temp.is_finite());
        assert!(sample.delta_tint.is_finite());
    }

    #[test]
    fn white_balance_sampling_ignores_active_inversion_profile() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let source = ImageBuffer::synthetic_negative(96, 64);
        let mut engine = RenderEngine::new(MockProvider {
            source,
            proxy_decodes,
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let region_profile =
            RollProfile::region_color_negative([0.12, 0.12, 0.76, 0.76], [0.94, 0.62, 0.36]);

        let passthrough_sample = engine
            .sample_white_balance_from_source(
                &asset,
                &RollProfile::passthrough_preview(),
                &EditRecipe::default(),
                ExportSpec::default(),
                0.5,
                0.5,
                2,
                0.1,
            )
            .expect("passthrough wb sample");
        let active_inversion_sample = engine
            .sample_white_balance_from_source(
                &asset,
                &region_profile,
                &EditRecipe {
                    exposure_ev: 2.0,
                    contrast: 0.8,
                    ..EditRecipe::default()
                },
                ExportSpec::default(),
                0.5,
                0.5,
                2,
                0.1,
            )
            .expect("active inversion wb sample");

        for (expected, actual) in passthrough_sample
            .sample_rgb
            .iter()
            .zip(active_inversion_sample.sample_rgb)
        {
            assert!(
                (*expected - actual).abs() < 1.0e-6,
                "WB film-base sampling must not read from an inverted or edited render"
            );
        }
    }

    #[test]
    fn wb_delta_neutralizes_sample_under_edit_recipe_model() {
        let scale = 0.1;
        let sample = [0.8, 0.55, 0.35];
        let (temp, tint) = wb_delta_from_sample(sample, scale).expect("delta should exist");
        let temp_mult = 2.0_f32.powf(temp * scale);
        let tint_rb_mult = 2.0_f32.powf(tint * scale * 0.5);
        let tint_g_mult = 2.0_f32.powf(-tint * scale);
        let adjusted = [
            sample[0] * temp_mult * tint_rb_mult,
            sample[1] * tint_g_mult,
            sample[2] * (1.0 / temp_mult) * tint_rb_mult,
        ];

        assert!((adjusted[0] - adjusted[1]).abs() < 1.0e-4);
        assert!((adjusted[1] - adjusted[2]).abs() < 1.0e-4);
    }

    #[test]
    fn wb_delta_neutralizes_blue_sample_under_edit_recipe_model() {
        let scale = 0.1;
        let sample = [0.25, 0.42, 0.9];
        let (temp, tint) = wb_delta_from_sample(sample, scale).expect("delta should exist");
        let temp_mult = 2.0_f32.powf(temp * scale);
        let tint_rb_mult = 2.0_f32.powf(tint * scale * 0.5);
        let tint_g_mult = 2.0_f32.powf(-tint * scale);
        let adjusted = [
            sample[0] * temp_mult * tint_rb_mult,
            sample[1] * tint_g_mult,
            sample[2] * (1.0 / temp_mult) * tint_rb_mult,
        ];

        assert!(
            temp > 0.0,
            "blue-heavy samples must request a warmer positive temp delta"
        );
        assert!((adjusted[0] - adjusted[1]).abs() < 1.0e-4);
        assert!((adjusted[1] - adjusted[2]).abs() < 1.0e-4);
    }

    #[test]
    fn tone_change_reuses_proxy_and_upstream_stage_caches() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let provider = MockProvider {
            source: ImageBuffer::synthetic_negative(1024, 768),
            proxy_decodes: proxy_decodes.clone(),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");

        let base_recipe = EditRecipe::default();
        let first = engine
            .render_preview(
                &asset,
                &RollProfile::default(),
                &base_recipe,
                PreviewSpec::default(),
            )
            .expect("first preview");
        let tone_recipe = EditRecipe {
            contrast: 0.2,
            ..EditRecipe::default()
        };
        let second = engine
            .render_preview(
                &asset,
                &RollProfile::default(),
                &tone_recipe,
                PreviewSpec::default(),
            )
            .expect("second preview");

        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 1);
        assert!(engine.stage_cache_len() >= 6);
        assert_eq!(first.working_image.width(), second.working_image.width());
    }

    #[test]
    fn proxy_cache_limit_can_hold_loaded_folder() {
        let proxy_decodes = Arc::new(AtomicUsize::new(0));
        let provider = MockProvider {
            source: ImageBuffer::synthetic_negative(128, 96),
            proxy_decodes: proxy_decodes.clone(),
        };
        let mut engine = RenderEngine::new(provider);
        engine.set_proxy_cache_limit(12);

        for index in 0..12 {
            let mut asset = engine
                .inspect_source(PathBuf::from(format!("mock-{index}.dng")).as_path())
                .expect("inspect");
            asset.revision_key = index as u128 + 1;
            engine
                .prefetch_preview(
                    &asset,
                    &RollProfile::default(),
                    &EditRecipe::default(),
                    PreviewSpec {
                        max_proxy_dim: 64,
                        max_preview_dim: 64,
                        ..PreviewSpec::default()
                    },
                )
                .expect("prefetch");
        }

        assert_eq!(engine.proxy_cache_len(), 12);
        assert_eq!(proxy_decodes.load(Ordering::SeqCst), 12);
    }

    #[test]
    fn repeated_tile_requests_reuse_tile_cache_entries() {
        let mut engine = RenderEngine::new(MockProvider {
            source: ImageBuffer::synthetic_negative(1600, 1200),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        });
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let tile_request = PreviewTileRequest {
            mip_level: 1,
            visible_tiles: vec![(0, 0)],
            neighbor_radius: 1,
        };

        let first = engine
            .render_preview_with_tiles(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec::default(),
                tile_request.clone(),
            )
            .expect("first tile render");
        let tile_cache_len = engine.tile_cache().len();
        let second = engine
            .render_preview_with_tiles(
                &asset,
                &RollProfile::default(),
                &EditRecipe::default(),
                PreviewSpec::default(),
                tile_request,
            )
            .expect("second tile render");

        assert_eq!(engine.tile_cache().len(), tile_cache_len);
        assert!(first.tile_summary.rendered_tiles >= 1);
        assert!(second.tile_summary.reused_tiles >= 1);
    }

    #[test]
    fn geometry_stage_applies_flip_rotate_and_crop() {
        let mut image = ImageBuffer::new(4, 2);
        for (index, value) in image.data_mut().iter_mut().enumerate() {
            *value = index as f32;
        }
        let recipe = EditRecipe {
            flip_horizontal: true,
            rotation_quarter_turns: 1,
            crop_rect: Some([0.0, 0.0, 0.5, 1.0]),
            ..EditRecipe::default()
        };

        let out = apply_geometry_stage(&image, &recipe);

        assert_eq!(out.width(), 1);
        assert_eq!(out.height(), 4);
    }

    #[test]
    fn clone_operation_copies_source_patch_to_target() {
        let mut image = ImageBuffer::new(5, 5);
        image.pixel_mut(1, 1).copy_from_slice(&[0.9, 0.1, 0.2]);
        image.pixel_mut(3, 3).copy_from_slice(&[0.0, 0.0, 0.0]);
        let recipe = EditRecipe {
            clone_operations: vec![crate::render::CloneOperation {
                id: crate::render::OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 3.0 / 4.0,
                target_y: 3.0 / 4.0,
                source_x: 1.0 / 4.0,
                source_y: 1.0 / 4.0,
                radius: 0.21,
                feather: 0.0,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        let pixel = image.pixel(3, 3);
        assert!((pixel[0] - 0.9).abs() < 1.0e-6);
        assert!((pixel[1] - 0.1).abs() < 1.0e-6);
        assert!((pixel[2] - 0.2).abs() < 1.0e-6);
        assert_eq!(image.pixel(1, 1), &[0.9, 0.1, 0.2]);
    }

    #[test]
    fn disabled_clone_operation_is_skipped() {
        let mut image = ImageBuffer::new(5, 5);
        image.pixel_mut(1, 1).copy_from_slice(&[0.9, 0.1, 0.2]);
        image.pixel_mut(3, 3).copy_from_slice(&[0.0, 0.0, 0.0]);
        let before = image.to_u16();
        let recipe = EditRecipe {
            clone_operations: vec![crate::render::CloneOperation {
                id: crate::render::OperationId(3),
                enabled: false,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 3.0 / 4.0,
                target_y: 3.0 / 4.0,
                source_x: 1.0 / 4.0,
                source_y: 1.0 / 4.0,
                radius: 0.21,
                feather: 0.0,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        assert_eq!(image.to_u16(), before);
    }

    #[test]
    fn clone_operation_opacity_blends_source_and_target() {
        let mut image = ImageBuffer::new(5, 5);
        image.pixel_mut(1, 1).copy_from_slice(&[1.0, 0.0, 0.0]);
        image.pixel_mut(3, 3).copy_from_slice(&[0.0, 0.0, 1.0]);
        let recipe = EditRecipe {
            clone_operations: vec![crate::render::CloneOperation {
                id: crate::render::OperationId(2),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 3.0 / 4.0,
                target_y: 3.0 / 4.0,
                source_x: 1.0 / 4.0,
                source_y: 1.0 / 4.0,
                radius: 0.21,
                feather: 0.0,
                opacity: 0.5,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        let pixel = image.pixel(3, 3);
        assert!((pixel[0] - 0.5).abs() < 1.0e-6);
        assert!((pixel[1] - 0.0).abs() < 1.0e-6);
        assert!((pixel[2] - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn heal_operation_opacity_zero_is_noop() {
        let mut image = ImageBuffer::new(5, 5);
        image.pixel_mut(1, 1).copy_from_slice(&[1.0, 0.2, 0.2]);
        image.pixel_mut(3, 3).copy_from_slice(&[0.0, 0.0, 1.0]);
        let before = image.to_u16();
        let recipe = EditRecipe {
            heal_operations: vec![crate::render::HealOperation {
                id: crate::render::OperationId(20),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 3.0 / 4.0,
                target_y: 3.0 / 4.0,
                source_x: 1.0 / 4.0,
                source_y: 1.0 / 4.0,
                radius: 0.21,
                feather: 0.0,
                opacity: 0.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        assert_eq!(image.to_u16(), before);
    }

    #[test]
    fn disabled_heal_operation_is_skipped() {
        let mut image = ImageBuffer::new(7, 7);
        image.pixel_mut(1, 1).copy_from_slice(&[0.95, 0.2, 0.2]);
        image.pixel_mut(5, 5).copy_from_slice(&[0.1, 0.1, 0.7]);
        let before = image.to_u16();
        let recipe = EditRecipe {
            heal_operations: vec![crate::render::HealOperation {
                id: crate::render::OperationId(23),
                enabled: false,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 5.0 / 6.0,
                target_y: 5.0 / 6.0,
                source_x: 1.0 / 6.0,
                source_y: 1.0 / 6.0,
                radius: 0.18,
                feather: 0.0,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        assert_eq!(image.to_u16(), before);
    }

    #[test]
    fn heal_operation_opacity_one_changes_target_region() {
        let mut image = ImageBuffer::new(7, 7);
        for y in 0..7 {
            for x in 0..7 {
                let value = 0.2 + (x as f32 * 0.02) + (y as f32 * 0.01);
                image
                    .pixel_mut(x, y)
                    .copy_from_slice(&[value, value, value]);
            }
        }
        image.pixel_mut(1, 1).copy_from_slice(&[0.95, 0.2, 0.2]);
        image.pixel_mut(5, 5).copy_from_slice(&[0.1, 0.1, 0.7]);
        let before_source = image.pixel(1, 1).to_vec();
        let before_target = image.pixel(5, 5).to_vec();
        let recipe = EditRecipe {
            heal_operations: vec![crate::render::HealOperation {
                id: crate::render::OperationId(21),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 5.0 / 6.0,
                target_y: 5.0 / 6.0,
                source_x: 1.0 / 6.0,
                source_y: 1.0 / 6.0,
                radius: 0.18,
                feather: 0.0,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        assert_eq!(image.pixel(1, 1), before_source.as_slice());
        assert_ne!(image.pixel(5, 5), before_target.as_slice());
    }

    #[test]
    fn heal_operation_handles_edges_without_panic() {
        let mut image = ImageBuffer::new(3, 3);
        image.pixel_mut(0, 0).copy_from_slice(&[0.9, 0.1, 0.1]);
        let recipe = EditRecipe {
            heal_operations: vec![crate::render::HealOperation {
                id: crate::render::OperationId(22),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 1.0,
                target_y: 1.0,
                source_x: 0.0,
                source_y: 0.0,
                radius: 0.5,
                feather: 1.0,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        apply_retouch_operations_stage(&mut image, &recipe);

        assert!(image.data().iter().all(|value| value.is_finite()));
    }

    #[test]
    fn processed_rgb_decoder_skips_capture_white_balance() {
        let mut image = ImageBuffer::new(1, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.25, 0.5, 0.75]);
        let original = image.clone();
        let asset = SourceAsset {
            path: PathBuf::from("mock.rw2"),
            format: SourceFormat::Raw,
            width: 1,
            height: 1,
            revision_key: 7,
            raw_meta: Some(RawMeta {
                capture_wb: [2.0, 1.0, 0.5],
                decoder_mode: "libraw_processed_rgb_xtrans".to_string(),
                ..RawMeta::default()
            }),
        };

        apply_capture_white_balance_stage(&mut image, &asset, &RollProfile::default());

        assert_eq!(image.to_u16(), original.to_u16());
    }

    #[test]
    fn processed_rgb_decoder_converts_linear_srgb_to_rec2020() {
        let mut image = ImageBuffer::new(1, 1);
        image.pixel_mut(0, 0).copy_from_slice(&[0.5, 0.25, 0.125]);
        let asset = SourceAsset {
            path: PathBuf::from("mock.fff"),
            format: SourceFormat::Raw,
            width: 1,
            height: 1,
            revision_key: 8,
            raw_meta: Some(RawMeta {
                decoder_mode: "libraw_processed_rgb_fallback".to_string(),
                ..RawMeta::default()
            }),
        };

        apply_camera_transform_stage(&mut image, &asset);

        let expected = mul_matrix3x3_vector(LINEAR_SRGB_TO_REC2020, [0.5, 0.25, 0.125]);
        let pixel = image.pixel(0, 0);
        assert!((pixel[0] - expected[0]).abs() < 1.0e-6);
        assert!((pixel[1] - expected[1]).abs() < 1.0e-6);
        assert!((pixel[2] - expected[2]).abs() < 1.0e-6);
        assert_eq!(image.color_space, ColorSpace::LinearRec2020);
    }

    #[test]
    fn display_ready_converts_linear_rec2020_to_srgb_primaries() {
        let mut image = ImageBuffer::new(1, 1);
        image.color_space = ColorSpace::LinearRec2020;
        image
            .pixel_mut(0, 0)
            .copy_from_slice(&[0.6274039, 0.06909729, 0.016391438]);

        let display = display_ready_clone(&image);
        let pixel = display.pixel(0, 0);

        assert!((pixel[0] - 1.0).abs() < 1.0e-5);
        assert!(pixel[1] < 1.0e-4);
        assert!(pixel[2] < 1.0e-4);
        assert_eq!(display.color_space, ColorSpace::Srgb);
    }

    #[test]
    fn neutral_density_stock_model_is_shared_by_preview_and_export() {
        let provider = MockProvider {
            source: ImageBuffer::synthetic_negative(96, 64),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let roll_profile = RollProfile {
            film_base_rgb: Some([0.85, 0.65, 0.42]),
            stock_model: Some(NEUTRAL_DENSITY_STOCK_MODEL.to_string()),
            ..RollProfile::default()
        };

        let preview = engine
            .render_preview(
                &asset,
                &roll_profile,
                &EditRecipe::default(),
                PreviewSpec {
                    max_proxy_dim: 128,
                    max_preview_dim: 128,
                    display_gamma: true,
                    ..PreviewSpec::default()
                },
            )
            .expect("preview");
        let export = engine
            .export_replay(
                &asset,
                &roll_profile,
                &EditRecipe::default(),
                ExportSpec::from_display_gamma(true),
            )
            .expect("export");

        assert_eq!(preview.display_image.width(), export.image.width());
        assert_eq!(preview.display_image.height(), export.image.height());
        assert!(mean_abs_diff(&preview.display_image, &export.image) < 1.0e-6);
        assert!(preview.statistics.neutral_negative_report.is_some());
        assert!(export.statistics.neutral_negative_report.is_some());
    }

    #[test]
    fn neutral_density_stock_model_changes_inversion_result() {
        let mut legacy = ImageBuffer::synthetic_negative(64, 48);
        let mut neutral = legacy.clone();
        apply_roll_normalization_stage(&mut legacy, &RollProfile::default()).expect("legacy roll");
        apply_inversion_stage(&mut legacy, &RollProfile::default()).expect("legacy inversion");
        let roll_profile = RollProfile {
            film_base_rgb: Some([0.85, 0.65, 0.42]),
            stock_model: Some(NEUTRAL_DENSITY_STOCK_MODEL.to_string()),
            ..RollProfile::default()
        };
        apply_roll_normalization_stage(&mut neutral, &roll_profile).expect("neutral roll");
        apply_inversion_stage(&mut neutral, &roll_profile).expect("neutral inversion");

        assert!(mean_abs_diff(&legacy, &neutral) > 0.01);
        assert!(neutral
            .data()
            .iter()
            .all(|value| (0.0..=1.0).contains(value)));
    }

    #[test]
    fn white_margin_neutral_after_region_inversion() {
        let mut input = ImageBuffer::new(96, 96);
        for y in 0..input.height() {
            for x in 0..input.width() {
                let pixel = input.pixel_mut(x, y);
                if (24..72).contains(&x) && (24..72).contains(&y) {
                    let t = (x - 24) as f32 / 48.0;
                    pixel[0] = 0.85 * (0.25 + 0.35 * t);
                    pixel[1] = 0.65 * (0.25 + 0.35 * t);
                    pixel[2] = 0.42 * (0.25 + 0.35 * t);
                } else {
                    pixel[0] = 1.0;
                    pixel[1] = 0.55;
                    pixel[2] = 0.95;
                }
            }
        }
        let roll_profile = RollProfile {
            non_image_margin_policy: NonImageMarginPolicy::NeutralWhite,
            ..RollProfile::region_color_negative([0.25, 0.25, 0.5, 0.5], [0.85, 0.65, 0.42])
        };

        apply_inversion_stage(&mut input, &roll_profile).expect("region inversion");

        let margin = input.pixel(4, 4);
        assert!((margin[0] - 1.0).abs() < 1.0e-6);
        assert!((margin[1] - 1.0).abs() < 1.0e-6);
        assert!((margin[2] - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn default_region_inversion_applies_to_full_frame() {
        let mut input = ImageBuffer::new(96, 96);
        for y in 0..input.height() {
            for x in 0..input.width() {
                let pixel = input.pixel_mut(x, y);
                if (24..72).contains(&x) && (24..72).contains(&y) {
                    let t = (x - 24) as f32 / 48.0;
                    pixel[0] = 0.85 * (0.25 + 0.35 * t);
                    pixel[1] = 0.65 * (0.25 + 0.35 * t);
                    pixel[2] = 0.42 * (0.25 + 0.35 * t);
                } else {
                    pixel[0] = 0.82;
                    pixel[1] = 0.58;
                    pixel[2] = 0.38;
                }
            }
        }
        let roll_profile =
            RollProfile::region_color_negative([0.25, 0.25, 0.5, 0.5], [0.85, 0.65, 0.42]);

        apply_inversion_stage(&mut input, &roll_profile).expect("region inversion");

        let margin = input.pixel(4, 4);
        assert!(
            (margin[0] - 1.0).abs() > 1.0e-4
                || (margin[1] - 1.0).abs() > 1.0e-4
                || (margin[2] - 1.0).abs() > 1.0e-4,
            "default region inversion must not blank the outside image area to white"
        );
    }

    #[test]
    fn outer_rebate_highlight_pink_is_neutralized_without_blanking_margin() {
        let mut input = ImageBuffer::new(96, 96);
        for y in 0..input.height() {
            for x in 0..input.width() {
                let pixel = input.pixel_mut(x, y);
                if (24..72).contains(&x) && (24..72).contains(&y) {
                    let t = (x - 24) as f32 / 48.0;
                    pixel[0] = 0.85 * (0.25 + 0.35 * t);
                    pixel[1] = 0.65 * (0.25 + 0.35 * t);
                    pixel[2] = 0.42 * (0.25 + 0.35 * t);
                } else {
                    pixel[0] = 0.82;
                    pixel[1] = 0.58;
                    pixel[2] = 0.38;
                }
            }
        }
        {
            let pixel = input.pixel_mut(2, 2);
            pixel[0] = 1.0;
            pixel[1] = 0.2;
            pixel[2] = 0.96;
        }
        stabilize_outer_rebate_highlights(&mut input, [0.25, 0.25, 0.5, 0.5]);

        let edge = input.pixel(2, 2);
        assert!((edge[0] - edge[1]).abs() < 1.0e-6);
        assert!((edge[1] - edge[2]).abs() < 1.0e-6);
        assert!(edge[0] > 0.92);

        let inner_margin = input.pixel(12, 12);
        assert!(
            (inner_margin[0] - inner_margin[1]).abs() > 1.0e-3
                || (inner_margin[1] - inner_margin[2]).abs() > 1.0e-3,
            "source-margin policy must not blank non-edge margin content"
        );
    }

    #[test]
    fn margin_color_does_not_change_image_region_result() {
        fn fixture(margin: [f32; 3]) -> ImageBuffer {
            let mut input = ImageBuffer::new(96, 96);
            for y in 0..input.height() {
                for x in 0..input.width() {
                    let pixel = input.pixel_mut(x, y);
                    if (24..72).contains(&x) && (24..72).contains(&y) {
                        let t = (x - 24) as f32 / 48.0;
                        pixel[0] = 0.85 * (0.25 + 0.35 * t);
                        pixel[1] = 0.65 * (0.25 + 0.35 * t);
                        pixel[2] = 0.42 * (0.25 + 0.35 * t);
                    } else {
                        pixel.copy_from_slice(&margin);
                    }
                }
            }
            input
        }
        let pink_margin = fixture([1.0, 0.55, 0.95]);
        let cyan_margin = fixture([0.3, 1.0, 1.0]);
        let roll_profile =
            RollProfile::region_color_negative([0.25, 0.25, 0.5, 0.5], [0.85, 0.65, 0.42]);
        let config = region_negative_config(&roll_profile).expect("region config");

        let pink = invert_color_negative_density(&pink_margin, &config).expect("pink margin");
        let cyan = invert_color_negative_density(&cyan_margin, &config).expect("cyan margin");

        assert_eq!(
            pink.diagnostics.density_black,
            cyan.diagnostics.density_black
        );
        assert_eq!(
            pink.diagnostics.density_white,
            cyan.diagnostics.density_white
        );
        assert_eq!(
            pink.diagnostics.density_range,
            cyan.diagnostics.density_range
        );
    }

    #[test]
    fn passthrough_stock_model_skips_roll_and_inversion() {
        let original = ImageBuffer::synthetic_negative(32, 24);
        let mut image = original.clone();
        let roll_profile = RollProfile::passthrough_preview();

        apply_roll_normalization_stage(&mut image, &roll_profile).expect("passthrough roll");
        let report =
            apply_inversion_stage(&mut image, &roll_profile).expect("passthrough inversion");

        assert!(report.is_none());
        assert_eq!(image.to_u16(), original.to_u16());
    }

    #[test]
    fn region_stock_model_uses_region_report() {
        let mut image = ImageBuffer::synthetic_negative(96, 72);
        let roll_profile =
            RollProfile::region_color_negative([0.15, 0.15, 0.70, 0.70], [0.82, 0.54, 0.32]);

        apply_roll_normalization_stage(&mut image, &roll_profile).expect("region roll");
        let report = apply_inversion_stage(&mut image, &roll_profile)
            .expect("region inversion")
            .expect("report");

        assert_eq!(
            report.base_estimation_method,
            crate::color::neutral_negative::FilmBaseEstimateMethod::ManualRgb
        );
        assert!(report.image_mean_luma.is_some());
        assert!(report.inv_roi_mean_luma.is_some());
        assert!(report.exposure_scale.is_some());
    }

    #[test]
    fn region_stock_model_preview_uses_density_core_without_auto_expose() {
        let source = ImageBuffer::synthetic_negative(96, 72);
        let provider = MockProvider {
            source: source.clone(),
            proxy_decodes: Arc::new(AtomicUsize::new(0)),
        };
        let mut engine = RenderEngine::new(provider);
        let asset = engine
            .inspect_source(PathBuf::from("mock.dng").as_path())
            .expect("inspect");
        let roll_profile =
            RollProfile::region_color_negative([0.15, 0.15, 0.70, 0.70], [0.82, 0.54, 0.32]);

        let mut expected_input = source.clone();
        apply_capture_white_balance_stage(&mut expected_input, &asset, &roll_profile);
        apply_camera_transform_stage(&mut expected_input, &asset);
        apply_working_space_stage(&mut expected_input);
        apply_roll_normalization_stage(&mut expected_input, &roll_profile).expect("roll");
        let expected = invert_color_negative_density(
            &expected_input,
            &region_negative_config(&roll_profile).expect("region config"),
        )
        .expect("region density core")
        .p_gamut_mapped;
        let mut expected = expected;
        apply_non_image_margin_policy(&mut expected, &roll_profile);

        let preview = engine
            .render_preview(
                &asset,
                &roll_profile,
                &EditRecipe::default(),
                PreviewSpec {
                    max_proxy_dim: 96,
                    max_preview_dim: 96,
                    display_gamma: false,
                    tile_size: 0,
                },
            )
            .expect("preview");

        assert!(
            mean_abs_diff(&preview.working_image, &expected) < 1.0e-6,
            "region preview must not run the legacy auto-exposure stage after density mapping"
        );
    }
}
