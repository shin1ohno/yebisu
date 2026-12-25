//! What the server's screen says each key did.
//!
//! The server never says which output answers which key. A key's answer is
//! taken as complete when the next key came later than this program needs to
//! redraw (`redraw`, measured on the same recording) and the line shows the
//! key's effect. Otherwise it shares one truth with the keys after it.

use crate::{
    caret::same_line,
    derived::derive,
    screens::{State, Timeline},
    session::{Session, Typed},
};
use unicode_width::UnicodeWidthStr;
use yebisu_predict::{Key, Named};

/// Keys this far apart show how long the program takes to redraw.
const ISOLATED: u64 = SLOWEST;
/// A program is never taken to be faster than this.
const FASTEST: u64 = 10_000;
/// The redraw time when too few isolated keys show it, and its upper bound.
const ASSUMED: u64 = 50_000;
const SLOWEST: u64 = 150_000;
/// A key without a visible effect is given this long to show one.
const LATE: u64 = 300_000;
/// What happens on the screen this long after a key is not its effect.
const EFFECT: u64 = 500_000;
/// Output this close together is one redraw, sent in pieces.
const PIECES: u64 = 3_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Truth {
    /// The first and last key that share this truth.
    pub first: usize,
    pub last: usize,
    /// The screen before the group's first key.
    pub before: usize,
    /// The screen that is the truth.
    pub state: usize,
    /// The first screen since the group began whose line equals the truth.
    pub settled: usize,
    /// The line or the caret changed.
    pub changed: bool,
}

impl Truth {
    /// Whether `key`, whose truth this is, is an input key.
    pub fn is_input(&self, key: &Typed) -> bool {
        key.note.input && !key.is_secret() && (self.changed || self.is_group())
    }

    pub fn is_group(&self) -> bool {
        self.first != self.last
    }
}

#[derive(Debug)]
pub struct Truths {
    /// One for each key.
    pub keys: Vec<Truth>,
    /// The screen after a key that shares its truth with later ones, where
    /// it can be known.
    pub derived: Vec<Option<State>>,
    /// The time this program was taken to need to redraw.
    pub redraw: u64,
}

impl Truths {
    pub fn new(session: &Session) -> Self {
        let (timeline, keys) = (&session.timeline, &session.keys);
        let redraw = redraw_time(timeline, keys);
        let mut truths = Vec::with_capacity(keys.len());
        let mut first = 0;
        while first < keys.len() {
            let before = settled_at(timeline, 0, keys[first].t);
            let mut last = first;
            let truth = loop {
                let truth = candidate(timeline, keys, first, last, before);
                let Some(next) = keys.get(last + 1) else {
                    break truth;
                };
                let gap = next.t.saturating_sub(keys[last].t);
                let shown = || {
                    evident(
                        timeline.state(before),
                        timeline.state(truth.state),
                        &keys[first..=last],
                        timeline,
                    )
                };
                if gap >= LATE.max(4 * redraw) || (gap >= redraw && shown()) {
                    break truth;
                }
                last += 1;
            };
            truths.extend((first..=last).map(|_| truth));
            first = last + 1;
        }
        let derived = truths
            .iter()
            .enumerate()
            .filter(|(index, truth)| *index == truth.first)
            .flat_map(|(_, truth)| {
                let after = timeline.state(truth.state);
                let before = timeline.state(truth.before);
                derive(timeline, before, after, &keys[truth.first..=truth.last])
            })
            .collect();
        Self {
            keys: truths,
            derived,
            redraw,
        }
    }
}

/// The last screen before `t` that was not followed at once by more of the
/// same redraw, no earlier than `from`.
fn settled_at(timeline: &Timeline, from: usize, t: u64) -> usize {
    let last = timeline.at(t.saturating_sub(1));
    let whole = |index: usize| {
        timeline
            .states
            .get(index + 1)
            .is_none_or(|next| next.t - timeline.state(index).t >= PIECES)
            && timeline.state(index).caret.is_some()
    };
    let mut index = last;
    while index > from && last - index < 16 {
        if whole(index) {
            return index;
        }
        index -= 1;
    }
    last
}

