use serde::{Deserialize, Serialize};

use super::common::{DecisionSource, RectNorm};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppliedDecision {
    pub decision_source: DecisionSource,
    pub frame_bounds_norm: Option<RectNorm>,
    pub rotation_deg: Option<i16>,
    pub mirrored: Option<bool>,
    pub frame_index: Option<u32>,
}
