//! A pane's terminal on the host's side: the program's bytes run through
//! `alacritty_terminal`. Herdr 1 sends its cells; Herdr 2 paints it for a
//! viewer that attaches. The cells follow the model of `sheprd-terminal`, the
//! app's own emulator, and the tests compare the two.
use alacritty_terminal::{
    Term,
    event::VoidListener,
    grid::{Dimensions, GridCell, Scroll},
    index::{Column, Line},
    term::{
        Config, TermMode,
        cell::{Cell, Flags},
        point_to_viewport,
    },
    vte::ansi::{Color, CursorShape, CursorStyle, NamedColor, Processor, StdSyncHandler},
};
use sheprd_client::protocol::{CellData, CursorState};
use std::time::{Duration, Instant};

mod text;

/// Lines above the screen that a pane keeps: more than the 10,000 that the app
/// asks for when it attaches.
pub(super) const HISTORY: usize = 12_000;
/// How long the app may go on sending key reports after the program ended
/// them: it reads the end later than the host sent it.
const LATE_REPORTS: Duration = Duration::from_secs(1);

// `CellData::modifier` bits (crate::terminal).
const STYLES: [(Flags, u16); 7] = [
    (Flags::BOLD, crate::terminal::BOLD),
    (Flags::DIM, crate::terminal::DIM),
    (Flags::ITALIC, crate::terminal::ITALIC),
    (Flags::ALL_UNDERLINES, crate::terminal::UNDERLINE),
    (Flags::INVERSE, crate::terminal::REVERSED),
    (Flags::HIDDEN, crate::terminal::HIDDEN),
    (Flags::STRIKEOUT, crate::terminal::STRIKETHROUGH),
];

/// The kitty keyboard flags, lowest bit first.
const KITTY: [TermMode; 5] = [
    TermMode::DISAMBIGUATE_ESC_CODES,
    TermMode::REPORT_EVENT_TYPES,
    TermMode::REPORT_ALTERNATE_KEYS,
    TermMode::REPORT_ALL_KEYS_AS_ESC,
    TermMode::REPORT_ASSOCIATED_TEXT,
];

