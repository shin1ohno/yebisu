//! Lines that no rule has anything to say about, whatever page they are on. A
//! page is judged as a whole, but where one row of a screen changed, only that
//! row and the next one can say something new.

use super::{
    boxes::Pairs,
    clean::{self, Clean, Question},
    decode,
    page::Page,
    rules::{Rules, Wants},
    shape,
    t1::lone_secrets,
};
use std::ops::Range;

/// What is known about a line before it is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Voice {
    Quiet,
    /// It asks for these rules, as it did when it was last searched.
    Asks(Wants),
    /// Nothing; the key is there to remember it by.
    New(Option<u64>),
}

/// The lines of one page, in order.
pub(super) struct Quiet {
    lines: Vec<(Range<usize>, Voice)>,
    /// Rows that may go on from the one above: one text that a program broke.
    joined: Vec<usize>,
    /// Nobody looked which rows do.
    any_joins: bool,
}

impl Quiet {
    /// Every line has to be looked at.
    pub fn nothing(page: &Page) -> Self {
        Self {
            lines: page.lines().map(|rows| (rows, Voice::New(None))).collect(),
            joined: Vec::new(),
            any_joins: true,
        }
    }

    /// `known` is the generation of the values found before.
    pub fn of(page: &Page, rules: &Rules, clean: &mut Clean, known: u64) -> Self {
        let mut quiet = Self {
            lines: Vec::with_capacity(page.rows.len()),
            joined: Vec::new(),
            any_joins: false,
        };
        let mut pairs = Pairs::default();
        for rows in page.lines() {
            let joins = may_join(page, rows.start, clean, &mut pairs);
            if joins {
                quiet.joined.push(rows.start);
            }
            // An anchor can begin in the text above, and a fragment too.
            let start = page.bytes_of(&rows).start;
            let before = clean.hash(&page.text[window(page, start, rules.reach())..start]);
            let key = page.key_of(&rows);
            let key = key.map(|key| clean::key(Question::Quiet, key, clean::both(before, known)));
            let asks = key.and_then(|key| clean.wants(key));
            let says_nothing = match (key, asks) {
                (Some(key), _) if clean.has(key) => true,
                (_, Some(_)) => false,
                (Some(key), None) => {
                    let nothing = says_nothing(page, rules, &rows);
                    if nothing {
                        clean.add(key);
                    }
                    nothing
                }
                (None, None) => false,
            };
            let voice = match asks {
                _ if says_nothing && !joins => Voice::Quiet,
                _ if says_nothing => Voice::Asks(0),
                Some(wants) => Voice::Asks(wants),
                // Anchors belong to rows, and a line can have many.
                None => Voice::New(key.filter(|_| rows.len() == 1)),
            };
            quiet.lines.push((rows, voice));
        }
        quiet
    }

    /// Whether any two rows may be one text.
    pub fn has_joins(&self) -> bool {
        self.any_joins || !self.joined.is_empty()
    }

    /// Whether `row` may go on from the one above.
    pub fn joins(&self, row: usize) -> bool {
        self.any_joins || self.joined.binary_search(&row).is_ok()
    }

    pub fn is_all(&self) -> bool {
        self.lines.iter().all(|(_, voice)| *voice == Voice::Quiet)
    }

    /// The rows of each line, and what is known about it.
    pub fn lines(&self) -> impl Iterator<Item = &(Range<usize>, Voice)> {
        self.lines.iter()
    }

    /// The parts of the page's text that are to be searched: the lines that
    /// `which` chooses, and what of the text before them matters. The second
    /// number is where the lines begin.
    pub fn parts(
        &self,
        page: &Page,
        reach: usize,
        which: impl Fn(&Voice) -> bool,
    ) -> Vec<(Range<usize>, usize)> {
        let mut parts: Vec<(Range<usize>, usize)> = Vec::new();
        for (rows, _) in self.lines.iter().filter(|(_, voice)| which(voice)) {
            let line = page.bytes_of(rows);
            let from = window(page, line.start, reach);
            match parts.last_mut() {
                Some((last, _)) if from <= last.end => last.end = line.end,
                _ => parts.push((from..line.end, line.start)),
            }
        }
        parts
    }
}

fn window(page: &Page, start: usize, reach: usize) -> usize {
    page.text.floor_char_boundary(start.saturating_sub(reach))
}

/// Whether the row above `row` and this one may be one text, wherever the edges
/// of their column are.
fn may_join(page: &Page, row: usize, clean: &mut Clean, pairs: &mut Pairs) -> bool {
    let Some(above) = row.checked_sub(1) else {
        return false;
    };
    // What a bar is the rows around these two tell.
    let framed = page.rows[above].framed || page.rows[row].framed;
    let around = if framed && page.text[page.bytes_of(&(above..row + 1))].contains('|') {
        above.saturating_sub(1)..(row + 2).min(page.rows.len())
    } else {
        above..row + 1
    };
    let about = clean::both((above - around.start) as u64, (around.end - row) as u64);
    let key = page.key_of(&around);
    let key = |question| key.map(|key| clean::key(question, key, about));
    let (never, may) = (key(Question::Joins), key(Question::MayJoin));
    if never.is_some_and(|key| clean.has(key)) {
        return false;
    }
    if may.is_some_and(|key| clean.has(key)) {
        return true;
    }
    let joins = pairs.may_join(page, above);
    if let Some(key) = if joins { may } else { never } {
        clean.add(key);
    }
    joins
}

/// Whether no rule finds anything in the line `rows`, which is not even the
/// reason to look at other lines.
fn says_nothing(page: &Page, rules: &Rules, rows: &Range<usize>) -> bool {
    let bytes = page.bytes_of(rows);
    let line = &page.text[bytes.clone()];
    if !lone_secrets(line).is_empty() || shape::is_long_word(line) {
        return false;
    }
    let from = window(page, bytes.start, rules.reach());
    let text = &page.text[from..bytes.end];
    if rules.has_anchor(text, bytes.start - from) {
        return false;
    }
    let mut says = false;
    let start = bytes.start - from;
    rules
        .memory()
        .find(text, |place, _| says |= place.end > start);
    decode::each(line, |_| says = true);
    let mut rows = rows.clone();
    !says && !rows.any(|row| decode::is_dumped(page, row))
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
