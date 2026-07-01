use crate::render::types::CacheKey;
use crate::ImageBuffer;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[derive(Debug)]
pub struct TileCache {
    entries: HashMap<CacheKey, Arc<ImageBuffer>>,
    order: VecDeque<CacheKey>,
    byte_budget: usize,
    used_bytes: usize,
}

impl TileCache {
    pub fn new(byte_budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            byte_budget,
            used_bytes: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<Arc<ImageBuffer>> {
        let value = self.entries.get(key).cloned();
        if value.is_some() {
            self.touch(key);
        }
        value
    }

    pub fn insert(&mut self, key: CacheKey, image: Arc<ImageBuffer>) {
        if let Some(previous) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(previous.memory_bytes());
            self.order.retain(|candidate| candidate != &key);
        }

        self.used_bytes = self.used_bytes.saturating_add(image.memory_bytes());
        self.entries.insert(key, image);
        self.order.push_back(key);
        self.trim_to_budget();
    }

    pub fn remove_matching(&mut self, predicate: impl Fn(&CacheKey) -> bool) {
        let mut removed_bytes = 0usize;
        self.entries.retain(|key, image| {
            let keep = !predicate(key);
            if !keep {
                removed_bytes = removed_bytes.saturating_add(image.memory_bytes());
            }
            keep
        });
        self.order.retain(|key| !predicate(key));
        self.used_bytes = self.used_bytes.saturating_sub(removed_bytes);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.used_bytes = 0;
    }

    fn touch(&mut self, key: &CacheKey) {
        self.order.retain(|candidate| candidate != key);
        self.order.push_back(*key);
    }

    fn trim_to_budget(&mut self) {
        while self.used_bytes > self.byte_budget {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(image) = self.entries.remove(&oldest) {
                self.used_bytes = self.used_bytes.saturating_sub(image.memory_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{EditRecipe, RenderKind, RenderStage, RollProfile};

    fn key(tile_x: u32) -> CacheKey {
        CacheKey {
            source_revision: 1,
            render_kind: RenderKind::Proxy,
            stage: RenderStage::DisplayTile,
            roll_profile_hash: RollProfile::default().stable_hash(),
            recipe_hash: EditRecipe::default().stable_hash(),
            mip_level: 0,
            tile_xy: Some((tile_x, 0)),
        }
    }

    #[test]
    fn cache_evicts_oldest_entry_when_budget_is_exceeded() {
        let mut cache = TileCache::new(ImageBuffer::new(8, 8).memory_bytes() * 2);

        cache.insert(key(0), Arc::new(ImageBuffer::new(8, 8)));
        cache.insert(key(1), Arc::new(ImageBuffer::new(8, 8)));
        cache.insert(key(2), Arc::new(ImageBuffer::new(8, 8)));

        assert!(cache.get(&key(0)).is_none());
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_some());
    }
}
