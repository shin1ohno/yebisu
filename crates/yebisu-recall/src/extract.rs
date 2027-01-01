//! The lines a person saw: once, in order, whole, each with the place where it
//! can be seen again.
//!
//! A stream of redraws becomes text by one promise, kept from look to look:
//! *whatever stood on the screen long enough to be read is either on it now or
//! written*. A look compares the rows with those of the look before. What is
//! gone is written, unless its words are still on the screen (they moved, grew
//! or were wrapped anew) or were written before (a redraw). Nothing depends on
//! which program draws, or how.
//!
//! - [`row`]: a row, and whether its text goes on below it;
//! - [`panes`]: texts side by side, each on its own;
//! - [`pass`]: rows caught before the emulator forgets them;
//! - [`stand`]: how long the letters of a row stood together;
//! - [`past`]: what was written;
//! - [`news`]: what is shown again, and not only drawn again;
//! - [`credit`]: what may be written although nobody had time to read it;
//! - [`chain`]: written rows on their way out, neighbours together;
//! - [`counted`]: the many states of a row that counts;
//! - [`cells`]: sentences inside the columns of a table.

mod cells;
mod chain;
mod counted;
mod credit;
mod news;
mod panes;
mod pass;
mod past;
mod row;
mod sheet;
mod stand;

use crate::{
    model::{Entry, Event, Moment, PaintReason, Place, TerminalUid},
    normal::fold,
    tap::Tap,
};
use alacritty_terminal::{index, term::cell::Cell};
use chain::{Chains, Link};
use credit::Credit;
use news::{Look, News};
use panes::Panes;
use pass::Passing;
use past::{Found, Past, Seen, Words};
use row::{Prints, Row};
use sheet::{Around, Joined, Pairs, Shown, goes_on};
use stand::Stand;
use std::{ops::Range, sync::Arc};

/// A state that stood shorter was still being drawn, and is not looked at,
const DRAWN_MS: u64 = 10;
/// unless a program never pauses. What must be read is on the screen for two
/// such looks at least.
const BUSY_MS: u64 = 40;
/// Words that stood for less time are too short to be read,
const READ_MS: u64 = 100;
/// but are written down to this time while there is credit for their kind.
const GLIMPSE_MS: u64 = 20;
const CREDIT: u64 = 600;
const CREDIT_MS: u64 = 200;
/// A row that stood still this long is written although it is still there.
const STILL_MS: u64 = 1_000;
/// One that keeps changing (a clock, a counter) is given more time.
const RESTLESS_MS: u64 = 3_000;
/// Text that got no longer for this time is finished, or stuck for a while.
const GROWN_MS: u64 = 500;
/// A row waits this long at most for its paragraph to be finished.
const PATIENCE_MS: u64 = 10_000;
/// A program that clears the screen and draws its text again takes less time
/// than this, and pauses less than this meanwhile.
const REDRAW_MS: u64 = 1_000;
const QUIET_MS: u64 = 200;
/// A real terminal shows an update that the program never ends after this.
const SYNC_MS: u64 = 150;
/// What stands between two panes.
const BORDERS: [char; 3] = ['\u{2502}', '\u{2503}', '\u{2551}'];
/// Rows of one wrapped text that are looked for together.
const PARAGRAPH: usize = 64;
/// Bytes applied before passed rows are looked at, and rows that call for it.
const PIECE: usize = 4096;
const CROWD: usize = 512;
/// Rows above the screen that wait to be written while a program redraws.
const ALOFT: usize = 2048;

/// One line of text as it was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The first moment at which all of it was on the screen. For a match that
    /// runs across several lines, the latest of their places.
    pub place: Place,
    /// The last moment at which it is known to have been there.
    pub until: Moment,
    /// Without trailing blanks. Rows that the terminal wrapped are one line.
    pub text: String,
    /// The next line stood directly below this one: a match may run across.
    pub joins_next: bool,
}

