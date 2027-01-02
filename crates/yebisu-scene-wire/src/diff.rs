//! Finds the operations of the last acknowledged list again in the new one:
//! runs that did not change, or that all moved by the same step.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use crate::{
    Error, Op, Result,
    error::at_most,
    frame_body::{List, Segment},
    geometry::Area,
    limits::{MAX_MASKS, MAX_SEGMENTS},
};

/// A shorter run costs about as much as its operations.
const MIN_RUN: usize = 3;
/// Places looked at for one operation, so repeated content stays linear.
const MAX_TRIES: usize = 8;

/// A list with one key per operation: equal but for the position, equal key.
pub(crate) struct Keyed {
    pub list: List,
    pub keys: Vec<u64>,
}

pub(crate) fn key(op: &Op) -> u64 {
    let mut hasher = DefaultHasher::new();
    (op.clip, op.group).hash(&mut hasher);
    op.paint.hash_content(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, Default)]
struct Run {
    from: usize,
    count: usize,
    dx: i16,
    dy: i16,
}

/// The new operations as copies from `base` and literals.
pub(crate) fn diff(base: &Keyed, ops: &[Op], keys: &[u64]) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut index = None;
    let (mut at, mut literal) = (0, 0);
    // Where the base goes on if everything since the last run was replaced.
    let mut expected = 0;
    while at < ops.len() {
        // Room for a literal, a run and a last literal. Without it nothing that
        // is found could be told, and looking on would cost a whole run each time.
        if segments.len() + 3 > MAX_SEGMENTS {
            literal += ops.len() - at;
            break;
        }
        let mut best = run(base, expected, ops, keys, at);
        if best.count < MIN_RUN {
            let index = index.get_or_insert_with(|| Index::new(base));
            for from in index.places(ops, keys, at) {
                let found = run(base, from, ops, keys, at);
                if found.count > best.count {
                    best = found;
                }
            }
        }
        if best.count < MIN_RUN {
            literal += 1;
            at += 1;
            expected += 1;
            continue;
        }
        if literal > 0 {
            segments.push(Segment::Literal { count: literal });
            literal = 0;
        }
        segments.push(Segment::Copy {
            from: best.from,
            count: best.count,
            dx: best.dx,
            dy: best.dy,
        });
        at += best.count;
        expected = best.from + best.count;
    }
    if literal > 0 {
        segments.push(Segment::Literal { count: literal });
    }
    segments
}

/// How far the base from `from` on equals the new list from `at` on, moved.
fn run(base: &Keyed, from: usize, ops: &[Op], keys: &[u64], at: usize) -> Run {
    let none = Run::default();
    let (Some(first), Some(new)) = (base.list.ops.get(from), ops.get(at)) else {
        return none;
    };
    let ([from_x, from_y], [x, y]) = (first.paint.position(), new.paint.position());
    let step = |from: i32, to: i32| {
        to.checked_sub(from)
            .and_then(|step| i16::try_from(step).ok())
    };
    let Some((dx, dy)) = step(from_x, x).zip(step(from_y, y)) else {
        return none;
    };
    let old = base.list.ops.iter().zip(&base.keys).skip(from);
    let new = ops.iter().zip(keys).skip(at);
    let count = old
        .zip(new)
        .take_while(|((old, old_key), (new, new_key))| {
            old_key == new_key
                && old.clip == new.clip
                && old.group == new.group
                && old.paint.moved(dx.into(), dy.into()) == Some(new.paint)
        })
        .count();
    Run {
        from,
        count,
        dx,
        dy,
    }
}

/// Places in the base by three operations in a row.
struct Index {
    first: HashMap<u64, u32>,
    next: Vec<Option<u32>>,
}

impl Index {
    fn new(base: &Keyed) -> Self {
        let len = base.keys.len();
        let mut index = Self {
            first: HashMap::with_capacity(len),
            next: vec![None; len],
        };
        // Backwards, so that each chain starts with the earliest place.
        for at in (0..len).rev() {
            let place = u32::try_from(at).ok();
            if let (Some(gram), Some(next), Some(place)) = (
                gram(&base.list.ops, &base.keys, at),
                index.next.get_mut(at),
                place,
            ) {
                *next = index.first.insert(gram, place);
            }
        }
        index
    }

    fn places(&self, ops: &[Op], keys: &[u64], at: usize) -> impl Iterator<Item = usize> {
        let first = gram(ops, keys, at).and_then(|gram| self.first.get(&gram).copied());
        std::iter::successors(first, |place| {
            self.next.get(usize::try_from(*place).ok()?).copied()?
        })
        .filter_map(|place| usize::try_from(place).ok())
        .take(MAX_TRIES)
    }
}

/// Three operations and the steps between them.
fn gram(ops: &[Op], keys: &[u64], at: usize) -> Option<u64> {
    let ops = ops.get(at..at + MIN_RUN)?;
    let keys = keys.get(at..at + MIN_RUN)?;
    let mut hasher = DefaultHasher::new();
    keys.hash(&mut hasher);
    for pair in ops.windows(2) {
        if let [a, b] = pair {
            let ([ax, ay], [bx, by]) = (a.paint.position(), b.paint.position());
            (bx.wrapping_sub(ax), by.wrapping_sub(ay)).hash(&mut hasher);
        }
    }
    Some(hasher.finish())
}

/// Gives every operation its mask index: copies keep the base's, literals find
/// their clip in the table or take an entry that no copy uses.
pub(crate) fn assign_masks(
    base: Option<&List>,
    segments: &[Segment],
    ops: &[Op],
) -> Result<(Vec<Area>, Vec<u16>)> {
    let mut masks = base.map(|base| base.masks.clone()).unwrap_or_default();
    let mut used = vec![false; masks.len()];
    let mut places = HashMap::new();
    for (place, mask) in masks.iter().enumerate() {
        places.entry(*mask).or_insert(place);
    }
    let mut index: Vec<Option<usize>> = Vec::with_capacity(ops.len());
    for segment in segments {
        match *segment {
            Segment::Copy { from, count, .. } => {
                let copied = base
                    .and_then(|base| base.index.get(from..from + count))
                    .ok_or(Error::Range("copy"))?;
                index.extend(copied.iter().map(|mask| Some(usize::from(*mask))));
            }
            Segment::Literal { count } => {
                let literal = ops.iter().skip(index.len()).take(count);
                index.extend(literal.map(|op| places.get(&op.clip).copied()));
            }
        }
    }
    for place in index.iter().flatten() {
        if let Some(used) = used.get_mut(*place) {
            *used = true;
        }
    }
    let mut free = (0..used.len()).filter(|place| used.get(*place) == Some(&false));
    let mut added = HashMap::new();
    let mut assigned = Vec::with_capacity(ops.len());
    for (op, place) in ops.iter().zip(index) {
        let place = match place {
            Some(place) => place,
            None => *added.entry(op.clip).or_insert_with(|| {
                let place = free.next().unwrap_or(masks.len());
                match masks.get_mut(place) {
                    Some(mask) => *mask = op.clip,
                    None => masks.push(op.clip),
                }
                place
            }),
        };
        at_most("masks", place + 1, MAX_MASKS)?;
        assigned.push(u16::try_from(place).map_err(|_| Error::Range("mask"))?);
    }
    Ok((masks, assigned))
}
