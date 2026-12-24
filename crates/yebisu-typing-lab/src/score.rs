//! Judges what was on the screen at every moment (docs/typing-lab.md).

use crate::{
    caret::same_line,
    recording::Note,
    replay::Schedule,
    screens::{BLANK, State, Timeline},
    session::Session,
    shown::{Drawn, Shown, WrongCell, beside_server, trimmed, wrapped},
    truth::Truths,
};
use rustc_hash::FxHashSet;
use std::collections::VecDeque;
use yebisu_predict::{Counters, Key, Overlay};

/// The time a key has to be visible.
pub const VISIBLE: u64 = 10_000;
/// Screens in the middle of a group that are looked at.
const MAX_BETWEEN: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reason {
    #[default]
    Unknown,
    Drawn,
    Silent,
    Withheld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyScore {
    /// Typed into an input line and changed it.
    pub input: bool,
    /// The last (or only) key of its group: judged for visibility.
    pub judged: bool,
    pub visible: bool,
    /// Press to the first moment its result was on the display.
    pub first: Option<u64>,
    /// Most wrong cells at one moment.
    pub wrong: usize,
    pub wrong_caret: bool,
    pub leaked: bool,
    /// Inside a group, and nothing says what the screen was after this key:
    /// only a character that cannot come from the line is called wrong.
    pub unjudged: bool,
    /// Visible, but the suggestion after the caret was still the old one.
    pub stale_suggestion: bool,
    /// Frames, and time, that wrong cells outlived the server's answer.
    pub repair_frames: u32,
    pub repair: u64,
    /// What the engine counted this key as.
    pub reason: Reason,
}

/// One moment that `explain` prints.
#[derive(Clone, Debug)]
pub struct Miss {
    pub key: usize,
    pub kind: &'static str,
    /// Engine time.
    pub at: u64,
    pub shown: Shown,
    pub cells: Vec<WrongCell>,
}

/// How the last screen compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ending {
    /// Cells (and the caret) that differ from the same screen without a
    /// guess: the strict test.
    pub guessed: usize,
    /// Cells of the emulator's screen that differ from the server's own, if
    /// the server was asked. No guess is involved.
    pub server: Option<usize>,
}

pub struct Scorer<'a> {
    session: &'a Session,
    truths: &'a Truths,
    schedule: &'a Schedule,
    timeline: &'a Timeline,
    draw: u64,
    pub keys: Vec<KeyScore>,
    /// Moments with a guess and no key that could cause it.
    pub stray: u32,
    /// Filled when asked for.
    pub misses: Option<Vec<Miss>>,
    shown: Shown,
    /// Keys the engine was given.
    pressed: usize,
    checks: VecDeque<(u64, usize)>,
    /// Judged keys whose result has not been on the screen.
    waiting: VecDeque<usize>,
    /// The guess as a password step began: older than the password.
    before_secret: Vec<Drawn>,
    /// The key whose wrong cells still show, frames since the answer, and
    /// when the answer came.
    open: Option<(usize, u32, Option<u64>)>,
    counters: Counters,
    accepted: Vec<&'a State>,
}

impl<'a> Scorer<'a> {
    pub fn new(
        session: &'a Session,
        truths: &'a Truths,
        schedule: &'a Schedule,
        draw: u64,
        explain: bool,
    ) -> Self {
        let keys = truths
            .keys
            .iter()
            .zip(&session.keys)
            .enumerate()
            .map(|(index, (truth, key))| {
                let Note { input, .. } = key.note;
                let input = input && !key.is_secret() && (truth.changed || truth.is_group());
                let last = index == truth.last;
                KeyScore {
                    input,
                    judged: input && truth.changed && last,
                    unjudged: !last && truths.derived[index].is_none(),
                    ..KeyScore::default()
                }
            })
            .collect();
        Self {
            session,
            truths,
            schedule,
            timeline: &session.timeline,
            draw,
            keys,
            stray: 0,
            misses: explain.then(Vec::new),
            shown: Shown::default(),
            pressed: 0,
            checks: VecDeque::new(),
            waiting: VecDeque::new(),
            before_secret: Vec::new(),
            open: None,
            counters: Counters::default(),
            accepted: Vec::new(),
        }
    }

