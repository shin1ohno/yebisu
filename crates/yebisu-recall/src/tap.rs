//! The emulator behind every part of a recording, seen from outside: [`Tap`]
//! forwards what a program wrote to `alacritty_terminal`'s `Term` and tells an
//! [`Observer`] about every row *before* it loses its content.
//!
//! `Term` alone cannot do this. It drops rows silently, and it keeps some of
//! its state private; `Tap` mirrors that state, so a screen can be written
//! down and drawn again ([`crate::screen`]).
//!
//! Where the two differ it behaves like herdr-core's own emulator
//! (ghostty-vt) and not like `Term`: the core answers a program that asks
//! where its cursor is, and the recorder compares its screen with the core's.
//! Real programs look the same in both; half-erased Japanese does not.
//!
//! Its input is hostile: any bytes, in any pieces, at any size. What a piece
//! boundary cuts apart is put together again, so the same bytes give the same
//! state however they arrive. Memory is bounded by the size of the screen: 24
//! bytes for a cell, and up to 250 if a program gives it 30 combining marks.
//! No byte costs more than writing every cell about once, which is what the
//! core does as well.

mod handler;
mod marks;
#[cfg(test)]
pub(crate) mod noise;
mod plain;
mod repeat;
mod rest;
#[cfg(test)]
pub(crate) mod state;
mod stream;

pub(crate) use handler::{columns, is_blank};
pub use marks::{Mark, Marks};
pub use rest::Resting;
pub(crate) use stream::END_UPDATE;

use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::{Cursor, Dimensions, Grid, GridCell},
    index::{Column, Line},
    term::{
        Config, Osc52, TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::{CharsetIndex, Color, CursorShape, CursorStyle, Handler, NamedColor, Rgb},
};
use std::ops::Range;
use stream::Stream;

/// The widest and tallest screen; a larger size is cut to it.
pub const MAX_SIDE: usize = 4096;
/// The most cells of one screen, 24 bytes each, and of its history.
pub const MAX_CELLS: usize = 1 << 20;
/// `Term` cannot place a wide character on a single column.
const MIN_COLS: usize = 2;
/// Combining marks kept on one cell: the limit of Unicode's stream-safe text.
const MAX_MARKS: usize = 30;
/// Bytes of a window title; the rest is cut.
const MAX_TITLE: usize = 4096;
/// Titles a program can save (XTWINOPS 22); the oldest goes first.
const MAX_TITLES: usize = 32;

/// Why rows are about to lose their content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Op {
    /// Top rows leave the primary screen into its history.
    Scrollback,
    /// Rows leave a scroll region or the alternate screen, and are gone.
    ScrollLost,
    InsertLines,
    DeleteLines,
    ClearAll,
    ClearBelow,
    ClearAbove,
    /// The history is erased; `rows` are negative.
    ClearSaved,
    ClearLine,
    EraseChars,
    DeleteChars,
    /// Characters are pushed out at the right edge.
    InsertBlank,
    /// The primary screen is hidden by the alternate one. Its rows are kept,
    /// but nothing reports them again until the program comes back to them.
    AltEnter,
    AltLeave,
    /// The terminal is reset, or a recording draws it anew.
    Reset,
    Decaln,
    Resize,
    /// A printed character is about to replace another one. Reported once for
    /// a row until the cursor jumps: the row is still whole at that moment.
    Overwrite,
}

/// Is told what is about to disappear.
pub trait Observer {
    /// Whether [`Op::Overwrite`] is wanted; it costs time per character.
    const OVERWRITE: bool = false;
    /// Whether to keep [`Marks`] for it.
    const MARKS: bool = false;

    /// `rows` are rows of `grid`, which still holds the old content. The
    /// cursor is where the program left it. Not every reported row changes:
    /// an erase of three cells reports their whole row.
    fn before(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>);

    /// The same, with the marks of all rows as they are now.
    fn before_marked(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>, _: &Marks) {
        self.before(op, rows, grid);
    }
}

/// Observes nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Nothing;

impl Observer for Nothing {
    fn before(&mut self, _: Op, _: Range<i32>, _: &Grid<Cell>) {}
}

