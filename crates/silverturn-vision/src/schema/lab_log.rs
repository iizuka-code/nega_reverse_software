use serde::{Deserialize, Serialize};

use super::common::{CorrectionReason, ImageRef, ProducerInfo, SchemaVersion, WorkflowIds};
use super::decision::AppliedDecision;
use super::detection::DetectionProposal;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LabCorrectionLog {
    pub schema_version: SchemaVersion,
    pub record_type: LabRecordType,
    pub image: ImageRef,
    pub workflow: WorkflowIds,
    pub operator_action_id: String,
    pub created_at_utc: String,
    pub source_vision_run_id: Option<String>,
    pub accepted_as_is: bool,
    pub correction_reason: Option<CorrectionReason>,
    pub final_decision: AppliedDecision,
    pub correction: Option<CorrectionDelta>,
    pub free_text_note: Option<String>,
    pub producer: Option<ProducerInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LabRecordType {
    OperatorCorrection,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CorrectionDelta {
    pub original_proposal: DetectionProposal,
    pub operator_changes: OperatorChanges,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct OperatorChanges {
    pub frame_bounds_changed: bool,
    pub orientation_changed: bool,
    pub frame_index_changed: bool,
}
