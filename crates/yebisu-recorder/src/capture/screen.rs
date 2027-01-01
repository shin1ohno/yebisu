//! A small emulator that follows each recording: what a terminal shows now, to
//! prove after an interruption that nothing is missing, and to compare with
//! the core's own screen.

use super::{
    order::Order,
    overlap::{EVIDENCE, Tail, Text},
};
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{TermMode, cell::Flags},
};
use yebisu_recall::{
    model::PaintReason,
    tap::{Nothing, Tap},
};

/// The empty halves of wide characters.
const SPACERS: Flags = Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER);

/// The emulator of the replay: it does as the core's does where `Term` alone does
/// not, such as when a program leaves a full screen that the core did not know of.
/// Any such difference would pass for a loss.
///
/// Synchronized updates are not held back: a comparison wants every byte that
/// has arrived, and the core draws them at once too.
pub(crate) struct Screen {
    tap: Tap<Nothing>,
    /// Bytes not drawn yet. Drawing a kilobyte here and one there costs three
    /// times what drawing many at once does.
    waiting: Vec<u8>,
    /// What came around a change of size, until the screen is compared.
    order: Option<Box<Order>>,
}

const AT_ONCE: usize = 32 << 10;

impl Screen {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            // Rows that left the screen are recorded; the screen alone is
            // evidence enough.
            tap: Tap::new(cols, rows, 0, Nothing),
            waiting: Vec::new(),
            order: None,
        }
    }

    /// The screen that another one was when it gave this drawing of itself.
    pub fn drawn_from((cols, rows): (u16, u16), drawing: &[u8]) -> Self {
        let mut screen = Self::new(cols, rows);
        screen.tap.paint(PaintReason::Keyframe, drawing);
        screen
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        if self.order.as_mut().is_some_and(|order| !order.feed(bytes)) {
            self.order = None;
        }
        self.waiting.extend_from_slice(bytes);
        if self.waiting.len() >= AT_ONCE {
            self.drawn();
        }
    }

    /// The emulator, with everything drawn.
    fn drawn(&mut self) -> &Tap<Nothing> {
        self.tap.feed(&self.waiting);
        self.waiting.clear();
        // A large paint is not worth keeping the room for.
        self.waiting.shrink_to(2 * AT_ONCE);
        &self.tap
    }

    /// The core says that it has this size now. Nobody says since which byte.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if !self.order().change(cols, rows) {
            self.order = None;
        }
        self.set_size(cols, rows);
    }

    pub(super) fn set_size(&mut self, cols: u16, rows: u16) {
        self.drawn();
        self.tap.resize(cols, rows);
    }

    /// What comes now may belong behind the next change of size.
    pub fn doubt(&mut self) {
        self.order().doubt();
    }

    fn order(&mut self) -> &mut Order {
        let size = (small(self.tap.cols()), small(self.tap.rows()));
        // Only a new one needs the drawing.
        if self.order.is_none() {
            self.drawn();
        }
        let tap = &mut self.tap;
        self.order
            .get_or_insert_with(|| Box::new(Order::new(tap.keyframe(), size)))
    }

    /// It is the core's screen, so every change of size stands well enough.
    pub fn settle(&mut self) {
        self.order = None;
    }

    /// Whether all that these rows show was on this screen shortly before its size changed
    /// or has come since. False also when nobody can tell.
    pub fn has_shown(&mut self, rows: &[String]) -> bool {
        let ours = self.rows();
        let order = self.order.as_ref();
        order.is_some_and(|order| order.has(&ours, rows))
    }

    /// This screen as it is when the changes of size since it was compared last
    /// stand at other places in the output, if one of these `is_right`.
    pub fn in_other_order(&self, is_right: impl FnMut(&mut Self) -> bool) -> Option<Self> {
        self.order.as_ref()?.find(is_right)
    }

    /// Whether a full-screen program has the screen; it has no history.
    pub fn is_full_screen(&mut self) -> bool {
        self.drawn().alternate()
    }

    /// Whether the core may scroll the program to read its history: only one that
    /// has the whole screen and takes the wheel.
    pub fn is_scrollable(&mut self) -> bool {
        let tap = self.drawn();
        tap.alternate() && tap.term().mode().intersects(TermMode::MOUSE_MODE)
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

/// Whether two screens of a terminal that was resized differ only by how rows
/// were cut and by how many of the first ones went: emulators do not agree on
/// that. So little text that it agrees by accident excuses nothing.
pub(crate) fn is_reflowed(ours: &[impl AsRef<str>], theirs: &[impl AsRef<str>]) -> bool {
    fn joined(rows: &[impl AsRef<str>]) -> String {
        let rows = rows.iter().flat_map(|row| row.as_ref().chars());
        rows.filter_map(squeezed).collect()
    }
    let (ours, theirs) = (joined(ours), joined(theirs));
    let (long, short) = if ours.len() > theirs.len() {
        (&ours, &theirs)
    } else {
        (&theirs, &ours)
    };
    ours == theirs || (short.chars().count() >= EVIDENCE && long.ends_with(short.as_str()))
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
