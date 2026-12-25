//! No secret value leaves this process: everything a terminal showed goes
//! through a [`Masker`] before it is stored. The contract is the section
//! "Masking" of docs/night-replay.md.
//!
//! A masker runs its own emulator, in which each cell remembers the byte that
//! drew it. Rows are judged as text before they are lost, and when they stand
//! still; what the rules find is overwritten in the waiting bytes. A value is
//! found however it came to the screen, and its drafts with it.
//!
//! - `rules`, `r1`, `t1`, `vendors`, `labels`, `cli`, `ja`: which texts are
//!   secrets;
//! - `taint`: values found before, in pieces;
//! - `watch`, `page`: rows as text with the origin of every character;
//! - `plain`: long output without the detour over the screen;
//! - `judge`, `boxes`, `keys`, `context`, `decode`, `qr`: the rules applied to
//!   a page;
//! - `scan`, `facts`: titles, links, clipboards, arguments;
//! - `held`: the events that wait;
//! - `text`: imported texts, which wait for nothing;
//! - [`leak`]: proof, for tests, that nothing survived.

mod boxes;
mod cli;
mod context;
mod decode;
mod error;
mod facts;
mod held;
mod ja;
mod judge;
mod keys;
mod labels;
pub mod leak;
mod page;
mod plain;
mod qr;
mod r1;
mod rules;
mod scan;
mod shape;
mod t1;
mod taint;
mod text;
mod vendors;
mod watch;

pub use error::{Error, Result};
pub use rules::{RULES, Rules};

use held::Held;
use judge::{Open, Verdict};
use keys::Before;
use page::Page;
use qr::CodeRow;
use scan::{Scanner, Strings};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    sync::Arc,
};
use taint::{Draft, Echo};
use watch::Watch;
use yebisu_recall::{
    model::{Event, Moment},
    tap::Tap,
};
use zeroize::Zeroizing;

/// How long output waits when nothing in it looks unfinished. What belongs
/// together arrives together; this is the time a slow program needs to draw it.
const SETTLE_MS: u64 = 1_400;
/// How long output waits for the end of a value that has begun: ten seconds
/// with the pace below and a poll every 250 ms.
const HOLD_MS: u64 = 9_250;
/// The least time between two looks at the whole screen.
const PACE_MS: u64 = 500;
/// Bytes that may wait. From `CROWDED` on, output that has left the screen is
/// released at once; at `FULL` everything is, with unfinished values covered.
const CROWDED: usize = 4 << 20;
const FULL: usize = 24 << 20;
/// Bytes of output between two looks when it comes faster than the pace.
const LOOK: usize = 256 << 10;
/// Bytes given to the emulator between two looks at what it reported.
const SLICE: usize = 16 << 10;
/// How often waiting pages are searched again because the last search found
/// more of a value that grew.
const PASSES: usize = 4;
/// Drafts remembered, and pages of a full-screen program for which a private
/// key that began stays open.
const MAX_DRAFTS: usize = 32;
const KEY_PAGES: u32 = 1_000;
/// Pages without a line of it after which a private key that did not end is
/// over, on the screen where one command follows another.
const KEY_REST: u32 = 16;

/// How many values were covered, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts(BTreeMap<&'static str, u64>);

impl Counts {
    fn add(&mut self, kind: &'static str) {
        *self.0.entry(kind).or_default() += 1;
    }

    pub fn total(&self) -> u64 {
        self.0.values().sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        self.0.iter().map(|(kind, count)| (*kind, *count))
    }
}

/// A judged page whose bytes still wait: a value found later can be on it.
struct Judged {
    page: Page,
    /// Rows of a screen, not rows that scrolled away.
    drawn: bool,
    /// What was known when it was judged.
    memory: u64,
    drafts: u64,
}

/// Masks one terminal. Events go in as they were captured and come out in the
/// same order with the same moments, as soon as they may be stored.
///
/// Call [`poll`](Self::poll) after every [`push`](Self::push) and at least
/// every 250 ms; memory stays below 32 MiB only then.
pub struct Masker {
    rules: Arc<Rules>,
    tap: Tap<Watch>,
    scanner: Scanner,
    held: Held,
    judged: VecDeque<Judged>,
    judged_bytes: usize,
    drafts: VecDeque<Draft>,
    /// Drafts ever remembered; the last ones are in `drafts`.
    drafts_known: u64,
    /// Pages of a full-screen program for which a private key stays open.
    key_pages: u32,
    /// The last page ended inside a private key, and for how many more pages
    /// that counts.
    key_rest: u32,
    key: Before,
    settled: Option<Moment>,
    /// Bytes of output since then.
    unseen: usize,
    /// The line that a change of the size cut through, and what came of the
    /// word at its end since.
    cut: Option<Page>,
    /// The last output did not end inside a character.
    ends_whole: bool,
    /// Whether long output may pass the emulator by; tests compare both ways.
    short_way: bool,
    /// Room for the bytes being read.
    slice: Vec<u8>,
    counts: Counts,
}