/// Replies are dropped: a recording answers nobody.
#[derive(Debug, Clone, Copy, Default)]
pub struct Quiet;

impl EventListener for Quiet {
    fn send_event(&self, _: Event) {}
}

#[derive(Clone, Copy)]
struct Dims {
    cols: usize,
    rows: usize,
}

impl Dims {
    /// The nearest size that `Term` survives and memory allows.
    fn new(cols: u16, rows: u16) -> Self {
        let cols = usize::from(cols).clamp(MIN_COLS, MAX_SIDE);
        let rows = usize::from(rows).clamp(1, MAX_SIDE.min(MAX_CELLS / cols));
        Self { cols, rows }
    }
}

/// The size a screen gets that is asked to have this one.
pub(crate) fn fitting_size(cols: u16, rows: u16) -> (u16, u16) {
    let dims = Dims::new(cols, rows);
    // Sides are at most `MAX_SIDE`.
    (dims.cols as u16, dims.rows as u16)
}

impl Dimensions for Dims {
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

/// The state that `Term` keeps to itself, mirrored.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shadow {
    /// The scroll region: `0..rows` unless a program set one, never empty.
    pub region: Range<i32>,
    pub tabs: Vec<bool>,
    pub charset: CharsetIndex,
    pub title: Option<String>,
    pub titles: Vec<Option<String>>,
    /// The last printed character that is not a mark: `CSI b` repeats it.
    pub preceding: Option<char>,
    /// The alternate screen's saved cursor while the primary one shows.
    pub alt_saved: Cursor<Cell>,
    /// The primary screen's saved cursor while the alternate one shows, when
    /// it is not the cursor itself (which is all that `Term` can put back).
    pub primary_saved: Option<Cursor<Cell>>,
    /// The alternate screen was entered by mode 47 or 1047, which do not save
    /// the cursor.
    pub shares_cursor: bool,
}

fn default_tab(column: usize) -> bool {
    column.is_multiple_of(8)
}

impl Shadow {
    fn new(dims: Dims) -> Self {
        Self {
            region: 0..dims.rows as i32,
            tabs: (0..dims.cols).map(default_tab).collect(),
            charset: CharsetIndex::G0,
            title: None,
            titles: Vec::new(),
            preceding: None,
            alt_saved: Cursor::default(),
            primary_saved: None,
            shares_cursor: false,
        }
    }
}

/// Which character drew which cell; see [`Tap::with_origins`].
#[derive(Default)]
struct Origins {
    /// Bytes applied; a character begins there while it is being printed.
    applied: u64,
    /// Where the character began that `CSI b` would repeat.
    preceding: u64,
}

const PLAIN_FG: Color = Color::Named(NamedColor::Foreground);
const PLAIN_BG: Color = Color::Named(NamedColor::Background);

/// Where the character that drew `cell` began, in bytes since the [`Tap`]
/// started. `None` for a cell that nothing was printed on since it was last
/// erased. Only a tap made with [`Tap::with_origins`] can be asked: in any
/// other, a colour of the program would be read as an offset.
#[inline]
pub fn origin(cell: &Cell) -> Option<u64> {
    let (Color::Spec(high), Color::Spec(low)) = (cell.fg, cell.bg) else {
        return None;
    };
    Some(offset_and_pen(high, low).0)
}

/// Which colours of its own the pen had, for what depends on that: `Term`
/// wraps a coloured blank to the next row and drops a plain one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pen {
    fg: bool,
    bg: bool,
}

impl Pen {
    /// The top two of the 48 bits of an origin.
    const FG: u64 = 1 << 47;
    const BG: u64 = 1 << 46;

    fn of(fg: Color, bg: Color) -> Self {
        Self {
            fg: fg != PLAIN_FG,
            bg: bg != PLAIN_BG,
        }
    }

    /// The pen that drew a cell which has an origin.
    fn in_mark(cell: &Cell) -> Self {
        match (cell.fg, cell.bg) {
            (Color::Spec(high), Color::Spec(low)) => offset_and_pen(high, low).1,
            (fg, bg) => Self::of(fg, bg),
        }
    }

