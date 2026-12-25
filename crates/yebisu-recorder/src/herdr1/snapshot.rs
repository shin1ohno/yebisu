//! One look at a pane: its history as text and its screen with colours, put
//! together from two answers. They are taken one after the other while the
//! program goes on, so the text decides whether they show the same moment.

use super::{
    api::View,
    row::{Row, cells, fold, ink},
};
use std::collections::HashMap;

/// The program's lines around the top of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Rows above the screen when it was taken.
    pub base: u64,
    pub cols: u16,
    pub rows: u16,
    /// Every line from the first row read, soft wraps joined.
    pub lines: Vec<String>,
    /// How many of `lines` are wholly above the screen.
    pub above: usize,
    /// Bytes of the next line that are above the screen too.
    pub open: usize,
    /// The first line may lack its beginning.
    pub cut: bool,
    /// Nothing older can be read.
    pub whole: bool,
    /// Rows above the screen when all was read; more than `base` if some
    /// scrolled meanwhile.
    pub depth: u64,
    /// Exactly `rows` rows.
    pub screen: Vec<Row>,
    /// The line each row of the screen belongs to, as far as there are lines.
    pub owners: Vec<usize>,
}

/// What was read, before it is put together.
#[derive(Debug)]
pub struct Parts<'a> {
    pub text: &'a str,
    pub from: u64,
    pub whole: bool,
    /// `from` is known to start a line.
    pub starts_line: bool,
    pub view: View,
    pub cols: u16,
    pub screen: Vec<Row>,
}

/// How sure it is that text and screen show the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Exact,
    /// The words agree, but not the number of rows: a character may be wider
    /// in Herdr than it is counted here.
    Loose,
}

impl Snapshot {
    /// `None` when the screen changed between the two answers.
    pub fn join(parts: Parts<'_>) -> Option<(Self, Fit)> {
        let Parts {
            text,
            from,
            whole,
            starts_line,
            view,
            cols,
            mut screen,
        } = parts;
        let mut lines = lines(text);
        let drawn = screen
            .iter()
            .rposition(|row| !row.is_blank())
            .map_or(0, |at| at + 1);
        let mut owners = vec![0; drawn];
        let (mut above, open) = match_rows(&lines, &mut screen[..drawn], &mut owners)?;
        let history = view.above.saturating_sub(from);
        let mut counted: u64 = lines[..above].iter().map(|line| height(line, cols)).sum();
        let mut stored = 0;
        if let Some(ink_above) = open {
            stored = split(&lines[above], ink_above, cols);
            counted += height(&lines[above][..stored], cols);
        }
        if drawn == 0 {
            // The text still has the screen that is blank by now.
            if counted > history {
                return None;
            }
            // Blank rows at the end are not in the text.
            while counted < history {
                lines.push(String::new());
                (above, counted) = (above + 1, counted + 1);
            }
        }
        let fit = if counted == history {
            Fit::Exact
        } else {
            Fit::Loose
        };
        screen.resize(usize::from(view.rows), Row::default());
        settle_wraps(&mut screen, usize::from(cols));
        let snapshot = Self {
            base: view.above,
            cols,
            rows: view.rows,
            lines,
            above,
            open: stored,
            cut: !starts_line,
            whole,
            depth: view.above,
            screen,
            owners,
        };
        Some((snapshot, fit))
    }

