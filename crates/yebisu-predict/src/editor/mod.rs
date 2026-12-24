//! Guesses for full-screen editors: vim, Neovim, nano and the search row of
//! less.
//!
//! An editor's keys change a window, not a line: Enter moves every row below
//! it, a wrapped line pushes the rest down, and in a vi most letters are not
//! text at all. So the whole window is modelled as lines of text
//! ([`text::Page`]), every key turns one [`view::View`] into the next, and a
//! screen confirms the view it shows, cell by cell. What setups do
//! differently is tried out when a guess fails and remembered
//! ([`habits::Habits`]). Letters are drawn only where the mode that types
//! them is certain.

mod draw;
mod habits;
mod lay;
mod look;
mod motion;
mod others;
mod read;
mod resolve;
mod rows;
mod safe;
mod teach;
mod text;
mod vi;
mod view;

use crate::{Hint, Key, Named, Overlay, grid::Grid, rtt::Rtt};
use habits::{Act, Habits, Kind};
use lay::{Area, Looks};
use read::{Banner, Sign};
pub(crate) use safe::modelled;
use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};
use view::{Mode, Stepper, View};

/// How long a screen that fits no guess may be a half-drawn one.
const HALF_DRAWN: Duration = Duration::from_millis(60);
/// How long a program that has a key may take to show it.
const REDRAW: Duration = Duration::from_millis(150);
/// How much longer a vi may keep an escape to itself.
const ESCAPE: Duration = Duration::from_millis(900);
/// Keys kept while the server is silent.
const MAX_PENDING: usize = 512;
/// Signs remembered.
const MAX_SIGNS: usize = 64;

/// What became of a key, for the counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Drawn,
    Withheld,
    Silent,
}

#[derive(Clone, Debug)]
struct Sent {
    key: Key,
    at: Duration,
    number: u64,
    /// The last piece of its key.
    whole: bool,
    /// What the editor shows after it, and what that rests on.
    view: View,
    acts: Vec<Act>,
    drawn: bool,
}

#[derive(Default)]
pub(crate) struct Editor {
    /// The editor on the screen.
    on: Option<Kind>,
    /// One for each kind of editor seen.
    known: Vec<Habits>,
    area: Option<Area>,
    looks: Looks,
    /// The confirmed view; the pending ones follow from it.
    base: Option<View>,
    pending: VecDeque<Sent>,
    /// Which mode each sign was seen in; `None` for more than one.
    signs: HashMap<Sign, Option<Mode>>,
    /// The screen before the current one, and the current one's sign.
    earlier: Grid,
    sign_now: Option<Sign>,
    /// This editor names the mode in which letters are typed.
    banners: bool,
    /// Keys sent when a program took the whole screen: those after them are
    /// not the shell's.
    whole_since: Option<u64>,
    /// Any screen was seen.
    started: bool,
    /// Since when the screen fits no view.
    missed: Option<Duration>,
    /// The view before an escape that is the last key on the screen.
    escaped: Option<View>,
    /// Guesses up to this key are not shown: a later one has changed the
    /// screen in a way only the program knows.
    outdated: u64,
    /// The keys up to this one may have brought another program into the
    /// window: nothing is drawn until the screen speaks for the editor.
    strange: Option<u64>,
    /// Letters were typed by its keys, and the mode was not on the screen.
    unsaid: bool,
    /// Typing showed just where this editor puts it, without a mode on the
    /// screen: it is set up not to name it.
    quiet: bool,
    /// Nothing more to try until another screen comes.
    stuck: bool,
    numbered: u64,
    received: (u64, Duration),
    heard: Duration,
    rtt: Rtt,
    pub(crate) overlay: Option<Overlay>,
    /// Confirm times of drawn keys and repairs since the last look.
    pub(crate) confirmed: Vec<Duration>,
    pub(crate) repaired: u64,
}

