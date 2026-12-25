//! `NOTES` told by what they have in common with the ones before of the same
//! window. A window has hundreds of regions and lines, of which a key or a line
//! of output changes one or moves some.
//!
//! ```text
//! u16 runs, each: u16 count, u16 from; from is an index into the list before
//!   from < 0xFFFF: i16 dx, i16 dy; the same entries, moved by so much
//!   from = 0xFFFF: the entries follow
//! ```

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::at_most,
    geometry::Area,
};

/// In the place of an index: the entries follow.
const LITERAL: u16 = u16::MAX;
/// Of entries that look the same, so many are tried as the start of a run.
const MAX_TRIES: usize = 4;

/// An entry of a list in `NOTES`.
pub(crate) trait Entry: Clone {
    fn area(&self) -> Area;
    fn area_mut(&mut self) -> &mut Area;
    /// Everything but the place.
    fn looks_like(&self, other: &Self) -> bool;
    /// The same for entries that look the same.
    fn hash_looks(&self, state: &mut DefaultHasher);
    fn put(&self, out: &mut Vec<u8>);
    fn read(reader: &mut Reader<'_>) -> Result<Self>;
    /// What it takes in a message that names no other.
    fn bytes(&self) -> usize;
}

/// Entries of the list before that come again, moved by the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Copied {
    from: usize,
    count: usize,
    by: (i16, i16),
}

enum Run {
    Copied(Copied),
    /// Up to this index of the new list.
    Literal {
        count: usize,
    },
}

pub(crate) fn put_changes<T: Entry>(before: &[T], now: &[T], out: &mut Vec<u8>) {
    let count = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
    let runs = runs(before, now);
    out.put_u16(count(runs.len()));
    let mut rest = now;
    for run in runs {
        let length = match run {
            Run::Copied(run) => {
                out.put_u16(count(run.count));
                out.put_u16(count(run.from));
                out.put_i16(run.by.0);
                out.put_i16(run.by.1);
                run.count
            }
            Run::Literal { count: length } => {
                out.put_u16(count(length));
                out.put_u16(LITERAL);
                for entry in rest.iter().take(length) {
                    entry.put(out);
                }
                length
            }
        };
        rest = rest.get(length..).unwrap_or_default();
    }
}

/// `room` is what all entries may take together, as if each had been sent: a
/// short message must not grow into a long one.
pub(crate) fn read_changes<T: Entry>(
    reader: &mut Reader<'_>,
    before: &[T],
    (what, most): (&'static str, usize),
    room: &mut usize,
) -> Result<Vec<T>> {
    let mut now: Vec<T> = Vec::new();
    for _ in 0..reader.u16()? {
        let (count, from) = (usize::from(reader.u16()?), reader.u16()?);
        at_most(what, now.len() + count, most)?;
        let mut keep = |entry: T| {
            *room = room
                .checked_sub(entry.bytes())
                .ok_or(Error::Range("copied notes"))?;
            now.push(entry);
            Ok::<(), Error>(())
        };
        if from == LITERAL {
            for _ in 0..count {
                keep(T::read(reader)?)?;
            }
            continue;
        }
        let by = (reader.i16()?, reader.i16()?);
        let from = usize::from(from);
        let copied = before.get(from..from + count).ok_or(Error::Missing {
            what: "notes before",
            id: u32::try_from(from + count).unwrap_or(u32::MAX),
        })?;
        for entry in copied {
            keep(moved(entry, by).ok_or(Error::Range("moved notes"))?)?;
        }
    }
    Ok(now)
}

fn moved<T: Entry>(entry: &T, (dx, dy): (i16, i16)) -> Option<T> {
    let mut entry = entry.clone();
    let area = entry.area_mut();
    area.x = area.x.checked_add_signed(dx)?;
    area.y = area.y.checked_add_signed(dy)?;
    Some(entry)
}

/// How far `new` is from `old`, if they are the same otherwise.
fn way<T: Entry>(old: &T, new: &T) -> Option<(i16, i16)> {
    let (from, to) = (old.area(), new.area());
    let by = |from: u16, to: u16| i16::try_from(i32::from(to) - i32::from(from)).ok();
    old.looks_like(new)
        .then_some((by(from.x, to.x)?, by(from.y, to.y)?))
}

fn looks<T: Entry>(entry: &T) -> u64 {
    let mut state = DefaultHasher::new();
    entry.hash_looks(&mut state);
    state.finish()
}

fn runs<T: Entry>(before: &[T], now: &[T]) -> Vec<Run> {
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for (index, entry) in before.iter().enumerate() {
        let places = places.entry(looks(entry)).or_default();
        if places.len() < MAX_TRIES {
            places.push(index);
        }
    }
    let mut runs = Vec::new();
    let (mut at, mut literal, mut next) = (0, 0, 0);
    while let Some(first) = now.get(at) {
        // Most lists go on where the run before ended, or one entry later.
        let known = places.get(&looks(first)).into_iter().flatten().copied();
        let best = [next, next + 1]
            .into_iter()
            .chain(known)
            .filter_map(|from| longest(before, now.get(at..)?, from))
            .max_by_key(|run| run.count);
        let Some(run) = best else {
            (at, literal, next) = (at + 1, literal + 1, next + 1);
            continue;
        };
        if literal > 0 {
            runs.push(Run::Literal { count: literal });
            literal = 0;
        }
        (at, next) = (at + run.count, run.from + run.count);
        runs.push(Run::Copied(run));
    }
    if literal > 0 {
        runs.push(Run::Literal { count: literal });
    }
    runs
}

/// The entries from the start of `now` on that stand from `from` on in `before`.
fn longest<T: Entry>(before: &[T], now: &[T], from: usize) -> Option<Copied> {
    let before = before.get(from..)?;
    let by = way(before.first()?, now.first()?)?;
    let same = |(old, new): &(&T, &T)| way(*old, *new) == Some(by);
    let count = before.iter().zip(now).take_while(same).count();
    Some(Copied { from, count, by })
}

impl Area {
    pub(crate) fn hash_size(self, state: &mut DefaultHasher) {
        (self.w, self.h).hash(state);
    }
}
