//! A screen as the bytes that draw it: plain ANSI that any terminal reads.
//!
//! It draws what programs really leave behind. The rest, such as half of a
//! wide character, it only approximates; [`super::patch`] says what is left.

use crate::tap::{Observer, Tap, columns, is_blank};
use alacritty_terminal::{
    grid::{Cursor, Dimensions, Grid},
    index::Line,
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::{CharsetIndex, Color, CursorShape, NamedColor, StandardCharset},
};
use std::io::Write;

const FG: Color = Color::Named(NamedColor::Foreground);
const BG: Color = Color::Named(NamedColor::Background);

/// Each attribute and the SGR parameter that sets it.
const ATTRIBUTES: [(Flags, &str); 11] = [
    (Flags::BOLD, ";1"),
    (Flags::DIM, ";2"),
    (Flags::ITALIC, ";3"),
    (Flags::UNDERLINE, ";4"),
    (Flags::DOUBLE_UNDERLINE, ";4:2"),
    (Flags::UNDERCURL, ";4:3"),
    (Flags::DOTTED_UNDERLINE, ";4:4"),
    (Flags::DASHED_UNDERLINE, ";4:5"),
    (Flags::INVERSE, ";7"),
    (Flags::HIDDEN, ";8"),
    (Flags::STRIKEOUT, ";9"),
];
const PEN_FLAGS: Flags = Flags::INVERSE
    .union(Flags::BOLD)
    .union(Flags::ITALIC)
    .union(Flags::DIM)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT)
    .union(Flags::ALL_UNDERLINES);

/// Each mode that is not the default when the other string is needed.
const MODES: [(TermMode, &str, &str); 15] = [
    (TermMode::LINE_WRAP, "\x1b[?7h", "\x1b[?7l"),
    (TermMode::INSERT, "\x1b[4h", "\x1b[4l"),
    (TermMode::LINE_FEED_NEW_LINE, "\x1b[20h", "\x1b[20l"),
    (TermMode::SHOW_CURSOR, "\x1b[?25h", "\x1b[?25l"),
    (TermMode::APP_CURSOR, "\x1b[?1h", "\x1b[?1l"),
    (TermMode::APP_KEYPAD, "\x1b=", "\x1b>"),
    (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h", "\x1b[?1000l"),
    (TermMode::MOUSE_DRAG, "\x1b[?1002h", "\x1b[?1002l"),
    (TermMode::MOUSE_MOTION, "\x1b[?1003h", "\x1b[?1003l"),
    (TermMode::FOCUS_IN_OUT, "\x1b[?1004h", "\x1b[?1004l"),
    (TermMode::UTF8_MOUSE, "\x1b[?1005h", "\x1b[?1005l"),
    (TermMode::SGR_MOUSE, "\x1b[?1006h", "\x1b[?1006l"),
    (TermMode::ALTERNATE_SCROLL, "\x1b[?1007h", "\x1b[?1007l"),
    (TermMode::URGENCY_HINTS, "\x1b[?1042h", "\x1b[?1042l"),
    (TermMode::BRACKETED_PASTE, "\x1b[?2004h", "\x1b[?2004l"),
];
const CHARSETS: [(CharsetIndex, u8); 4] = [
    (CharsetIndex::G0, b'('),
    (CharsetIndex::G1, b')'),
    (CharsetIndex::G2, b'*'),
    (CharsetIndex::G3, b'+'),
];
/// Fewer blanks than this are cheaper to print than to jump over.
const JUMP: usize = 5;

/// What the terminal that reads the drawing would print with next.
#[derive(Clone, PartialEq)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline: Option<Color>,
}

impl Pen {
    const PLAIN: Self = Self {
        fg: FG,
        bg: BG,
        flags: Flags::empty(),
        underline: None,
    };

    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            bg: cell.bg,
            flags: cell.flags & PEN_FLAGS,
            underline: cell.underline_color(),
        }
    }
}

/// How much of a screen to draw.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Everything,
    Text,
}

/// Draws `tap` from nothing, or gives up after about `limit` bytes.
pub(super) fn everything<O: Observer>(tap: &mut Tap<O>, limit: usize) -> Option<Vec<u8>> {
    let bytes = draw(tap, Detail::Everything, limit);
    (bytes.len() <= limit).then_some(bytes)
}

/// The same without history, colours and combining marks. A screen of a size
/// that no window has can be larger than one entry of a recording may be.
pub(super) fn text<O: Observer>(tap: &mut Tap<O>) -> Vec<u8> {
    draw(tap, Detail::Text, usize::MAX)
}

fn draw<O: Observer>(tap: &mut Tap<O>, detail: Detail, limit: usize) -> Vec<u8> {
    let mut out = Drawing {
        bytes: Vec::new(),
        pen: Pen::PLAIN,
        charsets: [StandardCharset::Ascii; 4],
        detail,
        limit,
    };
    out.palette(tap);
    if let Some(title) = tap.title() {
        out.put(format_args!("\x1b]2;{title}\x1b\\"));
    }
    let alternate = tap.alternate();
    tap.with_primary(|grid| {
        let history = match detail {
            Detail::Everything => grid.history_size(),
            Detail::Text => 0,
        };
        out.grid(grid, history);
        if alternate {
            out.cursor(&grid.cursor, grid, 0);
        }
    });
    let grid = tap.grid();
    if alternate {
        // The alternate screen starts with the primary one's cursor.
        out.text("\x1b[?1049h");
        out.plain();
        out.text("\x1b[H");
        out.grid(grid, 0);
    }
    out.settings(tap);
    out.modes(*tap.term().mode());
    out.bytes
}

