//! What the app makes of tiles and paths, under a budget.
//!
//! The tiles and paths as they were sent live in the frames, and the decoder
//! keeps them within the limits of the wire. Textures are another matter: one
//! small mask painted in a thousand colours is a thousand textures, so what
//! the host sends does not bound them. This store does.

use std::{collections::HashMap, hash::Hash};

/// Textures or built outlines by key. Put [`Shown::epoch`](crate::Shown::epoch)
/// into the key: ids start over with every epoch.
#[derive(Debug)]
pub struct Textures<K, V> {
    entries: HashMap<K, Entry<V>>,
    budget: usize,
    bytes: usize,
    /// Counts painted pictures.
    picture: u64,
    /// The last picture that left nothing to evict; asking again would search
    /// every entry for nothing.
    full: u64,
    evicted: Vec<V>,
}

#[derive(Debug)]
struct Entry<V> {
    value: V,
    bytes: usize,
    used: u64,
}

impl<K: Eq + Hash + Clone, V> Textures<K, V> {
    /// `budget` is the bytes of everything held, what is on the screen
    /// included.
    pub fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            budget,
            bytes: 0,
            picture: 1,
            full: 0,
            evicted: Vec::new(),
        }
    }

    /// Call before a picture is painted: what the last one used may go now.
    pub fn next_picture(&mut self) {
        self.picture += 1;
    }

    /// The entry for `key`, made with `make` if it is not there. `None` when
    /// this picture alone fills the budget: leave the operation out. `make` is
    /// then not called.
    pub fn get_or_make(&mut self, key: K, bytes: usize, make: impl FnOnce() -> V) -> Option<&V> {
        if !self.contains(&key) && self.make_room(bytes) {
            self.put(key.clone(), bytes, make());
        }
        self.get(&key)
    }

    /// The entry for `key`, if it is there. This picture uses it.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let entry = self.entries.get_mut(key)?;
        entry.used = self.picture;
        Some(&entry.value)
    }

    /// Takes what was made elsewhere, as if the last picture had used it. False
    /// when there is no room.
    pub fn insert(&mut self, key: K, bytes: usize, value: V) -> bool {
        self.remove(&key);
        let fits = self.make_room(bytes);
        if fits {
            self.put(key, bytes, value);
        } else {
            self.evicted.push(value);
        }
        fits
    }

    fn put(&mut self, key: K, bytes: usize, value: V) {
        self.bytes += bytes;
        let used = self.picture;
        self.entries.insert(key, Entry { value, bytes, used });
    }

    /// Whether `bytes` fit, without what this picture has not used if need be.
    fn make_room(&mut self, bytes: usize) -> bool {
        if !self.has_room(bytes) && self.full != self.picture {
            self.evict(bytes);
        }
        let fits = self.has_room(bytes);
        if !fits {
            self.full = self.picture;
        }
        fits
    }

    /// Whether `key` can be had without making it.
    pub fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    fn has_room(&self, bytes: usize) -> bool {
        self.bytes.saturating_add(bytes) <= self.budget
    }

    /// Makes room for `bytes`, and for a quarter of the budget more so the next
    /// new entry does not search again. The longest unused go first; what this
    /// picture uses stays.
    fn evict(&mut self, bytes: usize) {
        let mut old: Vec<(u64, K)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.used < self.picture)
            .map(|(key, entry)| (entry.used, key.clone()))
            .collect();
        old.sort_unstable_by_key(|(used, _)| *used);
        let goal = (self.budget - self.budget / 4).saturating_sub(bytes);
        for (_, key) in old {
            if self.bytes <= goal {
                break;
            }
            self.remove(&key);
        }
    }

    fn remove(&mut self, key: &K) {
        if let Some(entry) = self.entries.remove(key) {
            self.bytes -= entry.bytes;
            self.evicted.push(entry.value);
        }
    }

    /// Lets go of what does not match, such as another epoch.
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        let gone: Vec<K> = self
            .entries
            .keys()
            .filter(|key| !keep(key))
            .cloned()
            .collect();
        for key in &gone {
            self.remove(key);
        }
    }

    /// What is no longer held, to be released where textures are released.
    /// Call it after every picture.
    pub fn take_evicted(&mut self) -> Vec<V> {
        std::mem::take(&mut self.evicted)
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
