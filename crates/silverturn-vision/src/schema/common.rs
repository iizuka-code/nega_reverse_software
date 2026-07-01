use serde::{Deserialize, Serialize};

pub type SchemaVersion = u32;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProducerInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct ImageRef {
    pub image_id: String,
    pub session_id: String,
    pub pipeline_run_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct WorkflowIds {
    pub project_id: Option<String>,
    pub workspace_id: Option<String>,
    pub batch_id: Option<String>,
    pub roll_id: Option<String>,
    pub strip_id: Option<String>,
    pub frame_id: Option<String>,
    pub capture_id: Option<String>,
    pub scanner_id: Option<String>,
    pub scanner_setup_id: Option<String>,
    pub operator_id: Option<String>,
    pub export_id: Option<String>,
    pub device_image_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct RectNorm {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct PointNorm {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DetectionTarget {
    Frame,
    Orientation,
    Strip,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DetectionStatus {
    Ok,
    NoDetection,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DecisionSource {
    Manual,
    AutoProposal,
    AcceptedProposal,
    CorrectedProposal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionReason {
    MissedFrame,
    BadCrop,
    WrongOrientation,
    LowConfidence,
    ScannerMisalignment,
    OverlapOrOcclusion,
    Other,
}