impl Editor {
    pub(crate) fn is_on(&self) -> bool {
        self.on.is_some()
    }

    fn habits(&self) -> Option<&Habits> {
        let kind = self.on?;
        self.known.iter().find(|habits| habits.kind == kind)
    }

    fn habits_mut(&mut self) -> Option<&mut Habits> {
        let kind = self.on?;
        self.known.iter_mut().find(|habits| habits.kind == kind)
    }

    /// A key was sent; `pieces` is what the program may show it in.
    pub(crate) fn key(&mut self, now: Duration, pieces: &[Key], grid: &Grid) -> Outcome {
        self.numbered += 1;
        if self.pending.len() + pieces.len() > MAX_PENDING {
            self.pending.clear();
            self.base = self.on.map(|_| View::new(Mode::Unknown, None));
        }
        let first = self.pending.len();
        for (index, key) in pieces.iter().enumerate() {
            let (view, acts) = self.after(self.pending.len(), key);
            self.pending.push_back(Sent {
                key: key.clone(),
                at: now,
                number: self.numbered,
                whole: index + 1 == pieces.len(),
                view,
                acts,
                drawn: false,
            });
        }
        self.suspect();
        self.draw(grid);
        let sent = || self.pending.iter().skip(first);
        if sent().all(|sent| sent.drawn) {
            Outcome::Drawn
        } else if sent().all(|sent| sent.view.clear()) {
            Outcome::Withheld
        } else {
            Outcome::Silent
        }
    }

    /// The keys no screen has shown yet, for whoever comes after the editor.
    pub(crate) fn unanswered(&self) -> Vec<(Duration, u64, Key, bool)> {
        self.pending
            .iter()
            .map(|sent| (sent.at, sent.number, sent.key.clone(), sent.whole))
            .collect()
    }

    /// Keys sent whose result no screen has shown yet.
    pub(crate) fn waiting(&self) -> usize {
        self.pending.iter().filter(|sent| sent.whole).count()
    }

    pub(crate) fn waiting_since(&self) -> Option<Duration> {
        self.pending.front().map(|sent| sent.at)
    }

    pub(crate) fn received(&mut self, now: Duration, keys: u64) {
        if keys > self.received.0 {
            self.received = (keys, now);
        }
    }

    pub(crate) fn reset(&mut self, same_program: bool) {
        let numbered = self.numbered;
        if same_program {
            self.leave();
            self.pending.clear();
        } else {
            *self = Self {
                numbered,
                ..Self::default()
            };
        }
    }

    /// The view behind the first `count` pending keys.
    fn view(&self, count: usize) -> Option<&View> {
        match count.checked_sub(1) {
            None => self.base.as_ref(),
            Some(last) => self.pending.get(last).map(|sent| &sent.view),
        }
    }

    fn after(&self, count: usize, key: &Key) -> (View, Vec<Act>) {
        let (Some(habits), Some(view)) = (self.habits(), self.view(count)) else {
            return (View::new(Mode::Unknown, None), Vec::new());
        };
        self.step(habits, view, key)
    }

    fn step(&self, habits: &Habits, view: &View, key: &Key) -> (View, Vec<Act>) {
        let mut stepper = Stepper {
            habits,
            area: self.area,
            style: self.looks.blank,
            code: view.page.as_ref().map(look::Code::read).unwrap_or_default(),
            acts: Vec::new(),
        };
        let next = stepper.step(view, key);
        (next, stepper.acts)
    }

    /// Every pending key's view from the confirmed one.
    fn replay(&mut self) {
        for index in 0..self.pending.len() {
            let Some(key) = self.pending.get(index).map(|sent| sent.key.clone()) else {
                return;
            };
            let (view, acts) = self.after(index, &key);
            if let Some(sent) = self.pending.get_mut(index) {
                sent.view = view;
                sent.acts = acts;
            }
        }
    }

