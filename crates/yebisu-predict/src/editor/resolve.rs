//! Which of the pending keys a screen contains, and what it teaches when it
//! shows none of the guesses.

use super::{
    Editor, HALF_DRAWN, Sent, agree,
    habits::{Above, Act, Habits, Kind},
    lay::{Laid, Looks, Wrap, lay},
    read::{self, Sign},
    text::Page,
    view::{Mode, View},
};
use crate::{
    Key, Style,
    grid::{Caret, Grid},
    line::{Glyph, Line},
    sym::Sym,
};
use std::{sync::Arc, time::Duration};

/// Indents tried for a new line whose own was not foreseen.
const INDENTS: [i16; 10] = [4, 2, 8, 3, 1, -4, -2, -8, 6, 0];

/// How well a view fits a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fit {
    No,
    /// The caret's line and all that the keys changed; not some other rows.
    Partly,
    Whole,
}

pub(super) fn same_symbol(shown: &str, guessed: &str) -> bool {
    shown == guessed || (shown.trim().is_empty() && guessed.trim().is_empty())
}

/// Rows of the screen where `laid` differs from it.
fn differing(laid: &Laid, grid: &Grid) -> Vec<u16> {
    let area = laid.area;
    (area.top..area.bottom)
        .filter(|&y| {
            laid.row(y).iter().zip(area.left..).any(|(spot, x)| {
                spot.as_ref().is_some_and(|spot| {
                    grid.slot(x, y).is_none_or(|slot| {
                        !same_symbol(slot.sym.as_str(), spot.sym.as_str())
                            || slot.spacer != (spot.width == 0)
                    })
                })
            })
        })
        .collect()
}

/// Rows in which two views of the same window differ.
fn moved(a: &Laid, b: &Laid) -> Vec<u16> {
    let area = a.area;
    (area.top..area.bottom)
        .filter(|&y| a.row(y) != b.row(y))
        .collect()
}

/// Whether the row for commands shows `entry`.
fn shows_entry(grid: &Grid, caret: Caret, entry: &Line) -> bool {
    let mut x = 0;
    let mut place = None;
    for (index, glyph) in entry.glyphs.iter().enumerate() {
        if index == entry.caret {
            place = Some(x);
        }
        let same = grid
            .slot(x, caret.y)
            .is_some_and(|slot| same_symbol(slot.sym.as_str(), glyph.sym.as_str()));
        if !same {
            return false;
        }
        x += u16::from(glyph.width);
    }
    place.unwrap_or(x) == caret.x && (x..grid.cols).all(|x| grid.blank(x, caret.y))
}

impl Editor {
    pub(super) fn laid(&self, habits: &Habits, page: &Page) -> Option<Laid> {
        let mut buffer = [0; 4];
        let trail = habits
            .trail
            .map(|sign| (Sym::new(sign.encode_utf8(&mut buffer)), Style::default()));
        let looks = Looks {
            trail,
            ..self.looks.clone()
        };
        Some(lay(page, &self.area?, habits.wrap(), &looks))
    }

    fn fits(&self, habits: &Habits, base: Option<&Laid>, view: &View, grid: &Grid) -> Fit {
        let Some(caret) = grid.caret else {
            return Fit::No;
        };
        if let Mode::Entry(_) = view.mode {
            let fits = view
                .entry
                .as_ref()
                .is_some_and(|entry| shows_entry(grid, caret, entry));
            return if fits { Fit::Whole } else { Fit::No };
        }
        let Some(laid) = view
            .page
            .as_ref()
            .filter(|_| view.clear())
            .and_then(|page| self.laid(habits, page))
        else {
            return Fit::No;
        };
        if laid.caret != (caret.x, caret.y) {
            return Fit::No;
        }
        let off = differing(&laid, grid);
        if off.is_empty() {
            return Fit::Whole;
        }
        let own = view.page.as_ref().and_then(|page| {
            let from = *laid.starts.get(page.caret.line)?;
            let to = laid
                .starts
                .get(page.caret.line + 1)
                .copied()
                .unwrap_or(caret.y + 1);
            Some(from..to.max(caret.y + 1))
        });
        let touched = base.map(|base| moved(base, &laid)).unwrap_or_default();
        let harmless = |y: &u16| !own.as_ref().is_some_and(|own| own.contains(y)) && !touched.contains(y);
        if off.len() * 2 <= usize::from(laid.area.height()) && off.iter().all(harmless) {
            Fit::Partly
        } else {
            Fit::No
        }
    }