/// Turns one terminal's recording into lines, entry by entry.
pub struct Extractor {
    tap: Tap<Passing>,
    prints: Prints,
    uid: TerminalUid,
    /// The last entry that changed the screen.
    last: Place,
    /// The number the next entry has if none is missing.
    next: u64,
    /// Something was drawn at all, and since the last look.
    drawn: bool,
    dirty: bool,
    looked: Moment,
    /// When the update that is held back began.
    held: Option<Moment>,
    /// The row above all others (blank if unknown), rows above the screen that
    /// are not written yet, and the screen's rows.
    shown: Vec<Shown>,
    /// The first of the screen's rows among them.
    top: usize,
    /// Since when the program is drawing its text again.
    redraw: Option<Moment>,
    /// When the core or the recorder drew everything. The drawing goes on in the
    /// output of the same moment, a screen at a time.
    painted: Option<Moment>,
    /// Rows scrolled off the top so far.
    scrolled: u64,
    panes: Panes,
    news: News,
    past: Past,
    chains: Chains,
    /// Where rows that change in place go.
    aside: Option<u64>,
    glimpses: Credit,
}

impl Extractor {
    pub fn new(uid: TerminalUid) -> Self {
        let start = Place {
            uid,
            at: Moment(0),
            seq: 0,
        };
        let prints = Prints::new();
        Self {
            tap: Tap::new(80, 24, 0, Passing::new(prints.clone(), start)).holding_updates(),
            past: Past::new(prints.clone()),
            prints,
            uid,
            last: start,
            next: 0,
            drawn: false,
            dirty: false,
            looked: Moment(0),
            held: None,
            shown: vec![Shown::default()],
            top: 1,
            redraw: None,
            painted: None,
            scrolled: 0,
            panes: Panes::default(),
            news: News::new(),
            chains: Chains::default(),
            aside: None,
            glimpses: Credit::new(CREDIT, CREDIT_MS),
        }
    }

    /// Takes the next entry of the recording. Lines leave through `sink` some
    /// seconds after they were on the screen, so that neighbours leave together.
    pub fn feed(&mut self, entry: &Entry, sink: &mut impl FnMut(Line)) {
        let place = Place {
            uid: self.uid,
            at: entry.at,
            seq: entry.seq,
        };
        let whole = self.drawn && entry.seq == self.next;
        self.next = entry.seq.saturating_add(1);
        self.wait(entry.at, false);
        self.painted = self.painted.filter(|painted| *painted == entry.at);
        match &entry.event {
            Event::Output(bytes) => {
                self.apply(bytes, place, sink);
            }
            // A keyframe repeats what the entries before it drew.
            Event::Paint {
                reason: PaintReason::Keyframe,
                ..
            } if whole => {}
            Event::Paint { bytes, .. } => {
                self.begin(place);
                self.tap.restart();
                self.painted = Some(entry.at);
                self.apply(bytes, place, sink);
            }
            // Each segment repeats it.
            Event::Size { cols, rows } if self.drawn && self.is_size(*cols, *rows) => {}
            Event::Size { cols, rows } => {
                self.begin(place);
                self.tap.resize(*cols, *rows);
                if !self.drawn {
                    self.tap.observer_mut().reset();
                    self.shown.truncate(1);
                    self.shown.resize(1 + self.tap.rows(), Shown::default());
                } else if !self.tap.observer().is_empty() {
                    self.last = place;
                    self.dirty = true;
                }
            }
            _ => {}
        }
        self.leave(entry.at, false, sink);
    }

    fn is_size(&self, cols: u16, rows: u16) -> bool {
        (self.tap.cols(), self.tap.rows()) == (usize::from(cols), usize::from(rows))
    }

