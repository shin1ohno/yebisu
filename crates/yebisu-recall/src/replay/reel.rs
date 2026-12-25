//! The place in a segment, and how to go on from there.
//!
//! A segment is at most 64 MiB unpacked, but an entry can be three bytes long
//! and takes thirty times as much once it is decoded. So only a few are read
//! ahead, however many there are.

use crate::{event_code::Decoded, model::Moment, segment::Segment};
use std::{collections::VecDeque, iter::Peekable, sync::Arc};

/// Entries read ahead. To find its place again costs one pass over the stretch
/// between two keyframes; most stretches are shorter than this.
const AHEAD: usize = 4096;

/// How far to play.
#[derive(Debug, Clone, Copy)]
pub(super) enum Until {
    /// Everything up to this moment, all of its millisecond included.
    Moment(Moment),
    /// The entry with this number, and none after it.
    Entry(u64),
}

impl Until {
    pub fn covers(self, at: Moment, seq: u64) -> bool {
        match self {
            Self::Moment(moment) => at <= moment,
            Self::Entry(last) => seq <= last,
        }
    }
}

/// The segment being played.
pub(super) struct Reel {
    pub index: usize,
    /// `None` for one that does not read.
    pub segment: Option<Arc<Segment>>,
    /// The keyframe that the current stretch starts from.
    pub key: usize,
    /// The next entries, not applied yet.
    pub ahead: VecDeque<Decoded>,
    /// Whether there may be others in the stretch after those.
    pub more: bool,
}

impl Reel {
    pub fn new(index: usize, segment: Option<Arc<Segment>>, key: usize) -> Self {
        Self {
            index,
            more: segment.is_some(),
            segment,
            key,
            ahead: VecDeque::new(),
        }
    }

    /// Starts with the next keyframe.
    pub fn turn(&mut self) {
        self.key += 1;
        self.more = true;
    }

    /// Fills `ahead` from what is left of the stretch.
    pub fn read_ahead(&mut self, rest: &mut Peekable<impl Iterator<Item = Decoded>>) {
        self.ahead.extend(rest.by_ref().take(AHEAD));
        self.more = rest.peek().is_some();
    }

    /// The entries of this segment that are neither applied nor in `ahead`;
    /// `next` is the first number that is not applied.
    pub fn beyond(&self, next: u64) -> impl Iterator<Item = Decoded> + '_ {
        let next = self.ahead.back().map_or(next, |entry| entry.seq + 1);
        let first = self.key + usize::from(!self.more);
        self.segment.iter().flat_map(move |segment| {
            (first..segment.head().keys.len()).flat_map(move |key| stretch(segment, key, next))
        })
    }
}

/// Entries of one keyframe up to the next, from number `from` on, with the
/// segment's first two before the first. Ends where an entry does not read.
pub(super) fn stretch(
    segment: &Segment,
    key: usize,
    from: u64,
) -> impl Iterator<Item = Decoded> + '_ {
    let entries = match key {
        0 => segment.entries(),
        _ => segment.entries_from(key),
    };
    let end = end_of(segment, key);
    entries
        .map_while(Result::ok)
        .take_while(move |entry| entry.seq < end)
        .skip_while(move |entry| entry.seq < from)
}

/// The number after the last entry of that stretch.
pub(super) fn end_of(segment: &Segment, key: usize) -> u64 {
    let head = segment.head();
    let next = head.keys.get(key + 1);
    next.map_or(head.last.seq, |next| next.seq)
}