    /// A background for a cell without an origin. Which colour it was is not
    /// kept, and nobody asks a tap with origins for it.
    fn background(self) -> Color {
        if self.bg { Color::Indexed(0) } else { PLAIN_BG }
    }
}

#[inline]
fn offset_and_pen(high: Rgb, low: Rgb) -> (u64, Pen) {
    let [a, b, c, d, e, f] = [high.r, high.g, high.b, low.r, low.g, low.b];
    let bits = u64::from_be_bytes([0, 0, a, b, c, d, e, f]);
    let pen = Pen {
        fg: bits & Pen::FG != 0,
        bg: bits & Pen::BG != 0,
    };
    (bits & (Pen::BG - 1), pen)
}

/// The two colours that hold an offset: 46 bits, 70 terabytes of output.
fn marks(offset: u64, pen: Pen) -> (Color, Color) {
    let flag = |set: bool, bit: u64| if set { bit } else { 0 };
    let bits = offset & (Pen::BG - 1) | flag(pen.fg, Pen::FG) | flag(pen.bg, Pen::BG);
    let [_, _, a, b, c, d, e, f] = bits.to_be_bytes();
    (
        Color::Spec(Rgb { r: a, g: b, b: c }),
        Color::Spec(Rgb { r: d, g: e, b: f }),
    )
}

/// An emulator that reports what it is about to forget.
///
/// Give it bytes with [`feed`](Self::feed). It is also a `vte` handler, for a
/// caller with its own parser; such a caller loses origins, held updates and
/// the promise that piece boundaries do not matter.
pub struct Tap<O: Observer> {
    term: Term<Quiet>,
    observer: O,
    shadow: Shadow,
    marks: Marks,
    history: usize,
    /// The rows that `Term` allocated in advance were given back.
    trimmed: bool,
    origins: Option<Origins>,
    /// See [`Tap::keeping_letters`].
    keeps_letters: bool,
    /// The parser is inside a sequence, not in text.
    in_sequence: bool,
    /// Absent only while it is running.
    stream: Option<Box<Stream>>,
    /// Grows whenever the cursor moves other than by printing.
    jumps: u64,
    /// Row and `jumps` of the last [`Op::Overwrite`].
    reported: (i32, u64),
    /// Characters and blocks of rows printed: what a few bytes can cost.
    #[cfg(test)]
    printed: usize,
}

impl<O: Observer> Tap<O> {
    /// A blank screen. `history` is the number of rows kept above it. A tap
    /// that needs none should say 0: `Term` allocates 1000 rows as soon as the
    /// first one scrolls away, and they can go only once `history` is full.
    pub fn new(cols: u16, rows: u16, history: usize, observer: O) -> Self {
        let dims = Dims::new(cols, rows);
        let history = history.min(MAX_CELLS / dims.cols);
        let mut marks = Marks::default();
        if O::MARKS {
            marks.renew(dims.rows);
            marks.erase(0..dims.rows as i32, 0);
        }
        Self {
            term: Self::blank(dims, history),
            observer,
            shadow: Shadow::new(dims),
            marks,
            history,
            trimmed: false,
            origins: None,
            keeps_letters: false,
            in_sequence: false,
            stream: Some(Box::default()),
            jumps: 1,
            reported: (0, 0),
            #[cfg(test)]
            printed: 0,
        }
    }

