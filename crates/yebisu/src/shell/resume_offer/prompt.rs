//! Whether a pane's cursor stands at an empty shell prompt (issue 288).
//!
//! Somebody else can have typed half a line in a shared terminal. Herdr 2
//! tells no client whose the text on the screen is, and the emulator drops
//! the shell's own prompt marks (OSC 133), so the drawn cells are all there
//! is. A line passes when its text up to the cursor looks like a prompt with
//! nothing behind it, or is what the shell showed after a Ctrl-C from here.
//! Anything else is refused: a wrong refusal costs a Ctrl-C, a wrong pass
//! runs somebody's half command.
use crate::terminal_links::{SOFT_WRAP, UNMARKED};
use sheprd_client::protocol::{CellData, PaneSurfaceFrame};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthChar;

/// Why nothing is typed; the text is the status shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(super) enum Refused {
    #[error("Not resumed: the terminal is still loading")]
    Stale,
    #[error("Not resumed: scroll down to the prompt first")]
    Scrolled,
    #[error("Not resumed: clear the terminal's line first")]
    Line,
}

/// The line of the shell the cursor stands in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Line {
    /// The text up to the cursor, from the first of the rows it wrapped
    /// over, without the blanks at its end.
    text: String,
    /// The cursor's row, counted from the oldest line in history.
    row: u64,
    /// The pane's width: another one moves lines to other rows.
    width: u16,
    /// The cursor is shown.
    visible: bool,
    /// Nothing typed is right of the cursor.
    clear: bool,
    /// Its first row is in the pane.
    whole: bool,
    /// Nothing is under it, such as the rest of a command of many lines.
    last: bool,
}

/// A line over more rows than this is not read.
const MAX_ROWS: u16 = 16;

impl Line {
    /// Reads the cursor's line in `pane`.
    pub(super) fn read(surface: &PaneSurfaceFrame, pane: &str) -> Result<Self, Refused> {
        let frame = &surface.frame;
        let pane = surface.panes.iter().find(|p| p.pane_id == pane);
        let pane = pane.ok_or(Refused::Stale)?;
        if pane.scroll.is_some_and(|s| s.offset_from_bottom > 0) {
            return Err(Refused::Scrolled);
        }
        let area = pane.inner_rect;
        let cells = |row: u16| {
            let start = usize::from(row) * usize::from(frame.width) + usize::from(area.x);
            frame.cells.get(start..start + usize::from(area.width))
        };
        let cursor = frame.cursor.as_ref().ok_or(Refused::Line)?;
        let (Some(column), Some(down)) =
            (cursor.x.checked_sub(area.x), cursor.y.checked_sub(area.y))
        else {
            return Err(Refused::Stale);
        };
        if column >= area.width || down >= area.height {
            return Err(Refused::Stale);
        }
        let row = cells(cursor.y).ok_or(Refused::Stale)?;
        // Cells of another width: the terminal has not got its size yet.
        if row
            .first()
            .is_some_and(|cell| cell.modifier & UNMARKED != 0)
        {
            return Err(Refused::Stale);
        }
        let (left, right) = row.split_at(usize::from(column));
        let mut rows = vec![left];
        for up in 1..=down {
            let above = cells(cursor.y - up).ok_or(Refused::Stale)?;
            if !wraps(above) {
                break;
            }
            if up == MAX_ROWS {
                return Err(Refused::Line);
            }
            rows.push(above);
        }
        let rows_read = rows.len();
        let shown = rows.into_iter().rev().flatten().filter(|cell| !cell.skip);
        let text = shown.flat_map(text).collect::<String>();
        let history = pane.scroll.map_or(0, |s| s.max_offset_from_bottom);
        // Wrapped from the pane's first row on: the start of the line, and the
        // prompt, can be above it. A cursor in the first of several rows is
        // where a cleared screen begins.
        let top = rows_read == usize::from(down) + 1 && (down > 0 || area.height == 1);
        let begins = pane.scroll.is_some_and(|s| s.max_offset_from_bottom == 0);
        let mut under = (cursor.y + 1..area.y.saturating_add(area.height)).filter_map(cells);
        Ok(Self {
            text: text.trim_end().to_owned(),
            row: history.saturating_add(u64::from(down)),
            width: area.width,
            visible: cursor.visible,
            clear: clear(right),
            whole: begins || !top,
            last: under.all(|row| row.iter().all(blank)),
        })
    }
}

