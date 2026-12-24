//! Which of the pending keys a screen contains, and what it teaches when it
//! shows none of the guesses.

use super::{
    Editor, HALF_DRAWN, Sent, agree, trace,
    habits::{Above, Act, Habits, Kind},
    lay::{Laid, Looks, Wrap, lay},
    read::{self, Banner, Sign},
    text::Page,
    view::{Mode, View},
};
use crate::{
    Key, Named, Style,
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
                spot.as_ref().filter(|spot| !spot.loose).is_some_and(|spot| {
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
        let off = differing(&laid, grid);
        if laid.caret != (caret.x, caret.y) {
            // The caret may show the partner of a bracket for a moment.
            let glances = off.is_empty() && glances(view, grid, caret);
            return if glances { Fit::Whole } else { Fit::No };
        }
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
        base: &View,
        pending: &[&View],
        grid: &Grid,
        sign: Option<Mode>,
        least: usize,
    ) -> Option<(usize, bool)> {
        let laid = base
            .page
            .as_ref()
            .and_then(|page| self.laid(habits, page));
        let mut partly = None;
        for count in least..=pending.len() {
            let view = match count.checked_sub(1) {
                None => base,
                Some(last) => *pending.get(last)?,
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

    /// How many of up to `newest` pending keys the screen shows, at least
    /// `least`.
    fn shown(
        &self,
        newest: usize,
        grid: &Grid,
        sign: Option<Mode>,
        least: usize,
    ) -> Option<(usize, bool)> {
        let views: Vec<&View> = self
            .pending
            .iter()
            .take(newest)
            .map(|sent| &sent.view)
            .collect();
        self.fit(self.habits()?, self.base.as_ref()?, &views, grid, sign, least)
    }

    pub(super) fn reconcile(&mut self, now: Duration, grid: &Grid, sign: Sign) {
        let (oldest, newest) = self.contained(now);
        let mode = self.mode_of(sign);
        // A whole screen that fits is proof enough, however early it comes.
        let all = self.pending.len();
        let found = self
            .shown(all, grid, mode, oldest)
            .or_else(|| self.shown(all, grid, mode, 0))
            // A sign that was only learned may lag behind the text.
            .or_else(|| {
                (sign.banner == Banner::None)
                    .then(|| self.shown(all, grid, None, 0))
                    .flatten()
            });
        trace!(
            "FRAME {now:?} caret {:?} keys {oldest}..={newest} of {} sign {mode:?} fit {found:?} base {:?}",
            grid.caret.map(|caret| (caret.x, caret.y)),
            self.pending.len(),
            self.base.as_ref().map(|base| (base.mode, base.page.is_some()))
        );
        if let Some((count, whole)) = found {
            self.confirm(now, true, count, whole, grid, Some(sign));
            return;
        }
        if let Some(count) = self.waits_for_more(grid) {
            trace!("  an escape waits");
            if count > 0 {
                self.confirm(now, true, count, true, grid, None);
            }
            self.missed = None;
            return;
        }
        self.explain(newest, grid);
        if self.taught(now, newest, grid, mode, Some(sign)) {
            trace!("  taught");
            return;
        }
        if self.pending.is_empty() {
            self.force(0, 0, grid, Some(sign));
            return;
        }
        if self.resolved(oldest, newest, grid, mode) {
            trace!("  resolved, {} left", self.pending.len());
            return;
        }
        self.stuck = false;
        self.missed.get_or_insert(now);
    }

    /// vim shows an `O` behind an escape as a letter until it knows that no
    /// arrow key began there. How many keys come before that escape, if the
    /// screen shows this.
    fn waits_for_more(&self, grid: &Grid) -> Option<usize> {
        let count = (0..self.pending.len()).find(|&index| self.begins_sequence(index + 1))?;
        let (letter, _) = self.after(count, &self.pending.get(count + 1)?.key);
        (self.fits(self.habits()?, None, &letter, grid) == Fit::Whole).then_some(count)
    }

    /// Pending key `index` and the escape before it may be one arrow key.
    pub(super) fn begins_sequence(&self, index: usize) -> bool {
        let key = |index: usize| self.pending.get(index).map(|sent| &sent.key);
        let escape = index.checked_sub(1).and_then(key);
        self.on == Some(Kind::Vim)
            && matches!(escape, Some(Key::Named(Named::Esc, _)))
            && matches!(key(index), Some(Key::Text(text)) if text == "O" || text == "[")
    }

    /// The screen shows the first `count` pending keys; `fresh` when it has
    /// just come.
    fn confirm(
        &mut self,
        now: Duration,
        fresh: bool,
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
            if fresh {
                self.rtt.sample(took);
            }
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
        let wrap = habits.wrap();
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
        let laid = lay(page, &area, wrap, &self.looks);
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
                let rows = super::lay::spans(line, area.width(), wrap).len();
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
        let Some(base) = self.base.as_ref() else {
            return false;
        };
        // The same screen read with the other way in which lines go on.
        let words = habits
            .wrap
            .is_none()
            .then(|| self.read_by_words(habits, base))
            .flatten();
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
                    let again = words
                        .as_ref()
                        .filter(|_| matches!(other.wrap, Some(Wrap::Word { .. })));
                    for base in again.into_iter().chain([base]) {
                        let views = self.trial(&other, base, newest);
                        let views: Vec<&View> = views.iter().collect();
                        let fit = self.fit(&other, base, &views, grid, mode, index + 1);
                        if let Some((_, true)) = fit {
                            found = Some((other, *act, base.clone()));
                            break 'acts;
                        }
                    }
                }
            }
        }
        let Some((other, act, base)) = found else {
            return false;
        };
        trace!("  learned {act:?}");
        self.base = Some(base);
        if let Some(habits) = self.habits_mut() {
            *habits = other;
            habits.learned(act);
            if let Act::Margin(rows) = act {
                habits.moved(rows, true);
            }
        }
        self.count_repair(newest);
        self.replay();
        if let Some((count, whole)) = self.shown(newest, grid, mode, 0) {
            self.confirm(now, true, count, whole, grid, sign);
        }
        true
    }

    /// The confirmed view as it is when lines go on by words.
    fn read_by_words(&self, habits: &Habits, base: &View) -> Option<View> {
        let page = base.page.as_ref()?;
        page.lines.iter().any(|line| line.doubt).then_some(())?;
        let mut habits = habits.clone();
        habits.wrap = Some(Wrap::Word { indent: false });
        let area = self.area?;
        let caret = self.earlier.caret?;
        area.contains(caret.x, caret.y).then_some(())?;
        let mut read = read::page(&self.earlier, &area, &habits, area.top)?.page;
        read.top = page.top;
        Some(View {
            page: Some(read),
            begun: None,
            ..base.clone()
        })
    }

    fn trial(&self, habits: &Habits, base: &View, count: usize) -> Vec<View> {
        let mut views: Vec<View> = Vec::with_capacity(count);
        for sent in self.pending.iter().take(count) {
            let before = views.last().unwrap_or(base);
            let (next, _) = self.step(habits, before, &sent.key);
            views.push(next);
        }
        views
    }

    /// Temporary: where the views differ from the screen.
    fn explain(&self, newest: usize, grid: &Grid) {
        if std::env::var_os("YP_TRACE").is_none() {
            return;
        }
        for count in 0..=newest {
            let Some(view) = self.view(count) else { continue };
            let key = count.checked_sub(1).and_then(|at| self.pending.get(at)).map(|sent| (sent.key.clone(), sent.acts.clone()));
            let laid = view.page.as_ref().filter(|_| view.clear()).zip(self.habits()).and_then(|(page, habits)| self.laid(habits, page));
            let off = laid.as_ref().map(|laid| {
                let rows = differing(laid, grid);
                let text = rows.first().map(|y| {
                    let mine: String = laid.row(*y).iter().map(|spot| spot.as_ref().map_or("?", |spot| spot.sym.as_str()).to_owned()).collect();
                    (mine.trim_end().to_owned(), grid.row_text(*y))
                });
                (laid.caret, rows, text)
            });
            trace!("  view {count} after {key:?}: {:?} {off:?}", view.mode);
        }
    }

    /// Finds the caret's line again on a screen that shows no view: behind a
    /// command only the program knows, or after a wrong guess. The typed
    /// text itself tells how many keys the screen contains.
    fn resolved(
        &mut self,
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
            if view.mode != Mode::Insert {
                continue;
            }
            if run.is_empty() {
                // The screen names the mode that this key began, and nothing
                // typed after it is there yet.
                let began = sign == Some(Mode::Insert)
                    && self.view(count - 1).is_some_and(|before| {
                        !before.mode.types() && before.mode != Mode::Unknown
                    });
                let next = self.pending.get(count).and_then(|sent| match &sent.key {
                    Key::Text(text) => text.chars().next(),
                    _ => None,
                });
                let open = next.is_some_and(|c| before_caret(&[c], grid, caret).is_some());
                if began && !open {
                    self.adopt(count, view, grid);
                    return self.base.as_ref().is_some_and(View::clear);
                }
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
        if before_caret(run, grid, caret).is_none_or(|x| x == caret.x) {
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
        // A vi begins this row with the very character that was typed; any
        // other text there is a question, and its answer may be a secret.
        if let (Mode::Entry(prompt), Some(kind)) = (view.mode, self.on)
            && kind != Kind::Nano
            && glyphs.first().map(|glyph| glyph.sym.as_str()) != Some(&*prompt.to_string())
        {
            return false;
        }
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
        trace!("  adopt {count} {:?}", view.mode);
        self.count_repair(count);
        self.blame(count);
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

    /// The first drawn guess of `count` keys did not come true.
    fn blame(&mut self, count: usize) {
        let drawn = self.pending.iter().take(count).find(|sent| sent.drawn);
        if let Some(acts) = drawn.map(|sent| sent.acts.clone())
            && let Some(habits) = self.habits_mut()
        {
            for act in acts {
                habits.wrong(act);
            }
        }
    }

    fn count_repair(&mut self, count: usize) {
        if self.pending.iter().take(count).any(|sent| sent.drawn) {
            self.repaired = self.repaired.saturating_add(1);
        }
    }

    /// The screen contains `count` keys whatever it shows, and may contain
    /// up to `newest`.
    fn force(&mut self, count: usize, newest: usize, grid: &Grid, sign: Option<Sign>) {
        trace!("  force {count} (up to {newest}) of {}", self.pending.len());
        let Some(mut view) = self.view(count).cloned() else {
            return;
        };
        if newest > count && view.mode != Mode::Unknown {
            // Which of the keys behind them it shows cannot be told: the
            // text is known again when they too have surely arrived.
            self.count_repair(count);
            self.blame(count);
            self.pending.drain(..count);
            view.page = None;
            view.entry = None;
            self.base = Some(view);
            self.missed = None;
            self.stuck = false;
            self.replay();
            return;
        }
        let kind = self.on;
        let shown = sign.and_then(|sign| self.mode_of(sign));
        let inside = grid.caret.is_some_and(|caret| {
            kind.is_some_and(|kind| {
                read::area(grid, kind).is_some_and(|area| area.contains(caret.x, caret.y))
            })
        });
        let modern = self.habits().is_some_and(|habits| habits.modern);
        // A mode that the screen spells out is certain; a sign that was only
        // learned is weaker than the keys.
        let named = sign.is_some_and(|sign| sign.banner != Banner::None);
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
            (_, Some(shown)) if inside && (named || view.mode == Mode::Unknown) => {
                match (shown, view.mode) {
                    (Mode::Visual { .. }, Mode::Visual { lines }) => Mode::Visual { lines },
                    _ => shown,
                }
            }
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
        trace!("DUE {now:?} keys {oldest}..={newest} of {} sign {mode:?} missed {:?}", self.pending.len(), self.missed);
        if oldest > 0 {
            let left = self.pending.len();
            if let Some((count, whole)) = self.shown(newest, grid, mode, oldest) {
                trace!("  fit {count}");
                self.confirm(now, false, count, whole, grid, sign);
            } else {
                self.explain(newest, grid);
                if !self.taught(now, newest, grid, mode, sign) {
                    self.resolved(oldest, newest, grid, mode);
                }
            }
            // Whatever that found, those keys are not waited for any more.
            let gone = left - self.pending.len();
            if gone < oldest {
                self.force(oldest - gone, newest - gone, grid, sign);
            }
            return;
        }
        if self.missed.is_some_and(|since| since + HALF_DRAWN <= now)
            && !self.resolved(oldest, newest, grid, mode)
        {
            self.stuck = true;
        }
    }
}

/// Whether the caret stands on the partner of the bracket typed last.
fn glances(view: &View, grid: &Grid, caret: Caret) -> bool {
    let typed = view.page.as_ref().and_then(|page| {
        let at = page.caret.at.checked_sub(1)?;
        page.line()?.first_char(at)
    });
    let open = match typed {
        Some(')') => "(",
        Some(']') => "[",
        Some('}') => "{",
        _ => return false,
    };
    view.mode == Mode::Insert
        && grid
            .slot(caret.x, caret.y)
            .is_some_and(|slot| slot.sym.as_str() == open)
}

/// Where `run` begins when it stands right before the caret.
fn before_caret(run: &[char], grid: &Grid, caret: Caret) -> Option<u16> {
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
        grid.slot(at, caret.y)
            .filter(|slot| same_symbol(slot.sym.as_str(), c.encode_utf8(&mut buffer)))?;
        x = at;
    }
    Some(x)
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
        // Other editors move the caret and erase in two writes.
        Act::Erase if habits.kind == Kind::Vim => {
            other(&|habits| habits.leaves = !habits.leaves);
        }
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
            if habits.kind == Kind::Vim {
                other(&|habits| habits.leaves = !habits.leaves);
            }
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
        Act::Dedent(_) => other(&|habits| habits.closes = !habits.closes),
        Act::Margin(rows) => other(&|habits| habits.margin = (rows + 1, habits.margin.1.max(rows + 1))),
        Act::Rows => other(&|habits| habits.wrap = Some(Wrap::Word { indent: false })),
        Act::Past => {
            let nano = habits.kind == Kind::Nano;
            let ways: &[Wrap] = if nano {
                &[Wrap::Char, Wrap::Slide]
            } else {
                &[
                    Wrap::Word { indent: false },
                    Wrap::Word { indent: true },
                    Wrap::Char,
                ]
            };
            for &wrap in ways {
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
        Act::Erase | Act::ErasePair | Act::Command(_) | Act::Put | Act::Scroll | Act::Type => {}
    }
    found
}

