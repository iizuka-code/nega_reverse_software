use serde::{Deserialize, Serialize};
use silverturn_vision::schema::detection::DetectionResult;
use silverturn_vision::schema::lab_log::LabCorrectionLog;
use silverturn_vision::schema::product_log::ProductVisionLog;

pub type SchemaVersion = u32;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DatasetMode {
    Product,
    Lab,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DatasetEvent {
    pub schema_version: SchemaVersion,
    pub event_id: String,
    pub session_id: String,
    pub created_at_utc: String,
    pub mode: DatasetMode,
    pub image_id: Option<String>,
    pub kind: DatasetEventKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum DatasetEventKind {
    SessionStarted(SessionStartedEvent),
    DetectionRecorded(DetectionRecordedEvent),
    ProductDecisionRecorded(ProductDecisionRecordedEvent),
    CorrectionRecorded(CorrectionRecordedEvent),
    ExportRecorded(ExportRecordedEvent),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionStartedEvent {
    pub operator_id: Option<String>,
    pub scanner_id: Option<String>,
    pub scanner_setup_id: Option<String>,
    pub app_version: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DetectionRecordedEvent {
    pub source_image: SourceImageRef,
    pub detection: DetectionResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductDecisionRecordedEvent {
    pub source_image: SourceImageRef,
    pub product_log: ProductVisionLog,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CorrectionRecordedEvent {
    pub source_image: SourceImageRef,
    pub correction: LabCorrectionLog,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExportRecordedEvent {
    pub source_image: SourceImageRef,
    pub export: ExportSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceImageRef {
    pub path: String,
    pub file_size_bytes: u64,
    pub modified_at_utc: String,
    pub hash: Option<SourceFileHash>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceFileHash {
    pub algorithm: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArtifactRef {
    pub artifact_type: String,
    pub relative_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExportSummary {
    pub export_id: Option<String>,
    pub output_path: String,
    pub format: String,
    pub success: bool,
    pub artifact_refs: Vec<ArtifactRef>,
}
