pub mod schema;
pub mod sink;

pub use schema::{
    ArtifactRef, CorrectionRecordedEvent, DatasetEvent, DatasetEventKind, DatasetMode,
    DetectionRecordedEvent, ExportRecordedEvent, ExportSummary, ProductDecisionRecordedEvent,
    SessionStartedEvent, SourceFileHash, SourceImageRef,
};
pub use sink::{DatasetSink, DatasetSinkError, FileDatasetSink};
