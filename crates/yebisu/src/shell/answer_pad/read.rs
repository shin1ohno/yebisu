//! The question on the shown terminal, read from the cells it draws.
//!
//! Terminal text is untrusted (`core/ask.rs`): a choice is only ever sent as
//! the digit its own line names.
use crate::{
    core::ask::{self, Choice, Facts, Press, Risk},
    terminal_links::SOFT_WRAP,
};
use sheprd_client::{
    protocol::{FrameData, PaneSurfaceFrame, SurfaceRect},
    text::safe_text,
};

/// The widest row read, in cells, and the longest wrapped line, in bytes.
const COLUMNS: usize = 400;
const LONGEST: usize = 1200;
/// What programs put before the choice Return would take.
const MARKS: &str = "❯›▶▸●→>";
const BORDERS: &str = "│┃║|";

/// What the shown terminal asks. Two are equal while a person would give
/// both the same answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Question {
    /// All that can belong to it: two questions may end with the same words.
    pub(super) lines: Vec<String>,
    /// Empty when the screen names no choices.
    pub(crate) choices: Vec<Choice>,
    /// What decides it, when it is a permission prompt of a known program.
    pub(crate) facts: Option<Facts>,
    pub(crate) risk: Option<Risk>,
}

impl Question {
    /// The question without its words, for a pad that has room for its mark.
    pub(super) fn marked(&self) -> Self {
        Self {
            risk: self.risk,
            ..Self::default()
        }
    }

    /// Whether an answer to the one is an answer to the other, at any width.
    /// While nothing can be answered only the text goes on.
    pub(super) fn same(&self, other: &Self) -> bool {
        let words = |lines: &[String]| {
            let all = lines.iter().flat_map(|line| line.chars());
            all.filter(|c| !c.is_whitespace()).collect::<String>()
        };
        self.choices == other.choices
            && (self.choices.is_empty() || words(&self.lines) == words(&other.lines))
    }
}

/// The question in `pane` as `surface` draws it, and whether the pane is
/// scrolled back, so that the drawn lines are old ones.
pub(super) fn question(surface: &PaneSurfaceFrame, pane: &str) -> Option<(Question, bool)> {
    let pane = surface.panes.iter().find(|p| p.pane_id == pane)?;
    let scrolled = pane.scroll.is_some_and(|s| s.offset_from_bottom > 0);
    let rows = rows(&surface.frame, pane.inner_rect);
    Some((of(&rows, pane.inner_rect.width.into()), scrolled))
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
        let goes_on = wrapped && (marked || (text.starts_with(starts) && !numbered(&text)));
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

/// Whether a row begins with an option's number, behind a box's side and the
/// program's mark.
fn numbered(row: &str) -> bool {
    let before = |c: char| c.is_whitespace() || BORDERS.contains(c) || MARKS.contains(c);
    let mut text = row.trim_start_matches(before).chars();
    text.next().is_some_and(|c| c.is_ascii_digit()) && matches!(text.next(), Some('.' | ')'))
}

/// The cards' reader decides what is a question (`core/ask/parse.rs`), so
/// that a card and the pad never offer different answers. The pad has words
/// only for a menu that takes a digit; for any other prompt it shows the
/// plain keys.
pub(super) fn of(rows: &[String], columns: usize) -> Question {
    let mut ask = ask::parse_screen(rows, columns);
    if ask.choices.iter().any(|choice| choice.press != Press::Key) {
        ask.choices.clear();
    }
    Question {
        facts: ask.facts(),
        risk: ask.risk(),
        lines: ask.nearest().to_vec(),
        choices: ask.choices,
    }
}
