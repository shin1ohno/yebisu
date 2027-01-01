//! Where segments come from, and what is missing between them.

use super::{Damage, DamageKind};
use crate::{
    Error, Result,
    event_code::Cursor,
    segment::{Head, Segment},
};
use std::sync::Arc;

/// Where the segments of one terminal come from: a disk, the network, memory.
pub trait Source {
    /// The heads of the segments that exist, in the order of their numbers.
    fn heads(&self) -> &[Head];

    /// Segment `index` of [`heads`](Self::heads), unpacked. The player asks
    /// for the same one again after it has been elsewhere, and each time it
    /// stands behind one that did not read.
    fn segment(&mut self, index: usize) -> Result<Arc<Segment>>;
}

/// A recording that is wholly in memory.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    heads: Vec<Head>,
    segments: Vec<Arc<Segment>>,
}

impl Loaded {
    /// Takes the segments in any order.
    pub fn new(segments: impl IntoIterator<Item = Arc<Segment>>) -> Self {
        let mut segments: Vec<_> = segments.into_iter().collect();
        segments.sort_by_key(|segment| segment.head().index);
        let heads = segments.iter().map(|segment| segment.head().clone());
        Self {
            heads: heads.collect(),
            segments,
        }
    }
}

impl Source for Loaded {
    fn heads(&self) -> &[Head] {
        &self.heads
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        let segment = self.segments.get(index).map(Arc::clone);
        segment.ok_or(Error::Invalid("segment number"))
    }
}

/// Holes between the segments that exist.
pub(super) fn missing(heads: &[Head]) -> Vec<Damage> {
    let mut damages = Vec::new();
    let mut end = None;
    for head in heads {
        let first = head.first;
        let before = end.unwrap_or(Cursor {
            // Nobody knows since when: older segments may have been deleted.
            at: first.at,
            seq: 0,
        });
        if before.seq != first.seq {
            damages.push(Damage {
                kind: DamageKind::Missing,
                from: before.at,
                to: first.at,
                seqs: before.seq..first.seq,
            });
        }
        end = Some(head.last);
    }
    damages
}