    fn leave(&mut self) {
        self.on = None;
        self.base = None;
        self.area = None;
        self.overlay = None;
        self.missed = None;
        self.strange = None;
        self.unsaid = false;
        self.quiet = false;
        self.stuck = false;
        for sent in &mut self.pending {
            sent.view = View::new(Mode::Unknown, None);
            sent.acts.clear();
            sent.drawn = false;
        }
    }

    /// The server's screen as of `now`. False when no known editor draws it.
    pub(crate) fn frame(&mut self, now: Duration, grid: &Grid, hint: Hint<'_>) -> bool {
        self.heard = now;
        let first = !std::mem::replace(&mut self.started, true);
        if hint.alternate_screen == Some(true) {
            self.whole_since.get_or_insert(self.numbered);
        } else {
            self.whole_since = None;
        }
        let kind = read::kind(grid, hint, self.on);
        let Some(kind) = kind else {
            if self.on.is_some() {
                self.leave();
            }
            let count = self.contained(now).0;
            self.pending.drain(..count);
            self.earlier.clone_from(grid);
            return false;
        };
        if self.on != Some(kind) {
            self.enter(kind, first, grid);
        }
        let sign = read::sign(grid, self.area, hint);
        self.sign_now = Some(sign);
        if sign.banner == Banner::Insert
            && let Some(habits) = self.habits_mut()
        {
            habits.modern = true;
            self.banners = true;
        }
        let numbered = self
            .area
            .is_some_and(|area| area.numbers != lay::Numbers::None || area.bottom + 1 < grid.rows);
        if (numbered || read::ruler(grid))
            && let Some(habits) = self.habits_mut()
        {
            // Without a set-up of its own vim shows none of this, and with
            // one it is no longer the old vi.
            habits.dressed = true;
            habits.modern = true;
        }
        if sign.banner == Banner::Other {
            self.base = Some(View::new(Mode::Unknown, None));
            let count = self.contained(now).0;
            self.pending.drain(..count);
            self.replay();
            self.overlay = None;
            return false;
        }
        if grid.caret.is_some() {
            let modes: Vec<Mode> = self.pending.iter().map(|sent| sent.view.mode).collect();
            self.reconcile(now, grid, sign);
            let found = modes.len().saturating_sub(self.pending.len());
            let last = found.checked_sub(1).and_then(|last| modes.get(last));
            self.judge(sign.banner, last.copied());
        }
        self.earlier.clone_from(grid);
        self.draw(grid);
        true
    }

    fn enter(&mut self, kind: Kind, first: bool, grid: &Grid) {
        let renamed = self.on.is_some_and(|on| on.vi()) && kind.vi();
        self.on = Some(kind);
        if !self.known.iter().any(|habits| habits.kind == kind) {
            self.known.push(Habits::new(kind));
        }
        if renamed {
            return self.replay();
        }
        // An editor that has just started has a known mode. One that was
        // there before this connection may be in any.
        let mode = match kind {
            Kind::Nano => Mode::Insert,
            Kind::Less => Mode::Normal,
            _ if first => Mode::Unknown,
            _ => Mode::Normal,
        };
        self.missed = None;
        self.stuck = false;
        self.strange = (kind.vi() && first).then_some(self.numbered);
        self.escaped = None;
        self.unsaid = false;
        self.quiet = false;
        self.banners = false;
        self.area = None;
        self.base = Some(View::new(mode, None));
        // What was typed before the command that started it is the shell's.
        let shell = self.pending.iter().rposition(|sent| {
            crate::learn::leaves_line(&sent.key)
                && self.whole_since.is_none_or(|since| sent.number <= since)
        });
        if let Some(last) = shell {
            self.pending.drain(..=last);
        }
        self.look(grid);
        self.replay();
    }

    /// Finds the window again.
    fn look(&mut self, grid: &Grid) {
        let Some(habits) = self.habits() else { return };
        if let Some(area) = read::area(grid, habits.kind) {
            self.looks = read::looks(grid, &area, habits);
            self.area = Some(area);
        }
    }

