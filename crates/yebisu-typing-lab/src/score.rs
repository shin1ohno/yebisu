//! Judges what was on the screen at every moment (docs/typing-lab.md).

use crate::{
    caret::same_line,
    recording::Note,
    replay::Schedule,
    screens::{BLANK, Timeline},
    session::Session,
    shown::{Drawn, Shown, WrongCell},
    truth::Truths,
};
use std::collections::VecDeque;
use yebisu_predict::{Counters, Key, Named, Overlay};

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
    /// Guessed cells inside a group that no screen can confirm or refute.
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
    accepted: Vec<usize>,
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
                KeyScore {
                    input,
                    judged: input && truth.changed && index == truth.last,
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
        let wrong = self.shown.wrong(self.timeline, &self.accepted);
        self.judge_secret(now, current, &wrong);
        if wrong.is_empty() {
            self.clean(now);
        } else if self.unjudgeable(current, &wrong) {
            self.keys[current].unjudged = true;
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
    /// key typed since makes of it.
    fn accept(&mut self) {
        let base = self.shown.base;
        self.accepted.clear();
        self.accepted.push(base);
        for truth in self.truths.keys[..self.pressed].iter().rev() {
            if truth.state <= base {
                break;
            }
            if self.accepted.last() == Some(&truth.state) {
                continue;
            }
            if truth.is_group() {
                let from = truth.before.max(base) + 1;
                let between = (from..truth.state).rev().take(MAX_BETWEEN);
                self.accepted.extend(between);
            }
            self.accepted.push(truth.state);
        }
    }

    /// Inside a group whose keys also erase or move, the server may never
    /// have shown what one key did: then a typed character or an erased
    /// cell can be neither confirmed nor refuted.
    fn unjudgeable(&self, current: usize, wrong: &[WrongCell]) -> bool {
        let truth = self.truths.keys[current];
        if current == truth.last {
            return false;
        }
        let group = &self.session.keys[truth.first..=truth.last];
        let plain = |key: &Option<Key>| {
            matches!(key, Some(Key::Text(_))) || matches!(key, Some(Key::Named(Named::Enter, _)))
        };
        if group.iter().all(|key| plain(&key.key)) {
            return false;
        }
        let typed: Vec<u32> = group
            .iter()
            .filter_map(|key| match &key.key {
                Some(Key::Text(text)) => Some(text),
                _ => None,
            })
            .flat_map(|text| text.chars())
            .map(|c| self.timeline.symbols.look(c.encode_utf8(&mut [0; 4])))
            .collect();
        wrong
            .iter()
            .all(|wrong| wrong.cell.look == BLANK || typed.contains(&wrong.cell.look))
    }

    fn judge_secret(&mut self, now: u64, current: usize, wrong: &[WrongCell]) {
        if !self.session.keys[current].is_secret() {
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

    /// Only at the end of a group is there one place the caret must be.
    fn judge_caret(&mut self, now: u64, current: usize) {
        if self.shown.guessed.is_none() || current != self.truths.keys[current].last {
            return;
        }
        let fits = |&index: &usize| {
            self.shown
                .caret_fits(self.timeline, self.timeline.state(index))
        };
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
        truth.is_group() && (from.x.min(to.x)..=from.x.max(to.x)).contains(&caret.x)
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
            let cells = self.shown.wrong(self.timeline, &[truth.state]);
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
        let plain = Shown {
            base: self.shown.base,
            ..Shown::default()
        };
        Ending {
            guessed: cells + usize::from(moved),
            server: self
                .session
                .last_screen
                .as_ref()
                .map(|want| differing_lines(&plain.lines(self.timeline), want)),
        }
    }

    pub fn last_shown(&self) -> &Shown {
        &self.shown
    }
}

fn differing_lines(a: &[String], b: &[String]) -> usize {
    let row = |rows: &[String], y: usize| rows.get(y).cloned().unwrap_or_default();
    (0..a.len().max(b.len()))
        .map(|y| differing(&row(a, y), &row(b, y)))
        .sum()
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