    /// Takes an entry from long before the first one whose lines are wanted. In a
    /// full-screen program it is enough to know the screen, for what was there
    /// that long ago is news when it comes back. Others may print their whole text
    /// once more, so there it is read, and only not handed out.
    pub fn skim(&mut self, entry: &Entry) {
        let Event::Output(bytes) = &entry.event else {
            return self.feed(entry, &mut |_| {});
        };
        if !self.tap.alternate() {
            return self.feed(entry, &mut |_| {});
        }
        if self
            .held
            .is_some_and(|held| entry.at.since(held) >= SYNC_MS)
        {
            self.held = None;
            self.tap.end_sync();
        }
        self.last = Place {
            uid: self.uid,
            at: entry.at,
            seq: entry.seq,
        };
        self.next = entry.seq.saturating_add(1);
        self.painted = self.painted.filter(|painted| *painted == entry.at);
        self.begin(self.last);
        self.tap.feed(bytes);
        // Rows that left are not wanted.
        self.tap.observer_mut().reset();
        self.held = match self.tap.sync_pending() {
            true => self.held.or(Some(entry.at)),
            false => None,
        };
        self.drawn = true;
        self.dirty = true;
        self.looked = entry.at;
    }

    /// Writes everything that is on the screen `now` and hands out all lines:
    /// the recording ends here. More entries may follow, and what stays on the
    /// screen is not written again; but a line that is still growing is then
    /// written a second time, at its last form.
    pub fn flush(&mut self, now: Moment, sink: &mut impl FnMut(Line)) {
        self.wait(now, true);
        self.leave(now, true, sink);
    }

    /// Hands out at once what stood still for a second or is gone, without
    /// waiting for lines that may follow: for a search while the program runs.
    /// A line that is growing is kept back until it is finished.
    pub fn publish(&mut self, now: Moment, sink: &mut impl FnMut(Line)) {
        self.wait(now, false);
        self.leave(now, true, sink);
    }

    fn leave(&mut self, now: Moment, all: bool, sink: &mut impl FnMut(Line)) {
        if self.chains.due(now) || all {
            // Lines still on the screen were seen until now.
            for shown in &self.shown[self.top..] {
                if let Some(link) = shown.link {
                    self.chains.stood(link, self.looked);
                }
            }
            self.chains.leave(now, all, sink);
        }
    }

    /// Prepares for bytes that belong to `place`.
    fn begin(&mut self, place: Place) {
        let grid = self.tap.grid();
        let cursor = grid.cursor.point.line;
        // What an update that is held back brought so far was on no screen.
        let (finished, open) = match self.tap.sync_pending() {
            true => (0, None),
            false => (
                usize::try_from(cursor.0).unwrap_or(0),
                Some(self.prints.of(&grid[cursor][..])),
            ),
        };
        let before = self.last;
        let passing = self.tap.observer_mut();
        passing.before = before;
        passing.during = place;
        passing.seen = !self.dirty;
        (passing.finished, passing.open) = (finished, open);
    }

    fn apply(&mut self, bytes: &[u8], place: Place, sink: &mut impl FnMut(Line)) {
        self.drawn = true;
        for piece in bytes.chunks(PIECE) {
            self.begin(place);
            self.tap.feed(piece);
            self.last = place;
            self.dirty = true;
            if self.tap.observer().passed.len() >= CROWD {
                self.look(place.at);
                self.leave(place.at, false, sink);
            }
        }
        self.held = match self.tap.sync_pending() {
            true => self.held.or(Some(place.at)),
            false => None,
        };
    }

    /// The screen stood as it is until `now`.
    fn wait(&mut self, now: Moment, all: bool) {
        if self.held.is_some_and(|held| now.since(held) >= SYNC_MS) || (all && self.held.is_some())
        {
            self.held = None;
            self.begin(self.last);
            self.tap.end_sync();
            self.dirty = true;
        }
        let stood = now.since(self.last.at);
        // What came at one moment in several pieces is one state.
        let busy = stood > 0 && now.since(self.looked) >= BUSY_MS;
        if self.dirty && (all || stood >= DRAWN_MS || busy) {
            self.look(now);
        } else if !self.dirty {
            self.looked = self.looked.max(now);
        }
        if stood >= QUIET_MS
            || self
                .redraw
                .is_some_and(|since| now.since(since) >= REDRAW_MS)
        {
            self.redraw = None;
        }
        if all || !self.dirty {
            self.settle(now, all);
        }
    }

