use crate::TileKey;
use std::collections::HashMap;

struct Entry<V> {
    value: V,
    bytes: u64,
    /// Monotonic use counter: the smallest is the least recently used.
    tick: u64,
    /// Frame the entry was last used in.
    frame: u64,
}

/// LRU cache bounded by bytes. Entries used in the current frame (since [`begin_frame`](Self::begin_frame))
/// are never evicted, so one frame that needs more than the budget runs over it instead of
/// dropping tiles it is about to draw; the next frame shrinks back.
pub struct TileCache<V> {
    map: HashMap<TileKey, Entry<V>>,
    budget: u64,
    used: u64,
    tick: u64,
    frame: u64,
}

impl<V> TileCache<V> {
    pub fn new(budget_bytes: u64) -> Self {
        Self { map: HashMap::new(), budget: budget_bytes, used: 0, tick: 0, frame: 0 }
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    /// Takes effect at the next insert or [`trim`](Self::trim).
    pub fn set_budget(&mut self, budget_bytes: u64) {
        self.budget = budget_bytes;
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn used_bytes(&self) -> u64 {
        self.used
    }

    pub fn contains(&self, key: &TileKey) -> bool {
        self.map.contains_key(key)
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Mark `key` used in this frame; `false` when it is not cached.
    pub fn touch(&mut self, key: &TileKey) -> bool {
        self.tick += 1;
        match self.map.get_mut(key) {
            Some(e) => {
                e.tick = self.tick;
                e.frame = self.frame;
                true
            }
            None => false,
        }
    }

    pub fn get(&self, key: &TileKey) -> Option<&V> {
        self.map.get(key).map(|e| &e.value)
    }

    /// Insert (replacing any entry under `key`), count it as used now, then evict the least
    /// recently used entries of earlier frames until the budget holds.
    pub fn insert(&mut self, key: TileKey, value: V, bytes: u64) {
        self.tick += 1;
        if let Some(old) = self.map.insert(key, Entry { value, bytes, tick: self.tick, frame: self.frame }) {
            self.used -= old.bytes;
        }
        self.used += bytes;
        self.trim();
    }

    /// Evict down to the budget, sparing the current frame's entries.
    pub fn trim(&mut self) {
        while self.used > self.budget {
            let victim = self.map.iter().filter(|(_, e)| e.frame != self.frame).min_by_key(|(_, e)| e.tick).map(|(k, _)| *k);
            let Some(key) = victim else { break };
            if let Some(e) = self.map.remove(&key) {
                self.used -= e.bytes;
            }
        }
    }

    /// Drop every entry `keep` refuses, whatever the budget says.
    pub fn retain(&mut self, keep: impl Fn(&TileKey) -> bool) {
        let used = &mut self.used;
        self.map.retain(|key, e| {
            let stays = keep(key);
            if !stays {
                *used -= e.bytes;
            }
            stays
        });
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.used = 0;
    }
}