    fn blank(dims: Dims, history: usize) -> Term<Quiet> {
        let config = Config {
            scrolling_history: history,
            default_cursor_style: CursorStyle {
                shape: CursorShape::Block,
                blinking: false,
            },
            // How keys are encoded does not show, and `Term` panics when a
            // program pushes one keyboard mode too many.
            kitty_keyboard: false,
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        Term::new(config, &dims, Quiet)
    }

    /// Makes every printed cell remember which byte drew it, for [`origin`].
    /// Cells lose their own colours: the offset is kept in their place, so it
    /// survives scrolling, insertion, wrapping and resizing like a colour does.
    pub fn with_origins(mut self) -> Self {
        self.origins = Some(Origins::default());
        self
    }

    /// `Term` blanks the letter to the left where one is printed over half of a wide
    /// character whose other half is gone, as at the right edge of a full screen that
    /// got narrower. Who asks what a program wrote wants that letter to stay.
    pub fn keeping_letters(mut self) -> Self {
        self.keeps_letters = true;
        self
    }

    /// Holds a synchronized update (`CSI ? 2026 h`) back until the program
    /// ends it, as a real terminal does. Without this, output applies as it
    /// arrives.
    pub fn holding_updates(mut self) -> Self {
        if let Some(stream) = &mut self.stream {
            stream.hold_updates();
        }
        self
    }

    /// Applies bytes a program wrote.
    pub fn feed(&mut self, bytes: &[u8]) {
        if let Some(mut stream) = self.stream.take() {
            stream.feed(self, bytes);
            self.stream = Some(stream);
        }
        self.give_spare_rows_back();
    }

    /// At 200 columns 800 spare rows are 4 MB for each terminal. Once the
    /// history is full it only turns round and needs no more of them.
    fn give_spare_rows_back(&mut self) {
        if !self.trimmed && self.history > 0 {
            let grid = self.term.grid_mut();
            if grid.history_size() >= self.history {
                grid.truncate();
                self.trimmed = true;
            }
        }
    }

    /// Whether a synchronized update is being held back.
    pub fn sync_pending(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| stream.holding())
    }

    /// Synchronized updates begun so far, to tell a new one from an old one.
    pub fn syncs(&self) -> u64 {
        self.stream.as_ref().map_or(0, |stream| stream.syncs())
    }

