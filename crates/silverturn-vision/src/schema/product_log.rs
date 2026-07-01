use serde::{Deserialize, Serialize};

use super::common::{ImageRef, ProducerInfo, SchemaVersion, WorkflowIds};
use super::decision::AppliedDecision;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProductVisionLog {
    pub schema_version: SchemaVersion,
    pub record_type: ProductRecordType,
    pub image: ImageRef,
    pub workflow: WorkflowIds,
    pub created_at_utc: String,
    pub vision_run_id: Option<String>,
    pub detector_id: Option<String>,
    pub detector_version: Option<String>,
    pub accepted_as_is: Option<bool>,
    pub confidence: Option<f32>,
    pub final_decision: AppliedDecision,
    pub producer: Option<ProducerInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProductRecordType {
    ProductVisionLog,
}