    /// The fewest pending keys of `counts` whose result the screen shows.
    fn fit(
        &self,
        habits: &Habits,
        pending: &[(&View, bool)],
        grid: &Grid,
        sign: Option<Mode>,
        least: usize,
    ) -> Option<(usize, bool)> {
        let base = self.base.as_ref()?;
        let laid = base
            .page
            .as_ref()
            .and_then(|page| self.laid(habits, page));
        let mut partly = None;
        for count in least..=pending.len() {
            let view = match count.checked_sub(1) {
                None => base,
                Some(last) => pending.get(last)?.0,
            };
            if !agree(sign, view.mode) {
                continue;
            }
            match self.fits(habits, laid.as_ref(), view, grid) {
                Fit::Whole => return Some((count, true)),
                Fit::Partly => partly = partly.or(Some((count, false))),
                Fit::No => {}
            }
        }
        partly
    }

    fn views(&self, count: usize) -> Vec<(&View, bool)> {
        self.pending
            .iter()
            .take(count)
            .map(|sent| (&sent.view, sent.whole))
            .collect()
    }

    pub(super) fn reconcile(&mut self, now: Duration, grid: &Grid, sign: Sign) {
        let (oldest, newest) = self.contained(now);
        let mode = self.mode_of(sign);
        let found = self.habits().and_then(|habits| {
            let views = self.views(newest);
            self.fit(habits, &views, grid, mode, oldest)
                .or_else(|| self.fit(habits, &views, grid, mode, 0))
        });
        if let Some((count, whole)) = found {
            self.confirm(now, count, whole, grid, Some(sign));
            return;
        }
        if self.taught(now, newest, grid, mode, Some(sign)) {
            return;
        }
        if self.pending.is_empty() {
            self.force(0, grid, Some(sign));
            return;
        }
        if self.resolved(now, oldest, newest, grid, mode) {
            return;
        }
        self.stuck = false;
        self.missed.get_or_insert(now);
    }

    /// The screen shows the first `count` pending keys.
    fn confirm(
        &mut self,
        now: Duration,
        count: usize,
        whole: bool,
        grid: &Grid,
        sign: Option<Sign>,
    ) {
        let Some(mut view) = self.view(count).cloned() else {
            return;
        };
        let mut typed = false;
        let sent: Vec<Sent> = self.pending.drain(..count).collect();
        let mut before = self.base.clone();
        for sent in &sent {
            // A key that changes nothing to see proves nothing.
            let changed = before.as_ref().is_none_or(|before| differ(before, &sent.view));
            if changed && let Some(habits) = self.habits_mut() {
                for act in &sent.acts {
                    habits.right(*act);
                    if let Act::Margin(rows) = act {
                        habits.moved(*rows, false);
                    }
                }
            }
            typed |= changed
                && sent.view.mode == Mode::Insert
                && matches!(&sent.key, Key::Text(_))
                && before.as_ref().is_some_and(|before| before.mode == Mode::Insert);
            let took = now.saturating_sub(sent.at);
            if sent.drawn && sent.whole {
                self.confirmed.push(took);
            }
            self.rtt.sample(took);
            before = Some(sent.view.clone());
        }
        if let Some(sign) = sign
            && (typed || self.pending.is_empty() && view.mode == Mode::Normal)
        {
            self.learn_sign(sign, view.mode);
        }
        self.missed = None;
        self.stuck = false;
        if !matches!(view.mode, Mode::Entry(_)) {
            self.refresh(&mut view, whole, grid);
        }
        self.base = Some(view);
        self.replay();
    }

