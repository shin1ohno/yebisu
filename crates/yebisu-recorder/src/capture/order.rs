//! Where a change of size belongs in the output. The core says it on a stream of
//! its own, and 0.1.13 tells nowhere which bytes the program printed before it. What
//! can be known comes from the way it sends ([`crate::core::hearing`]):
//!
//! - It passes the new size on before anything that is printed for it. So only
//!   output that was still on its way then can have come first and belong behind it.
//!   That output is held until no event can come that belongs before it.
//! - What was printed earlier can come behind the size. Nothing says how much.
//!
//! So a place may be wrong by a moment, and then the screen differs from the core's
//! although every byte is there. [`Order`] keeps what came around the change and
//! draws it again with the size at the other places: when one of them gives the
//! core's screen, nothing is missing. When none does, something may be.
//!
//! One thing remains. On the main screen the two emulators wrap rows differently, and a
//! program that goes up some rows to paint them again then wipes others in each of them.
//! That adds up until the screens are compared. They show other rows then, but none that
//! was not recorded ([`Order::has`]). Bytes that only wipe or move something could be
//! missing there without a word; the core drops none without drawing the screen anew,
//! unless a program has the whole screen.

use super::{
    screen::Screen,
    terminal::{Desk, Stream, Tracked},
};
use crate::core::paint::plain;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// Output around a change of size is kept up to here. A program that prints more
/// before the screens are compared has drawn all of it anew.
const MOST: usize = 1 << 20;
/// So many bytes behind the word on a size may have been printed before it.
const REACH: usize = 64 << 10;
/// Changes that are waited for together: a person pulls at the edge of a window.
const CHANGES: usize = 64;
/// Places tried for the last change, and bytes drawn for all of them together.
const PLACES: usize = 160;
const DRAWN: usize = 4 << 20;
/// Of the changes before the last one so many are moved as well.
const EARLIER: usize = 3;

/// What was drawn since shortly before a change of size.
pub(super) struct Order {
    /// The screen before all of it, as a drawing, and its size.
    before: Vec<u8>,
    size: (u16, u16),
    bytes: Vec<u8>,
    changes: Vec<Change>,
    /// From here on everything may belong behind the change that comes next.
    from: Option<usize>,
}

/// A change of size somewhere in the bytes.
#[derive(Clone, Copy)]
struct Change {
    /// It was not before this, and it was drawn here.
    from: usize,
    at: usize,
    size: (u16, u16),
}

impl Order {
    pub fn new(before: Vec<u8>, size: (u16, u16)) -> Self {
        Self {
            before,
            size,
            bytes: Vec::new(),
            changes: Vec::new(),
            from: None,
        }
    }

    pub fn doubt(&mut self) {
        self.from = Some(self.bytes.len());
    }

    /// False when it is too much to keep.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        self.bytes.extend_from_slice(bytes);
        self.bytes.len() <= MOST
    }

    /// False when there are too many.
    pub fn change(&mut self, cols: u16, rows: u16) -> bool {
        let at = self.bytes.len();
        self.changes.push(Change {
            from: self.from.take().unwrap_or(at),
            at,
            size: (cols, rows),
        });
        self.changes.len() <= CHANGES
    }

    /// The screen with the changes at other places that `is_right`, if there is one.
    pub fn find(&self, mut is_right: impl FnMut(&mut Screen) -> bool) -> Option<Screen> {
        let (last, earlier) = self.changes.split_last()?;
        let mut places: Vec<usize> = earlier.iter().map(|change| change.at).collect();
        places.push(last.at);
        let mut drawn = 0;
        let mut is_there = |places: &[usize]| {
            drawn += self.bytes.len() + self.before.len();
            if drawn > DRAWN {
                return None;
            }
            let mut screen = self.draw(places);
            is_right(&mut screen).then_some(screen)
        };
        // Before or behind what was held, for the last few together.
        let moved: Vec<usize> = (0..self.changes.len())
            .rev()
            .take(EARLIER + 1)
            .filter(|at| self.changes[*at].from < self.changes[*at].at)
            .collect();
        for choice in 1..1_usize << moved.len() {
            let mut places = places.clone();
            for (bit, at) in moved.iter().enumerate() {
                if choice >> bit & 1 == 1 {
                    places[*at] = self.changes[*at].from;
                }
            }
            if let Some(screen) = is_there(&places) {
                return Some(screen);
            }
        }
        for place in self.places(*last) {
            if let Some(at) = places.last_mut() {
                *at = place;
            }
            if let Some(screen) = is_there(&places) {
                return Some(screen);
            }
        }
        None
    }

    /// Whether each row of the core's screen was here before or has been printed since, as
    /// often as it is there now. Then nothing of it is missing, wherever it stands. The
    /// two have to be much the same all the same: a screen that was wiped has no rows.
    pub fn has(&self, ours: &[String], rows: &[String]) -> bool {
        let ours = ours.iter().filter(|row| !row.is_empty());
        let (shared, other): (Vec<_>, Vec<_>) = ours.partition(|row| rows.contains(row));
        if shared.len() < other.len().max(1) {
            return false;
        }
        let mut before = Screen::drawn_from(self.size, &self.before);
        let text = before.rows().concat() + &plain(&self.bytes);
        let mut seen = HashMap::new();
        for row in rows.iter().filter(|row| !row.is_empty()) {
            *seen.entry(row.as_str()).or_insert(0) += 1;
        }
        seen.into_iter()
            .all(|(row, times)| text.matches(row).take(times).count() == times)
    }

    /// Where a program may have begun to print for the new size: at a sequence or
    /// on a new line. Between two of them it makes no difference to most screens.
    fn places(&self, change: Change) -> Vec<usize> {
        let to = self.bytes.len().min(change.at + REACH);
        let begins = |at: &usize| {
            self.bytes.get(*at) == Some(&0x1b)
                || at.checked_sub(1).map(|before| self.bytes[before]) == Some(b'\n')
                || *at == self.bytes.len()
        };
        let all: Vec<usize> = (change.from..=to).filter(begins).collect();
        let apart = all.len().div_ceil(PLACES).max(1);
        all.into_iter().step_by(apart).collect()
    }

    fn draw(&self, places: &[usize]) -> Screen {
        let mut screen = Screen::drawn_from(self.size, &self.before);
        let mut so_far = 0;
        for (change, place) in self.changes.iter().zip(places) {
            // A change never comes before the one that was said earlier.
            let place = (*place).clamp(so_far, self.bytes.len());
            screen.feed(&self.bytes[so_far..place]);
            screen.set_size(change.size.0, change.size.1);
            so_far = place;
        }
        screen.feed(&self.bytes[so_far..]);
        screen
    }
}

