use serde::{Deserialize, Serialize};

use super::common::{
    DetectionStatus, DetectionTarget, ImageRef, PointNorm, ProducerInfo, RectNorm, SchemaVersion,
    WorkflowIds,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectionResult {
    pub schema_version: SchemaVersion,
    pub record_type: DetectionRecordType,
    pub image: ImageRef,
    pub workflow: WorkflowIds,
    pub vision_run_id: String,
    pub detector_id: String,
    pub detector_version: String,
    pub created_at_utc: String,
    pub target: DetectionTarget,
    pub status: DetectionStatus,
    pub confidence: f32,
    pub observations: DetectionObservation,
    pub proposals: DetectionProposal,
    pub producer: Option<ProducerInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DetectionRecordType {
    DetectionResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct DetectionObservation {
    pub frame: Option<FrameObservation>,
    pub orientation: Option<OrientationObservation>,
    pub strip: Option<StripObservation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct DetectionProposal {
    pub frame_bounds_norm: Option<RectNorm>,
    pub rotation_deg: Option<i16>,
    pub mirrored: Option<bool>,
    pub frame_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FrameObservation {
    pub bounds_norm: RectNorm,
    pub confidence: f32,
    pub mask_polygon_norm: Option<Vec<PointNorm>>,
    pub edge_strength: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OrientationObservation {
    pub candidates: Vec<OrientationCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OrientationCandidate {
    pub rotation_deg: i16,
    pub mirrored: bool,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StripObservation {
    pub frame_index: Option<u32>,
    pub strip_id: Option<String>,
    pub spacing_estimate: Option<f32>,
    pub confidence: f32,
}
