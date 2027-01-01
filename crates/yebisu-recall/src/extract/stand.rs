//! How long the letters of a row have stood next to each other.
//!
//! A row rarely changes as a whole: a counter runs beside a sentence that
//! stays. What a person can remember is a stretch of letters, and it is gone
//! when two neighbours in it part. So every pair of neighbours has its own
//! time, and a row must be written before a change only if that change ends a
//! stretch that stood long enough and is not written yet.

use crate::model::Moment;
use std::{ops::Range, sync::Arc};

/// Bytes that must agree for a match behind the first difference: a kanji and
/// a bit, or a short word.
const GRAM: usize = 4;
/// Places that are tried for each of them.
const TRIES: usize = 4;

/// Neighbours that came together at the same time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    /// Behind its last byte.
    end: u32,
    since: Moment,
    /// A row that has them was written.
    written: bool,
}

/// For each byte of a row's folded text, since when it stands behind the byte
/// before it.
#[derive(Debug, Clone)]
pub(super) struct Stand(Arc<[Stretch]>);

impl Stand {
    pub fn new(text: &str, since: Moment) -> Self {
        Self(Arc::new([Stretch {
            end: length(text),
            since,
            written: false,
        }]))
    }

    /// The same row after a change at `now`: what was kept keeps its time.
    /// `written` says that the row before the change is written.
    pub fn follow(&self, kept: &[Kept], text: &str, now: Moment, written: bool) -> Self {
        let mut new: Vec<Stretch> = Vec::new();
        let fresh = |new: &mut Vec<Stretch>, end| {
            push(new, end, now, false);
        };
        for block in kept {
            // The first byte has another one before it now, unless it still
            // begins the row.
            let first = block.new.start + u32::from(block.old.start + block.new.start > 0);
            fresh(&mut new, first);
            for stretch in self.0.iter() {
                let end = stretch.end.min(block.old.end);
                if end > block.old.start {
                    let end = end - block.old.start + block.new.start;
                    push(&mut new, end, stretch.since, stretch.written || written);
                }
            }
        }
        fresh(&mut new, length(text));
        Self(new.into())
    }

    /// Whether a change at `now` that leaves only `kept` ends a stretch that
    /// stood for `need` milliseconds and is not written.
    pub fn ends(&self, kept: &[Kept], now: Moment, need: u64) -> bool {
        let gone = kept.is_empty();
        let mut kept = kept.iter().peekable();
        // The stretch of old enough neighbours that is being looked at.
        let (mut broken, mut news) = (false, false);
        let mut from = 0;
        for stretch in self.0.iter() {
            if now.since(stretch.since) < need {
                (broken, news) = (false, false);
            } else {
                news |= !stretch.written;
                // Pairs that end in this stretch; the row's first byte has none.
                let pairs = from.max(1)..stretch.end;
                while kept.next_if(|block| block.old.end <= pairs.start).is_some() {}
                // A pair is kept if both of its bytes are in one block.
                let whole = kept.peek().is_some_and(|block| {
                    block.old.start < pairs.start && pairs.end <= block.old.end
                });
                broken |= gone || (!pairs.is_empty() && !whole);
                if broken && news {
                    return true;
                }
            }
            from = stretch.end;
        }
        false
    }

    /// The letters have been on the screen since `since` at least.
    pub fn at_least(&mut self, since: Moment) {
        if self.0.iter().any(|stretch| stretch.since > since) {
            let older = |stretch: &Stretch| Stretch {
                since: stretch.since.min(since),
                ..*stretch
            };
            self.0 = self.0.iter().map(older).collect();
        }
    }

    /// Everything that stood before `now` is written.
    pub fn write_before(&mut self, now: Moment) {
        let written = |stretch: &Stretch| Stretch {
            written: stretch.written || stretch.since < now,
            ..*stretch
        };
        self.0 = self.0.iter().map(written).collect();
    }