/// Output is held for so long at most. Every second the core is asked something
/// that tells whether an event is still to come.
const HELD: Duration = Duration::from_secs(2);
/// A program that was silent for so many times as long before some output as the
/// word on the new size came behind it has answered the change.
const ANSWERS: u64 = 10;

/// The last output, as long as an event may come that belongs before it.
pub(super) struct Held {
    at: Moment,
    since: Instant,
    bytes: Vec<u8>,
    /// Everything was read up to here, and this output with it.
    proof: Option<Moment>,
}

impl Tracked {
    /// Output of the main stream, in which `sure` bytes stand where they belong.
    pub(super) fn arrives(&mut self, desk: &mut Desk<'_>, bytes: &[u8], sure: usize) {
        // Before its first drawing there is nothing to resize, and some streams
        // bring their own sizes.
        let is_bare = |main: &Stream| main.painted && !main.sizes;
        let sure = match &self.main {
            Some(main) if is_bare(main) => sure.min(bytes.len()),
            _ => bytes.len(),
        };
        let (now, later) = bytes.split_at(sure);
        if !now.is_empty() {
            self.release(desk);
            self.stream(desk, now);
        }
        if later.is_empty() {
            return;
        }
        let held = self.held.get_or_insert_with(|| Held {
            at: desk.at,
            since: Instant::now(),
            bytes: Vec::new(),
            proof: None,
        });
        held.bytes.extend_from_slice(later);
        if held.bytes.len() > MOST {
            self.release(desk);
        }
    }

    /// What is held stands where it belongs.
    pub fn release(&mut self, desk: &mut Desk<'_>) {
        let Some(held) = self.held.take() else {
            return;
        };
        let now = std::mem::replace(&mut desk.at, held.at);
        self.stream(desk, &held.bytes);
        desk.at = now;
        if let (Some(until), Some(main)) = (held.proof, &self.main) {
            self.prove(desk, main.channel, until);
        }
    }

    /// Waits no longer for a word that does not come.
    pub fn release_old(&mut self, desk: &mut Desk<'_>) {
        if self
            .held
            .as_ref()
            .is_some_and(|held| held.since.elapsed() > HELD)
        {
            self.release(desk);
        }
    }

    /// Keeps a proof that is about what is held. False when nothing is.
    pub fn prove_later(&mut self, until: Moment) -> bool {
        let held = self.held.as_mut();
        held.map(|held| held.proof = Some(until)).is_some()
    }

    /// The core says a new size on another stream than the output.
    pub fn turned(&mut self, desk: &mut Desk<'_>, cols: u16, rows: u16) {
        let Some(held) = self.held.as_ref().filter(|_| self.size != (cols, rows)) else {
            self.release(desk);
            self.resize(desk, cols, rows);
            return;
        };
        let (word, at) = (desk.at, held.at);
        let silent = self.main.as_ref().map_or(0, |main| at.since(main.heard));
        if silent >= word.since(at).saturating_mul(ANSWERS) {
            desk.at = at;
            self.resize(desk, cols, rows);
            desk.at = word;
            self.release(desk);
        } else {
            if let Some(screen) = &mut self.screen {
                screen.doubt();
            }
            self.release(desk);
            self.resize(desk, cols, rows);
        }
    }
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