    /// Takes the server's looks, and rows that were not known, into a view
    /// that the screen confirms.
    fn refresh(&mut self, view: &mut View, whole: bool, grid: &Grid) {
        let Some(habits) = self.habits().cloned() else {
            return;
        };
        let habits = &habits;
        let wrap = habits.wrap;
        let Some(area) = self.area else { return };
        self.looks = {
            let looks = read::looks(grid, &area, habits);
            Looks {
                filler: looks.filler.or_else(|| self.looks.filler.take()),
                ..looks
            }
        };
        let Some(page) = view.page.as_mut() else {
            return;
        };
        if !whole {
            let line = page.line().cloned();
            if let Some(read) = read::page(grid, &area, habits, area.top) {
                let at = page.caret.at;
                *page = read.page;
                if let (Some(line), Some(own)) = (line, page.line_mut()) {
                    *own = line;
                    page.caret.at = at;
                }
            }
            return;
        }
        let laid = lay(page, &area, wrap.unwrap_or(Wrap::Char), &self.looks);
        // From the first row that was not known on, the screen says more.
        let unknown = page.lines.iter().position(|line| !line.known);
        let last = laid.starts.len();
        let from = unknown.or((last < page.lines.len()).then_some(last));
        let behind = page.lines.len() == last && page.after == super::text::After::More;
        if let Some(row) = unknown.and_then(|line| laid.starts.get(line)) {
            if unknown.is_some_and(|line| line > page.caret.line)
                && let Some(read) = read::page(grid, &area, habits, *row)
                && let Some(from) = from
            {
                page.lines.truncate(from);
                page.lines.extend(read.page.lines);
                page.after = read.page.after;
            } else if let Some(read) = read::page(grid, &area, habits, area.top) {
                *page = read.page;
            }
        } else if behind || from.is_some() {
            let row = laid
                .starts
                .get(last.saturating_sub(1))
                .copied()
                .unwrap_or(area.top);
            // The last line that fits, and what is new below it.
            let next = page.lines.get(last.saturating_sub(1)).map_or(row, |line| {
                let rows = super::lay::spans(line, area.width(), wrap.unwrap_or(Wrap::Char)).len();
                row + u16::try_from(rows).unwrap_or(0)
            });
            if next < area.bottom
                && page.caret.line < last
                && let Some(read) = read::page(grid, &area, habits, next)
            {
                page.lines.truncate(last);
                page.lines.extend(read.page.lines);
                page.after = read.page.after;
            }
        }
        restyle(page, &laid, grid);
    }