struct Size {
    cols: usize,
    rows: usize,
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

pub(super) struct Screen {
    term: Term<VoidListener>,
    parser: Processor<StdSyncHandler>,
    /// Grows by two with every change: Herdr 1's odd revisions are half-done
    /// content, which nothing may search.
    content: u64,
    /// The program has key reports on, and when it last turned them off.
    reporting: bool,
    reported: Option<Instant>,
}

impl Screen {
    pub(super) fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: HISTORY,
            kitty_keyboard: true,
            // Stands for "no program chose a shape", which DECSCUSR cannot ask.
            default_cursor_style: CursorStyle {
                shape: CursorShape::HollowBlock,
                blinking: false,
            },
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size(cols, rows), VoidListener),
            parser: Processor::new(),
            content: 2,
            reporting: false,
            reported: None,
        }
    }

    pub(super) fn feed(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.parser.advance(&mut self.term, bytes);
            self.content += 2;
            let modes = self.term.mode();
            let on = modes.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL);
            if std::mem::replace(&mut self.reporting, on) && !on {
                self.reported = Some(Instant::now());
            }
        }
    }

    pub(super) fn resize(&mut self, cols: u16, rows: u16) {
        if (cols, rows) != (self.cols(), self.rows()) {
            self.term.resize(size(cols, rows));
            self.content += 2;
        }
    }

    pub(super) fn cols(&self) -> u16 {
        side(self.term.columns())
    }
    pub(super) fn rows(&self) -> u16 {
        side(self.term.screen_lines())
    }
    pub(super) fn content(&self) -> u64 {
        self.content
    }
    /// Lines above the screen, and how many of them the view is scrolled up.
    pub(super) fn history(&self) -> usize {
        self.term.history_size()
    }
    pub(super) fn offset(&self) -> usize {
        self.term.grid().display_offset()
    }
    /// The program draws on the alternate screen.
    pub(super) fn alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
    /// The program reads the mouse.
    pub(super) fn mouse(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }
    /// The program asked for every key as a key, releases too.
    pub(super) fn reports_keys(&self) -> bool {
        self.term
            .mode()
            .contains(TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::REPORT_EVENT_TYPES)
    }

    /// Whether a key report means a key here: the program asked for reports,
    /// or did a moment ago.
    pub(super) fn reads_reports(&self, now: Instant) -> bool {
        let late = |at: Instant| now.saturating_duration_since(at) < LATE_REPORTS;
        self.reporting || self.reported.is_some_and(late)
    }

    /// Moves the view `lines` up into the history; negative moves back down.
    pub(super) fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }
    pub(super) fn scroll_to(&mut self, offset: usize) {
        let now = i32::try_from(self.offset()).unwrap_or(i32::MAX);
        let to = i32::try_from(offset.min(self.history())).unwrap_or(i32::MAX);
        self.scroll(to.saturating_sub(now));
    }

    /// The view's cells, row by row. The second cell of a wide character is
    /// empty with `skip` set. `links` is the table hyperlinks index into.
    pub(super) fn cells(&self, links: &mut Vec<String>) -> Vec<CellData> {
        let grid = self.term.grid();
        let top = -i32::try_from(self.offset()).unwrap_or(0);
        (0..grid.screen_lines())
            .flat_map(|row| {
                let row = &grid[Line(top + i32::try_from(row).unwrap_or(0))];
                (0..grid.columns()).map(move |column| &row[Column(column)])
            })
            .map(|cell| data(cell, links))
            .collect()
    }

    /// The cursor in the view, or `None` while it is scrolled out of it.
    pub(super) fn cursor(&self) -> Option<CursorState> {
        let content = self.term.renderable_content();
        let point = point_to_viewport(content.display_offset, content.cursor.point)
            .filter(|point| point.line < self.term.screen_lines())?;
        let visible = content.cursor.shape != CursorShape::Hidden;
        Some(CursorState {
            x: side(point.column.0),
            y: side(point.line),
            visible,
            shape: if visible { self.cursor_shape() } else { 0 },
        })
    }

    /// The program's cursor as a DECSCUSR parameter; 0 is the user's own.
    fn cursor_shape(&self) -> u8 {
        let style = self.term.cursor_style();
        let steady = u8::from(!style.blinking);
        match style.shape {
            CursorShape::Block => 1 + steady,
            CursorShape::Underline => 3 + steady,
            CursorShape::Beam => 5 + steady,
            CursorShape::HollowBlock | CursorShape::Hidden => 0,
        }
    }

    /// What a viewer that attaches reads first: `history` lines, the screen,
    /// the cursor and the modes. A program on the alternate screen shows only
    /// that one; the shell's lines come back when it prints again.
    pub(super) fn paint(&self, history: usize) -> Vec<u8> {
        let grid = self.term.grid();
        let mode = *self.term.mode();
        let mut out = String::from("\x1b[0m");
        let mut first = -i32::try_from(history.min(self.history())).unwrap_or(0);
        if self.alternate() {
            out.push_str("\x1b[?1049h\x1b[H");
            first = 0;
        }
        let last = i32::try_from(grid.screen_lines()).unwrap_or(1) - 1;
        let mut style = String::new();
        for line in first..=last {
            let row = &grid[Line(line)];
            // Colored blanks at the end count, plain ones do not.
            let used = (0..grid.columns()).rposition(|column| !row[Column(column)].is_empty());
            for column in 0..used.map_or(0, |last| last + 1) {
                let cell = &row[Column(column)];
                if !cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    let next = sgr(cell);
                    if next != style {
                        out.push_str(&next);
                        style = next;
                    }
                    push(&mut out, cell);
                }
            }
            // A row the terminal wrapped goes on in the next one by itself.
            let wrapped = row[Column(grid.columns() - 1)]
                .flags
                .contains(Flags::WRAPLINE);
            if line < last && !wrapped {
                out.push_str("\x1b[0m\x1b]8;;\x1b\\\r\n");
                style.clear();
            }
        }
        let cursor = grid.cursor.point;
        out.push_str(&format!(
            "\x1b[0m\x1b]8;;\x1b\\\x1b[{};{}H",
            cursor.line.0 + 1,
            cursor.column.0 + 1
        ));
        if grid.cursor.input_needs_wrap {
            // The next character wraps: print the last one again, so the
            // viewer's cursor waits behind it too.
            let mut column = cursor.column;
            if grid[cursor.line][column]
                .flags
                .contains(Flags::WIDE_CHAR_SPACER)
            {
                column -= 1;
                out.push('\u{8}');
            }
            let cell = &grid[cursor.line][column];
            out.push_str(&sgr(cell));
            push(&mut out, cell);
            out.push_str("\x1b[0m\x1b]8;;\x1b\\");
        }
        for (flag, set) in [
            (TermMode::APP_CURSOR, "\x1b[?1h"),
            (TermMode::BRACKETED_PASTE, "\x1b[?2004h"),
            (TermMode::MOUSE_REPORT_CLICK, "\x1b[?1000h"),
            (TermMode::MOUSE_DRAG, "\x1b[?1002h"),
            (TermMode::MOUSE_MOTION, "\x1b[?1003h"),
            (TermMode::SGR_MOUSE, "\x1b[?1006h"),
        ] {
            if mode.contains(flag) {
                out.push_str(set);
            }
        }
        if !mode.contains(TermMode::SHOW_CURSOR) {
            out.push_str("\x1b[?25l");
        }
        let keys = (KITTY.iter().enumerate())
            .filter(|(_, flag)| mode.contains(**flag))
            .fold(0, |bits, (bit, _)| bits | 1 << bit);
        if keys != 0 {
            out.push_str(&format!("\x1b[>{keys}u"));
        }
        let shape = self.cursor_shape();
        if shape != 0 {
            out.push_str(&format!("\x1b[{shape} q"));
        }
        out.into_bytes()
    }
}