fn candidate(
    timeline: &Timeline,
    keys: &[Typed],
    first: usize,
    last: usize,
    before: usize,
) -> Truth {
    let next = keys.get(last + 1).map_or(u64::MAX, |next| next.t);
    let from = timeline.at(keys[last].t);
    let prior = timeline.state(before);
    let mut state = settled_at(timeline, from, next.min(keys[last].t + EFFECT));
    if same_line(prior, timeline.state(state)) {
        state = settled_at(timeline, from, next);
    }
    let truth = timeline.state(state);
    let settled = (before.max(1)..=state)
        .find(|&index| {
            timeline.state(index).t >= keys[first].t && same_line(timeline.state(index), truth)
        })
        .unwrap_or(state);
    let moved = || {
        let vertical = keys[first..=last].iter().any(|key| {
            matches!(
                key.key,
                Some(Key::Named(Named::Enter | Named::Up | Named::Down, _))
            )
        });
        vertical && prior.caret.map(|caret| caret.y) != truth.caret.map(|caret| caret.y)
    };
    Truth {
        first,
        last,
        before,
        state,
        settled,
        changed: truth.caret.is_some() && (!same_line(prior, truth) || moved()),
    }
}

/// Whether the screen shows that the program has handled `keys`.
fn evident(before: &State, after: &State, keys: &[Typed], timeline: &Timeline) -> bool {
    let Some(last) = keys.last() else {
        return true;
    };
    if !last.note.input || last.is_secret() {
        return true;
    }
    let changed = !same_line(before, after);
    // Plain typing moves the caret by what was typed.
    let mut widths = Vec::new();
    let mut plain = true;
    for key in keys {
        match &key.key {
            Some(Key::Text(text)) => widths.extend(
                text.chars()
                    .map(|c| i32::try_from(c.to_string().width()).unwrap_or(0)),
            ),
            Some(Key::Named(Named::Backspace, mods)) if mods.is_none() => {
                plain &= widths.pop().is_some();
            }
            _ => plain = false,
        }
    }
    if !plain {
        return changed;
    }
    let (Some(from), Some(to)) = (before.caret, after.caret) else {
        return changed;
    };
    let typed: i32 = widths.iter().sum();
    if i32::from(to.x) - i32::from(from.x) == typed {
        return changed || typed == 0;
    }
    // It wrapped, or the program added something: then the last typed
    // character is at least left of the caret.
    let Some(Key::Text(text)) = &last.key else {
        return changed;
    };
    let typed = text.chars().last().map(String::from).unwrap_or_default();
    changed && left_of_caret(after) == Some(timeline.symbols.look(&typed))
}

fn left_of_caret(state: &State) -> Option<u32> {
    let (row, caret) = state.line()?;
    row.cells[..usize::from(caret.x).min(row.cells.len())]
        .iter()
        .rev()
        .find(|cell| !cell.spacer)
        .map(|cell| cell.look)
}

/// How long the program takes from a key to its last change of the line,
/// for 98 of 100 keys typed on their own, and a quarter more.
fn redraw_time(timeline: &Timeline, keys: &[Typed]) -> u64 {
    let mut delays = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        let next = keys.get(index + 1).map_or(u64::MAX, |next| next.t);
        if !key.note.input || next.saturating_sub(key.t) < ISOLATED {
            continue;
        }
        let mut shown = timeline.at(key.t);
        let mut changed = None;
        let until = timeline.at(key.t + ISOLATED);
        for state in shown + 1..=until {
            let now = timeline.state(state);
            if now.caret.is_some() && !same_line(timeline.state(shown), now) {
                changed = Some(now.t - key.t);
                shown = state;
            }
        }
        delays.extend(changed);
    }
    if delays.len() < 10 {
        return ASSUMED;
    }
    delays.sort_unstable();
    let slow = delays[(delays.len() * 98 / 100).min(delays.len() - 1)];
    (slow + slow / 4).clamp(FASTEST, SLOWEST)
}

#[cfg(test)]
#[path = "truth_tests.rs"]
mod tests;
