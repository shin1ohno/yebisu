//! One terminal's recording by its segments, the unfinished one included.

use super::Stretch;
use crate::{Result, store::reader::Recorded};
use std::sync::Arc;
use yebisu_recall::{
    model::{Entry, Event, Moment, PaintReason, Place, TerminalUid},
    replay::{Loaded, Player},
    report::Standing,
    segment::{Segment, read_head},
};

/// Segments that are read at most to find out since when something holds.
pub(super) const LOOK_BACK: usize = 400;

pub(super) struct Tape {
    stretches: Vec<Stretch>,
    unfinished: Option<(u32, Vec<u8>)>,
}

impl Tape {
    /// `listed` is what the list of files knows of its segments.
    pub fn read(recorded: &Recorded, listed: &[Stretch]) -> Result<Self> {
        // Before the others are listed: one that the recorder closes meanwhile is
        // then among them.
        let unfinished = recorded.unfinished()?;
        let there = recorded.segments_now()?;
        let unfinished = unfinished.filter(|(index, _)| !there.contains(index));
        let mut stretches: Vec<Stretch> = Vec::new();
        for index in there {
            let known = listed.iter().find(|one| one.index == index);
            stretches.extend(match known {
                Some(known) => Some(*known),
                None => recorded
                    .segment(index)
                    .ok()
                    .and_then(|plain| stretch(&plain)),
            });
        }
        if let Some((_, plain)) = &unfinished {
            stretches.extend(stretch(plain));
        }
        stretches.sort_by_key(|one| one.index);
        Ok(Self {
            stretches,
            unfinished,
        })
    }

    pub fn stretches(&self) -> &[Stretch] {
        &self.stretches
    }

    pub fn span(&self) -> Option<(Moment, Moment, usize)> {
        let (first, last) = (self.stretches.first()?, self.stretches.last()?);
        Some((first.from, last.to, self.stretches.len()))
    }

    pub fn unfinished(&self, index: u32) -> Option<&[u8]> {
        let (of, plain) = self.unfinished.as_ref()?;
        (*of == index).then_some(plain.as_slice())
    }

    pub fn is_unfinished_at(&self, at: Moment) -> bool {
        let unfinished = self.unfinished.as_ref().map(|(index, _)| *index);
        let last = self.stretches.last();
        last.is_some_and(|last| Some(last.index) == unfinished && last.from <= at)
    }

    /// The segments that may have a place in them, the newest first; without a
    /// number the one that shows this moment.
    pub fn find(&self, at: Moment, seq: Option<u64>) -> Vec<u32> {
        let begun = self.stretches.iter().rev().filter(|one| one.from <= at);
        match seq {
            Some(_) => begun
                .filter(|one| one.to >= at)
                .map(|one| one.index)
                .collect(),
            None => begun.take(1).map(|one| one.index).collect(),
        }
    }
}

fn stretch(plain: &[u8]) -> Option<Stretch> {
    let (head, _) = read_head(plain).ok()?;
    Some(Stretch {
        index: head.index,
        from: head.keys.first().map_or(head.first.at, |key| key.at),
        to: head.last.at,
    })
}

/// Hands over the entries of a segment from `from` to `to`, both included. One
/// that a newer version wrote is left out.
pub(super) fn entries(
    segment: &Segment,
    from: Moment,
    to: Moment,
    each: &mut dyn FnMut(&Entry),
) -> Result<()> {
    // The keyframe at `from` may come after entries of the same millisecond.
    let key = segment.key_before(Moment(from.0.saturating_sub(1)));
    let entries = match key {
        0 => segment.entries(),
        key => segment.entries_from(key),
    };
    for entry in entries {
        let Some(entry) = entry?.known() else {
            continue;
        };
        if entry.at > to {
            break;
        }
        if entry.at >= from {
            each(&entry);
        }
    }
    Ok(())
}

/// A player that stays in one segment.
pub(super) struct Sight {
    uid: TerminalUid,
    index: u32,
    player: Player<Loaded>,
}

impl Sight {
    pub fn new(uid: TerminalUid, index: u32, segment: Arc<Segment>) -> Result<Self> {
        Ok(Self {
            uid,
            index,
            player: Player::new(Loaded::new([segment]))?,
        })
    }

    pub fn is_of(&self, uid: TerminalUid, index: u32) -> bool {
        (self.uid, self.index) == (uid, index)
    }

    pub fn rows(&mut self, at: Moment, seq: Option<u64>) -> Option<Vec<String>> {
        match seq {
            Some(seq) => {
                let uid = self.uid;
                if !self.player.seek_place(Place { uid, at, seq }) {
                    return None;
                }
            }
            None => self.player.seek(at),
        }
        Some(self.player.screen().text())
    }
}

/// What held at a moment, found by going back through the segments: each says at
/// its start what held then, but not since when.
#[derive(Default)]
pub(super) struct Stood {
    found: Standing,
    any: bool,
}

impl Stood {
    /// Reads the segment before those that were read. False when nothing older
    /// matters.
    pub fn go_back(
        &mut self,
        uid: TerminalUid,
        segment: &Segment,
        before: Moment,
    ) -> yebisu_recall::Result<bool> {
        let mut here = Standing::default();
        // The first entries say again what held before.
        let mut opening = true;
        let mut again = false;
        let mut key = false;
        for entry in segment.entries() {
            let Some(entry) = entry?.known() else {
                continue;
            };
            if entry.at > before {
                break;
            }
            let was_opening = opening;
            opening &= match &entry.event {
                Event::Record(_) | Event::Size { .. } => !key,
                Event::Paint {
                    reason: PaintReason::Keyframe,
                    ..
                } => !std::mem::replace(&mut key, true),
                Event::Status(_) | Event::Title(_) | Event::Foreground(_) => true,
                _ => false,
            };
            here.last = Some(Place {
                uid,
                at: entry.at,
                seq: entry.seq,
            });
            match entry.event {
                Event::Status(status) => {
                    let state = |status: &Option<Box<yebisu_recall::model::Status>>| {
                        status.as_ref().map(|status| status.state.clone())
                    };
                    if here.since.is_none() || state(&status) != state(&here.status) {
                        here.since = Some(entry.at);
                        again = was_opening && opening && segment.head().index > 0;
                    }
                    here.status = status;
                }
                Event::Title(title) => here.title = title,
                Event::Foreground(program) => here.foreground = program,
                Event::Ended { .. } => here.ended = true,
                Event::Output(_) | Event::Record(_) => here.ended = false,
                _ => {}
            }
        }
        if here.last.is_none() {
            return Ok(true);
        }
        if !std::mem::replace(&mut self.any, true) {
            self.found = here;
            return Ok(again);
        }
        // Only the beginning of what held is still asked for.
        let state = |of: &Standing| of.status.as_ref().map(|status| status.state.clone());
        if state(&here) != state(&self.found) || here.since.is_none() {
            return Ok(false);
        }
        self.found.since = here.since;
        Ok(again)
    }

    pub fn over(self) -> Standing {
        self.found
    }
}
