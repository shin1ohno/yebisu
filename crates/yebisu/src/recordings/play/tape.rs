//! The segments of one terminal that are on this iPad, for the player, and the
//! stretches that are not.
use super::{Hole, HoleWhy};
use crate::recordings::{shared::Shared, store::Store};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};
use yebisu_recall::{
    Error, Result,
    model::{HostId, Moment, TerminalUid},
    replay::{Damage, DamageKind, Source},
    segment::{Head, Segment, read_head},
    sync::FileName,
};

/// Bytes of the file that hold most heads.
const HEAD: u64 = 64 << 10;
/// The longest head, with room for what is around it.
const MAX_HEAD: u64 = (1 << 20) + 64;
/// Segments unpacked at once, and the bytes of them beside the newest one.
const KEPT: usize = 4;
const KEPT_BYTES: u64 = 20 << 20;

/// A segment the host has, by its times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) index: u32,
    pub(super) from: Moment,
    pub(super) to: Moment,
    pub(super) held: bool,
    /// Nothing that reads will come: it is damaged on the host, or only a newer
    /// app reads it.
    pub(super) useless: bool,
}

pub(super) fn list(store: &Store, id: HostId, uid: TerminalUid) -> Vec<Listed> {
    let listed = store.with(id, |shelf| {
        let terminal = shelf.catalog.terminals.get(&uid)?;
        let one = |(index, item): (&u32, &crate::recordings::store::catalog::Item)| Listed {
            index: *index,
            from: item.from,
            to: item.to,
            held: item.is_open(),
            useless: item.newer || (!item.held() && item.is_given_up()),
        };
        Some(terminal.segments.iter().map(one).collect())
    });
    listed.flatten().unwrap_or_default()
}

pub(super) struct Tape {
    shared: Arc<Shared>,
    store: Arc<Store>,
    id: HostId,
    uid: TerminalUid,
    heads: Vec<Head>,
    /// The newest last.
    cache: VecDeque<(u32, u64, Arc<Segment>)>,
    /// Segments that did not read since somebody asked. They may be here again
    /// before the list is looked at.
    dropped: Vec<u32>,
}

impl Tape {
    /// Reads the heads of all segments that are here, but for those `before`
    /// had. One that does not read is dropped, and comes again.
    pub(super) fn new(
        shared: &Arc<Shared>,
        store: &Arc<Store>,
        id: HostId,
        uid: TerminalUid,
        listed: &[Listed],
        before: Option<Self>,
    ) -> Self {
        let (known, cache) = match before {
            Some(tape) => (tape.heads, tape.cache),
            None => (Vec::new(), VecDeque::new()),
        };
        let mut known: BTreeMap<u32, Head> =
            known.into_iter().map(|head| (head.index, head)).collect();
        let mut heads: Vec<Head> = Vec::with_capacity(listed.len());
        let mut dropped = Vec::new();
        for one in listed.iter().filter(|one| one.held) {
            let index = one.index;
            let head = match known.remove(&index) {
                Some(head) => Some(head),
                None => {
                    let name = FileName::Segment { uid, index };
                    let head = head(store, id, &name);
                    if let Err(error) = &head
                        && shared.unread(store, id, &name, error)
                    {
                        dropped.push(index);
                    }
                    head.ok()
                }
            };
            // The player takes only what fits together. A host that says
            // otherwise is not worth more.
            let fits = |head: &Head| {
                head.uid == uid
                    && head.host == id
                    && head.index == index
                    && heads.last().is_none_or(|last| {
                        last.last.seq <= head.first.seq && last.last.at <= head.first.at
                    })
            };
            heads.extend(head.filter(fits));
        }
        Self {
            shared: Arc::clone(shared),
            store: Arc::clone(store),
            id,
            uid,
            heads,
            cache,
            dropped,
        }
    }

    pub(super) fn take_dropped(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.dropped)
    }
}