    /// For a program that never stands still: the text alone is one moment,
    /// too. Its rows get their colours from `drawn`, rows seen before or after.
    /// `depth` is the height of the history after the text was read.
    pub fn of_text(parts: Parts<'_>, drawn: &[Row], depth: u64) -> Self {
        let Parts {
            text,
            from,
            whole,
            starts_line,
            view,
            cols,
            screen,
        } = parts;
        let mut lines = lines(text);
        let mut left = view.above.saturating_sub(from);
        let mut above = 0;
        let mut open = 0;
        while left > 0 {
            if above == lines.len() {
                lines.push(String::new());
            }
            let rows = height(&lines[above], cols);
            if rows > left {
                let first = fold(&lines[above], cols).into_iter().take(left as usize);
                open = first.map(str::len).sum();
                break;
            }
            left -= rows;
            above += 1;
        }
        let known: HashMap<String, &Row> = drawn
            .iter()
            .chain(&screen)
            .filter(|row| !row.is_blank())
            .map(|row| (row.text().trim_end().to_owned(), row))
            .collect();
        let mut rows: Vec<Row> = Vec::new();
        let mut owners = Vec::new();
        for (at, line) in lines[above..].iter().enumerate() {
            let owner = above + at;
            let skip = if at == 0 { open } else { 0 };
            let parts = fold(line.get(skip..).unwrap_or(""), cols);
            let last = parts.len() - 1;
            for (at, part) in parts.into_iter().enumerate() {
                let spans = match known.get(part.trim_end()) {
                    Some(row) => row.spans.clone(),
                    None => Row::plain(part, false).spans,
                };
                rows.push(Row {
                    spans,
                    wrapped: at < last,
                });
                owners.push(owner);
            }
        }
        rows.resize(usize::from(view.rows), Row::default());
        owners.truncate(rows.len());
        settle_wraps(&mut rows, usize::from(cols));
        Self {
            base: view.above,
            cols,
            rows: view.rows,
            lines,
            above,
            open,
            cut: !starts_line,
            whole,
            depth: depth.max(view.above),
            screen: rows,
            owners,
        }
    }
}

/// Rows a line takes.
pub fn height(line: &str, cols: u16) -> u64 {
    fold(line, cols).len() as u64
}

fn lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.trim_end_matches('\r').to_owned())
        .collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    lines
}

/// Rows at the end of `frame` that belong to `text`, the text of the screen
/// alone. `None` when they show different moments.
pub fn rows_of(text: &str, frame: &[Row]) -> Option<usize> {
    let mut end = frame
        .iter()
        .rposition(|row| !row.is_blank())
        .map_or(0, |at| at + 1);
    let drawn = end;
    for line in lines(text).iter().rev() {
        let (start, left) = take(line, frame, end)?;
        if left > 0 {
            return None;
        }
        end = start;
    }
    Some(drawn - end + (frame.len() - drawn))
}

/// Gives every row its line in `owners`, from the last one up, and marks the
/// rows whose line goes on. Returns the lines above the first row, and the
/// characters of the next line that are above it when it straddles the edge.
fn match_rows(
    lines: &[String],
    rows: &mut [Row],
    owners: &mut [usize],
) -> Option<(usize, Option<usize>)> {
    let mut end = rows.len();
    let mut above = lines.len();
    while end > 0 {
        above = above.checked_sub(1)?;
        let (start, left) = take(&lines[above], rows, end)?;
        for row in &mut rows[start..end - 1] {
            row.wrapped = true;
        }
        owners[start..end].fill(above);
        end = start;
        if left > 0 {
            return Some((above, Some(left)));
        }
    }
    Some((above, None))
}

/// The rows before `end` that make up `line`: where they start, and how many
/// characters of the line come before the first row there is.
fn take(line: &str, rows: &[Row], end: usize) -> Option<(usize, usize)> {
    let wanted: Vec<char> = ink(line.chars()).collect();
    let mut left = wanted.len();
    let mut at = end;
    loop {
        if at == 0 {
            // A blank line above an empty screen edge is simply above it.
            return Some((0, left));
        }
        at -= 1;
        let here: Vec<char> = ink(rows[at].chars()).collect();
        let start = left.checked_sub(here.len())?;
        if wanted[start..left] != here[..] {
            return None;
        }
        left = start;
        if left == 0 {
            return Some((at, 0));
        }
    }
}

/// Where the first `count` characters of a line that are not blank end, at a
/// row's edge if one is there.
fn split(line: &str, count: usize, cols: u16) -> usize {
    let mut seen = 0;
    let mut bytes = 0;
    for row in fold(line, cols) {
        seen += ink(row.chars()).count();
        bytes += row.len();
        if seen >= count {
            break;
        }
    }
    if seen == count {
        return bytes;
    }
    let mut left = count;
    for (at, c) in line.char_indices() {
        if left == 0 {
            return at;
        }
        left -= usize::from(!c.is_whitespace());
    }
    line.len()
}

/// Keeps only the marks that the replaying emulator can make as well: it wraps
/// when a row is full and another character follows.
fn settle_wraps(rows: &mut [Row], cols: usize) {
    for at in 0..rows.len() {
        let next = rows
            .get(at + 1)
            .and_then(|next| next.chars().next())
            .map_or(0, cells);
        let row = &mut rows[at];
        row.wrapped &= next > 0 && row.width() <= cols;
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