struct Drawing {
    bytes: Vec<u8>,
    pen: Pen,
    charsets: [StandardCharset; 4],
    detail: Detail,
    /// Above this the drawing is of no use: no more rows are added.
    limit: usize,
}

impl Drawing {
    fn text(&mut self, text: &str) {
        self.bytes.extend_from_slice(text.as_bytes());
    }

    fn put(&mut self, text: std::fmt::Arguments<'_>) {
        // Writing to a vector cannot fail.
        let _ = self.bytes.write_fmt(text);
    }

    fn character(&mut self, character: char) {
        let mut utf8 = [0; 4];
        self.text(character.encode_utf8(&mut utf8));
    }

    fn palette<O: Observer>(&mut self, tap: &Tap<O>) {
        for index in 0..=258 {
            let Some(rgb) = tap.term().colors()[index] else {
                continue;
            };
            match index {
                0..=255 => self.put(format_args!("\x1b]4;{index};")),
                // 256, 257 and 258: the text, the background, the cursor.
                _ => self.put(format_args!("\x1b]{};", index - 246)),
            }
            self.put(format_args!(
                "#{:02x}{:02x}{:02x}\x1b\\",
                rgb.r, rgb.g, rgb.b
            ));
        }
    }

    fn plain(&mut self) {
        self.set_pen(Pen::PLAIN);
    }

    fn set_pen(&mut self, mut pen: Pen) {
        if self.detail == Detail::Text {
            pen = Pen::PLAIN;
        }
        if pen == self.pen {
            return;
        }
        // From nothing every time: shorter forms save little once compressed.
        self.text("\x1b[");
        for (flag, parameter) in ATTRIBUTES {
            if pen.flags.contains(flag) {
                self.text(parameter);
            }
        }
        self.color(pen.fg, 30);
        self.color(pen.bg, 40);
        match pen.underline {
            Some(Color::Indexed(index)) => self.put(format_args!(";58:5:{index}")),
            Some(Color::Spec(rgb)) => {
                self.put(format_args!(";58:2:{}:{}:{}", rgb.r, rgb.g, rgb.b));
            }
            _ => {}
        }
        self.text("m");
        self.pen = pen;
    }

    /// `base` is 30 for text, 40 for the background.
    fn color(&mut self, color: Color, base: u16) {
        match color {
            Color::Named(name) => match name as u16 {
                dark @ 0..8 => self.put(format_args!(";{}", base + dark)),
                bright @ 8..16 => self.put(format_args!(";{}", base + 52 + bright)),
                _ => {}
            },
            Color::Indexed(index) => self.put(format_args!(";{};5;{index}", base + 8)),
            Color::Spec(rgb) => {
                self.put(format_args!(
                    ";{};2;{};{};{}",
                    base + 8,
                    rgb.r,
                    rgb.g,
                    rgb.b
                ));
            }
        }
    }

    /// The rows, from a blank screen with the cursor at its top left.
    fn grid(&mut self, grid: &Grid<Cell>, history: usize) {
        self.charsets(&[StandardCharset::Ascii; 4]);
        self.plain();
        let mut last = grid.screen_lines() as i32 - 1;
        if history == 0 {
            // Rows that scroll out need every row below them; these do not.
            while last > 0 && grid[Line(last)][..].iter().all(is_empty) {
                last -= 1;
            }
        }
        for line in -(history as i32)..=last {
            if self.bytes.len() > self.limit {
                return;
            }
            self.row(&grid[Line(line)][..], line == last);
        }
    }