    /// Compares the screen with the last look and writes what is gone.
    fn look(&mut self, now: Moment) {
        self.dirty = false;
        let mut panes = std::mem::take(&mut self.panes);
        let lines = read(&self.tap, &mut panes, &self.prints, self.looked, now);
        self.panes = panes;
        let rows = lines.len();
        let prints: Vec<u64> = lines.iter().map(|(line, _)| self.prints.of(line)).collect();
        let passing = self.tap.observer();
        if passing.is_empty()
            && prints
                .iter()
                .eq(self.shown[self.top..].iter().map(|shown| &shown.row.print))
        {
            self.looked = now;
            return;
        }
        let old = std::mem::take(&mut self.shown);
        // What scrolls off goes on below what is still waiting there. After a
        // clear nothing is: the program starts again.
        let cleared = !passing.clears.is_empty();
        let kept = if cleared { 1 } else { self.top };
        let top = kept + passing.passed.len();
        let print = |at: usize| match at {
            at if at < kept => old[at].row.print,
            at if at < top => passing.passed[at - kept].row.print,
            at => prints[at - top],
        };
        let pairs = Pairs::new(&old, top + rows, print);
        let mut new: Vec<Shown> = (0..top + rows)
            .map(|at| match pairs.old_of[at] {
                Some(from) => {
                    let mut shown = old[from].clone();
                    if from < self.top && at >= top {
                        // It was above the screen, where nobody saw it.
                        shown.born = self.last;
                        shown.stand = Stand::new(&shown.row.folded, self.looked);
                    }
                    shown.until = (at < top).then(|| shown.until.unwrap_or(self.looked));
                    shown.growing &= now.since(shown.born.at) < GROWN_MS;
                    shown
                }
                None if at >= top => {
                    let row = Row::known(lines[at - top].0, prints[at - top], &self.prints);
                    Shown::new(Arc::new(row), self.last, self.looked)
                }
                None => Shown::default(),
            })
            .collect();
        let spares: Vec<bool> = lines.iter().map(|(_, spare)| *spare).collect();
        let passing = self.tap.observer_mut();
        for (at, passed) in (kept..).zip(passing.passed.drain(..)) {
            if pairs.old_of[at].is_none() {
                new[at] = passed.shown();
            }
        }
        for (at, spare) in (top..).zip(spares) {
            // Text that runs on below is read in its pane, not across.
            new[at].spare = spare && !goes_on(&new, at - 1) && !goes_on(&new, at);
        }
        let lost = std::mem::take(&mut passing.lost);
        let clears: Vec<usize> = passing.clears.iter().map(|at| kept + at).collect();
        let torn = passing.torn;
        passing.reset();
        let redraw = self.redraw.is_some() || self.painted.is_some();
        if cleared {
            // A drawing is whole: what passes in it does not pass again.
            self.redraw = self.painted.is_none().then_some(self.last.at);
            new[0] = Shown::default();
        }
        let look = Look {
            old: &old,
            pairs: &pairs,
            looked: self.looked,
            last: self.last,
            now,
            alternate: self.tap.alternate(),
            redraw,
            painted: self.painted.is_some(),
            clears: &clears,
            scrolled: self.scrolled,
        };
        self.news.judge(&look, &mut self.past, &mut new);
        for shown in &mut new {
            shown.table = !look.alternate;
        }
        self.write_gone(&old, &pairs, &mut new, now);
        self.write_lost(&old, &new, &lost, now);
        self.pass(&mut new, top, now);
        if torn {
            new[0] = Shown::default();
        }
        self.shown = new;
        self.looked = now;
    }

    /// Writes rows that left through the top, and lets go of them. While a
    /// program draws everything again, what passes may be a draft that passes
    /// once more in its next frame: it waits like the rows on the screen.
    fn pass(&mut self, new: &mut Vec<Shown>, mut top: usize, now: Moment) {
        for at in 1..top {
            if self.redraw.is_none() || top - at > ALOFT {
                self.write(new, at, None, now);
            } else {
                self.recognise(new, at, None);
            }
        }
        let done = (1..top).take_while(|at| new[*at].is_done()).count();
        for shown in new.drain(..done) {
            self.past.saw(shown.row.words, self.looked);
        }
        top -= done;
        self.scrolled += done as u64;
        self.top = top;
    }

