use crate::schema::DatasetEvent;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub trait DatasetSink: Send + Sync {
    fn record_event(&self, event: &DatasetEvent) -> Result<(), DatasetSinkError>;
}

#[derive(Debug, Clone)]
pub struct FileDatasetSink {
    root_dir: PathBuf,
}

impl FileDatasetSink {
    pub fn new(root_dir: impl Into<PathBuf>) -> Self {
        Self {
            root_dir: root_dir.into(),
        }
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    fn session_dir(&self, session_id: &str) -> PathBuf {
        self.root_dir.join(session_id)
    }

    fn events_path(&self, session_id: &str) -> PathBuf {
        self.session_dir(session_id).join("events.jsonl")
    }

    fn ensure_session_layout(&self, session_id: &str) -> Result<(), DatasetSinkError> {
        validate_session_id(session_id)?;

        let session_dir = self.session_dir(session_id);
        let artifacts_dir = session_dir.join("artifacts");
        fs::create_dir_all(&artifacts_dir).map_err(DatasetSinkError::Io)?;
        Ok(())
    }
}

impl DatasetSink for FileDatasetSink {
    fn record_event(&self, event: &DatasetEvent) -> Result<(), DatasetSinkError> {
        self.ensure_session_layout(&event.session_id)?;

        let path = self.events_path(&event.session_id);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(DatasetSinkError::Io)?;

        serde_json::to_writer(&mut file, event).map_err(DatasetSinkError::Serialize)?;
        file.write_all(b"\n").map_err(DatasetSinkError::Io)?;
        file.flush().map_err(DatasetSinkError::Io)?;
        Ok(())
    }
}

fn validate_session_id(session_id: &str) -> Result<(), DatasetSinkError> {
    if session_id.trim().is_empty() {
        return Err(DatasetSinkError::InvalidPath(
            "session_id must not be empty or whitespace".into(),
        ));
    }
    if session_id.contains('/') || session_id.contains('\\') {
        return Err(DatasetSinkError::InvalidPath(
            "session_id must not contain path separators".into(),
        ));
    }
    if session_id.contains("..") {
        return Err(DatasetSinkError::InvalidPath(
            "session_id must not contain '..'".into(),
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub enum DatasetSinkError {
    Io(std::io::Error),
    Serialize(serde_json::Error),
    InvalidPath(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{DatasetEvent, DatasetEventKind, DatasetMode, SessionStartedEvent};
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time went backwards")
            .as_nanos();
        std::env::temp_dir().join(format!("silverturn_dataset_test_{}_{}", name, nanos))
    }

    fn session_started_event(session_id: &str, event_id: &str) -> DatasetEvent {
        DatasetEvent {
            schema_version: 1,
            event_id: event_id.into(),
            session_id: session_id.into(),
            created_at_utc: "2026-03-17T00:00:00Z".into(),
            mode: DatasetMode::Lab,
            image_id: None,
            kind: DatasetEventKind::SessionStarted(SessionStartedEvent {
                operator_id: None,
                scanner_id: None,
                scanner_setup_id: None,
                app_version: Some("test".into()),
                notes: None,
            }),
        }
    }

    #[test]
    fn record_event_creates_events_file_and_artifacts_dir() {
        let root = temp_root("create_layout");
        let sink = FileDatasetSink::new(&root);
        let event = session_started_event("sess_test_01", "evt_01");

        sink.record_event(&event)
            .expect("record_event should succeed");

        let session_dir = root.join("sess_test_01");
        assert!(session_dir.join("events.jsonl").exists());
        assert!(session_dir.join("artifacts").is_dir());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn two_record_event_calls_append_two_jsonl_lines() {
        let root = temp_root("append_lines");
        let sink = FileDatasetSink::new(&root);

        sink.record_event(&session_started_event("sess_test_02", "evt_01"))
            .expect("first record_event should succeed");
        sink.record_event(&session_started_event("sess_test_02", "evt_02"))
            .expect("second record_event should succeed");

        let contents = fs::read_to_string(root.join("sess_test_02").join("events.jsonl"))
            .expect("should read events.jsonl");
        assert_eq!(contents.lines().count(), 2);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_session_id_returns_invalid_path() {
        let root = temp_root("invalid_session");
        let sink = FileDatasetSink::new(&root);

        for bad in ["", "   ", "a/b", "a\\b", "..", "sess..01"] {
            let err = sink
                .record_event(&session_started_event(bad, "evt_bad"))
                .expect_err("invalid session id should fail");
            assert!(matches!(err, DatasetSinkError::InvalidPath(_)));
        }

        let _ = fs::remove_dir_all(root);
    }
}
