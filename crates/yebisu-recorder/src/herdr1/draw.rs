//! From what the recording shows to what the pane shows, in the fewest rows.
//!
//! `target` is the rows that scrolled out since the last drawing, then the
//! screen. The first rows of it take the place of the rows shown, so a row
//! that scrolled out untouched costs nothing; the rest are written at the
//! bottom, which scrolls each older row into the replay's history once.

use super::row::{Row, cells};
use std::fmt::Write;

/// What a drawing begins with: no cursor, because Herdr 1 does not say where
/// it is, and no automatic wrap, so a row that is counted wider here than in
/// Herdr cannot run into the next one.
const PROLOGUE: &str = "\x1b[?25l\x1b[?7l";
/// Bytes of one event; a long history becomes several.
const PIECE: usize = 64 << 10;

/// Bytes to append to a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    /// The first piece draws on an empty screen: it goes in as a `Paint`.
    pub fresh: bool,
    pub pieces: Vec<Vec<u8>>,
}

/// Draws `target` over `shown`, which has as many rows as the screen; from an
/// empty screen when `shown` is `None` or hardly anything of it stays.
/// `target` has at least as many rows as the screen.
pub fn draw(shown: Option<&[Row]>, target: &[Row], cols: u16, rows: usize) -> Option<Drawing> {
    let scrolls = target.len() > rows;
    if let Some(shown) = shown {
        let stale = stale(shown, target, rows);
        let changed = stale.iter().filter(|stale| **stale).count();
        if changed == 0 && !scrolls {
            return None;
        }
        if scrolls || changed * 2 <= rows {
            return Some(Drawing {
                fresh: false,
                pieces: write(&stale, target, cols, rows, ""),
            });
        }
    }
    let stale: Vec<bool> = target
        .iter()
        .take(rows)
        .map(|row| !row.spans.is_empty())
        .collect();
    Some(Drawing {
        fresh: true,
        pieces: write(&stale, target, cols, rows, PROLOGUE),
    })
}

/// Which rows of the screen have to be written again.
fn stale(shown: &[Row], target: &[Row], rows: usize) -> Vec<bool> {
    let history = target.len().saturating_sub(rows);
    let blank = Row::default();
    (0..rows.min(target.len()))
        .map(|at| {
            let (was, is) = (shown.get(at).unwrap_or(&blank), &target[at]);
            // Text read from the history has no colours: a row that is already
            // shown keeps the ones it has.
            was.wrapped != is.wrapped
                || if at < history {
                    !was.same_text(is)
                } else {
                    was.spans != is.spans
                }
        })
        .collect()
}

struct Pen {
    pieces: Vec<Vec<u8>>,
    out: String,
    wrapping: bool,
    cols: usize,
}

impl Pen {
    fn wrapping(&mut self, on: bool) {
        if self.wrapping != on {
            self.out.push_str(if on { "\x1b[?7h" } else { "\x1b[?7l" });
            self.wrapping = on;
        }
    }

    /// Writes one row from its first cell; `joined` when the row before it
    /// was written to its end and wraps into this one.
    fn row(&mut self, row: &Row, next: Option<&Row>, joined: bool, clear: bool) {
        let mut styled = false;
        for span in &row.spans {
            if styled {
                self.out.push_str("\x1b[0m");
            }
            styled = !span.style.is_empty();
            self.out.push_str(&span.style);
            self.out.push_str(&span.text);
        }
        if styled {
            self.out.push_str("\x1b[0m");
        }
        if row.wrapped {
            for _ in padding(row, next, self.cols) {
                self.out.push(' ');
            }
        } else if joined && clear && row.width() < self.cols {
            self.out.push_str("\x1b[K");
        }
    }

    fn cut(&mut self) {
        if self.out.len() >= PIECE {
            self.pieces.push(std::mem::take(&mut self.out).into_bytes());
        }
    }
}

/// Blanks that bring a wrapped row to the edge, where the next character
/// wraps by itself.
fn padding(row: &Row, next: Option<&Row>, cols: usize) -> std::ops::Range<usize> {
    let width = row.width();
    let wide = next.is_some_and(|next| next.chars().next().map_or(0, cells) > 1);
    // A wide character that does not fit leaves the last cell empty.
    let edge = if wide && width + 1 == cols {
        width
    } else {
        cols
    };
    width.min(edge)..edge
}

fn write(stale: &[bool], target: &[Row], cols: u16, rows: usize, prologue: &str) -> Vec<Vec<u8>> {
    let mut pen = Pen {
        pieces: Vec::new(),
        out: prologue.to_owned(),
        wrapping: false,
        cols: usize::from(cols),
    };
    let scrolls = target.len() > rows;
    let mut joined = false;
    for (at, row) in target.iter().take(rows).enumerate() {
        // A line that goes on below the screen scrolls by wrapping, so its
        // last row here is written again to bring the cursor to the edge.
        let leads = scrolls && at + 1 == rows && row.wrapped;
        if !(joined || leads || stale.get(at).is_some_and(|stale| *stale)) {
            continue;
        }
        if !joined {
            pen.wrapping(row.wrapped);
            // Writing to a String cannot fail.
            let _ = write!(pen.out, "\x1b[{};1H\x1b[K", at + 1);
        }
        pen.row(row, target.get(at + 1), joined, true);
        joined = row.wrapped;
        if !joined {
            pen.wrapping(false);
        }
        pen.cut();
    }
    if scrolls {
        if !joined {
            let _ = write!(pen.out, "\x1b[{rows};1H");
        }
        for (at, row) in target.iter().enumerate().skip(rows) {
            if !joined {
                pen.wrapping(row.wrapped);
                pen.out.push_str("\r\n");
            }
            pen.row(row, target.get(at + 1), joined, false);
            joined = row.wrapped;
            pen.cut();
        }
        pen.wrapping(false);
    }
    if !pen.out.is_empty() {
        pen.pieces.push(pen.out.into_bytes());
    }
    pen.pieces
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
