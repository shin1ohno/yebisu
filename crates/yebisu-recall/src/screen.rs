//! What a person saw: the emulator fed with a recording, as cells to draw, as
//! text, and as a drawing ([`Screen::keyframe`]) from which another screen
//! continues exactly.

mod drawing;
mod keyframe;
mod patch;
mod timed;

pub use timed::{TimedScreen, UPDATE_MS};

use crate::{
    model::Event,
    tap::{Nothing, Tap, row_text},
};
use alacritty_terminal::{
    index::{Column, Line},
    term::{
        TermMode,
        cell::{Cell, Flags},
        color::Colors,
    },
    vte::ansi::{Color as PenColor, CursorShape as PenShape, NamedColor},
};
use std::fmt;

/// Rows kept above the screen: what comes back when it grows. A keyframe
/// carries them, so this is as small as a large window is tall.
pub const HISTORY: usize = 200;

/// A colour as the program chose it; the viewer's theme gives the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Color {
    /// The theme's text or background colour.
    #[default]
    Default,
    /// The 256-colour palette; 0 to 15 belong to the theme.
    Indexed(u8),
    Rgb([u8; 3]),
}

/// How a character is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Style(u16);

impl Style {
    pub const BOLD: Self = Self(1);
    pub const DIM: Self = Self(1 << 1);
    pub const ITALIC: Self = Self(1 << 2);
    /// Text and background change places.
    pub const INVERSE: Self = Self(1 << 3);
    /// The program asked not to show the text.
    pub const HIDDEN: Self = Self(1 << 4);
    pub const STRIKE: Self = Self(1 << 5);
    pub const UNDERLINE: Self = Self(1 << 6);
    pub const DOUBLE_UNDERLINE: Self = Self(1 << 7);
    pub const CURLY_UNDERLINE: Self = Self(1 << 8);
    pub const DOTTED_UNDERLINE: Self = Self(1 << 9);
    pub const DASHED_UNDERLINE: Self = Self(1 << 10);
    /// The line goes on in the next row; on a row's last cell only.
    pub const WRAPS: Self = Self(1 << 11);

    const TABLE: [(Flags, Self); 12] = [
        (Flags::BOLD, Self::BOLD),
        (Flags::DIM, Self::DIM),
        (Flags::ITALIC, Self::ITALIC),
        (Flags::INVERSE, Self::INVERSE),
        (Flags::HIDDEN, Self::HIDDEN),
        (Flags::STRIKEOUT, Self::STRIKE),
        (Flags::UNDERLINE, Self::UNDERLINE),
        (Flags::DOUBLE_UNDERLINE, Self::DOUBLE_UNDERLINE),
        (Flags::UNDERCURL, Self::CURLY_UNDERLINE),
        (Flags::DOTTED_UNDERLINE, Self::DOTTED_UNDERLINE),
        (Flags::DASHED_UNDERLINE, Self::DASHED_UNDERLINE),
        (Flags::WRAPLINE, Self::WRAPS),
    ];

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn is_plain(self) -> bool {
        self.0 == 0
    }

    /// The bits, for a caller that crosses a language boundary.
    pub fn bits(self) -> u16 {
        self.0
    }

    fn of(flags: Flags) -> Self {
        if flags.is_empty() {
            return Self(0);
        }
        Self(
            Self::TABLE
                .iter()
                .filter(|(flag, _)| flags.contains(*flag))
                .fold(0, |bits, (_, style)| bits | style.0),
        )
    }
}

impl fmt::Debug for Style {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "Style({:#x})", self.0)
    }
}

/// One character with the combining marks that belong to it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Glyph {
    first: char,
    marks: Option<Box<str>>,
}

impl Glyph {
    const BLANK: Self = Self {
        first: ' ',
        marks: None,
    };

    pub fn first(&self) -> char {
        self.first
    }

    /// What follows the first character; almost always nothing.
    pub fn marks(&self) -> &str {
        self.marks.as_deref().unwrap_or("")
    }

    pub fn is_blank(&self) -> bool {
        self.first == ' ' && self.marks.is_none()
    }

    pub fn push_to(&self, text: &mut String) {
        text.push(self.first);
        text.push_str(self.marks());
    }
}

impl fmt::Display for Glyph {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}{}", self.first, self.marks())
    }
}

impl fmt::Debug for Glyph {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:?}", self.to_string())
    }
}

/// One cell, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellView {
    pub text: Glyph,
    pub fg: Color,
    pub bg: Color,
    pub flags: Style,
    /// 2 for a wide character, 0 for the cell it covers, else 1.
    pub width: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CursorView {
    pub col: u16,
    pub row: u16,
    pub shape: CursorShape,
    pub blinking: bool,
    /// Programs hide the cursor while they draw, and some always do.
    pub visible: bool,
}

/// A whole screen at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    /// Row by row, `cols` each.
    pub cells: Vec<CellView>,
    pub cursor: CursorView,
}

impl Frame {
    /// The cells of one row; empty below the screen.
    pub fn row(&self, row: usize) -> &[CellView] {
        let cols = usize::from(self.cols);
        self.cells
            .get(row * cols..(row + 1) * cols)
            .unwrap_or_default()
    }
}

/// A terminal that a recording is played into, without a sense of time.
/// What a person saw also depends on that: see [`TimedScreen`].
pub struct Screen {
    tap: Tap<Nothing>,
}

