use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Session-local identifier for an imported image.
///
/// This is intentionally not a UUID and not a filesystem path. It is a stable
/// key inside one loaded SilverTurn session so UI layers can stop treating
/// `PathBuf` as the primary identity.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
pub struct ImageId(u64);

impl ImageId {
    pub fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub fn get(self) -> u64 {
        self.0
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRecord {
    pub id: ImageId,
    pub path: PathBuf,
    pub source_revision: u128,
    pub session_index: usize,
    pub file_size_bytes: Option<u64>,
    pub modified_unix_nanos: Option<u128>,
}

impl ImageRecord {
    pub fn from_path(id: ImageId, session_index: usize, path: PathBuf) -> Self {
        let metadata = std::fs::metadata(&path).ok();
        let file_size_bytes = metadata.as_ref().map(|meta| meta.len());
        let modified_unix_nanos = metadata
            .as_ref()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_nanos());

        Self {
            id,
            source_revision: source_revision_key(&path, file_size_bytes, modified_unix_nanos),
            path,
            session_index,
            file_size_bytes,
            modified_unix_nanos,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageStore {
    records: Vec<ImageRecord>,
    selected_id: Option<ImageId>,
}

impl ImageStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_paths(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let mut store = Self::new();
        store.replace_paths(paths);
        store
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.selected_id = None;
    }

    pub fn replace_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.records = paths
            .into_iter()
            .enumerate()
            .map(|(index, path)| {
                ImageRecord::from_path(ImageId::new(index as u64 + 1), index, path)
            })
            .collect();
        self.selected_id = self.records.first().map(|record| record.id);
    }

    pub fn insert_path(&mut self, path: PathBuf) -> ImageId {
        if let Some(id) = self.id_for_path(&path) {
            return id;
        }
        let next_raw = self
            .records
            .iter()
            .map(|record| record.id.as_u64())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let id = ImageId::new(next_raw);
        let session_index = self.records.len();
        self.records
            .push(ImageRecord::from_path(id, session_index, path));
        if self.selected_id.is_none() {
            self.selected_id = Some(id);
        }
        id
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn records(&self) -> &[ImageRecord] {
        &self.records
    }

    pub fn iter(&self) -> impl Iterator<Item = &ImageRecord> {
        self.records.iter()
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.records.iter().map(|record| record.path.as_path())
    }

    pub fn selected_id(&self) -> Option<ImageId> {
        self.selected_id
    }

    pub fn selected_record(&self) -> Option<&ImageRecord> {
        let selected_id = self.selected_id?;
        self.record(selected_id)
    }

    pub fn selected_path(&self) -> Option<&Path> {
        self.selected_record().map(|record| record.path.as_path())
    }

    pub fn selected_index(&self) -> Option<usize> {
        let selected_id = self.selected_id?;
        self.index_of(selected_id)
    }

    pub fn record(&self, id: ImageId) -> Option<&ImageRecord> {
        self.records.iter().find(|record| record.id == id)
    }

    pub fn get(&self, id: ImageId) -> Option<&ImageRecord> {
        self.record(id)
    }

    pub fn get_mut(&mut self, id: ImageId) -> Option<&mut ImageRecord> {
        self.records.iter_mut().find(|record| record.id == id)
    }

    pub fn id_at(&self, index: usize) -> Option<ImageId> {
        self.records.get(index).map(|record| record.id)
    }

    pub fn index_of(&self, id: ImageId) -> Option<usize> {
        self.records.iter().position(|record| record.id == id)
    }

    pub fn id_for_path(&self, path: &Path) -> Option<ImageId> {
        self.records
            .iter()
            .find(|record| record.path == path)
            .map(|record| record.id)
    }

    pub fn path_for_id(&self, id: ImageId) -> Option<&Path> {
        self.record(id).map(|record| record.path.as_path())
    }

    pub fn select_id(&mut self, id: ImageId) -> Option<&ImageRecord> {
        self.record(id)?;
        self.selected_id = Some(id);
        self.selected_record()
    }

    pub fn select_index(&mut self, index: usize) -> Option<ImageId> {
        let id = self.id_at(index)?;
        self.selected_id = Some(id);
        Some(id)
    }

    pub fn select_path(&mut self, path: &Path) -> Option<ImageId> {
        let id = self
            .records
            .iter()
            .find(|record| record.path == path)
            .map(|record| record.id)?;
        self.selected_id = Some(id);
        Some(id)
    }
}

fn source_revision_key(
    path: &Path,
    file_size_bytes: Option<u64>,
    modified_unix_nanos: Option<u128>,
) -> u128 {
    let mut first = DefaultHasher::new();
    path.hash(&mut first);
    file_size_bytes.hash(&mut first);
    modified_unix_nanos.hash(&mut first);

    let mut second = DefaultHasher::new();
    modified_unix_nanos.hash(&mut second);
    file_size_bytes.hash(&mut second);
    path.hash(&mut second);

    ((first.finish() as u128) << 64) | second.finish() as u128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_store_assigns_session_local_ids_in_order() {
        let store = ImageStore::from_paths([
            PathBuf::from("roll/frame_001.rw2"),
            PathBuf::from("roll/frame_002.rw2"),
            PathBuf::from("roll/frame_003.rw2"),
        ]);

        let ids: Vec<u64> = store
            .records()
            .iter()
            .map(|record| record.id.as_u64())
            .collect();

        assert_eq!(ids, vec![1, 2, 3]);
        assert_eq!(store.selected_index(), Some(0));
    }

    #[test]
    fn image_store_selection_round_trips_between_index_id_and_path() {
        let mut store = ImageStore::from_paths([
            PathBuf::from("a.dng"),
            PathBuf::from("b.dng"),
            PathBuf::from("c.dng"),
        ]);

        let selected = store.select_index(2).expect("id at index");

        assert_eq!(selected.as_u64(), 3);
        assert_eq!(store.selected_id(), Some(selected));
        assert_eq!(store.selected_index(), Some(2));
        assert_eq!(store.selected_path(), Some(Path::new("c.dng")));
        assert_eq!(store.index_of(selected), Some(2));
        assert_eq!(store.id_for_path(Path::new("c.dng")), Some(selected));
        assert_eq!(store.path_for_id(selected), Some(Path::new("c.dng")));
        assert_eq!(
            store.get(selected).map(|record| record.path.as_path()),
            Some(Path::new("c.dng"))
        );
    }

    #[test]
    fn image_store_insert_path_reuses_existing_path_id() {
        let mut store = ImageStore::new();
        let first = store.insert_path(PathBuf::from("frame_001.rw2"));
        let again = store.insert_path(PathBuf::from("frame_001.rw2"));
        let second = store.insert_path(PathBuf::from("frame_002.rw2"));

        assert_eq!(first, again);
        assert_ne!(first, second);
        assert_eq!(store.len(), 2);
        assert_eq!(store.selected_id(), Some(first));
        assert_eq!(
            store
                .iter()
                .map(|record| record.id.get())
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn image_store_keeps_duplicate_paths_as_distinct_records() {
        let duplicate = PathBuf::from("same.rw2");
        let store = ImageStore::from_paths([duplicate.clone(), duplicate]);

        assert_eq!(store.len(), 2);
        assert_ne!(store.records()[0].id, store.records()[1].id);
        assert_eq!(store.records()[0].path, store.records()[1].path);
    }

    #[test]
    fn image_store_replace_paths_resets_stale_selection() {
        let mut store =
            ImageStore::from_paths([PathBuf::from("old_1.rw2"), PathBuf::from("old_2.rw2")]);
        store.select_index(1);

        store.replace_paths([PathBuf::from("new_1.rw2")]);

        assert_eq!(store.len(), 1);
        assert_eq!(store.selected_index(), Some(0));
        assert_eq!(store.selected_path(), Some(Path::new("new_1.rw2")));
    }

    #[test]
    fn image_store_source_revision_changes_with_metadata_inputs() {
        let path = Path::new("roll/frame_001.dng");

        assert_ne!(
            source_revision_key(path, Some(100), Some(1)),
            source_revision_key(path, Some(101), Some(1))
        );
        assert_ne!(
            source_revision_key(path, Some(100), Some(1)),
            source_revision_key(path, Some(100), Some(2))
        );
    }
}