/// What the scanner said about a slice, until the slice is no longer borrowed.
#[derive(Default)]
struct Said {
    texts: Vec<(u64, Vec<u8>)>,
    hidden: Vec<(Range<u64>, u8, &'static str)>,
}

impl Strings for Said {
    fn text(&mut self, text: &[u8], at: u64) {
        self.texts.push((at, text.to_vec()));
    }

    fn hide(&mut self, range: Range<u64>, with: u8, kind: &'static str) {
        match self.hidden.last_mut() {
            Some((last, _, _)) if last.end == range.start => last.end = range.end,
            _ => self.hidden.push((range, with, kind)),
        }
    }
}

impl Masker {
    pub fn new(rules: Arc<Rules>, cols: u16, rows: u16) -> Self {
        Self {
            rules,
            tap: Tap::new(cols, rows, 0, Watch::default()).with_origins(),
            scanner: Scanner::default(),
            held: Held::default(),
            judged: VecDeque::new(),
            judged_bytes: 0,
            drafts: VecDeque::new(),
            drafts_known: 0,
            key_pages: 0,
            key_rest: 0,
            key: Before::default(),
            settled: None,
            unseen: 0,
            cut: None,
            ends_whole: true,
            short_way: true,
            slice: Vec::new(),
            counts: Counts::default(),
        }
    }

    /// Values covered so far, by kind.
    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    /// Bytes of memory that wait for a decision.
    pub fn weight(&self) -> usize {
        self.held.weight() + self.judged_bytes
    }

    /// When [`poll`](Self::poll) has something to do; `None` when nothing waits.
    pub fn next_due(&self) -> Option<Moment> {
        self.held.front().map(|(at, _)| at.plus(SETTLE_MS))
    }

    /// Takes the next event. Moments never step back.
    pub fn push(&mut self, at: Moment, mut event: Event) {
        match event {
            Event::Output(_) => {
                let start = self.held.push(at, event);
                self.read(start);
            }
            Event::Paint { .. } => {
                let start = self.held.push(at, event);
                self.tap.restart();
                let mut said = Said::default();
                self.scanner.restart(start, &mut said);
                self.hear(said);
                self.judge_ready();
                // An unfinished character is dropped by the emulator.
                self.ends_whole = true;
                let base = start - self.tap.position();
                self.tap.observer_mut().restart(base);
                self.read(start);
            }
            Event::Size { cols, rows } => {
                self.held.push(at, event);
                // A smaller screen loses what the next letters belong to.
                let line = self.tap.observer().line_here(self.tap.grid());
                self.cut = line.text.ends_with(is_token).then_some(line);
                self.tap.resize(cols, rows);
                self.judge_ready();
            }
            _ => {
                let words = facts::take_out(&mut event);
                if words.trim().is_empty() {
                    self.held.push(at, event);
                    return;
                }
                let start = self.held.push_words(at, event, words.clone().into_bytes());
                let mut page = Page::prose();
                let mut offset = start;
                for line in words.split_inclusive('\n') {
                    page.push_text(line.trim_end_matches('\n'), offset);
                    offset += line.len() as u64;
                }
                self.judge(page, false);
            }
        }
    }

    /// Releases what may be stored at `now`, a moment not before the last
    /// event's. Ordinary output comes out after 1.4 to 2 seconds, output that
    /// ends in the beginning of a secret after 10 at the latest.
    pub fn poll(&mut self, now: Moment, out: &mut impl FnMut(Moment, Event)) {
        let Some((at, _)) = self.held.front() else {
            return;
        };
        let weight = self.weight();
        let crowded = weight > CROWDED;
        let rested = self
            .settled
            .is_none_or(|settled| now < settled || now.since(settled) >= PACE_MS);
        // What waits is searched as a whole, so not for every few bytes.
        let due = now >= at.plus(SETTLE_MS) && rested;
        let pressed = crowded && (rested || self.unseen >= LOOK || weight > FULL);
        if !due && !pressed {
            return;
        }
        self.settled = Some(now);
        self.unseen = 0;
        self.settle();
        let mut open = self.unfinished();
        let mut wait_from = self.waits_from(&open);
        let shown = if crowded {
            let since = self.held.start();
            self.tap.observer().oldest_shown(self.tap.grid(), since)
        } else {
            0
        };
        while let Some((at, end)) = self.held.front() {
            let full = self.weight() > FULL;
            let ripe = at.plus(SETTLE_MS) <= now;
            if !(ripe || full || (crowded && end <= shown)) {
                break;
            }
            if end > wait_from {
                if at.plus(HOLD_MS) > now && !full {
                    break;
                }
                self.give_up(std::mem::take(&mut open));
                wait_from = u64::MAX;
            }
            if let Some((at, event)) = self.held.pop() {
                out(at, event);
            }
            if full {
                self.forget();
            }
        }
        self.forget();
    }