fn size(cols: u16, rows: u16) -> Size {
    // alacritty needs two columns for a wide character.
    Size {
        cols: usize::from(cols).max(2),
        rows: usize::from(rows).max(1),
    }
}

fn side(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn push(out: &mut String, cell: &Cell) {
    out.push(if cell.c == '\t' { ' ' } else { cell.c });
    out.extend(cell.zerowidth().into_iter().flatten());
}

fn data(cell: &Cell, links: &mut Vec<String>) -> CellData {
    let skip = cell.flags.contains(Flags::WIDE_CHAR_SPACER);
    let mut symbol = String::new();
    if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
        symbol.push(' ');
    } else if !skip {
        push(&mut symbol, cell);
    }
    let hyperlink = cell.hyperlink().and_then(|link| {
        let index = links.iter().position(|known| known == link.uri());
        let index = index.unwrap_or_else(|| {
            links.push(link.uri().to_owned());
            links.len() - 1
        });
        u32::try_from(index).ok()
    });
    CellData {
        symbol,
        fg: color(cell.fg),
        bg: color(cell.bg),
        modifier: STYLES
            .iter()
            .filter(|(flag, _)| cell.flags.intersects(*flag))
            .fold(0, |bits, (_, bit)| bits | bit),
        skip,
        hyperlink,
    }
}

/// `CellData`'s colors: named 1 to 16, indexed 0x010000XX, RGB 0x02RRGGBB, and
/// 0 for the theme's own.
fn color(color: Color) -> u32 {
    match color {
        Color::Spec(rgb) => {
            0x0200_0000 | u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b)
        }
        Color::Indexed(index) => 0x0100_0000 | u32::from(index),
        Color::Named(name) => palette(name).map_or(0, |index| index + 1),
    }
}

/// The palette entry of a named color; `None` for the defaults.
fn palette(name: NamedColor) -> Option<u32> {
    let index = name as u32;
    (index < 16).then_some(index)
}

/// The sequences that make a cell's look, from a reset on.
fn sgr(cell: &Cell) -> String {
    let mut codes = String::from("\x1b[0");
    for (flag, code) in [
        (Flags::BOLD, ";1"),
        (Flags::DIM, ";2"),
        (Flags::ITALIC, ";3"),
        (Flags::ALL_UNDERLINES, ";4"),
        (Flags::INVERSE, ";7"),
        (Flags::HIDDEN, ";8"),
        (Flags::STRIKEOUT, ";9"),
    ] {
        if cell.flags.intersects(flag) {
            codes.push_str(code);
        }
    }
    for (color, base) in [(cell.fg, 30), (cell.bg, 40)] {
        match color {
            Color::Spec(rgb) => {
                codes.push_str(&format!(";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b));
            }
            Color::Indexed(index) => codes.push_str(&format!(";{};5;{index}", base + 8)),
            Color::Named(name) => {
                if let Some(index) = palette(name) {
                    // The bright eight have codes of their own, 60 higher.
                    let bright = if index < 8 { 0 } else { 60 - 8 };
                    codes.push_str(&format!(";{}", base + bright + index));
                }
            }
        }
    }
    let link = cell.hyperlink();
    let uri = link.as_ref().map_or("", |link| link.uri());
    format!("{codes}m\x1b]8;;{uri}\x1b\\")
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