    /// Nothing happened until `now`: judges what stood until then.
    pub fn advance(&mut self, now: u64) {
        while let Some((_, key)) = self.checks.pop_front_if(|(at, _)| *at < now) {
            self.check(key);
        }
    }

    /// Key `index` is about to be given to the engine.
    pub fn press(&mut self, index: usize, counters: Counters) {
        // A key's result must stand until the next key at the latest.
        while let Some((_, key)) = self.checks.pop_front() {
            self.check(key);
        }
        self.counters = counters;
        // Until the new size arrives in a replay, the view has the old one; in
        // the app it has the new one at once. Such a key cannot be judged.
        let size = |state: usize| self.timeline.state(state).rows.len();
        let width = |state: usize| self.timeline.state(state).row(0).map(|row| row.cells.len());
        let (shown, wanted) = (self.shown.base, self.truths.keys[index].state);
        if (size(shown), width(shown)) != (size(wanted), width(wanted)) {
            self.keys[index].judged = false;
        }
        if self.keys[index].judged {
            let at = (self.schedule.press[index] + VISIBLE).saturating_sub(self.draw);
            if at < self.schedule.sent[index] {
                self.check(index);
            } else {
                self.checks.push_back((at, index));
            }
            self.waiting.push_back(index);
        }
        let secret = |index: usize| self.session.keys[index].is_secret();
        if secret(index) && !index.checked_sub(1).is_some_and(secret) {
            self.before_secret.clone_from(&self.shown.cells);
        }
        self.pressed = index + 1;
    }

    /// The engine has been given key `index`.
    pub fn told(&mut self, index: usize, counters: Counters) {
        let was = self.counters;
        self.keys[index].reason = if counters.drawn > was.drawn {
            Reason::Drawn
        } else if counters.withheld > was.withheld {
            Reason::Withheld
        } else if counters.silent > was.silent {
            Reason::Silent
        } else {
            Reason::Unknown
        };
    }

    /// The view at `now`, after a frame or anything else.
    pub fn shown(&mut self, now: u64, base: usize, overlay: Option<&Overlay>, frame: bool) {
        let before = (self.shown.guessing, self.shown.base);
        self.shown.set(base, overlay, self.timeline);
        if !self.shown.guessing && before == (false, base) {
            return;
        }
        self.resolve(now);
        let Some(current) = self.pressed.checked_sub(1) else {
            self.stray += u32::from(!self.shown.cells.is_empty());
            return;
        };
        if !self.shown.guessing {
            self.clean(now);
            return;
        }
        self.accept();
        let wrong = self
            .shown
            .wrong(self.timeline, self.accepted.iter().copied());
        self.judge_secret(now, current, &wrong);
        if wrong.is_empty() {
            self.clean(now);
        } else if self.keys[current].unjudged && self.may_be_right(current, &wrong) {
            self.miss(current, "unjudged", now, &wrong);
        } else {
            self.keys[current].wrong = self.keys[current].wrong.max(wrong.len());
            let (key, frames, since) = self.open.get_or_insert((current, 0, None));
            if base >= self.truths.keys[*key].settled {
                *frames += u32::from(frame);
                since.get_or_insert(now);
            }
            self.miss(current, "wrong", now, &wrong);
            return;
        }
        self.judge_caret(now, current);
    }

    /// The screens that the guess may show: the confirmed one, and what each
    /// key pressed since makes of it. Never what a later key does.
    fn accept(&mut self) {
        let (base, timeline, truths) = (self.shown.base, self.timeline, self.truths);
        self.accepted.clear();
        self.accepted.push(timeline.state(base));
        let Some(current) = self.pressed.checked_sub(1) else {
            return;
        };
        for index in (0..=current).rev() {
            let truth = truths.keys[index];
            if truth.state <= base {
                break;
            }
            if index == truth.last || (self.keys[index].unjudged && index == current) {
                self.accepted.push(timeline.state(truth.state));
            }
            self.accepted.extend(&truths.derived[index]);
            if truth.is_group() && (index == current || index == truth.last) {
                self.accept_between(index, base);
            }
        }
    }

