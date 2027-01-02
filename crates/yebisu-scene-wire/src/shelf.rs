//! What the client holds, as the encoder knows it: one wire id per content,
//! and the least recently used content leaves first.

use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasher, Hash, RandomState},
    sync::{Arc, Weak},
};

use crate::{Error, PathShape, Result, Tile, error::at_most, message::Dropped};

/// Weak links from ids of the host are dropped above this many per item.
const SOURCES_PER_ITEM: usize = 4;
const MIN_SOURCES: usize = 1024;

pub(crate) trait Weight {
    const NAME: &'static str;
    fn weight(&self) -> usize;
}

impl Weight for Tile {
    const NAME: &'static str = "tiles";
    fn weight(&self) -> usize {
        self.bytes().len()
    }
}

impl Weight for PathShape {
    const NAME: &'static str = "paths";
    fn weight(&self) -> usize {
        self.segment_count()
    }
}

struct Item<T> {
    value: Arc<T>,
    hash: u64,
    /// The last frame that used it.
    used: u32,
}

pub(crate) struct Shelf<T> {
    items: HashMap<u32, Item<T>>,
    by_hash: HashMap<u64, u32>,
    /// Finds an item without hashing it again. The host may use an id for
    /// something else later, so the pointer has to match as well.
    by_source: HashMap<u32, (Weak<T>, u32)>,
    hasher: RandomState,
    last_id: u32,
    weight: usize,
    max_count: usize,
    max_weight: usize,
}

/// One item of a new scene: where it is, or that it has to be sent.
struct Wanted<T> {
    source: u32,
    value: Arc<T>,
    known: Option<u32>,
    hash: Option<u64>,
}

impl<T: Eq + Hash + Weight> Shelf<T> {
    pub fn new(max_count: usize, max_weight: usize) -> Self {
        Self {
            items: HashMap::new(),
            by_hash: HashMap::new(),
            by_source: HashMap::new(),
            hasher: RandomState::new(),
            last_id: 0,
            weight: 0,
            max_count,
            max_weight,
        }
    }

    pub fn get(&self, id: u32) -> Option<&T> {
        self.items.get(&id).map(|item| item.value.as_ref())
    }

    /// Finds the content of a scene and what has to leave for the rest.
    /// `kept` is asked only then, and names what must stay.
    pub fn plan<'a>(
        &self,
        content: impl Iterator<Item = (u32, &'a Arc<T>)>,
        kept: impl FnOnce() -> HashSet<u32>,
    ) -> Result<Plan<T>>
    where
        T: 'a,
    {
        let wanted: Vec<_> = content.map(|(id, value)| self.find(id, value)).collect();
        // The same new content under two ids counts and goes once.
        let mut fresh: HashMap<u64, usize> = HashMap::new();
        for want in wanted.iter().filter(|want| want.known.is_none()) {
            if let Some(hash) = want.hash {
                fresh.insert(hash, want.value.weight());
            }
        }
        let (count, weight) = (fresh.len(), fresh.values().sum());
        let ids = u32::try_from(count).ok();
        if ids.and_then(|ids| self.last_id.checked_add(ids)).is_none() {
            return Err(Error::Range("next id"));
        }
        let mut dropped = Vec::new();
        if self.items.len() + count > self.max_count || self.weight + weight > self.max_weight {
            let mut kept = kept();
            kept.extend(wanted.iter().filter_map(|want| want.known));
            dropped = self.leaving(&kept, count, weight)?;
        }
        Ok(Plan { wanted, dropped })
    }

    /// Carries out a plan made since the last change. New ids ascend.
    pub fn commit(&mut self, plan: Plan<T>, frame: u32) -> Placed {
        for id in &plan.dropped {
            self.remove(*id);
        }
        let mut placed = Placed {
            dropped: plan.dropped,
            ..Placed::default()
        };
        for want in plan.wanted {
            // The second of two equal new ones finds the first.
            let known = want.known.or_else(|| self.same_as(&want.value, want.hash?));
            let id = known.unwrap_or_else(|| {
                let id = self.add(&want, frame);
                placed.fresh.push(id);
                id
            });
            if let Some(item) = self.items.get_mut(&id) {
                item.used = frame;
            }
            self.by_source
                .insert(want.source, (Arc::downgrade(&want.value), id));
            placed.ids.insert(want.source, id);
        }
        if self.by_source.len() > MIN_SOURCES + SOURCES_PER_ITEM * self.items.len() {
            self.by_source.clear();
        }
        placed
    }

    fn find(&self, source: u32, value: &Arc<T>) -> Wanted<T> {
        let linked = self.by_source.get(&source).and_then(|(weak, id)| {
            let same = std::ptr::eq(Weak::as_ptr(weak), Arc::as_ptr(value));
            (same && self.items.contains_key(id)).then_some(*id)
        });
        let hash = linked.is_none().then(|| self.hasher.hash_one(value));
        Wanted {
            source,
            value: value.clone(),
            known: linked.or_else(|| self.same_as(value, hash?)),
            hash,
        }
    }

    fn same_as(&self, value: &T, hash: u64) -> Option<u32> {
        let id = self.by_hash.get(&hash)?;
        (*self.items.get(id)?.value == *value).then_some(*id)
    }

    fn add(&mut self, want: &Wanted<T>, frame: u32) -> u32 {
        self.last_id += 1;
        let id = self.last_id;
        let hash = want.hash.unwrap_or_default();
        self.by_hash.insert(hash, id);
        self.weight += want.value.weight();
        self.items.insert(
            id,
            Item {
                value: want.value.clone(),
                hash,
                used: frame,
            },
        );
        id
    }

    fn remove(&mut self, id: u32) {
        if let Some(item) = self.items.remove(&id) {
            self.weight -= item.value.weight();
            if self.by_hash.get(&item.hash) == Some(&id) {
                self.by_hash.remove(&item.hash);
            }
        }
    }

    /// The least recently used ids that make room for `count` more items, and
    /// a quarter of the shelf besides, so this is not needed every frame.
    fn leaving(&self, kept: &HashSet<u32>, count: usize, weight: usize) -> Result<Vec<u32>> {
        let mut candidates: Vec<_> = self
            .items
            .iter()
            .filter(|(id, _)| !kept.contains(id))
            .map(|(id, item)| (item.used, *id, item.value.weight()))
            .collect();
        candidates.sort_unstable();
        let (mut items, mut total) = (self.items.len() + count, self.weight + weight);
        let mut leaving = Vec::new();
        for (_, id, own_weight) in candidates {
            if items <= self.max_count / 4 * 3 && total <= self.max_weight / 4 * 3 {
                break;
            }
            leaving.push(id);
            items -= 1;
            total -= own_weight;
        }
        at_most(T::NAME, items, self.max_count)?;
        at_most(T::NAME, total, self.max_weight)?;
        Ok(leaving)
    }
}

/// What [`Shelf::commit`] will do.
pub(crate) struct Plan<T> {
    wanted: Vec<Wanted<T>>,
    dropped: Vec<u32>,
}

/// What [`Shelf::commit`] did.
#[derive(Default)]
pub(crate) struct Placed {
    pub ids: HashMap<u32, u32>,
    pub fresh: Vec<u32>,
    pub dropped: Vec<u32>,
}

impl Dropped {
    pub fn of(tiles: &Placed, paths: &Placed) -> Self {
        Self {
            tiles: tiles.dropped.clone(),
            paths: paths.dropped.clone(),
        }
    }
}