    /// Since when the oldest neighbours stand.
    pub fn oldest(&self) -> Moment {
        let since = self.0.iter().map(|stretch| stretch.since);
        since.min().unwrap_or(Moment(0))
    }
}

fn length(text: &str) -> u32 {
    u32::try_from(text.len()).unwrap_or(u32::MAX)
}

fn push(stretches: &mut Vec<Stretch>, end: u32, since: Moment, written: bool) {
    let from = stretches.last().map_or(0, |last| last.end);
    if end <= from {
        return;
    }
    match stretches.last_mut() {
        Some(last) if (last.since, last.written) == (since, written) => last.end = end,
        _ => stretches.push(Stretch {
            end,
            since,
            written,
        }),
    }
}

/// A piece of a row that is in the next one too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Kept {
    pub old: Range<u32>,
    pub new: Range<u32>,
}

/// The pieces that two texts have in common, in order. A piece that is missed
/// costs a repeated line; none is ever claimed that is not there.
pub(super) fn kept(old: &str, new: &str) -> Vec<Kept> {
    let (old, new) = (old.as_bytes(), new.as_bytes());
    let mut kept = Vec::new();
    let mut take = |old_at: usize, new_at: usize, len: usize| {
        let at = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
        if len > 0 {
            kept.push(Kept {
                old: at(old_at)..at(old_at + len),
                new: at(new_at)..at(new_at + len),
            });
        }
    };
    let head = same(old.iter(), new.iter());
    take(0, 0, head);
    let (old_rest, new_rest) = (&old[head..], &new[head..]);
    let tail = same(old_rest.iter().rev(), new_rest.iter().rev());
    let old_mid = &old_rest[..old_rest.len() - tail];
    let new_mid = &new_rest[..new_rest.len() - tail];
    if old_mid.len() >= GRAM && new_mid.len() >= GRAM {
        middle(old_mid, new_mid, |old_at, new_at, len| {
            take(head + old_at, head + new_at, len);
        });
    }
    take(old.len() - tail, new.len() - tail, tail);
    kept
}

fn same<'a>(a: impl Iterator<Item = &'a u8>, b: impl Iterator<Item = &'a u8>) -> usize {
    a.zip(b).take_while(|(a, b)| a == b).count()
}

const NONE: u16 = u16::MAX;

/// Finds common pieces from left to right, by the first letters of each.
fn middle(old: &[u8], new: &[u8], mut take: impl FnMut(usize, usize, usize)) {
    let slot = |gram: &[u8]| {
        let word = gram
            .iter()
            .fold(0_u32, |word, byte| word << 8 | u32::from(*byte));
        (word.wrapping_mul(0x9e37_79b1) >> 24) as usize
    };
    let new = &new[..new.len().min(usize::from(NONE))];
    // The places of each gram, nearest first.
    let mut first = [NONE; 256];
    let mut next = vec![NONE; new.len()];
    for at in (0..=new.len() - GRAM).rev() {
        let slot = slot(&new[at..at + GRAM]);
        next[at] = first[slot];
        first[slot] = at as u16;
    }
    let (mut at, mut from) = (0, 0);
    while at + GRAM <= old.len() {
        let gram = &old[at..at + GRAM];
        let slot = slot(gram);
        // Places behind which a match was taken are of no more use.
        while first[slot] != NONE && usize::from(first[slot]) < from {
            first[slot] = next[usize::from(first[slot])];
        }
        let mut place = first[slot];
        let mut found = None;
        for _ in 0..TRIES {
            if place == NONE {
                break;
            }
            let start = usize::from(place);
            if new[start..].starts_with(gram) {
                found = Some(start);
                break;
            }
            place = next[start];
        }
        match found {
            Some(start) => {
                let len = same(old[at..].iter(), new[start..].iter());
                take(at, start, len);
                at += len;
                from = start + len;
            }
            None => at += 1,
        }
    }
}

#[cfg(test)]
#[path = "stand_tests.rs"]
mod tests;