    /// Screens the server had inside a group before it had the key after
    /// `index`.
    fn accept_between(&mut self, index: usize, base: usize) {
        let truth = self.truths.keys[index];
        let next = self
            .session
            .keys
            .get(index + 1)
            .map_or(u64::MAX, |key| key.t);
        let timeline = self.timeline;
        let states = &timeline.states;
        let from = truth.before.max(base) + 1;
        let between = states.get(from..truth.state).unwrap_or_default().iter();
        self.accepted
            .extend(between.filter(|state| state.t < next).take(MAX_BETWEEN));
    }

    /// Whether every wrong cell of an unjudged key could still be right: it
    /// is empty, was typed in this group, or stands on or beside the line
    /// before or after it.
    fn may_be_right(&self, current: usize, wrong: &[WrongCell]) -> bool {
        let truth = self.truths.keys[current];
        let typed = self.session.keys[truth.first..=current]
            .iter()
            .filter_map(|key| match &key.key {
                Some(Key::Text(text)) => Some(text),
                _ => None,
            })
            .flat_map(|text| text.chars())
            .map(|c| self.timeline.symbols.look(c.encode_utf8(&mut [0; 4])));
        let near = [truth.before, truth.state].into_iter().flat_map(|index| {
            let state = self.timeline.state(index);
            let y = state.caret.map_or(0, |caret| i32::from(caret.y));
            let rows = (y - 1..=y + 1).filter_map(|y| state.row(y));
            rows.flat_map(|row| row.cells.iter().map(|cell| cell.look))
        });
        let known: FxHashSet<u32> = typed.chain(near).chain([BLANK]).collect();
        wrong.iter().all(|wrong| known.contains(&wrong.cell.look))
    }

    fn judge_secret(&mut self, now: u64, current: usize, wrong: &[WrongCell]) {
        let key = &self.session.keys[current];
        if !key.is_secret() {
            return;
        }
        // The terminal itself echoes what is typed before the prompt shows.
        let echoed = key.tty.is_some_and(|tty| tty.echo) && wrong.is_empty();
        if echoed && self.truths.keys[current].changed {
            return;
        }
        let leaked: Vec<WrongCell> = self
            .shown
            .cells
            .iter()
            .filter(|cell| {
                let place = |old: &Drawn| (old.x, old.y, old.look) == (cell.x, cell.y, cell.look);
                cell.look != BLANK
                    && !self.before_secret.iter().any(place)
                    && (cell.unconfirmed || wrong.iter().any(|wrong| wrong.cell == **cell))
            })
            .map(|cell| WrongCell {
                cell: *cell,
                want: BLANK,
            })
            .collect();
        if !leaked.is_empty() {
            self.keys[current].leaked = true;
            self.miss(current, "leaked", now, &leaked);
        }
    }

    fn judge_caret(&mut self, now: u64, current: usize) {
        if self.shown.guessed.is_none() || self.keys[current].unjudged {
            return;
        }
        let fits = |state: &&State| self.shown.caret_fits(self.timeline, state);
        if self.accepted.iter().any(fits) || self.between_group_carets(current) {
            return;
        }
        self.keys[current].wrong_caret = true;
        self.miss(current, "caret", now, &[]);
    }

    /// A caret inside the stretch that the last group typed: the engine shows
    /// a part of the group's keys.
    fn between_group_carets(&self, current: usize) -> bool {
        let truth = self.truths.keys[current];
        let (Some(caret), Some(from), Some(to)) = (
            self.shown.caret(self.timeline),
            self.timeline.state(truth.before).caret,
            self.timeline.state(truth.state).caret,
        ) else {
            return false;
        };
        let known = self.truths.derived[truth.first..truth.last]
            .iter()
            .all(Option::is_some);
        !known && (from.x.min(to.x)..=from.x.max(to.x)).contains(&caret.x)
    }