    /// Tries what other setups do. When the screen shows one of those, this
    /// editor is known to do it that way.
    fn taught(
        &mut self,
        now: Duration,
        newest: usize,
        grid: &Grid,
        mode: Option<Mode>,
        sign: Option<Sign>,
    ) -> bool {
        let Some(habits) = self.habits() else {
            return false;
        };
        let mut starts = vec![habits.clone()];
        if let Some(sign) = trailing(grid).filter(|sign| habits.trail != Some(*sign)) {
            let mut start = habits.clone();
            start.trail = Some(sign);
            starts.push(start);
        }
        let mut found = None;
        'acts: for (index, sent) in self.pending.iter().take(newest).enumerate() {
            if !sent.view.clear() {
                break;
            }
            for act in &sent.acts {
                let tries = starts.iter().enumerate().flat_map(|(at, start)| {
                    let same = (at > 0).then(|| start.clone());
                    same.into_iter().chain(others(start, *act))
                });
                for other in tries {
                    let views = self.trial(&other, newest);
                    let pairs: Vec<(&View, bool)> =
                        views.iter().map(|view| (view, true)).collect();
                    let fit = self.fit(&other, &pairs, grid, mode, index + 1);
                    if let Some((_, true)) = fit {
                        found = Some((other, *act));
                        break 'acts;
                    }
                }
            }
        }
        let Some((other, act)) = found else {
            return false;
        };
        if let Some(habits) = self.habits_mut() {
            *habits = other;
            habits.learned(act);
            if let Act::Margin(rows) = act {
                habits.moved(rows, true);
            }
        }
        self.count_repair(newest);
        self.replay();
        let fit = self.habits().and_then(|habits| {
            let views = self.views(newest);
            self.fit(habits, &views, grid, mode, 0)
        });
        if let Some((count, whole)) = fit {
            self.confirm(now, count, whole, grid, sign);
        }
        true
    }

    fn trial(&self, habits: &Habits, count: usize) -> Vec<View> {
        let mut views: Vec<View> = Vec::with_capacity(count);
        for sent in self.pending.iter().take(count) {
            let Some(before) = views.last().or(self.base.as_ref()) else {
                break;
            };
            let (next, _) = self.step(habits, before, &sent.key);
            views.push(next);
        }
        views
    }

    /// Finds the caret's line again on a screen that shows no view: behind a
    /// command only the program knows, or after a wrong guess. The typed
    /// text itself tells how many keys the screen contains.
    fn resolved(
        &mut self,
        _now: Duration,
        oldest: usize,
        newest: usize,
        grid: &Grid,
        sign: Option<Mode>,
    ) -> bool {
        let Some(caret) = grid.caret else {
            return false;
        };
        for count in (oldest.max(1)..=newest).rev() {
            let Some(view) = self.view(count).cloned() else {
                continue;
            };
            if !agree(sign, view.mode) || view.mode == Mode::Unknown {
                continue;
            }
            let run = self.run(count);
            if let Mode::Entry(_) = view.mode {
                if self.entry_found(count, &run, view, grid, caret) {
                    return true;
                }
                continue;
            }
            if view.mode != Mode::Insert || run.is_empty() {
                continue;
            }
            if self.stands(&run, grid, caret) {
                self.adopt(count, view, grid);
                return self.base.as_ref().is_some_and(View::clear);
            }
        }
        false
    }

    /// The characters typed last of the first `count` pending keys.
    fn run(&self, count: usize) -> Vec<char> {
        let mut run: Vec<char> = self
            .pending
            .iter()
            .take(count)
            .rev()
            .map_while(|sent| match &sent.key {
                Key::Text(text)
                    if sent.view.mode.types() || matches!(sent.view.mode, Mode::Entry(_)) =>
                {
                    text.chars().next()
                }
                _ => None,
            })
            .collect();
        run.reverse();
        // The key that began the typing is not part of it.
        let begins = run.len() == count
            && self.base.as_ref().is_some_and(|base| !base.mode.types())
            || run.len() < count
                && self
                    .pending
                    .get(count - run.len())
                    .zip(self.view(count - run.len()))
                    .is_some_and(|(_, before)| {
                        !before.mode.types() && !matches!(before.mode, Mode::Entry(_))
                    });
        if begins && !run.is_empty() {
            run.remove(0);
        }
        run
    }

    /// Whether `run` stands right before the caret as an echo: put there
    /// since the screen before, not found there.
    fn stands(&self, run: &[char], grid: &Grid, caret: Caret) -> bool {
        let mut x = caret.x;
        for c in run.iter().rev() {
            let Some(mut at) = x.checked_sub(1) else {
                // It wrapped: the rest cannot be seen from here.
                break;
            };
            if grid.slot(at, caret.y).is_some_and(|slot| slot.spacer) {
                at = at.saturating_sub(1);
            }
            let mut buffer = [0; 4];
            let same = grid
                .slot(at, caret.y)
                .is_some_and(|slot| same_symbol(slot.sym.as_str(), c.encode_utf8(&mut buffer)));
            if !same {
                return false;
            }
            x = at;
        }
        if x == caret.x {
            return false;
        }
        if run.len() >= 3 && !run.iter().all(|c| Some(c) == run.first()) {
            return true;
        }
        // One letter may have stood there before: then its row is an old one.
        let row = |grid: &Grid, y: u16| grid.row_text(y);
        let now = row(grid, caret.y);
        (0..self.earlier.rows).all(|y| row(&self.earlier, y) != now)
    }

    /// The row for commands holds what was typed behind a prompt that was
    /// not known.
    fn entry_found(
        &mut self,
        count: usize,
        run: &[char],
        mut view: View,
        grid: &Grid,
        caret: Caret,
    ) -> bool {
        let inside = self
            .area
            .is_some_and(|area| area.contains(caret.x, caret.y));
        if inside {
            return false;
        }
        let mut glyphs = Vec::new();
        let mut x = 0;
        let mut at = None;
        while x < grid.cols {
            if x == caret.x {
                at = Some(glyphs.len());
            }
            let Some(slot) = grid.slot(x, caret.y) else {
                break;
            };
            let glyph = Glyph::new(slot.sym.as_str(), slot.style, false);
            let wide = grid.slot(x + 1, caret.y).is_some_and(|next| next.spacer);
            x += if wide { 2 } else { 1 };
            glyphs.push(glyph);
        }
        let Some(at) = at else { return false };
        while glyphs.len() > at && glyphs.last().is_some_and(|glyph| glyph.sym.blank()) {
            glyphs.pop();
        }
        let typed: String = run.iter().collect();
        let shown: String = glyphs
            .iter()
            .take(at)
            .map(|glyph| glyph.sym.as_str())
            .collect();
        if !shown.ends_with(&typed) || run.is_empty() && self.earlier_entry(caret) {
            return false;
        }
        view.entry = Some(Line {
            glyphs,
            caret: at,
            floor: at.saturating_sub(run.len()),
        });
        self.base = Some(view);
        self.pending.drain(..count);
        self.missed = None;
        self.stuck = false;
        self.replay();
        true
    }

    fn earlier_entry(&self, caret: Caret) -> bool {
        self.earlier.caret.is_some_and(|earlier| earlier.y == caret.y)
    }

    /// Takes the screen as it is, with the first `count` keys in it.
    fn adopt(&mut self, count: usize, mut view: View, grid: &Grid) {
        self.count_repair(count);
        if let Some(sent) = self
            .pending
            .iter()
            .take(count)
            .find(|sent| sent.drawn)
            .cloned()
            && let Some(habits) = self.habits_mut()
        {
            for act in &sent.acts {
                habits.wrong(*act);
            }
        }
        self.pending.drain(..count);
        self.look(grid);
        let read = self.habits().and_then(|habits| {
            let area = self.area?;
            let caret = grid.caret?;
            area.contains(caret.x, caret.y).then_some(())?;
            read::page(grid, &area, habits, area.top)
        });
        if let (Some(wrap), Some(habits)) =
            (read.as_ref().and_then(|read| read.wrap), self.habits_mut())
            && habits.wrap.is_none()
        {
            habits.wrap = Some(wrap);
        }
        let top = view
            .page
            .as_ref()
            .or(self.base.as_ref().and_then(|base| base.page.as_ref()))
            .is_none_or(|page| page.top);
        view.page = read.map(|read| read.page).map(|mut page| {
            // Without numbers only a window that never moved is at the top.
            page.top |= page.number.is_none() && top && count == 0;
            page
        });
        if !matches!(view.mode, Mode::Entry(_)) {
            view.entry = None;
        }
        view.begun = None;
        view.anchor = None;
        self.base = Some(view);
        self.missed = None;
        self.stuck = false;
        self.replay();
    }

    fn count_repair(&mut self, count: usize) {
        if self.pending.iter().take(count).any(|sent| sent.drawn) {
            self.repaired = self.repaired.saturating_add(1);
        }
    }

    /// The screen contains `count` keys whatever it shows.
    fn force(&mut self, count: usize, grid: &Grid, sign: Option<Sign>) {
        let Some(mut view) = self.view(count).cloned() else {
            return;
        };
        let kind = self.on;
        let shown = sign.and_then(|sign| self.mode_of(sign));
        let inside = grid.caret.is_some_and(|caret| {
            kind.is_some_and(|kind| {
                read::area(grid, kind).is_some_and(|area| area.contains(caret.x, caret.y))
            })
        });
        let modern = self.habits().is_some_and(|habits| habits.modern);
        view.mode = match (view.mode, shown) {
            (Mode::Entry(_), _) if !inside && view.entry.is_some() => {
                let fits = grid.caret.is_some_and(|caret| {
                    view.entry
                        .as_ref()
                        .is_some_and(|entry| shows_entry(grid, caret, entry))
                });
                if fits { view.mode } else { Mode::Unknown }
            }
            (Mode::Entry(prompt), _) if !inside && kind == Some(Kind::Nano) => Mode::Entry(prompt),
            (_, Some(shown)) if inside => match (shown, view.mode) {
                (Mode::Visual { .. }, Mode::Visual { lines }) => Mode::Visual { lines },
                _ => shown,
            },
            (_, _) if inside && kind == Some(Kind::Nano) => Mode::Insert,
            // Without a mode on the screen, a vi that shows its modes is in
            // its first one.
            (Mode::Unknown | Mode::Entry(_), None) if inside && modern => Mode::Normal,
            (_, _) if kind == Some(Kind::Less) => Mode::Normal,
            (mode, _) if inside => mode,
            _ => Mode::Unknown,
        };
        if view.mode != Mode::Normal {
            view.partial.clear();
        }
        self.adopt(count, view, grid);
    }

    /// Something is due: a screen that stayed as it was, or a key that is
    /// surely on it.
    pub(super) fn expire(&mut self, now: Duration, grid: &Grid) {
        let (oldest, newest) = self.contained(now);
        let sign = self.sign_now;
        let mode = sign.and_then(|sign| self.mode_of(sign));
        if self.expiry().is_some_and(|at| at <= now) && oldest > 0 {
            let found = self.habits().and_then(|habits| {
                let views = self.views(newest);
                self.fit(habits, &views, grid, mode, oldest)
            });
            if let Some((count, whole)) = found {
                self.confirm(now, count, whole, grid, sign);
            } else if !self.taught(now, newest, grid, mode, sign)
                && !self.resolved(now, oldest, newest, grid, mode)
            {
                self.force(oldest, grid, sign);
            }
            return;
        }
        if self.missed.is_some_and(|since| since + HALF_DRAWN <= now)
            && !self.resolved(now, oldest, newest, grid, mode)
        {
            self.stuck = true;
        }
    }
}