    /// Writes rows of the last look that are neither here nor written.
    fn write_gone(&mut self, old: &[Shown], pairs: &Pairs, new: &mut [Shown], now: Moment) {
        let mut joined: Option<Joined> = None;
        // Rows to write, and whether each is one of many wordings of a spot.
        let mut gone: Vec<(usize, bool)> = Vec::new();
        // Written ones that leave an unwritten row behind.
        let mut above: Vec<usize> = Vec::new();
        for (at, row) in old.iter().enumerate().skip(1) {
            if pairs.new_of[at].is_some() || row.row.is_blank() {
                continue;
            }
            self.past.saw(row.row.words, self.looked);
            let heir = pairs.heir(at).filter(|heir| !new[*heir].row.is_blank());
            let turned = |heir: &usize| new[*heir].row.words == row.row.words && !new[*heir].news;
            if let Some(heir) = heir.filter(turned) {
                // Only a spinner or a frame turned: the words are the same. Its
                // place shows the sign that stood there first.
                let new = &mut new[heir];
                let mut turned = new.row.clone();
                if turned.text != row.row.text {
                    Arc::make_mut(&mut turned).text.clone_from(&row.row.text);
                }
                *new = Shown {
                    row: turned,
                    spare: new.spare,
                    counted: new.counted,
                    ..row.clone()
                };
                continue;
            }
            let grew = heir.is_some_and(|heir| new[heir].row.folded.starts_with(&row.row.folded));
            let mut kept = Vec::new();
            if let Some(heir) = heir {
                let heir = &mut new[heir];
                kept = stand::kept(&row.row.folded, &heir.row.folded);
                heir.stand = row
                    .stand
                    .follow(&kept, &heir.row.folded, self.looked, row.written);
                heir.changes = row.changes.saturating_add(u8::from(!grew));
                heir.fluid = true;
                heir.growing = grew;
                if grew {
                    heir.grew = row.link.or(row.grew);
                    heir.follows = row.follows;
                }
            }
            if let Some(link) = row.link {
                self.chains.stood(link, self.looked);
            }
            if row.written && row.link.is_some() {
                let below = pairs.new_of.get(at + 1).copied().flatten();
                above.extend(below.filter(|below| !new[*below].is_done()).map(|_| at));
            }
            if row.written || row.spare {
                continue;
            }
            let joined = joined.get_or_insert_with(|| Joined::new(new));
            // The row below answers for itself only if it is gone as well.
            let below = pairs.new_of.get(at + 1).is_some_and(Option::is_some);
            let words = Around::new(old, at, below);
            if let Some(rows) = joined.find(&words, heir) {
                // What takes over must be written even if it goes at once.
                for shown in new[rows].iter_mut().filter(|_| !grew) {
                    shown.stand.at_least(row.stand.oldest());
                }
                continue;
            }
            let ends = |need: u64| row.stand.ends(&kept, self.last.at, need);
            let read = ends(READ_MS);
            if !read && !ends(GLIMPSE_MS) {
                continue;
            }
            let known = |words: Words<'_>| {
                let found = self.past.find(words, None);
                found.is_some_and(|found| !read || !found.flashed)
            };
            if row.news || !joined.covers(&words, known) {
                if !read && !self.glimpses.spend(self.shape(&row.row.folded), now) {
                    continue;
                }
                gone.push((at, heir.is_some() && !grew && row.changes > 0));
            }
            if let Some(heir) = heir {
                new[heir].stand.write_before(self.looked);
            }
        }
        if gone.is_empty() && above.is_empty() {
            return;
        }
        let mut old = old.to_vec();
        for at in above {
            self.part(&mut old, at, pairs, new, now);
        }
        let mut from = 0;
        while let Some(&(first, restless)) = gone.get(from) {
            // Rows that stood together are written together.
            let run = (from..gone.len())
                .take_while(|at| gone[*at] == (first + at - from, restless))
                .count();
            let rows = first..first + run;
            from += run;
            if restless {
                self.write_aside(&mut old, rows, now);
                continue;
            }
            for at in rows.clone() {
                self.write_row(&mut old, at, self.looked, now);
            }
            self.part(&mut old, rows.end - 1, pairs, new, now);
        }
    }

    /// A written row left the screen and the one below it stays: that one goes
    /// on where this one ended.
    fn part(
        &mut self,
        old: &mut [Shown],
        at: usize,
        pairs: &Pairs,
        new: &mut [Shown],
        now: Moment,
    ) {
        let next = at + 1;
        let Some(below) = pairs.new_of.get(next).copied().flatten() else {
            return;
        };
        if new[below].written {
            return;
        }
        if !goes_on(old, at) {
            new[below].follows = old[at].link;
            return;
        }
        // Together with the row above it, as long as that is known.
        self.recognise(old, next, Some(self.looked));
        if !old[next].is_done() {
            self.write_row(old, next, self.looked, now);
        }
        new[below].written = old[next].written;
        new[below].link = old[next].link;
        new[below].found = old[next].found;
    }

    /// Writes states that no look saw, erased in the moment they were drawn:
    /// only what is not a variation of something seen is worth keeping.
    fn write_lost(
        &mut self,
        old: &[Shown],
        new: &[Shown],
        lost: &[Vec<pass::Passed>],
        now: Moment,
    ) {
        if lost.is_empty() {
            return;
        }
        let joined = Joined::new(new);
        let mut shapes: Vec<u64> = old
            .iter()
            .chain(new)
            .map(|shown| self.shape(&shown.row.folded))
            .collect();
        shapes.sort_unstable();
        let is_known = |shape: u64| shapes.binary_search(&shape).is_ok();
        for group in lost {
            let mut group: Vec<Shown> = std::iter::once(Shown::default())
                .chain(group.iter().cloned().map(pass::Passed::shown))
                .collect();
            for at in 1..group.len() {
                let row = &group[at].row;
                // A look may have read what stands side by side one after the other.
                let mut parts = row.text.split(BORDERS);
                if row.is_blank()
                    || is_known(self.shape(&row.folded))
                    || parts.all(|part| {
                        let part = folded(part);
                        part.is_empty() || is_known(self.shape(&part))
                    })
                {
                    continue;
                }
                let words = Around::new(&group, at, false);
                if !joined.covers(&words, |words| self.past.find(words, None).is_some()) {
                    let until = group[at].born.at;
                    self.write_row(&mut group, at, until, now);
                }
            }
        }
    }

    /// A row's words without its numbers.
    fn shape(&self, folded: &str) -> u64 {
        let words = folded.bytes().filter(|byte| !byte.is_ascii_digit());
        self.prints.bytes(&words.collect::<Vec<u8>>())
    }

    /// Writes rows that have stood still on the screen, whole paragraphs at once.
    fn settle(&mut self, now: Moment, all: bool) {
        if self.shown.iter().all(Shown::is_done) {
            return;
        }
        let mut shown = std::mem::take(&mut self.shown);
        // Rows above the screen can be seen later: they wait for that, but not for ever.
        // One of them holds up all that came behind it.
        let is_over = all || now.since(self.last.at) >= PATIENCE_MS;
        let mut from = if is_over { 1 } else { self.top };
        while from < shown.len() {
            let mut to = from + 1;
            while goes_on(&shown, to - 1) {
                to += 1;
            }
            let still = |shown: &Shown| {
                let need = if shown.changes >= sheet::RESTLESS {
                    RESTLESS_MS
                } else {
                    STILL_MS
                };
                now.since(shown.born.at) >= need
            };
            let done = all || shown[from..to].iter().all(still);
            for at in from..to {
                if done || now.since(shown[at].born.at) >= PATIENCE_MS {
                    self.write(&mut shown, at, Some(now), now);
                }
            }
            from = to;
        }
        self.shown = shown;
    }

    /// Marks a row as written if it says again what was written before. A row that
    /// stands, until the moment `stood`, does so only if the place where it was
    /// written shows it, or can be changed: then that is where it came first.
    fn recognise(&mut self, rows: &mut [Shown], at: usize, stood: Option<Moment>) {
        let shown = &rows[at];
        let (born, news) = (shown.born, shown.news);
        if shown.is_done() || (news && stood.is_none()) {
            return;
        }
        let Some(found) = self.find(rows, at) else {
            return;
        };
        match stood.filter(|_| found.flashed) {
            Some(until) => {
                let moves = |link| self.chains.moves(link, born, until);
                if !found.link.is_some_and(moves) {
                    return;
                }
                self.past.stands(found);
            }
            None if news => return,
            None => {}
        }
        let shown = &mut rows[at];
        shown.written = true;
        shown.found = Some(found);
        shown.link = found.link;
    }

    /// Finds a row in the written text.
    fn find(&self, rows: &[Shown], at: usize) -> Option<Found> {
        let after = rows[at - 1].found.filter(|_| goes_on(rows, at - 1));
        let below = rows.get(at + 1).is_some_and(|below| below.written);
        let around = Around::new(rows, at, below);
        let found = self.past.find(around.words(), after);
        // The rows above were found where something else follows them, such as what
        // stood beside them. All of them together may stand elsewhere.
        found.or_else(|| {
            after?;
            let above = (1..at).rev().take(PARAGRAPH);
            let first = above.take_while(|above| goes_on(rows, *above)).last()?;
            let text = rows[first..=at].iter().map(|shown| &*shown.row.folded);
            let text: String = text.collect();
            let words = Words {
                before: "",
                row: &text,
                ..around.words()
            };
            let found = self.past.find(words, None)?;
            Some(Found {
                link: None,
                ..found
            })
        })
    }

    /// Writes a row unless it is blank, written, or a redraw. `until` is the
    /// moment it was last seen; without one, that is the last look or its own.
    fn write(&mut self, rows: &mut [Shown], at: usize, until: Option<Moment>, now: Moment) {
        // The same row again and again says no more after the second time.
        if at > 2 && !rows[at].written {
            let [first, second, row] = [at - 2, at - 1, at].map(|at| &rows[at]);
            if second.written
                && first.row.print == row.row.print
                && second.row.print == row.row.print
            {
                let link = second.link;
                rows[at].written = true;
                rows[at].link = link;
            }
        }
        self.recognise(rows, at, until);
        if !rows[at].is_done() {
            self.write_row(rows, at, until.unwrap_or(self.looked), now);
        }
    }

    fn write_row(&mut self, rows: &mut [Shown], at: usize, until: Moment, now: Moment) {
        // The nearest row above with text, and whether nothing is between.
        let above = (at.saturating_sub(3)..at)
            .rev()
            .find(|above| !rows[*above].row.is_blank());
        let direct = above == Some(at - 1);
        let above_link = above.and_then(|above| rows[above].link);
        let item = rows[at].item(until);
        let grown = rows[at].grew.or_else(|| {
            let (link, last) = self.chains.below(above_link?)?;
            (!last.is_blank() && item.row.folded.starts_with(&last.folded)).then_some(link)
        });
        let replaced = grown.filter(|link| self.chains.replace(*link, item.clone(), now));
        let tail = |link: &Link| self.chains.is_tail(*link);
        let (link, joined) = if let Some(link) = replaced {
            (link, above_link.filter(|_| direct))
        } else if let Some(above) = rows[at].follows.filter(tail) {
            (self.chains.push_after(above, item, true, now), Some(above))
        } else if let Some(above) = above_link.filter(tail) {
            let link = self.chains.push_after(above, item, direct, now);
            (link, direct.then_some(above))
        } else {
            let chain = self.chains.begin(false, now);
            // Once more what stands above, so the words stay together.
            if goes_on(rows, at - 1) {
                let above = self
                    .chains
                    .push(chain, rows[at - 1].item(until), false, now);
                self.past
                    .add(&rows[at - 1].row, above, None, until, Seen::Copied);
                (self.chains.push(chain, item, true, now), Some(above))
            } else {
                (self.chains.push(chain, item, false, now), None)
            }
        };
        let above = joined.map(|link| (link, rows[at - 1].row.folded.as_str()));
        let seen = match rows[at].flashed {
            true => Seen::Flashed,
            false => Seen::Stood,
        };
        self.past.add(&rows[at].row, link, above, until, seen);
        rows[at].written = true;
        rows[at].link = Some(link);
        if rows.get(at + 1).is_some_and(|below| below.written) && goes_on(rows, at) {
            self.repeat_below(rows, at + 1, until, now);
        }
    }

    /// Writes a row once more behind the one above it, which came later: a
    /// phrase may run from one into the other.
    fn repeat_below(&mut self, rows: &mut [Shown], at: usize, until: Moment, now: Moment) {
        let Some(above) = rows[at - 1].link else {
            return;
        };
        let link = self
            .chains
            .push_after(above, rows[at].item(until), true, now);
        let words = Some((above, rows[at - 1].row.folded.as_str()));
        self.past
            .add(&rows[at].row, link, words, until, Seen::Copied);
        rows[at].written = true;
        rows[at].link = Some(link);
    }

    /// Writes one of the many wordings of a spot, with what its words run into,
    /// away from the text that grows around it.
    fn write_aside(&mut self, rows: &mut [Shown], run: Range<usize>, now: Moment) {
        let aside = match self.aside.filter(|aside| self.chains.is_open(*aside)) {
            Some(aside) => aside,
            None => self.chains.begin(true, now),
        };
        self.aside = Some(aside);
        let mut above: Option<(Link, Arc<Row>)> = None;
        let from = run.start - usize::from(goes_on(rows, run.start - 1));
        let to = run.end + usize::from(goes_on(rows, run.end - 1));
        for (at, shown) in (from..).zip(&rows[from..to]) {
            let mut item = shown.item(self.looked);
            // What it runs into was written when it came back itself.
            item.news &= run.contains(&at);
            let link = self.chains.push(aside, item, above.is_some(), now);
            let words = above
                .as_ref()
                .map(|(link, row)| (*link, row.folded.as_str()));
            let how = match run.contains(&at) {
                true => Seen::Stood,
                false => Seen::Copied,
            };
            self.past.add(&shown.row, link, words, self.looked, how);
            above = Some((link, shown.row.clone()));
        }
        for shown in &mut rows[run] {
            shown.written = true;
        }
    }
}

