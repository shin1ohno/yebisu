//! The question on the shown terminal, read from the cells it draws.
//!
//! Terminal text is untrusted (`core/ask.rs`): a choice is only ever sent as
//! the digit its own line names. A numbered list in an agent's prose is not a
//! question, so a block of choices counts only when one of them carries the
//! program's own mark and little follows it on the screen.
use crate::{
    core::ask::{self, Choice},
    terminal_links::SOFT_WRAP,
};
use sheprd_client::{
    protocol::{FrameData, PaneSurfaceFrame, SurfaceRect},
    text::safe_text,
};

/// The widest row read, in cells, and the longest wrapped line, in bytes.
const COLUMNS: usize = 400;
const LONGEST: usize = 1200;
/// The lines above the choices that tell one question from the next.
const NEAR: usize = 3;
/// Lines with text a program may draw under its choices: hints, a border.
const BELOW: usize = 5;
/// What programs put before the choice Return would take.
const MARKS: &str = "❯›▶▸●→>";
const BORDERS: &str = "│┃║|";

/// What the shown terminal asks. Two are equal while a person would give
/// both the same answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Question {
    pub(super) near: Vec<String>,
    /// Empty when the screen names no choices.
    pub(crate) choices: Vec<Choice>,
}

/// The question in `pane` as `surface` draws it, and whether the pane is
/// scrolled back, so that the drawn lines are old ones.
pub(super) fn question(surface: &PaneSurfaceFrame, pane: &str) -> Option<(Question, bool)> {
    let pane = surface.panes.iter().find(|p| p.pane_id == pane)?;
    let scrolled = pane.scroll.is_some_and(|s| s.offset_from_bottom > 0);
    Some((of(rows(&surface.frame, pane.inner_rect)), scrolled))
}

/// The lines in `rect` as text; the second half of a wide cell is skipped.
/// A line the terminal wrapped is one line: half a choice says something
/// else. Herdr 2 marks those rows; without marks a row filled to its edge
/// counts, when text follows at the left edge.
fn rows(frame: &FrameData, rect: SurfaceRect) -> Vec<String> {
    let width = usize::from(frame.width).max(1);
    let left = usize::from(rect.x).min(width);
    let right = (left + usize::from(rect.width)).min(width);
    let marked = frame
        .cells
        .iter()
        .any(|cell| cell.modifier & SOFT_WRAP != 0);
    let mut lines: Vec<String> = Vec::new();
    let mut wrapped = false;
    let drawn = frame.cells.chunks(width);
    for row in drawn.skip(rect.y.into()).take(rect.height.into()) {
        let cells = row.get(left..right.min(row.len())).unwrap_or_default();
        let shown = cells.iter().filter(|cell| !cell.skip);
        let text: String = shown
            .map(|cell| match cell.symbol.as_str() {
                "" => " ",
                symbol => symbol,
            })
            .collect();
        let text = safe_text(&text, COLUMNS);
        let starts = |c: char| !c.is_whitespace() && !BORDERS.contains(c);
        let goes_on = wrapped && (marked || (text.starts_with(starts) && line(&text).is_none()));
        wrapped = match cells.last() {
            Some(cell) if marked => cell.modifier & SOFT_WRAP != 0,
            Some(cell) => cell.skip || cell.symbol.chars().any(starts),
            None => false,
        };
        match lines
            .last_mut()
            .filter(|last| goes_on && last.len() < LONGEST)
        {
            Some(last) => last.push_str(&text),
            None => lines.push(text),
        }
    }
    for line in &mut lines {
        line.truncate(line.trim_end().len());
    }
    lines
}

/// A line without a box's sides, and the column its text starts at.
fn inside(row: &str) -> (usize, &str) {
    let blank = |c: char| c.is_whitespace() || BORDERS.contains(c);
    let text = row.trim_start_matches(blank);
    let column = row.chars().count() - text.chars().count();
    (column, text.trim_end_matches(blank))
}

struct Line<'a> {
    marked: bool,
    key: &'a str,
    /// The column of the words, where a wrapped line goes on.
    column: usize,
    label: &'a str,
}

/// `❯ 1. Yes`, `│   2) No  │`.
fn line(row: &str) -> Option<Line<'_>> {
    let (start, text) = inside(row);
    let rest = text.trim_start_matches(|c: char| MARKS.contains(c));
    let marked = rest.len() < text.len();
    let rest = rest.trim_start();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let (key, after) = rest.split_at_checked(digits).filter(|_| digits == 1)?;
    let label = after
        .strip_prefix(". ")
        .or_else(|| after.strip_prefix(") "))?;
    let label = label.trim_start();
    let column = start + text.chars().count() - label.chars().count();
    (!label.is_empty()).then_some(Line {
        marked,
        key,
        column,
        label,
    })
}

pub(super) fn of(rows: Vec<String>) -> Question {
    // A choice that goes on below its words is one line for the parser.
    let mut joined: Vec<String> = Vec::with_capacity(rows.len());
    let mut marked = false;
    let mut last = None;
    let mut open = None;
    for row in &rows {
        if let Some(line) = line(row) {
            marked = line.marked || (marked && line.key != "1");
            open = Some(line.column);
            last = Some(joined.len());
            joined.push(format!("{}. {}", line.key, line.label));
            continue;
        }
        let (column, text) = inside(row);
        if let (Some(words), Some(choice)) = (open, joined.last_mut())
            && !text.is_empty()
            && column >= words
        {
            choice.push(' ');
            choice.push_str(text);
            continue;
        }
        open = None;
        joined.push(text.to_owned());
    }
    let below = last.map_or(0, |last| {
        let after = joined.iter().skip(last + 1);
        after.filter(|row| !row.is_empty()).count()
    });
    let mut ask = ask::parse(&joined);
    if !marked || below > BELOW {
        ask.choices.clear();
        ask.lines = joined.into_iter().filter(|row| !row.is_empty()).collect();
    }
    let skip = ask.lines.len().saturating_sub(NEAR);
    Question {
        near: ask.lines.split_off(skip),
        choices: ask.choices,
    }
}