/// Whether two views look different.
fn differ(a: &View, b: &View) -> bool {
    if a.mode != b.mode {
        return true;
    }
    if a.entry != b.entry {
        return true;
    }
    match (&a.page, &b.page) {
        (Some(a), Some(b)) => {
            a.caret != b.caret
                || a.lines.len() != b.lines.len()
                || a.lines.iter().zip(&b.lines).any(|(a, b)| !Arc::ptr_eq(a, b) && a != b)
        }
        (a, b) => a.is_some() != b.is_some(),
    }
}

/// Gives every known glyph the look it has on the screen.
fn restyle(page: &mut Page, laid: &Laid, grid: &Grid) {
    let area = laid.area;
    for (index, start) in laid.starts.iter().enumerate() {
        let Some(line) = page.lines.get_mut(index).filter(|line| line.known) else {
            continue;
        };
        let end = laid.starts.get(index + 1).copied().unwrap_or(area.bottom);
        let mut looks = Vec::with_capacity(line.len());
        for y in *start..end {
            for x in area.left + area.gutter..area.right {
                if let Some(slot) = grid.slot(x, y).filter(|slot| !slot.spacer) {
                    looks.push(slot.style);
                }
            }
        }
        // Rows of one line follow each other without a gap, unless it wraps
        // by words; then a look may be off by a few letters until it is read
        // again.
        let line = Arc::make_mut(line);
        for (glyph, look) in line.glyphs.iter_mut().zip(looks) {
            glyph.style = look;
            glyph.guess = false;
        }
        for glyph in &mut line.glyphs {
            glyph.guess = false;
        }
    }
}