/// The characters of `cell` that take room. A mark of no width can be a
/// picture's place in the cell, not the shell's text.
fn text(cell: &CellData) -> impl Iterator<Item = char> {
    let wide = |c: &char| c.width() != Some(0);
    let empty = !cell.symbol.chars().any(|c| wide(&c));
    let shown = cell.symbol.chars().filter(wide);
    shown.chain(empty.then_some(' '))
}

fn blank(cell: &CellData) -> bool {
    !cell.skip && text(cell).all(char::is_whitespace)
}

/// Whether the emulator wrapped this row into the next.
fn wraps(row: &[CellData]) -> bool {
    row.last().is_some_and(|c| c.modifier & SOFT_WRAP != 0)
}

/// Whether the cells from the cursor on hold nothing, or only a prompt's
/// right side: apart from the cursor and against the right edge, where zsh
/// leaves one cell free. Text at the cursor is a line whose cursor moved
/// back, or a suggestion, which shells make only for text already typed.
fn clear(right: &[CellData]) -> bool {
    let Some(last) = right.iter().rposition(|cell| !blank(cell)) else {
        return true;
    };
    !wraps(right) && right.iter().take(2).all(blank) && last + 2 >= right.len()
}

/// What ends the usual prompts of bash, zsh, fish and their themes.
const ENDS: [char; 7] = ['$', '%', '#', '>', '❯', '›', '➜'];

/// Whether `text` is a prompt with nothing typed behind it, by its look: the
/// only prompt end in it is its last character. `host$ echo $` has two.
fn looks_empty(text: &str) -> bool {
    let Some(end) = text.chars().last().filter(|c| ENDS.contains(c)) else {
        return false;
    };
    let before = match end {
        // Some themes draw `❯❯❯`.
        '❯' | '›' => text.trim_end_matches(end),
        _ => &text[..text.len() - end.len_utf8()],
    };
    if before.contains(ENDS) || before.starts_with(char::is_whitespace) {
        return false;
    }
    // `> ` and `dquote> ` also ask for the rest of an unfinished command.
    end != '>' || before.contains(['@', '~', '/', '\\'])
}

/// How long the shell may take to show its prompt after a Ctrl-C. Later the
/// line may have somebody's text on it already.
const ANSWER: Duration = Duration::from_secs(3);

/// The panes whose prompt is kept.
const PANES: usize = 64;

/// A Ctrl-C this iPad sent, until the shell's new line shows.
#[derive(Debug)]
struct Asked {
    pane: String,
    before: Line,
    at: Instant,
}

/// The prompts the panes of one connection showed after a Ctrl-C from here,
/// which no theme can hide.
#[derive(Debug, Default)]
pub(super) struct Prompts {
    asked: Option<Asked>,
    seen: BTreeMap<String, String>,
}

impl Prompts {
    /// A Ctrl-C went to `pane`, whose cursor stood in `before`.
    pub(super) fn cleared(&mut self, pane: &str, before: Line, at: Instant) {
        let pane = pane.to_owned();
        self.asked = Some(Asked { pane, before, at });
    }

    /// The focused pane shows `line` now. The first text on a line below the
    /// one with the Ctrl-C is the shell's prompt.
    pub(super) fn observe(
        &mut self,
        pane: &str,
        line: impl FnOnce() -> Option<Line>,
        now: Instant,
    ) {
        let Some(asked) = &self.asked else {
            return;
        };
        if asked.pane != pane || now.saturating_duration_since(asked.at) > ANSWER {
            self.asked = None;
            return;
        }
        let Some(line) = line() else { return };
        if line.width != asked.before.width {
            self.asked = None;
        } else if line.row > asked.before.row && !line.text.is_empty() {
            self.asked = None;
            if line.clear {
                if self.seen.len() >= PANES && !self.seen.contains_key(pane) {
                    // Another Ctrl-C there makes it known again.
                    self.seen.pop_first();
                }
                self.seen.insert(pane.to_owned(), line.text);
            }
        }
    }

    /// Whether `line` of `pane` is an empty prompt.
    pub(super) fn check(&self, pane: &str, line: &Line) -> Result<(), Refused> {
        let seen = self.seen.get(pane);
        let same = seen == Some(&line.text);
        // More than the prompt known here: the rest was typed.
        let more = !same && seen.is_some_and(|seen| line.text.starts_with(seen.as_str()));
        // A program that hides the cursor draws its own screen.
        let alone = line.visible && line.whole && line.last;
        let looks = alone && !more && looks_empty(&line.text);
        if line.clear && (same || looks) {
            Ok(())
        } else {
            Err(Refused::Line)
        }
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