    /// Releases everything: the terminal ended, or the recorder stops. What
    /// could still have grown into a secret is covered.
    pub fn finish(&mut self, out: &mut impl FnMut(Moment, Event)) {
        self.settle();
        let open = self.unfinished();
        self.give_up(open);
        while let Some((at, event)) = self.held.pop() {
            out(at, event);
        }
        self.forget();
    }

    /// Reads the last event, whose first byte is byte `start`.
    fn read(&mut self, start: u64) {
        let mut at = 0;
        let mut slice = std::mem::take(&mut self.slice);
        loop {
            at += self.read_lines(start, at);
            slice.clear();
            let rest = self.held.last_output().and_then(|bytes| bytes.get(at..));
            slice.extend(rest.unwrap_or_default().iter().take(SLICE));
            if slice.is_empty() {
                break;
            }
            self.feed(&slice, start + at as u64);
            at += slice.len();
        }
        self.unseen += at;
        self.slice = slice;
    }

    /// Gives `bytes` to the scanner and the emulator, and judges what the
    /// emulator lost.
    fn feed(&mut self, bytes: &[u8], offset: u64) {
        self.scan(bytes, offset);
        self.go_on(bytes, offset);
        self.tap.observer_mut().fed += bytes.len();
        self.tap.feed(bytes);
        self.judge_ready();
        self.ends_whole = bytes.last().is_none_or(u8::is_ascii);
    }

    /// Judges the word that a change of the size cut through.
    fn go_on(&mut self, bytes: &[u8], offset: u64) {
        let Some(mut line) = self.cut.take() else {
            return;
        };
        let is_part = |byte: &&u8| is_token(char::from(**byte));
        let length = bytes.iter().take_while(is_part).count();
        line.go_on(&String::from_utf8_lossy(&bytes[..length]), offset);
        line.prose = true;
        if length == bytes.len() && line.weight() < SLICE {
            self.cut = Some(line.clone());
        }
        if length > 0 {
            self.judge(line, false);
        }
    }

    fn scan(&mut self, bytes: &[u8], offset: u64) {
        let mut said = Said::default();
        self.scanner.feed(bytes, offset, &mut said);
        let shown = self.held.start()..offset + bytes.len() as u64;
        self.tap.observer_mut().blanks = self.scanner.paper_changes(shown) >= scan::COLOURFUL;
        self.hear(said);
    }

    fn hear(&mut self, said: Said) {
        for (range, with, kind) in said.hidden {
            if self.held.fill(range, with) {
                self.counts.add(kind);
            }
        }
        for (at, text) in said.texts {
            // Broken characters are no part of any secret; what matters is
            // that every byte keeps its place.
            let text = decode::text_of(text);
            let mut page = Page::prose();
            page.push_text(&text, at);
            self.judge(page, false);
        }
    }

    fn judge_ready(&mut self) {
        for (page, drawn) in self.tap.observer_mut().ready() {
            self.judge(page, drawn);
        }
    }

    /// Applies the rules to a page and keeps it while its bytes wait.
    fn judge(&mut self, page: Page, drawn: bool) {
        self.key.on_a_page = self.key_pages > 0 && page.full_screen;
        let memory = self.rules.memory().generation();
        let verdict = judge::judge(&page, &self.rules, &self.scanner, &self.key);
        if !page.prose {
            self.follow_key(&verdict);
        }
        self.apply(&page, verdict);
        if self.held.is_past(page.newest) {
            return;
        }
        self.judged_bytes += page.weight();
        // What was found here or before is looked for when the screen settles,
        // for all pages at once.
        self.judged.push_back(Judged {
            page,
            drawn,
            memory,
            drafts: 0,
        });
    }