    fn check(&mut self, key: usize) {
        let truth = self.truths.keys[key];
        let after = self.timeline.state(truth.state);
        let visible = self.has(key);
        self.keys[key].visible = visible;
        if visible {
            self.keys[key].stale_suggestion = self.shown.stale_suggestion(self.timeline, after);
        } else {
            let at = self.schedule.press[key] + VISIBLE - self.draw;
            let cells = self.shown.wrong(self.timeline, [after]);
            self.miss(key, "late", at, &cells);
        }
    }

    /// Whether the view shows what key `key` did.
    fn has(&self, key: usize) -> bool {
        let truth = self.truths.keys[key];
        let after = self.timeline.state(truth.state);
        self.shown.equals(self.timeline, after)
            || (self.shown.cells.is_empty()
                && self.shown.base >= truth.settled
                && self.shown.base <= truth.state
                && same_line(self.timeline.state(self.shown.base), after))
    }

    /// The oldest keys whose result, or a later key's, now stands.
    fn resolve(&mut self, now: u64) {
        let past = |key: usize| {
            self.shown.cells.is_empty() && self.shown.base >= self.truths.keys[key].state
        };
        let Some(count) = (0..self.waiting.len())
            .rev()
            .find(|&index| past(self.waiting[index]) || self.has(self.waiting[index]))
        else {
            return;
        };
        for key in self.waiting.drain(..=count) {
            let at = (now + self.draw).saturating_sub(self.schedule.press[key]);
            self.keys[key].first = Some(at);
        }
    }

    fn clean(&mut self, now: u64) {
        if let Some((key, frames, since)) = self.open.take() {
            let score = &mut self.keys[key];
            score.repair_frames = score.repair_frames.max(frames);
            if let Some(since) = since {
                score.repair = score.repair.max(now - since);
            }
        }
    }

    fn miss(&mut self, key: usize, kind: &'static str, at: u64, cells: &[WrongCell]) {
        if let Some(misses) = &mut self.misses {
            misses.push(Miss {
                key,
                kind,
                at,
                shown: self.shown.clone(),
                cells: cells.to_vec(),
            });
        }
    }

    /// Everything has happened: judges the rest and the last screen.
    pub fn finish(&mut self, now: u64) -> Ending {
        self.advance(u64::MAX);
        self.clean(now);
        let base = self.timeline.state(self.shown.base);
        let place = base.caret.map(|caret| (caret.x, caret.y));
        let moved = self.shown.guessed.is_some_and(|at| Some(at) != place);
        let cells = self.shown.wrong_cells_at(base, 0);
        Ending {
            guessed: cells + usize::from(moved),
            server: self.beside_server().map(|rows| differing_cells(&rows)),
        }
    }

    /// The last confirmed screen without a guess and the server's own, row by
    /// row, if the server was asked.
    pub fn beside_server(&self) -> Option<Vec<(String, String)>> {
        let lines = self.session.last_screen.as_ref()?;
        let plain = Shown {
            base: self.shown.base,
            ..Shown::default()
        };
        let state = self.timeline.state(self.shown.base);
        let cols = state.rows.first().map_or(1, |row| row.cells.len());
        // The two emulators need not agree on what wrapped, and only that is
        // no difference: compare rows, or lines if those are closer.
        let rows = beside_server(&plain.text(self.timeline), &wrapped(lines, cols));
        let lines = beside_server(&plain.joined(self.timeline), &trimmed(lines));
        let closer = differing_cells(&lines) < differing_cells(&rows);
        Some(if closer { lines } else { rows })
    }
}

fn differing_cells(rows: &[(String, String)]) -> usize {
    rows.iter().map(|(a, b)| differing(a, b)).sum()
}

fn differing(a: &str, b: &str) -> usize {
    if a == b {
        return 0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    (0..a.len().max(b.len()))
        .filter(|&index| a.get(index) != b.get(index))
        .count()
}

#[cfg(test)]
#[path = "score_tests.rs"]
mod tests;