/// A sign before the caret that may stand for a blank at a line's end.
fn trailing(grid: &Grid) -> Option<char> {
    let caret = grid.caret?;
    let slot = grid.slot(caret.x.checked_sub(1)?, caret.y)?;
    let sign = slot.sym.as_str().chars().next()?;
    matches!(sign, '·' | '•' | '∙' | '⋅' | '␣' | '×' | '-' | '.' | '_' | '~').then_some(sign)
}

/// What other setups do where `act` was guessed one way.
fn others(habits: &Habits, act: Act) -> Vec<Habits> {
    let mut found = Vec::new();
    let mut other = |change: &dyn Fn(&mut Habits)| {
        let mut habits = habits.clone();
        change(&mut habits);
        found.push(habits);
    };
    match act {
        Act::Erase => other(&|habits| habits.leaves = !habits.leaves),
        Act::EraseStart => other(&|habits| habits.past_start = !habits.past_start),
        Act::EraseJoin => other(&|habits| habits.joins = !habits.joins),
        Act::EraseIndent => {
            for tab in [4, 2, 8, 3] {
                other(&|habits| {
                    habits.erases_tab = true;
                    habits.tab = tab;
                });
            }
            other(&|habits| habits.erases_tab = false);
            other(&|habits| habits.leaves = !habits.leaves);
        }
        Act::Indent => other(&|habits| habits.indents = !habits.indents),
        Act::Line(above) | Act::OpenLine(above) => {
            for columns in INDENTS {
                other(&|habits| {
                    habits.indents = true;
                    habits.after.insert(above, columns);
                });
            }
            if let Above::Leader(c) = above {
                let now = habits.leaders.get(&c) == Some(&true);
                other(&|habits| {
                    habits.indents = true;
                    habits.leaders.insert(c, !now);
                });
            }
        }
        Act::Cross(width) => {
            let now = habits.width.is_some();
            other(&|habits| habits.width = (!now).then_some(width));
        }
        Act::Open(c) | Act::Pair(c) => {
            let close = match c {
                '(' => ')',
                '[' => ']',
                '{' => '}',
                quote => quote,
            };
            let now = habits.partner.get(&c).copied().flatten().is_some();
            other(&|habits| {
                habits.partner.insert(c, (!now).then_some(close));
            });
        }
        Act::Skip(c) => {
            let open = match c {
                ')' => '(',
                ']' => '[',
                '}' => '{',
                quote => quote,
            };
            let now = habits.partner.get(&open).copied().flatten().is_some();
            other(&|habits| {
                habits.partner.insert(open, (!now).then_some(c));
            });
        }
        Act::Dedent(_) => {
            for columns in [4, 2, 8, 0] {
                other(&|habits| habits.closes = columns);
            }
        }
        Act::Margin(rows) => other(&|habits| habits.margin = (rows + 1, habits.margin.1.max(rows + 1))),
        Act::Past => {
            for wrap in [
                Wrap::Word { indent: false },
                Wrap::Word { indent: true },
                Wrap::Char,
                Wrap::Slide,
            ] {
                other(&|habits| habits.wrap = Some(wrap));
            }
        }
        Act::Tab => {
            for tab in [4, 2, 8, 3] {
                other(&|habits| habits.tab = tab);
            }
        }
        Act::Arrow => other(&|habits| habits.raw_arrows = !habits.raw_arrows),
        Act::Change => other(&|habits| habits.dollar = !habits.dollar),
        Act::Start => other(&|habits| habits.starts = !habits.starts),
        Act::ErasePair | Act::Command(_) | Act::Put | Act::Scroll | Act::Type => {}
    }
    found
}