fn folded(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    fold(text, &mut folded);
    folded
}

/// The screen's rows in reading order, and whether each is a spare.
fn read<'a>(
    tap: &'a Tap<Passing>,
    panes: &mut Panes,
    prints: &Prints,
    looked: Moment,
    now: Moment,
) -> Vec<(&'a [Cell], bool)> {
    let grid = tap.grid();
    let cells = |at: usize| &grid[index::Line(at as i32)][..];
    if !tap.alternate() {
        panes.forget();
        return (0..tap.rows()).map(|at| (cells(at), false)).collect();
    }
    let mut lines: Vec<(&[Cell], bool)> = Vec::with_capacity(tap.rows());
    for pane in panes.read(grid, prints, looked, now) {
        // A blank row keeps the panes apart.
        if !lines.is_empty() {
            lines.push((&[], false));
        }
        let rows = pane.rows.map(|at| &cells(at)[pane.cols.clone()]);
        lines.extend(rows.map(|cells| (cells, pane.spare)));
    }
    lines
}

#[cfg(test)]
mod play;

#[cfg(test)]
#[path = "extract_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "extract/tables_tests.rs"]
mod tables_tests;

#[cfg(test)]
#[path = "extract/again_tests.rs"]
mod again_tests;

#[cfg(test)]
#[path = "extract/places_tests.rs"]
mod places_tests;

#[cfg(test)]
#[path = "extract/bounds_tests.rs"]
mod bounds_tests;