    /// Time passed. The caller draws again when this returns true.
    pub(crate) fn tick(&mut self, now: Duration, grid: &Grid) -> bool {
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return false;
        }
        let before = self.overlay.clone();
        self.expire(now, grid);
        self.draw(grid);
        before != self.overlay
    }

    pub(crate) fn deadline(&self) -> Option<Duration> {
        self.on?;
        let missed = self
            .missed
            .filter(|_| !self.stuck)
            .map(|since| since + HALF_DRAWN);
        [missed, self.expiry()].into_iter().flatten().min()
    }

    fn expiry(&self) -> Option<Duration> {
        self.settled(0)
    }

    /// When the pending key `index` can no longer be on its way.
    fn settled(&self, index: usize) -> Option<Duration> {
        let sent = self.pending.get(index)?;
        if matches!(sent.key, Key::Named(Named::Esc, _)) || self.begins_sequence(index) {
            // It may begin the sequence of another key, or go on with it: a
            // vi waits for the next one up to a second.
            return match self.pending.get(index + 1) {
                Some(_) => self.settled(index + 1),
                None => self.arrived(sent).map(|at| at + ESCAPE),
            };
        }
        self.arrived(sent)
    }

    fn arrived(&self, sent: &Sent) -> Option<Duration> {
        let (keys, at) = self.received;
        if sent.number <= keys {
            let at = at.max(sent.at);
            // With no screen since, the answer may be held up behind a lost
            // packet as well as not exist.
            let patience = if self.heard > at {
                REDRAW
            } else {
                REDRAW.max(self.rtt.overdue())
            };
            return Some(at + patience);
        }
        (self.heard > sent.at + self.rtt.least()).then(|| sent.at + self.rtt.overdue())
    }

    /// The least and the most pending keys that the screen may contain.
    fn contained(&self, now: Duration) -> (usize, usize) {
        let trip = self.rtt.least() * 3 / 4;
        let oldest = (0..self.pending.len())
            .take_while(|index| self.settled(*index).is_some_and(|at| at <= now))
            .count();
        let newest = self
            .pending
            .iter()
            .take_while(|sent| sent.at + trip <= now)
            .count();
        (oldest, newest.max(oldest))
    }

    /// The mode that `sign` stands for, as far as it was learned.
    fn mode_of(&self, sign: Sign) -> Option<Mode> {
        match sign.banner {
            Banner::Insert => return Some(Mode::Insert),
            Banner::Normal => return Some(Mode::Normal),
            Banner::Replace => return Some(Mode::Replace),
            Banner::Visual => return Some(Mode::Visual { lines: false }),
            // An editor that says so while letters are typed is in its
            // command mode when it says nothing.
            Banner::None if self.banners => return Some(Mode::Normal),
            Banner::None | Banner::Other => {}
        }
        self.signs.get(&sign).copied().flatten()
    }

    /// `mode` was certain on a screen with `sign`.
    fn learn_sign(&mut self, sign: Sign, mode: Mode) {
        if sign.banner != Banner::None || !matches!(mode, Mode::Normal | Mode::Insert) {
            return;
        }
        if self.signs.len() >= MAX_SIGNS {
            self.signs.clear();
        }
        let known = self.signs.entry(sign).or_insert(Some(mode));
        if *known != Some(mode) {
            *known = None;
        }
    }
}

/// Whether a screen that says `sign` may show a view in `mode`.
fn agree(sign: Option<Mode>, mode: Mode) -> bool {
    match (sign, mode) {
        (None, _) | (_, Mode::Entry(_)) => true,
        (Some(Mode::Visual { .. }), Mode::Visual { .. }) => true,
        (Some(sign), mode) => sign == mode,
    }
}

#[cfg(test)]
#[path = "../editor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../editor_safe_tests.rs"]
mod safe_tests;