    /// Remembers whether a private key goes on on the next page.
    fn follow_key(&mut self, verdict: &Verdict) {
        self.key_pages = match verdict.key_open {
            Some(true) => KEY_PAGES,
            Some(false) => 0,
            None => self.key_pages.saturating_sub(1),
        };
        if verdict.key_lead.is_some() {
            self.key.lead.clone_from(&verdict.key_lead);
            self.key_rest = KEY_REST;
            return;
        }
        self.key_rest = self.key_rest.saturating_sub(1);
        if verdict.key_lines || verdict.key_open.is_some() || self.key_rest == 0 {
            self.key.lead = None;
        }
    }

    fn apply(&mut self, page: &Page, verdict: Verdict) {
        for find in verdict.finds {
            let mut covered = false;
            for place in &find.places {
                covered |= self.cover(page, place.clone());
            }
            if covered {
                self.counts.add(find.kind);
            }
            if let Some(draft) = find.draft {
                self.remember(draft);
            }
            if !find.lessons.is_empty() {
                let mut memory = self.rules.memory_mut();
                for (value, public) in &find.lessons {
                    memory.learn(value, *public, find.key_line);
                    if !find.key_line && find.kind != judge::KNOWN {
                        memory.learn_encoded(value, *public);
                    }
                }
            }
        }
        if self.hide_code(page, &verdict.codes) {
            self.counts.add("qr-code");
        }
    }

    fn cover(&mut self, page: &Page, place: Range<usize>) -> bool {
        let mut covered = false;
        for stretch in page.stretches(place) {
            covered |= self.held.cover(stretch.origin, stretch.text);
        }
        covered
    }

    /// Whether the draft is a new one.
    fn remember(&mut self, draft: Draft) -> bool {
        if self.drafts.iter().any(|known| known.is_same(&draft)) {
            return false;
        }
        if self.drafts.len() >= MAX_DRAFTS {
            self.drafts.pop_front();
        }
        self.drafts.push_back(draft);
        self.drafts_known += 1;
        true
    }

    /// Looks on a page for what was found after it was judged.
    fn look_again(&mut self, judged: &mut Judged) {
        let mut places = Vec::new();
        {
            let memory = self.rules.memory();
            if memory.generation() != judged.memory {
                let page = &judged.page;
                memory.find(&page.text, |place, key_line| {
                    let line = page.line_around(&place);
                    places.push(shape::with_rest(&page.text, &line, place, key_line));
                });
                judged.memory = memory.generation();
            }
        }
        if judged.drawn || judged.page.prose {
            let new = (self.drafts_known - judged.drafts).min(self.drafts.len() as u64) as usize;
            let mut grown = Vec::new();
            for draft in self.drafts.iter().rev().take(new) {
                find_draft(
                    &judged.page,
                    draft,
                    |line, echo| {
                        if echo.grown {
                            let value = Zeroizing::new(line[echo.range.clone()].to_owned());
                            grown.push((Draft::new(line, &echo.range, draft.is_known()), value));
                        }
                    },
                    &mut places,
                );
            }
            for (draft, value) in grown {
                let known = draft.is_known();
                if self.remember(draft) && known {
                    self.rules.memory_mut().learn(&value, 0, false);
                }
            }
        }
        judged.drafts = self.drafts_known;
        for place in places {
            if self.cover(&judged.page, place) {
                self.counts.add("draft");
            }
        }
    }

    /// Judges what the screen shows now.
    fn look_at_screen(&mut self) {
        let since = self.held.start();
        let mut watch = std::mem::take(self.tap.observer_mut());
        watch.settle(self.tap.grid(), since);
        *self.tap.observer_mut() = watch;
        self.judge_ready();
    }

    /// Judges the screen, and looks again at what it showed.
    fn settle(&mut self) {
        self.look_at_screen();
        let mut judged = std::mem::take(&mut self.judged);
        for _ in 0..PASSES {
            let known = (self.drafts_known, self.rules.memory().generation());
            for page in &mut judged {
                self.look_again(page);
            }
            if known == (self.drafts_known, self.rules.memory().generation()) {
                break;
            }
        }
        self.judged = judged;
    }

    /// Values on the screen that may have only begun, and the bytes of them
    /// and of their drafts that wait.
    fn unfinished(&self) -> Vec<Waiting> {
        let grid = self.tap.grid();
        let since = self.held.start();
        let Some((page, rows)) = self.tap.observer().picture(grid, since) else {
            return Vec::new();
        };
        let cursor = watch::cursor_in(&page, &rows, grid);
        judge::unfinished(&page, &self.rules, cursor)
            .into_iter()
            .filter_map(|open| self.waiting(&page, open))
            .collect()
    }