    /// Applies a held update that the program has not ended.
    pub fn end_sync(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            stream.release(self);
            self.stream = Some(stream);
        }
    }

    /// What was received and not applied: a held update, or the start of an
    /// unfinished sequence or character. Feeding it to a tap without any
    /// brings both to the same state.
    pub(crate) fn unfinished(&self) -> Vec<u8> {
        self.stream
            .as_ref()
            .map_or_else(Vec::new, |stream| stream.unfinished())
    }

    /// Clears everything, as a recording does before it draws the screen
    /// anew. The size and the count of bytes stay.
    pub fn restart(&mut self) {
        self.tell(Op::Reset, 0..self.lines());
        let dims = Dims {
            cols: self.cols(),
            rows: self.rows(),
        };
        self.term = Self::blank(dims, self.history);
        self.erased(0..self.lines(), 0);
        self.trimmed = false;
        self.shadow = Shadow::new(dims);
        if let Some(stream) = &mut self.stream {
            stream.restart();
        }
        self.jumps += 1;
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let dims = Dims::new(cols, rows);
        if (dims.cols, dims.rows) == (self.cols(), self.rows()) {
            return;
        }
        self.tell(Op::Resize, 0..self.lines());
        if self.origins.is_some() {
            let forget =
                |grid: &mut Grid<Cell>| forget_blank_origins(grid, -(grid.history_size() as i32));
            if self.alternate() {
                self.patch_primary(forget);
            } else {
                forget(self.term.grid_mut());
            }
        }
        let old_cols = self.cols();
        let added = dims.rows.saturating_sub(self.rows());
        let pulled = if self.shadow.primary_saved.is_some() && added > 0 {
            self.with_primary(|grid| grid.history_size()).min(added)
        } else {
            0
        };
        self.term.resize(dims);
        self.trimmed = false;
        let shadow = &mut self.shadow;
        if dims.cols != old_cols {
            shadow.tabs.truncate(dims.cols);
            shadow.tabs.extend((old_cols..dims.cols).map(default_tab));
        }
        shadow.region = 0..dims.rows as i32;
        // What `Grid::resize` does to the saved cursors that are mirrored.
        let hidden = if self.term.mode().contains(TermMode::ALT_SCREEN) {
            shadow.primary_saved.as_mut()
        } else {
            Some(&mut shadow.alt_saved)
        };
        if let Some(cursor) = hidden {
            let point = &mut cursor.point;
            point.line = (point.line + pulled).min(Line(dims.rows as i32 - 1));
            point.column = point.column.min(Column(dims.cols - 1));
        }
        if O::MARKS {
            self.marks.renew(dims.rows);
        }
        // After that: it looks at the primary screen, and then a cursor that
        // `Grid::resize` has moved is mirrored as well.
        self.mark_rows_used();
        self.jumps += 1;
    }

    pub fn term(&self) -> &Term<Quiet> {
        &self.term
    }

    /// The screen that shows, with the primary one's history above it.
    pub fn grid(&self) -> &Grid<Cell> {
        self.term.grid()
    }

    /// What tells which rows changed, if the observer wants it.
    pub fn marks(&self) -> &Marks {
        &self.marks
    }

    pub fn observer(&self) -> &O {
        &self.observer
    }

    pub fn observer_mut(&mut self) -> &mut O {
        &mut self.observer
    }

    /// Shows the observer the screen as it is now.
    pub fn show<R>(&mut self, see: impl FnOnce(&mut O, &Grid<Cell>, &Marks) -> R) -> R {
        see(&mut self.observer, self.term.grid(), &self.marks)
    }

    pub fn cols(&self) -> usize {
        self.term.columns()
    }

    pub fn rows(&self) -> usize {
        self.term.screen_lines()
    }

    /// Whether the alternate screen shows: a full-screen program.
    pub fn alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// The rows that scroll, counted from the top of the screen.
    pub fn region(&self) -> Range<i32> {
        self.shadow.region.clone()
    }

    pub fn title(&self) -> Option<&str> {
        self.shadow.title.as_deref()
    }

    /// Bytes applied since the start; the next character's [`origin`].
    /// Counted only by a tap [`with_origins`](Self::with_origins).
    pub fn position(&self) -> u64 {
        self.origins.as_ref().map_or(0, |origins| origins.applied)
    }

    pub(crate) fn shadow(&self) -> &Shadow {
        &self.shadow
    }

    /// The primary screen, also while the alternate one hides it.
    pub fn with_primary<R>(&mut self, read: impl FnOnce(&Grid<Cell>) -> R) -> R {
        if !self.alternate() {
            return read(self.term.grid());
        }
        self.patch_primary(|grid| read(grid))
    }

    /// The hidden primary screen, to change it.
    pub(crate) fn patch_primary<R>(&mut self, change: impl FnOnce(&mut Grid<Cell>) -> R) -> R {
        // `Term` shows its other grid only by swapping, and swapping back
        // clears the alternate one and forgets the primary's saved cursor.
        let stand_in = Grid::new(self.rows(), self.cols(), 0);
        let alternate = std::mem::replace(self.term.grid_mut(), stand_in);
        self.term.swap_alt();
        let grid = self.term.grid_mut();
        if let Some(saved) = self.shadow.primary_saved.take() {
            grid.saved_cursor = saved;
        }
        let result = change(grid);
        if grid.saved_cursor != grid.cursor {
            self.shadow.primary_saved = Some(grid.saved_cursor.clone());
        }
        self.term.swap_alt();
        *self.term.grid_mut() = alternate;
        result
    }

    // What follows puts back what no byte can; see `crate::screen`.

    /// A blank tap of the same size and history that observes nothing.
    pub(crate) fn like(&self) -> Tap<Nothing> {
        // Sides are at most `MAX_SIDE`.
        Tap::new(
            self.cols() as u16,
            self.rows() as u16,
            self.history,
            Nothing,
        )
    }

    pub(crate) fn grid_mut(&mut self) -> &mut Grid<Cell> {
        self.changed(0..self.lines());
        self.term.grid_mut()
    }

    /// The saved cursor of the alternate screen, while the primary one shows.
    pub(crate) fn set_alternate_saved(&mut self, cursor: Cursor<Cell>) {
        if self.alternate() {
            return;
        }
        self.patch_alternate(|grid| grid.saved_cursor = cursor.clone());
        self.shadow.alt_saved = cursor;
    }

    /// Changes the hidden alternate screen, which has only a saved cursor and
    /// rows that are cleared when it shows.
    fn patch_alternate(&mut self, change: impl FnOnce(&mut Grid<Cell>)) {
        let saved = self.term.grid().saved_cursor.clone();
        self.term.swap_alt();
        change(self.term.grid_mut());
        self.term.swap_alt();
        self.term.grid_mut().saved_cursor = saved;
    }

    pub(crate) fn set_shares_cursor(&mut self, shares: bool) {
        self.shadow.shares_cursor = shares && self.alternate();
    }

    pub(crate) fn set_titles(&mut self, title: Option<String>, saved: &[Option<String>]) {
        self.shadow.titles.clear();
        for title in saved.iter().take(MAX_TITLES) {
            Handler::set_title(self, title.clone());
            Handler::push_title(self);
        }
        Handler::set_title(self, title);
    }

    pub(crate) fn set_preceding(&mut self, preceding: Option<char>) {
        // A mark takes no place, and nothing can be repeated in none.
        self.shadow.preceding = preceding.filter(|character| columns(*character) > 0);
    }

    fn lines(&self) -> i32 {
        self.rows() as i32
    }

    fn cursor_line(&self) -> i32 {
        self.term.grid().cursor.point.line.0
    }

    /// Whoever calls this changes the rows next, or moves them. If that can put
    /// anything on them, [`changed`](Self::changed) or a sister has to follow.
    fn tell(&mut self, op: Op, rows: Range<i32>) {
        if rows.start < rows.end {
            let grid = self.term.grid();
            self.observer
                .before_marked(op, rows.clone(), grid, &self.marks);
            if O::MARKS {
                self.marks.renumber(rows);
            }
        }
    }

    /// Anything may be on these rows now.
    fn changed(&mut self, rows: Range<i32>) {
        if O::MARKS {
            self.marks.change(rows);
        }
    }

    /// Something was printed in the cursor's row, up to where it stands.
    fn printed(&mut self) {
        if O::MARKS {
            let cursor = &self.term.grid().cursor;
            let (line, column) = (cursor.point.line.0, cursor.point.column.0);
            let end = column + usize::from(cursor.input_needs_wrap);
            self.marks.print(line, end);
        }
    }

    /// These rows are blank from column `start` on.
    fn erased(&mut self, rows: Range<i32>, start: usize) {
        if O::MARKS {
            self.marks.erase(rows, start);
        }
    }

    /// `Term` remembers for each row how far it was written, and clears only
    /// that much. Resizing leaves the mark too short, and old cells stay when
    /// the row is cleared later. Lending a whole row out sets the mark to its
    /// end.
    fn mark_rows_used(&mut self) {
        let mark = |grid: &mut Grid<Cell>| {
            for line in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
                let _ = &mut grid[Line(line)][..];
            }
        };
        mark(self.term.grid_mut());
        if self.alternate() {
            self.patch_primary(mark);
        } else {
            self.patch_alternate(mark);
        }
    }
}