impl Tape {
    /// Everything it has, for the next one; this one is empty then.
    pub(super) fn take(&mut self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            store: Arc::clone(&self.store),
            id: self.id,
            uid: self.uid,
            heads: std::mem::take(&mut self.heads),
            cache: std::mem::take(&mut self.cache),
            dropped: Vec::new(),
        }
    }
}

fn head(store: &Store, id: HostId, name: &FileName) -> crate::Result<Head> {
    let file = store.open_file(id, name)?;
    let start = |len: u64| file.read_at(0, usize::try_from(len.min(file.len())).unwrap_or(0));
    match read_head(&start(HEAD)?) {
        Ok((head, _)) => Ok(head),
        Err(_) => Ok(read_head(&start(MAX_HEAD)?)?.0),
    }
}

/// Bytes of a segment in memory, near enough.
fn weight(segment: &Segment) -> u64 {
    let head = segment.head();
    let last = head.keys.last().map_or(0, |key| key.offset);
    last.max(head.raw_bytes)
}

impl Source for Tape {
    fn heads(&self) -> &[Head] {
        &self.heads
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        let head = self.heads.get(index);
        let index = head.ok_or(Error::Invalid("segment number"))?.index;
        if let Some(at) = self.cache.iter().position(|(one, ..)| *one == index)
            && let Some(kept) = self.cache.remove(at)
        {
            let segment = Arc::clone(&kept.2);
            self.cache.push_back(kept);
            return Ok(segment);
        }
        let name = FileName::Segment {
            uid: self.uid,
            index,
        };
        let segment = self.shared.segment(&self.store, self.id, &name);
        let segment = segment.map_err(|_| {
            self.dropped.push(index);
            Error::Invalid("stored segment")
        })?;
        let segment = Arc::new(segment);
        let weight = weight(&segment);
        self.cache.push_back((index, weight, Arc::clone(&segment)));
        let mut others: u64 = self.cache.iter().map(|(_, weight, _)| weight).sum();
        others -= weight;
        while self.cache.len() > KEPT || (others > KEPT_BYTES && self.cache.len() > 1) {
            others -= self.cache.pop_front().map_or(0, |(_, weight, _)| weight);
        }
        Ok(segment)
    }
}

/// Everything that cannot be shown, in order: what the host still has, and
/// what nobody has.
pub(super) fn holes(listed: &[Listed], damages: &[Damage]) -> Vec<Hole> {
    let hole = |why, from, to| Hole { why, from, to };
    let mut absent: Vec<Hole> = Vec::new();
    for one in listed.iter().filter(|one| !one.held) {
        let why = if one.useless {
            HoleWhy::Unreadable
        } else {
            HoleWhy::Fetching
        };
        match absent.last_mut() {
            Some(last) if last.why == why && last.to >= one.from => last.to = last.to.max(one.to),
            _ => absent.push(hole(why, one.from, one.to)),
        }
    }
    let mut holes: Vec<Hole> = Vec::new();
    for damage in damages {
        if damage.kind == DamageKind::Unreadable {
            holes.push(hole(HoleWhy::Unreadable, damage.from, damage.to));
            continue;
        }
        // What of it is not merely still on the host, or of no use.
        let mut from = damage.from;
        for one in &absent {
            if one.to <= from || one.from >= damage.to {
                continue;
            }
            if from < one.from {
                holes.push(hole(HoleWhy::Missing, from, one.from));
            }
            from = from.max(one.to);
        }
        if from < damage.to {
            holes.push(hole(HoleWhy::Missing, from, damage.to));
        }
    }
    holes.extend(absent);
    holes.sort_by_key(|one| (one.from, one.to));
    holes
}

/// The hole that a moment is in.
pub(super) fn hole_at(holes: &[Hole], at: Moment) -> Option<Hole> {
    let covers = |one: &&Hole| one.from <= at && at < one.to;
    holes.iter().find(covers).copied()
}

#[cfg(test)]
#[path = "tape_tests.rs"]
mod tests;