    fn waiting(&self, page: &Page, open: Open) -> Option<Waiting> {
        let mut bytes = Vec::new();
        let mut add = |page: &Page, place: Range<usize>| {
            for stretch in page.stretches(place) {
                if self.held.shows(stretch.origin, stretch.text) {
                    bytes.push((stretch.origin, stretch.text.to_owned()));
                }
            }
        };
        add(page, open.place.clone());
        for judged in self.judged.iter().filter(|judged| judged.drawn) {
            let mut places = Vec::new();
            find_draft(&judged.page, &open.draft, |_, _| {}, &mut places);
            for place in places {
                add(&judged.page, place);
            }
        }
        (!bytes.is_empty()).then_some(Waiting {
            bytes,
            is_secret: open.is_secret,
            draft: open.draft,
        })
    }

    /// The first byte that has to wait longer than the rest.
    fn waits_from(&self, open: &[Waiting]) -> u64 {
        let since = self.held.start();
        open.iter()
            .flat_map(|waiting| &waiting.bytes)
            .map(|(origin, _)| (*origin).max(since))
            .chain(self.scanner.unfinished())
            .min()
            .unwrap_or(u64::MAX)
    }

    /// Covers values that did not end in time.
    fn give_up(&mut self, open: Vec<Waiting>) {
        for waiting in open {
            let mut covered = false;
            if !waiting.is_secret {
                continue;
            }
            for (origin, text) in &waiting.bytes {
                covered |= self.held.cover(*origin, text);
            }
            if covered {
                self.counts.add("unfinished");
            }
            self.remember(waiting.draft);
        }
        let mut said = Said::default();
        self.scanner.give_up(&mut said);
        self.hear(said);
    }

    /// Drops what is only needed while bytes wait.
    fn forget(&mut self) {
        let held = &self.held;
        self.judged
            .retain(|judged| !held.is_past(judged.page.newest));
        self.judged_bytes = self.judged.iter().map(|judged| judged.page.weight()).sum();
        self.scanner.forget(self.held.start());
    }

    /// Draws a QR code as an even area. The lengths of its characters and the
    /// colours between them would show it again, so its bytes are replaced.
    fn hide_code(&mut self, page: &Page, rows: &[CodeRow]) -> bool {
        let mut hidden = false;
        for row in rows {
            let mut cells: Vec<(usize, u64, usize)> = Vec::with_capacity(row.cells.len());
            for (column, at) in &row.cells {
                let place = *at..page.text.ceil_char_boundary(at + 1);
                for stretch in page.stretches(place) {
                    cells.push((*column, stretch.origin, stretch.text.len()));
                }
            }
            hidden |= self.held.hide_row(&cells);
        }
        hidden
    }
}

fn is_token(character: char) -> bool {
    u8::try_from(character).is_ok_and(shape::is_token_byte)
}

/// The bytes of a value that may not be released yet.
struct Waiting {
    bytes: Vec<(u64, String)>,
    /// Whether to cover it when nothing more comes.
    is_secret: bool,
    draft: Draft,
}

/// Finds the places on `page` that belong to `draft`, and calls `each` with
/// their lines.
fn find_draft(
    page: &Page,
    draft: &Draft,
    mut each: impl FnMut(&str, &Echo),
    places: &mut Vec<Range<usize>>,
) {
    // Only lines with the words before the value, its start or its end.
    let mut lines: Vec<Range<usize>> = Vec::new();
    for sign in draft.signs() {
        for (at, _) in page.text.match_indices(sign) {
            if lines
                .last()
                .is_none_or(|line| line.end <= at || at < line.start)
            {
                lines.push(page.line_around(&(at..at + sign.len())));
            }
        }
    }
    lines.sort_unstable_by_key(|line| line.start);
    lines.dedup();
    for bytes in lines {
        let line = &page.text[bytes.clone()];
        draft.find(line, |echo| {
            each(line, &echo);
            places.push(bytes.start + echo.range.start..bytes.start + echo.range.end);
        });
    }
}

#[cfg(test)]
#[path = "mask/masker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mask/load_tests.rs"]
mod load;

#[cfg(test)]
#[path = "mask/cost_tests.rs"]
mod cost;

#[cfg(test)]
#[path = "mask/scenarios_tests.rs"]
mod scenarios;

#[cfg(test)]
#[path = "mask/layouts_tests.rs"]
mod layouts;