impl Screen {
    /// A blank screen that keeps [`HISTORY`] rows above it.
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::with_history(cols, rows, HISTORY)
    }

    /// Two screens agree after they grow only if they keep the same history.
    pub fn with_history(cols: u16, rows: u16, lines: usize) -> Self {
        Self {
            tap: Tap::new(cols, rows, lines, Nothing).holding_updates(),
        }
    }

    /// Applies output, a paint or a size; every other event changes nothing.
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::Output(bytes) => self.tap.feed(bytes),
            Event::Paint { reason, bytes } => self.tap.paint(*reason, bytes),
            Event::Size { cols, rows } => self.tap.resize(*cols, *rows),
            _ => {}
        }
    }

    pub fn cols(&self) -> u16 {
        side(self.tap.cols())
    }

    pub fn rows(&self) -> u16 {
        side(self.tap.rows())
    }

    /// Whether the program is in the middle of a synchronized update, whose
    /// output does not show yet.
    pub fn sync_pending(&self) -> bool {
        self.tap.sync_pending()
    }

    /// Synchronized updates begun so far: a changed number is a new one.
    pub fn syncs(&self) -> u64 {
        self.tap.syncs()
    }

    /// Shows a pending update that the program has not ended. A terminal
    /// does so after 150 ms; a screen has no clock: see [`TimedScreen`].
    pub fn end_sync(&mut self) {
        self.tap.end_sync();
    }

    /// Whether a full-screen program is showing.
    pub fn alternate(&self) -> bool {
        self.tap.alternate()
    }

    /// The title the program's output set.
    pub fn title(&self) -> Option<&str> {
        self.tap.title()
    }

    /// The rows from top to bottom, without trailing blanks unless a row
    /// goes on in the next one.
    pub fn text(&self) -> Vec<String> {
        let grid = self.tap.grid();
        (0..self.tap.rows())
            .map(|line| {
                let mut text = String::new();
                row_text(&grid[Line(line as i32)][..], &mut text);
                text
            })
            .collect()
    }

    pub fn frame(&self) -> Frame {
        let term = self.tap.term();
        let (grid, colors, mode) = (term.grid(), term.colors(), term.mode());
        let (cols, rows) = (self.tap.cols(), self.tap.rows());
        let mut cells = Vec::with_capacity(cols * rows);
        for line in 0..rows {
            cells.extend(grid[Line(line as i32)][..].iter().map(|c| view(c, colors)));
            // Deleting characters can move the mark away from the edge, where
            // it means nothing.
            let start = cells.len() - cols;
            for cell in &mut cells[start..start + cols - 1] {
                cell.flags = cell.flags.without(Style::WRAPS);
            }
        }
        let point = grid.cursor.point;
        let style = term.cursor_style();
        Frame {
            cols: side(cols),
            rows: side(rows),
            cells,
            cursor: CursorView {
                col: side(point.column.0),
                row: side(usize::try_from(point.line.0).unwrap_or(0)),
                shape: match style.shape {
                    PenShape::Underline => CursorShape::Underline,
                    PenShape::Beam => CursorShape::Bar,
                    _ => CursorShape::Block,
                },
                blinking: style.blinking,
                visible: mode.contains(TermMode::SHOW_CURSOR) && style.shape != PenShape::Hidden,
            },
        }
    }

    /// The text around a place on the screen, for a quote: `cols` cells from
    /// `col` in `row`.
    pub fn text_at(&self, row: u16, col: u16, cols: u16) -> String {
        let mut text = String::new();
        if usize::from(row) < self.tap.rows() {
            let cells = &self.tap.grid()[Line(i32::from(row))];
            let end = (usize::from(col) + usize::from(cols)).min(self.tap.cols());
            let start = usize::from(col).min(end);
            row_text(&cells[Column(start)..Column(end)], &mut text);
        }
        text
    }

    /// The whole state as bytes: any terminal draws the same picture from
    /// them, and a [`Screen`] of the same size that applies them as
    /// `Paint { reason: Keyframe }` behaves the same from there on.
    pub fn keyframe(&mut self) -> Vec<u8> {
        keyframe::write(&mut self.tap)
    }
}

/// Sizes are at most 4096 (`tap::MAX_SIDE`).
fn side(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}

fn view(cell: &Cell, colors: &Colors) -> CellView {
    let width = if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
        0
    } else if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let text = if matches!(cell.c, '\t' | ' ') && cell.extra.is_none() {
        Glyph::BLANK
    } else {
        let marks = cell.zerowidth().filter(|marks| !marks.is_empty());
        Glyph {
            // A tab is stored where it started; it shows nothing.
            first: if cell.c == '\t' { ' ' } else { cell.c },
            marks: marks.map(|marks| marks.iter().collect::<String>().into_boxed_str()),
        }
    };
    CellView {
        text,
        fg: color(cell.fg, colors),
        bg: color(cell.bg, colors),
        flags: Style::of(cell.flags),
        width,
    }
}

/// A program can redefine any colour (OSC 4, 10, 11); then it shows as that.
fn color(color: PenColor, colors: &Colors) -> Color {
    let index = match color {
        PenColor::Spec(rgb) => return Color::Rgb([rgb.r, rgb.g, rgb.b]),
        PenColor::Indexed(index) => usize::from(index),
        PenColor::Named(name) => name as usize,
    };
    if let Some(rgb) = colors[index] {
        return Color::Rgb([rgb.r, rgb.g, rgb.b]);
    }
    match u8::try_from(index) {
        Ok(index) => Color::Indexed(index),
        Err(_) => Color::Default,
    }
}

const _: () = assert!(NamedColor::Foreground as usize == 256);

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
