use crate::image::buffer::ImageBuffer;
use crate::metrics::quality::ConversionMetrics;
use crate::pipeline::ConversionStageTimings;
use crate::{
    NeutralNegativeReport, RegionDensitySettings, NEUTRAL_DENSITY_STOCK_MODEL,
    PASSTHROUGH_STOCK_MODEL, REGION_COLOR_NEGATIVE_STOCK_MODEL,
};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

pub type RenderCancelCheck<'a> = dyn FnMut() -> bool + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SourceFormat {
    Raw,
    Tiff,
    Raster,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RawSensorKind {
    Bayer,
    XTrans,
    Monochrome,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RenderKind {
    Proxy,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RenderStage {
    Metadata,
    Decode,
    Proxy,
    CaptureWhiteBalanced,
    CameraTransformed,
    WorkingSpace,
    RollNormalized,
    Inverted,
    ToneMapped,
    Edited,
    Geometry,
    Retouched,
    Statistics,
    DisplayMip,
    DisplayTile,
    ExportOutput,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawMeta {
    pub sensor_kind: RawSensorKind,
    pub cfa: Option<String>,
    pub cfa_filters: Option<u32>,
    pub black_level: [f32; 4],
    pub white_level: f32,
    pub capture_wb: [f32; 3],
    pub active_area: Option<[u32; 4]>,
    pub camera_to_rgb: Option<[[f32; 3]; 3]>,
    pub decoder_mode: String,
}

impl Default for RawMeta {
    fn default() -> Self {
        Self {
            sensor_kind: RawSensorKind::Unknown,
            cfa: None,
            cfa_filters: None,
            black_level: [0.0; 4],
            white_level: 1.0,
            capture_wb: [1.0, 1.0, 1.0],
            active_area: None,
            camera_to_rgb: None,
            decoder_mode: "unknown".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceAsset {
    pub path: PathBuf,
    pub format: SourceFormat,
    pub width: u32,
    pub height: u32,
    pub revision_key: u128,
    pub raw_meta: Option<RawMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RollProfile {
    pub film_base_rgb: Option<[f32; 3]>,
    pub dmin: Option<f32>,
    pub dmax: Option<f32>,
    pub capture_wb_override: Option<[f32; 3]>,
    pub stock_model: Option<String>,
    pub image_region: Option<[f32; 4]>,
    pub unexposed_region: Option<[f32; 4]>,
    pub non_image_margin_policy: NonImageMarginPolicy,
    pub region_density: RegionDensitySettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NonImageMarginPolicy {
    SourceMargin,
    NeutralWhite,
    CropOut,
}

impl Default for NonImageMarginPolicy {
    fn default() -> Self {
        Self::SourceMargin
    }
}

impl Default for RollProfile {
    fn default() -> Self {
        Self {
            film_base_rgb: None,
            dmin: None,
            dmax: None,
            capture_wb_override: None,
            stock_model: None,
            image_region: None,
            unexposed_region: None,
            non_image_margin_policy: NonImageMarginPolicy::default(),
            region_density: RegionDensitySettings::default(),
        }
    }
}

impl RollProfile {
    pub fn neutral_density_default() -> Self {
        Self {
            stock_model: Some(NEUTRAL_DENSITY_STOCK_MODEL.to_string()),
            ..Self::default()
        }
    }

    pub fn passthrough_preview() -> Self {
        Self {
            stock_model: Some(PASSTHROUGH_STOCK_MODEL.to_string()),
            ..Self::default()
        }
    }

    pub fn region_color_negative(image_region: [f32; 4], base_rgb: [f32; 3]) -> Self {
        Self {
            stock_model: Some(REGION_COLOR_NEGATIVE_STOCK_MODEL.to_string()),
            film_base_rgb: Some(base_rgb),
            image_region: Some(image_region),
            ..Self::default()
        }
    }

    pub fn region_color_negative_from_unexposed(
        image_region: [f32; 4],
        unexposed_region: [f32; 4],
    ) -> Self {
        Self {
            stock_model: Some(REGION_COLOR_NEGATIVE_STOCK_MODEL.to_string()),
            image_region: Some(image_region),
            unexposed_region: Some(unexposed_region),
            ..Self::default()
        }
    }

    pub fn with_region_density(mut self, settings: RegionDensitySettings) -> Self {
        self.region_density = settings;
        self
    }

    pub fn stable_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        hash_option_f32_array3(&mut hasher, &self.film_base_rgb);
        hash_option_f32(&mut hasher, self.dmin);
        hash_option_f32(&mut hasher, self.dmax);
        hash_option_f32_array3(&mut hasher, &self.capture_wb_override);
        self.stock_model.hash(&mut hasher);
        hash_option_f32_array4(&mut hasher, &self.image_region);
        hash_option_f32_array4(&mut hasher, &self.unexposed_region);
        self.non_image_margin_policy.hash(&mut hasher);
        hash_region_density_settings(&mut hasher, &self.region_density);
        hasher.finish()
    }

    pub fn capture_white_balance_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        hash_option_f32_array3(&mut hasher, &self.capture_wb_override);
        hasher.finish()
    }

    pub fn inversion_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        hash_option_f32_array3(&mut hasher, &self.film_base_rgb);
        hash_option_f32(&mut hasher, self.dmin);
        hash_option_f32(&mut hasher, self.dmax);
        self.stock_model.hash(&mut hasher);
        hash_option_f32_array4(&mut hasher, &self.image_region);
        hash_option_f32_array4(&mut hasher, &self.unexposed_region);
        self.non_image_margin_policy.hash(&mut hasher);
        hash_region_density_settings(&mut hasher, &self.region_density);
        hasher.finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OperationId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CloneStrokeId(pub u64);

impl CloneStrokeId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

pub type RetouchStrokeId = CloneStrokeId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RetouchTool {
    Clone,
    Heal,
}

impl Default for RetouchTool {
    fn default() -> Self {
        Self::Clone
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloneOperation {
    pub id: OperationId,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Session-local image id when the caller has one. Core rendering treats
    /// the recipe as already scoped to the current image, so this is metadata
    /// for UI/application layers rather than a dispatch key.
    pub image_id: Option<u64>,
    /// Optional grouping metadata for drag-created clone strokes. Rendering
    /// still replays the operation list in order; stroke fields are for UI,
    /// history, and future stroke-level editing only.
    pub stroke_id: Option<CloneStrokeId>,
    pub stroke_index: Option<u32>,
    pub target_x: f32,
    pub target_y: f32,
    pub source_x: f32,
    pub source_y: f32,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
    pub algorithm_version: u32,
}

impl CloneOperation {
    pub fn normalized(mut self) -> Self {
        self.target_x = self.target_x.clamp(0.0, 1.0);
        self.target_y = self.target_y.clamp(0.0, 1.0);
        self.source_x = self.source_x.clamp(0.0, 1.0);
        self.source_y = self.source_y.clamp(0.0, 1.0);
        self.radius = self.radius.clamp(0.0005, 0.5);
        self.feather = self.feather.clamp(0.0, 1.0);
        self.opacity = self.opacity.clamp(0.0, 1.0);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealOperation {
    pub id: OperationId,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Session-local image id metadata. Rendering support is added in a later slice.
    pub image_id: Option<u64>,
    /// Shared retouch stroke metadata. This aliases the existing clone stroke id
    /// so Slice 7 does not invalidate stored clone operations.
    pub stroke_id: Option<RetouchStrokeId>,
    pub stroke_index: Option<u32>,
    pub target_x: f32,
    pub target_y: f32,
    pub source_x: f32,
    pub source_y: f32,
    pub radius: f32,
    pub feather: f32,
    pub opacity: f32,
    pub algorithm_version: u32,
}

impl HealOperation {
    pub fn normalized(mut self) -> Self {
        self.target_x = self.target_x.clamp(0.0, 1.0);
        self.target_y = self.target_y.clamp(0.0, 1.0);
        self.source_x = self.source_x.clamp(0.0, 1.0);
        self.source_y = self.source_y.clamp(0.0, 1.0);
        self.radius = self.radius.clamp(0.0005, 0.5);
        self.feather = self.feather.clamp(0.0, 1.0);
        self.opacity = self.opacity.clamp(0.0, 1.0);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RetouchOperation {
    Clone(CloneOperation),
    Heal(HealOperation),
}

impl RetouchOperation {
    pub fn enabled(&self) -> bool {
        match self {
            Self::Clone(operation) => operation.enabled,
            Self::Heal(operation) => operation.enabled,
        }
    }

    pub fn tool(&self) -> RetouchTool {
        match self {
            Self::Clone(_) => RetouchTool::Clone,
            Self::Heal(_) => RetouchTool::Heal,
        }
    }

    pub fn id(&self) -> OperationId {
        match self {
            Self::Clone(operation) => operation.id,
            Self::Heal(operation) => operation.id,
        }
    }

    pub fn stroke_id(&self) -> Option<RetouchStrokeId> {
        match self {
            Self::Clone(operation) => operation.stroke_id,
            Self::Heal(operation) => operation.stroke_id,
        }
    }

    pub fn normalized(self) -> Self {
        match self {
            Self::Clone(operation) => Self::Clone(operation.normalized()),
            Self::Heal(operation) => Self::Heal(operation.normalized()),
        }
    }
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditRecipe {
    pub flip_horizontal: bool,
    pub rotation_quarter_turns: i8,
    pub crop_rect: Option<[f32; 4]>,
    pub exposure_ev: f32,
    pub temp: f32,
    pub tint: f32,
    pub contrast: f32,
    #[serde(default = "identity_color_mix_matrix")]
    pub color_mix_matrix: [[f32; 3]; 3],
    pub clone_operations: Vec<CloneOperation>,
    pub heal_operations: Vec<HealOperation>,
}

pub fn identity_color_mix_matrix() -> [[f32; 3]; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            flip_horizontal: false,
            rotation_quarter_turns: 0,
            crop_rect: None,
            exposure_ev: 0.0,
            temp: 0.0,
            tint: 0.0,
            contrast: 0.0,
            color_mix_matrix: identity_color_mix_matrix(),
            clone_operations: Vec::new(),
            heal_operations: Vec::new(),
        }
    }
}

impl EditRecipe {
    pub fn stable_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.flip_horizontal.hash(&mut hasher);
        self.rotation_quarter_turns.hash(&mut hasher);
        hash_option_f32_array4(&mut hasher, &self.crop_rect);
        self.exposure_ev.to_bits().hash(&mut hasher);
        self.temp.to_bits().hash(&mut hasher);
        self.tint.to_bits().hash(&mut hasher);
        self.contrast.to_bits().hash(&mut hasher);
        hash_color_mix_matrix(&mut hasher, &self.color_mix_matrix);
        hash_clone_operations(&mut hasher, &self.clone_operations);
        hash_heal_operations(&mut hasher, &self.heal_operations);
        hasher.finish()
    }

    pub fn tone_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.exposure_ev.to_bits().hash(&mut hasher);
        self.temp.to_bits().hash(&mut hasher);
        self.tint.to_bits().hash(&mut hasher);
        self.contrast.to_bits().hash(&mut hasher);
        hash_color_mix_matrix(&mut hasher, &self.color_mix_matrix);
        hasher.finish()
    }

    pub fn geometry_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.flip_horizontal.hash(&mut hasher);
        self.rotation_quarter_turns.hash(&mut hasher);
        hash_option_f32_array4(&mut hasher, &self.crop_rect);
        hasher.finish()
    }

    pub fn change_against(&self, previous: &Self) -> Option<RenderChange> {
        let geometry_changed = self.flip_horizontal != previous.flip_horizontal
            || self.rotation_quarter_turns != previous.rotation_quarter_turns
            || self.crop_rect != previous.crop_rect
            || self.clone_operations != previous.clone_operations
            || self.heal_operations != previous.heal_operations;
        let tone_changed = self.exposure_ev != previous.exposure_ev
            || self.temp != previous.temp
            || self.tint != previous.tint
            || self.contrast != previous.contrast
            || self.color_mix_matrix != previous.color_mix_matrix;

        if tone_changed {
            Some(RenderChange::Tone)
        } else if geometry_changed {
            Some(RenderChange::Geometry)
        } else {
            None
        }
    }
}

fn hash_color_mix_matrix(hasher: &mut DefaultHasher, matrix: &[[f32; 3]; 3]) {
    for row in matrix {
        for value in row {
            value.to_bits().hash(hasher);
        }
    }
}

fn hash_clone_operations(hasher: &mut DefaultHasher, operations: &[CloneOperation]) {
    operations.len().hash(hasher);
    for operation in operations {
        operation.id.hash(hasher);
        operation.enabled.hash(hasher);
        operation.image_id.hash(hasher);
        operation.stroke_id.hash(hasher);
        operation.stroke_index.hash(hasher);
        operation.target_x.to_bits().hash(hasher);
        operation.target_y.to_bits().hash(hasher);
        operation.source_x.to_bits().hash(hasher);
        operation.source_y.to_bits().hash(hasher);
        operation.radius.to_bits().hash(hasher);
        operation.feather.to_bits().hash(hasher);
        operation.opacity.to_bits().hash(hasher);
        operation.algorithm_version.hash(hasher);
    }
}

fn hash_heal_operations(hasher: &mut DefaultHasher, operations: &[HealOperation]) {
    operations.len().hash(hasher);
    for operation in operations {
        operation.id.hash(hasher);
        operation.enabled.hash(hasher);
        operation.image_id.hash(hasher);
        operation.stroke_id.hash(hasher);
        operation.stroke_index.hash(hasher);
        operation.target_x.to_bits().hash(hasher);
        operation.target_y.to_bits().hash(hasher);
        operation.source_x.to_bits().hash(hasher);
        operation.source_y.to_bits().hash(hasher);
        operation.radius.to_bits().hash(hasher);
        operation.feather.to_bits().hash(hasher);
        operation.opacity.to_bits().hash(hasher);
        operation.algorithm_version.hash(hasher);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RenderChange {
    SourceRevision,
    ProxySettings,
    CaptureWhiteBalance,
    CameraTransform,
    RollProfile,
    Tone,
    Geometry,
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CacheKey {
    pub source_revision: u128,
    pub render_kind: RenderKind,
    pub stage: RenderStage,
    pub roll_profile_hash: u64,
    pub recipe_hash: u64,
    pub mip_level: u8,
    pub tile_xy: Option<(u32, u32)>,
}

impl CacheKey {
    pub fn new(
        source_revision: u128,
        render_kind: RenderKind,
        stage: RenderStage,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
    ) -> Self {
        Self::with_detail(
            source_revision,
            render_kind,
            stage,
            roll_profile,
            recipe,
            0,
            None,
        )
    }

    pub fn with_detail(
        source_revision: u128,
        render_kind: RenderKind,
        stage: RenderStage,
        roll_profile: &RollProfile,
        recipe: &EditRecipe,
        mip_level: u8,
        tile_xy: Option<(u32, u32)>,
    ) -> Self {
        Self {
            source_revision,
            render_kind,
            stage,
            roll_profile_hash: roll_profile.stable_hash(),
            recipe_hash: recipe.stable_hash(),
            mip_level,
            tile_xy,
        }
    }

    pub fn from_hashes(
        source_revision: u128,
        render_kind: RenderKind,
        stage: RenderStage,
        roll_profile_hash: u64,
        recipe_hash: u64,
        mip_level: u8,
        tile_xy: Option<(u32, u32)>,
    ) -> Self {
        Self {
            source_revision,
            render_kind,
            stage,
            roll_profile_hash,
            recipe_hash,
            mip_level,
            tile_xy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewSpec {
    pub max_proxy_dim: u32,
    pub max_preview_dim: u32,
    pub tile_size: u32,
    pub display_gamma: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewTileRequest {
    pub mip_level: u8,
    pub visible_tiles: Vec<(u32, u32)>,
    pub neighbor_radius: u32,
}

impl Default for PreviewTileRequest {
    fn default() -> Self {
        Self {
            mip_level: 0,
            visible_tiles: Vec::new(),
            neighbor_radius: 1,
        }
    }
}

impl PreviewTileRequest {
    pub fn full_frame() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TilePriority {
    Visible,
    Neighbor,
    Prefetch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTile {
    pub mip_level: u8,
    pub tile_xy: (u32, u32),
    pub priority: TilePriority,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileRenderSummary {
    pub mip_level: u8,
    pub visible_tiles: usize,
    pub neighbor_tiles: usize,
    pub prefetched_tiles: usize,
    pub rendered_tiles: usize,
    pub reused_tiles: usize,
}

impl Default for PreviewSpec {
    fn default() -> Self {
        Self {
            max_proxy_dim: 1280,
            max_preview_dim: 1600,
            tile_size: 256,
            display_gamma: true,
        }
    }
}

impl PreviewSpec {
    pub fn stable_hash(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.max_proxy_dim.hash(&mut hasher);
        self.max_preview_dim.hash(&mut hasher);
        self.tile_size.hash(&mut hasher);
        self.display_gamma.hash(&mut hasher);
        hasher.finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportSpec {
    pub output_transform: ExportOutputTransform,
    pub color_metadata: ExportColorMetadata,
    pub high_quality_decode: bool,
    pub resolution: ExportResolution,
    pub jpeg_quality: u8,
}

impl Default for ExportSpec {
    fn default() -> Self {
        Self {
            output_transform: ExportOutputTransform::DisplaySrgb,
            color_metadata: ExportColorMetadata::None,
            high_quality_decode: true,
            resolution: ExportResolution::Original,
            jpeg_quality: 95,
        }
    }
}

impl ExportSpec {
    pub fn from_display_gamma(display_gamma: bool) -> Self {
        Self {
            output_transform: if display_gamma {
                ExportOutputTransform::DisplaySrgb
            } else {
                ExportOutputTransform::LinearRec2020
            },
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExportResolution {
    Low,
    Medium,
    High,
    Original,
    Custom { width: u32, height: u32 },
}

impl Default for ExportResolution {
    fn default() -> Self {
        Self::Original
    }
}

impl ExportResolution {
    pub const OPTIONS: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Original];

    pub fn as_config_value(self) -> String {
        match self {
            Self::Low => "low".to_string(),
            Self::Medium => "medium".to_string(),
            Self::High => "high".to_string(),
            Self::Original => "original".to_string(),
            Self::Custom { width, height } => {
                format!("custom:{}x{}", width.max(1), height.max(1))
            }
        }
    }

    pub fn from_config_value(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        if let Some(custom) = normalized.strip_prefix("custom:") {
            return parse_export_resolution_dimensions(custom);
        }
        if normalized.contains('x') {
            return parse_export_resolution_dimensions(&normalized);
        }
        match normalized.as_str() {
            "low" | "small" | "preview" => Some(Self::Low),
            "medium" | "half" | "1/2" => Some(Self::Medium),
            "high" | "half_pixels" | "1/2_pixels" => Some(Self::High),
            "original" | "max" | "maximum" | "full" | "raw" => Some(Self::Original),
            _ => None,
        }
    }

    pub fn target_dimensions(
        self,
        source_width: u32,
        source_height: u32,
        current_width: u32,
        current_height: u32,
    ) -> (u32, u32) {
        match self {
            Self::Low => (current_width.max(1), current_height.max(1)),
            Self::Medium => ((source_width / 2).max(1), (source_height / 2).max(1)),
            Self::High => {
                let scale = 1.0_f64 / 2.0_f64.sqrt();
                (
                    ((source_width as f64 * scale).round() as u32).max(1),
                    ((source_height as f64 * scale).round() as u32).max(1),
                )
            }
            Self::Original => (source_width.max(1), source_height.max(1)),
            Self::Custom { width, height } => (width.max(1), height.max(1)),
        }
    }
}

fn parse_export_resolution_dimensions(value: &str) -> Option<ExportResolution> {
    let (width, height) = value.split_once('x')?;
    let width = width.trim().parse::<u32>().ok()?;
    let height = height.trim().parse::<u32>().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(ExportResolution::Custom { width, height })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportOutputTransform {
    LinearRec2020,
    DisplaySrgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportColorMetadata {
    None,
    SidecarJson,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportColorProfile {
    pub label: String,
    pub embedded_in_output: bool,
}

#[derive(Debug, Clone)]
pub struct RenderStatistics {
    pub metrics: Option<ConversionMetrics>,
    pub histogram: Vec<u32>,
    pub neutral_negative_report: Option<NeutralNegativeReport>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WhiteBalanceSample {
    pub sample_rgb: [f32; 3],
    pub delta_temp: f32,
    pub delta_tint: f32,
}

#[derive(Debug, Clone)]
pub struct PreviewResult {
    pub asset: SourceAsset,
    pub working_image: Arc<ImageBuffer>,
    pub display_image: ImageBuffer,
    pub statistics: RenderStatistics,
    pub tile_summary: TileRenderSummary,
    pub timings: ConversionStageTimings,
}

#[derive(Debug, Clone)]
pub struct ExportReplayResult {
    pub asset: SourceAsset,
    pub image: ImageBuffer,
    pub output_transform: ExportOutputTransform,
    pub color_profile: Option<ExportColorProfile>,
    pub statistics: RenderStatistics,
    pub timings: ConversionStageTimings,
}

fn hash_option_f32(hasher: &mut DefaultHasher, value: Option<f32>) {
    match value {
        Some(value) => value.to_bits().hash(hasher),
        None => 0u8.hash(hasher),
    }
}

fn hash_option_f32_array3(hasher: &mut DefaultHasher, value: &Option<[f32; 3]>) {
    match value {
        Some(values) => {
            1u8.hash(hasher);
            for value in values {
                value.to_bits().hash(hasher);
            }
        }
        None => 0u8.hash(hasher),
    }
}

fn hash_option_f32_array4(hasher: &mut DefaultHasher, value: &Option<[f32; 4]>) {
    match value {
        Some(values) => {
            1u8.hash(hasher);
            for value in values {
                value.to_bits().hash(hasher);
            }
        }
        None => 0u8.hash(hasher),
    }
}

fn hash_region_density_settings(hasher: &mut DefaultHasher, value: &RegionDensitySettings) {
    value.inversion_mode.hash(hasher);
    hash_option_f32_array3(hasher, &value.black_rgb);
    value.saturation_threshold.to_bits().hash(hasher);
    value.base_luma_low_percentile.to_bits().hash(hasher);
    value.base_luma_high_percentile.to_bits().hash(hasher);
    value.density_black_percentile.to_bits().hash(hasher);
    value.density_white_percentile.to_bits().hash(hasher);
    value.min_density_range.to_bits().hash(hasher);
    value.red_density_gain.to_bits().hash(hasher);
    value.green_density_gain.to_bits().hash(hasher);
    value.blue_density_gain.to_bits().hash(hasher);
    value.chroma_density_gain.to_bits().hash(hasher);
    value.linear_inversion_gamma.to_bits().hash(hasher);
    value.mean_balance_enabled.hash(hasher);
    value.stretch_k.to_bits().hash(hasher);
    value.output_exposure_offset.to_bits().hash(hasher);
    value.output_contrast.to_bits().hash(hasher);
    value.use_per_channel_density_range.hash(hasher);
    value.use_auto_gray_world.hash(hasher);
    value.wb_density_policy.hash(hasher);
    value.render_preset.hash(hasher);
    value.render_contrast.to_bits().hash(hasher);
    value.render_saturation.to_bits().hash(hasher);
    value.tone_curve_mode.hash(hasher);
    value.gamut_mode.hash(hasher);
    value.output_transfer.hash(hasher);
    value.noise_preset.hash(hasher);
    value.luma_denoise_strength.to_bits().hash(hasher);
    value.chroma_denoise_strength.to_bits().hash(hasher);
    value.denoise_radius.hash(hasher);
    value.denoise_spatial_sigma.to_bits().hash(hasher);
    value.denoise_range_sigma.to_bits().hash(hasher);
    value.edge_protection.to_bits().hash(hasher);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_recipe_hash_changes_with_controls() {
        let base = EditRecipe::default().stable_hash();
        let changed = EditRecipe {
            contrast: 0.1,
            ..EditRecipe::default()
        }
        .stable_hash();

        assert_ne!(base, changed);
    }

    #[test]
    fn edit_recipe_hash_changes_with_color_mix_matrix() {
        let base = EditRecipe::default();
        let changed = EditRecipe {
            color_mix_matrix: [[1.0, -0.1, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            ..EditRecipe::default()
        };

        assert_ne!(base.stable_hash(), changed.stable_hash());
        assert_ne!(base.tone_hash(), changed.tone_hash());
        assert_eq!(base.change_against(&changed), Some(RenderChange::Tone));
    }

    #[test]
    fn edit_recipe_hash_changes_with_clone_operations() {
        let base = EditRecipe::default().stable_hash();
        let changed = EditRecipe {
            clone_operations: vec![CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: Some(42),
                stroke_id: None,
                stroke_index: None,
                target_x: 0.75,
                target_y: 0.5,
                source_x: 0.25,
                source_y: 0.5,
                radius: 0.03,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        }
        .stable_hash();

        assert_ne!(base, changed);
    }

    #[test]
    fn edit_recipe_hash_changes_with_heal_operations() {
        let base = EditRecipe::default().stable_hash();
        let changed = EditRecipe {
            heal_operations: vec![HealOperation {
                id: OperationId(2),
                enabled: true,
                image_id: Some(7),
                stroke_id: Some(RetouchStrokeId::new(3)),
                stroke_index: Some(0),
                target_x: 0.65,
                target_y: 0.5,
                source_x: 0.2,
                source_y: 0.5,
                radius: 0.04,
                feather: 0.5,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        }
        .stable_hash();

        assert_ne!(base, changed);
    }

    #[test]
    fn clone_operation_normalization_clamps_to_contract() {
        let operation = CloneOperation {
            id: OperationId(7),
            enabled: true,
            image_id: None,
            stroke_id: None,
            stroke_index: None,
            target_x: -2.0,
            target_y: 3.0,
            source_x: 2.0,
            source_y: -1.0,
            radius: 2.0,
            feather: -0.5,
            opacity: 1.5,
            algorithm_version: 1,
        }
        .normalized();

        assert_eq!(operation.target_x, 0.0);
        assert_eq!(operation.target_y, 1.0);
        assert_eq!(operation.source_x, 1.0);
        assert_eq!(operation.source_y, 0.0);
        assert_eq!(operation.radius, 0.5);
        assert_eq!(operation.feather, 0.0);
        assert_eq!(operation.opacity, 1.0);
    }

    #[test]
    fn clone_stroke_id_is_distinct_from_operation_id() {
        let stroke_id = CloneStrokeId::new(7);
        let operation_id = OperationId(7);

        assert_eq!(stroke_id.get(), operation_id.0);
        assert_eq!(format!("{stroke_id:?}"), "CloneStrokeId(7)");
        assert_eq!(format!("{operation_id:?}"), "OperationId(7)");
    }

    #[test]
    fn clone_operation_hash_tracks_stroke_metadata() {
        let base = EditRecipe {
            clone_operations: vec![CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: Some(CloneStrokeId::new(9)),
                stroke_index: Some(0),
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.25,
                source_y: 0.25,
                radius: 0.05,
                feather: 0.4,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };
        let changed_index = EditRecipe {
            clone_operations: vec![CloneOperation {
                stroke_index: Some(1),
                ..base.clone_operations[0].clone()
            }],
            ..EditRecipe::default()
        };

        assert_ne!(base.stable_hash(), changed_index.stable_hash());
    }

    #[test]
    fn retouch_operation_hash_tracks_enabled_flag() {
        let base = EditRecipe {
            clone_operations: vec![CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.25,
                source_y: 0.25,
                radius: 0.05,
                feather: 0.4,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            heal_operations: vec![HealOperation {
                id: OperationId(2),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.55,
                target_y: 0.5,
                source_x: 0.3,
                source_y: 0.25,
                radius: 0.04,
                feather: 0.4,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };
        let mut clone_disabled = base.clone();
        clone_disabled.clone_operations[0].enabled = false;
        let mut heal_disabled = base.clone();
        heal_disabled.heal_operations[0].enabled = false;

        assert_ne!(base.stable_hash(), clone_disabled.stable_hash());
        assert_ne!(base.stable_hash(), heal_disabled.stable_hash());
    }

    #[test]
    fn retouch_tool_clone_is_default() {
        assert_eq!(RetouchTool::default(), RetouchTool::Clone);
    }

    #[test]
    fn retouch_operation_wraps_clone_operation() {
        let clone = CloneOperation {
            id: OperationId(11),
            enabled: true,
            image_id: Some(3),
            stroke_id: Some(CloneStrokeId::new(4)),
            stroke_index: Some(2),
            target_x: 0.6,
            target_y: 0.7,
            source_x: 0.1,
            source_y: 0.2,
            radius: 0.04,
            feather: 0.5,
            opacity: 0.9,
            algorithm_version: 1,
        };
        let operation = RetouchOperation::Clone(clone.clone());

        assert_eq!(operation.tool(), RetouchTool::Clone);
        assert_eq!(operation.id(), clone.id);
        assert_eq!(operation.stroke_id(), clone.stroke_id);
    }

    #[test]
    fn heal_operation_skeleton_normalizes_like_clone_operation() {
        let heal = HealOperation {
            id: OperationId(12),
            enabled: true,
            image_id: Some(8),
            stroke_id: Some(RetouchStrokeId::new(9)),
            stroke_index: Some(0),
            target_x: -1.0,
            target_y: 2.0,
            source_x: 1.5,
            source_y: -0.5,
            radius: 2.0,
            feather: -1.0,
            opacity: 4.0,
            algorithm_version: 1,
        };
        let operation = RetouchOperation::Heal(heal).normalized();
        assert_eq!(operation.tool(), RetouchTool::Heal);

        match operation {
            RetouchOperation::Heal(normalized) => {
                assert_eq!(normalized.target_x, 0.0);
                assert_eq!(normalized.target_y, 1.0);
                assert_eq!(normalized.source_x, 1.0);
                assert_eq!(normalized.source_y, 0.0);
                assert_eq!(normalized.radius, 0.5);
                assert_eq!(normalized.feather, 0.0);
                assert_eq!(normalized.opacity, 1.0);
            }
            RetouchOperation::Clone(_) => panic!("expected heal operation"),
        }
    }

    #[test]
    fn preview_spec_defaults_match_ui_proxy_contract() {
        let spec = PreviewSpec::default();
        assert_eq!(spec.max_proxy_dim, 1280);
        assert_eq!(spec.max_preview_dim, 1600);
        assert_eq!(spec.tile_size, 256);
        assert!(spec.display_gamma);
    }

    #[test]
    fn neutral_density_roll_profile_uses_public_stock_model() {
        let profile = RollProfile::neutral_density_default();

        assert_eq!(
            profile.stock_model.as_deref(),
            Some(NEUTRAL_DENSITY_STOCK_MODEL)
        );
        assert_ne!(profile.stable_hash(), RollProfile::default().stable_hash());
    }

    #[test]
    fn passthrough_roll_profile_uses_public_stock_model() {
        let profile = RollProfile::passthrough_preview();

        assert_eq!(
            profile.stock_model.as_deref(),
            Some(PASSTHROUGH_STOCK_MODEL)
        );
        assert_ne!(
            profile.stable_hash(),
            RollProfile::neutral_density_default().stable_hash()
        );
    }

    #[test]
    fn region_roll_profile_hashes_region_rectangles() {
        let first = RollProfile::region_color_negative([0.1, 0.1, 0.8, 0.8], [0.82, 0.54, 0.32]);
        let second = RollProfile::region_color_negative([0.2, 0.1, 0.7, 0.8], [0.82, 0.54, 0.32]);

        assert_eq!(
            first.stock_model.as_deref(),
            Some(REGION_COLOR_NEGATIVE_STOCK_MODEL)
        );
        assert_ne!(first.stable_hash(), second.stable_hash());
        assert_ne!(first.inversion_hash(), second.inversion_hash());
    }

    #[test]
    fn export_spec_from_display_gamma_maps_to_expected_transform() {
        let srgb = ExportSpec::from_display_gamma(true);
        let linear = ExportSpec::from_display_gamma(false);

        assert_eq!(srgb.output_transform, ExportOutputTransform::DisplaySrgb);
        assert_eq!(
            linear.output_transform,
            ExportOutputTransform::LinearRec2020
        );
        assert!(srgb.high_quality_decode);
    }

    #[test]
    fn export_resolution_dimensions_follow_pixel_budget() {
        assert_eq!(
            ExportResolution::Low.target_dimensions(11904, 8842, 1295, 971),
            (1295, 971)
        );
        assert_eq!(
            ExportResolution::Medium.target_dimensions(11904, 8842, 1295, 971),
            (5952, 4421)
        );
        assert_eq!(
            ExportResolution::Original.target_dimensions(11904, 8842, 1295, 971),
            (11904, 8842)
        );
        assert_eq!(
            ExportResolution::High.target_dimensions(11904, 8842, 1295, 971),
            (8417, 6252)
        );
        assert_eq!(
            ExportResolution::Custom {
                width: 1600,
                height: 1200,
            }
            .target_dimensions(11904, 8842, 1295, 971),
            (1600, 1200)
        );
    }

    #[test]
    fn export_resolution_custom_config_round_trips() {
        let resolution = ExportResolution::Custom {
            width: 3000,
            height: 2000,
        };

        assert_eq!(resolution.as_config_value(), "custom:3000x2000");
        assert_eq!(
            ExportResolution::from_config_value("custom:3000x2000"),
            Some(resolution)
        );
        assert_eq!(
            ExportResolution::from_config_value("3000x2000"),
            Some(resolution)
        );
        assert_eq!(ExportResolution::from_config_value("custom:0x2000"), None);
    }

    #[test]
    fn cache_key_builder_is_stable() {
        let roll_profile = RollProfile {
            film_base_rgb: Some([0.85, 0.65, 0.42]),
            ..RollProfile::default()
        };
        let recipe = EditRecipe {
            exposure_ev: 0.25,
            ..EditRecipe::default()
        };

        let first = CacheKey::with_detail(
            42,
            RenderKind::Proxy,
            RenderStage::Proxy,
            &roll_profile,
            &recipe,
            1,
            Some((2, 3)),
        );
        let second = CacheKey::with_detail(
            42,
            RenderKind::Proxy,
            RenderStage::Proxy,
            &roll_profile,
            &recipe,
            1,
            Some((2, 3)),
        );

        assert_eq!(first, second);
    }

    #[test]
    fn edit_recipe_change_detects_geometry_separately_from_tone() {
        let base = EditRecipe::default();
        let geometry = EditRecipe {
            flip_horizontal: true,
            ..EditRecipe::default()
        };
        let tone = EditRecipe {
            contrast: 0.2,
            ..EditRecipe::default()
        };

        assert_eq!(geometry.change_against(&base), Some(RenderChange::Geometry));
        assert_eq!(tone.change_against(&base), Some(RenderChange::Tone));
    }

    #[test]
    fn edit_recipe_change_detects_clone_operations_as_geometry() {
        let base = EditRecipe::default();
        let changed = EditRecipe {
            clone_operations: vec![CloneOperation {
                id: OperationId(1),
                enabled: true,
                image_id: None,
                stroke_id: None,
                stroke_index: None,
                target_x: 0.5,
                target_y: 0.5,
                source_x: 0.25,
                source_y: 0.25,
                radius: 0.05,
                feather: 0.4,
                opacity: 1.0,
                algorithm_version: 1,
            }],
            ..EditRecipe::default()
        };

        assert_eq!(changed.change_against(&base), Some(RenderChange::Geometry));
    }
}