    /// One row, from its first column; ends at the first column of the next.
    fn row(&mut self, cells: &[Cell], last: bool) {
        let cols = cells.len();
        let end = &cells[cols - 1];
        // The end of a wrapped row must be printed for the next character to
        // wrap; on the last row that would scroll.
        let wraps = !last && end.flags.contains(Flags::WRAPLINE) && end.c != '\t';
        let gap = wraps && end.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER);
        let drawn = match (wraps, gap) {
            (true, true) => cols - 1,
            (true, false) => cols,
            _ => cells
                .iter()
                .rposition(|c| !is_empty(c))
                .map_or(0, |i| i + 1),
        };
        self.cells(cells, drawn);
        if gap {
            // A wide character that does not fit leaves a gap in its own
            // colours, and the next row in them too if it scrolls into view.
            self.set_pen(Pen::of(end));
            self.text("\u{3000}\r");
            self.plain();
            self.text("\x1b[K");
        } else if wraps {
            self.plain();
            self.text(" \r");
        } else if !last {
            self.plain();
            self.text("\r\n");
        }
    }

    fn cells(&mut self, cells: &[Cell], end: usize) {
        let mut at = 0;
        while at < end {
            let cell = &cells[at];
            let empty = cells[at..end].iter().take_while(|c| is_empty(c)).count();
            if empty > 0 {
                // Jumping to the end would not leave a wrap pending.
                if empty >= JUMP && at + empty < cells.len() {
                    self.put(format_args!("\x1b[{empty}C"));
                } else {
                    self.plain();
                    (0..empty).for_each(|_| self.text(" "));
                }
                at += empty;
            } else if cell.c == '\t' && Pen::of(cell) == Pen::PLAIN {
                self.text("\t");
                let stop = ((at / 8 + 1) * 8).min(cells.len() - 1);
                if at + 1 < stop {
                    self.put(format_args!("\x1b[{}D", stop - at - 1));
                }
                // A tab at the right edge does not move; print over nothing.
                at += 1;
            } else {
                at += self.glyph(cells, at);
            }
        }
    }

    /// Prints the cell at `at` and returns the columns it took.
    fn glyph(&mut self, cells: &[Cell], at: usize) -> usize {
        let cell = &cells[at];
        self.set_pen(Pen::of(cell));
        let half = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let whole = wide && {
            let next = cells.get(at + 1);
            next.is_some_and(|next| next.flags.contains(Flags::WIDE_CHAR_SPACER))
        };
        let width = if whole { 2 } else { 1 };
        // Anything else would move the rest of the row.
        if cell.flags.intersects(half) || (wide && !whole) || columns(cell.c) != width {
            self.text(" ");
            return 1;
        }
        self.character(cell.c);
        if self.detail == Detail::Everything {
            for mark in cell.zerowidth().unwrap_or(&[]) {
                self.character(*mark);
            }
        }
        width
    }

    fn charsets(&mut self, wanted: &[StandardCharset; 4]) {
        for (at, (_, designator)) in CHARSETS.iter().enumerate() {
            if self.charsets[at] != wanted[at] {
                let set = match wanted[at] {
                    StandardCharset::Ascii => b'B',
                    StandardCharset::SpecialCharacterAndLineDrawing => b'0',
                };
                self.bytes.extend_from_slice(&[0x1b, *designator, set]);
                self.charsets[at] = wanted[at];
            }
        }
    }

    /// Puts the cursor there with its pen, and with its wrap pending.
    fn cursor(&mut self, cursor: &Cursor<Cell>, grid: &Grid<Cell>, origin: i32) {
        let point = cursor.point;
        let row = (point.line.0 - origin).max(0) + 1;
        let cells = &grid[point.line][..];
        let mut at = point.column.0;
        let pending = cursor.input_needs_wrap && at + 1 == cells.len();
        if pending && at > 0 && cells[at].flags.contains(Flags::WIDE_CHAR_SPACER) {
            at -= 1;
        }
        self.put(format_args!("\x1b[{row};{}H", at + 1));
        if pending {
            self.charsets(&[StandardCharset::Ascii; 4]);
            self.glyph(cells, at);
        }
        self.set_pen(Pen::of(&cursor.template));
        self.charsets(&CHARSETS.map(|(index, _)| cursor.charsets[index]));
    }

    fn settings<O: Observer>(&mut self, tap: &Tap<O>) {
        let shadow = tap.shadow();
        let grid = tap.grid();
        if (shadow.tabs.iter().enumerate()).any(|(at, tab)| *tab != at.is_multiple_of(8)) {
            self.text("\x1b[3g");
            for (at, _) in shadow.tabs.iter().enumerate().filter(|(_, tab)| **tab) {
                self.put(format_args!("\x1b[{}G\x1bH", at + 1));
            }
        }
        let rows = tap.rows() as i32;
        if shadow.region != (0..rows) {
            let region = &shadow.region;
            self.put(format_args!("\x1b[{};{}r", region.start + 1, region.end));
        }
        if grid.saved_cursor != Cursor::default() {
            self.cursor(&grid.saved_cursor, grid, 0);
            self.text("\x1b7");
        }
        let mode = tap.term().mode();
        if mode.contains(TermMode::ORIGIN) {
            self.text("\x1b[?6h");
            self.cursor(&grid.cursor, grid, shadow.region.start);
        } else {
            self.cursor(&grid.cursor, grid, 0);
        }
        if shadow.charset == CharsetIndex::G1 {
            self.text("\x0e");
        }
        let style = tap.term().cursor_style();
        let shape = match style.shape {
            CursorShape::Underline => 3,
            CursorShape::Beam => 5,
            _ => 1,
        };
        if shape != 1 || style.blinking {
            self.put(format_args!("\x1b[{} q", shape + u8::from(!style.blinking)));
        }
    }

    fn modes(&mut self, mode: TermMode) {
        let usual = TermMode::default();
        for (flag, on, off) in MODES {
            if mode.contains(flag) != usual.contains(flag) {
                self.text(if mode.contains(flag) { on } else { off });
            }
        }
    }
}

/// A cell that a cleared screen has too.
fn is_empty(cell: &Cell) -> bool {
    cell.bg == BG && is_blank(cell)
}