/// With origins, a printed blank is a coloured cell, and when a row of the
/// primary screen is cut, `Term` wraps coloured cells and drops blank ones.
/// Trailing blanks give their origin up first, so that rows end up where they
/// do without origins.
fn forget_blank_origins(grid: &mut Grid<Cell>, first: i32) {
    let plain = Pen::of(PLAIN_FG, PLAIN_BG);
    for line in first..grid.screen_lines() as i32 {
        for at in (0..grid.columns()).rev() {
            let mut cell = grid[Line(line)][Column(at)].clone();
            let marked = origin(&cell).is_some() && Pen::in_mark(&cell) == plain;
            if marked {
                (cell.fg, cell.bg) = (PLAIN_FG, PLAIN_BG);
            }
            if !cell.is_empty() {
                break;
            }
            if marked {
                grid[Line(line)][Column(at)] = cell;
            }
        }
    }
}

/// The text of one row, trailing blanks removed unless the row goes on in
/// the next one, which is the answer.
pub fn row_text(cells: &[Cell], out: &mut String) -> bool {
    let mut end = out.len();
    for cell in cells {
        if cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        // `Term` stores a tab in the cell it started from.
        let blank = matches!(cell.c, ' ' | '\t');
        out.push(if blank { ' ' } else { cell.c });
        let marks = cell.zerowidth().unwrap_or(&[]);
        out.extend(marks);
        if !blank || !marks.is_empty() {
            end = out.len();
        }
    }
    let wraps = cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE));
    if !wraps {
        out.truncate(end);
    }
    wraps
}

#[cfg(test)]
#[path = "tap_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tap/marks_tests.rs"]
mod marks_tests;
