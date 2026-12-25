//! A small emulator that follows each recording: what a terminal shows now, to
//! prove after an interruption that nothing is missing, and to compare with
//! the core's own screen.

use super::overlap::{Tail, Text};
use alacritty_terminal::{
    Term,
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, TermMode, cell::Flags},
    vte::ansi::{Processor, Timeout},
};
use std::time::Duration;

/// The empty halves of wide characters.
const SPACERS: Flags = Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER);
/// A larger size than any screen has; the core's word on it is untrusted.
const MAX_SIDE: u16 = 1000;

/// Synchronized updates are not held back: a comparison wants every byte that
/// has arrived, and the core draws them at once too.
#[derive(Default)]
struct Unheld;

impl Timeout for Unheld {
    fn set_timeout(&mut self, _: Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Size {
    /// The emulator needs at least one line and two columns.
    fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: usize::from(cols.clamp(2, MAX_SIDE)),
            rows: usize::from(rows.clamp(1, MAX_SIDE)),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

pub(crate) struct Screen {
    term: Term<VoidListener>,
    parser: Processor<Unheld>,
    /// Bytes not drawn yet. Drawing a kilobyte here and one there costs three
    /// times what drawing many at once does.
    waiting: Vec<u8>,
}

const AT_ONCE: usize = 32 << 10;

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            // Rows that left the screen are recorded; the screen alone is
            // evidence enough, and the emulator would set aside 1000 rows.
            scrolling_history: 0,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &Size::new(cols, rows), VoidListener),
            parser: Processor::new(),
            waiting: Vec::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.waiting.extend_from_slice(bytes);
        if self.waiting.len() >= AT_ONCE {
            self.drawn();
        }
    }

    /// The emulator, with everything drawn.
    fn drawn(&mut self) -> &Term<VoidListener> {
        self.parser.advance(&mut self.term, &self.waiting);
        self.waiting.clear();
        // A large paint is not worth keeping the room for.
        self.waiting.shrink_to(2 * AT_ONCE);
        &self.term
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.drawn();
        self.term.resize(Size::new(cols, rows));
    }

    /// Whether a full-screen program has the screen; it has no history.
    pub fn is_full_screen(&mut self) -> bool {
        self.drawn().mode().contains(TermMode::ALT_SCREEN)
    }

    /// The cursor's row on the screen.
    pub fn cursor(&mut self) -> usize {
        usize::try_from(self.drawn().grid().cursor.point.line.0).unwrap_or(0)
    }

    /// The screen's rows, appended to `text`.
    pub fn draw(&mut self, text: &mut Text) {
        self.rows().iter().for_each(|row| text.row(row));
    }

    /// The screen as what was recorded last.
    pub fn tail(&mut self) -> Tail {
        let mut text = Text::default();
        self.draw(&mut text);
        Tail {
            screen: 0,
            below: self.cursor().saturating_sub(text.last_row()),
            text,
            masked: false,
        }
    }

    /// Every row of the screen, without blanks.
    pub fn rows(&mut self) -> Vec<String> {
        let grid = self.drawn().grid();
        // At most a thousand rows, by `Size`.
        (0..grid.screen_lines() as i32)
            .map(|line| {
                let row = &grid[Line(line)];
                let mut text = String::new();
                for column in 0..grid.columns() {
                    let cell = &row[Column(column)];
                    if !cell.flags.intersects(SPACERS) {
                        text.extend(squeezed(cell.c));
                        text.extend(cell.zerowidth().into_iter().flatten());
                    }
                }
                text
            })
            .collect()
    }
}

fn squeezed(c: char) -> Option<char> {
    (!c.is_whitespace() && !c.is_control()).then_some(c)
}

/// Compares two screens of one size: rows compared, rows that differ.
pub(crate) fn compare(ours: &[String], theirs: &[String]) -> (u16, u16) {
    let differed = ours.iter().zip(theirs).filter(|(a, b)| a != b).count();
    (small(ours.len()), small(differed))
}

/// Compares a screen with the text the core reads out: whole lines, where the
/// screen may have cut them into rows, and maybe more above the screen.
pub(crate) fn compare_text(ours: &[String], theirs: &str) -> (u16, u16) {
    let theirs: String = theirs.chars().filter_map(squeezed).collect();
    let mut rest = theirs.as_str();
    let mut differed = 0;
    for row in ours.iter().rev() {
        rest = match rest.strip_suffix(row.as_str()) {
            Some(above) => above,
            None => {
                differed += 1;
                // The row stands in the place of as many characters.
                let count = row.chars().count();
                let cut = rest.char_indices().rev().take(count).last();
                &rest[..cut.map_or(rest.len(), |(at, _)| at)]
            }
        };
    }
    // Everything may be erased on our side only.
    let blank = ours.iter().all(String::is_empty) && !theirs.is_empty();
    (small(ours.len()), small(differed + usize::from(blank)))
}

fn small(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
