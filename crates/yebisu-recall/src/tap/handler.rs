//! Every method of `vte`'s handler: told to the observer when it destroys
//! something, mirrored when `Term` hides its effect, and forwarded.

use super::{
    MAX_MARKS, MAX_TITLE, MAX_TITLES, Observer, Op, PLAIN_FG, Pen, Tap, default_tab,
    forget_blank_origins, marks, origin,
};
use alacritty_terminal::{
    grid::{Cursor, Dimensions, GridCell},
    index::{Column, Line, Point},
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::{
        Attr, CharsetIndex, ClearMode, CursorShape, CursorStyle, Handler, LineClearMode, Mode,
        NamedMode, NamedPrivateMode, PrivateMode, Rgb, StandardCharset, TabulationClearMode,
    },
};
use unicode_width::UnicodeWidthChar;

const ALTERNATE: PrivateMode = PrivateMode::Named(NamedPrivateMode::SwapScreenAndSetRestoreCursor);
/// Two older numbers of the same mode, which `Term` does not know, and the
/// cursor alone.
const ALTERNATE_47: PrivateMode = PrivateMode::Unknown(47);
const ALTERNATE_1047: PrivateMode = PrivateMode::Unknown(1047);
const SAVED_CURSOR: PrivateMode = PrivateMode::Unknown(1048);

impl<O: Observer> Tap<O> {
    /// Rows about to leave through the top of `origin..region.end`.
    pub(super) fn up(&mut self, op: Op, origin: i32, count: usize) {
        let region = self.region();
        let count = count.min((region.end - region.start).max(0) as usize) as i32;
        // `Grid::scroll_up` keeps rows only when they leave from row 0.
        let op = if origin == 0 && !self.alternate() {
            Op::Scrollback
        } else {
            op
        };
        self.tell(op, origin..(origin + count).min(region.end));
        if O::MARKS {
            self.marks.up(origin..region.end, count);
        }
    }

    /// Rows about to leave through the bottom of the region.
    fn down(&mut self, op: Op, origin: i32, count: usize) {
        let region = self.region();
        let height = (region.end - region.start).min(region.end - origin).max(0);
        let count = count.min(height as usize) as i32;
        self.tell(op, region.end - count..region.end);
        if O::MARKS {
            self.marks.down(origin..region.end, count);
        }
    }

    fn before_linefeed(&mut self) {
        let region = self.region();
        if self.cursor_line() + 1 == region.end {
            self.up(Op::ScrollLost, region.start, 1);
        }
    }

    /// Whether printing `width` columns now goes to the next line first.
    pub(super) fn wraps(&self, width: usize) -> bool {
        let cursor = &self.term().grid().cursor;
        self.term().mode().contains(TermMode::LINE_WRAP)
            && (cursor.input_needs_wrap || (width == 2 && cursor.point.column + 1 >= self.cols()))
    }

    /// Whether printing `new` on this cell loses something.
    pub(super) fn doomed(&self, line: i32, column: usize, new: char) -> bool {
        let grid = self.term.grid();
        if column >= grid.columns() {
            return false;
        }
        let cell = &grid[Line(line)][Column(column)];
        // Half of a wide character takes the other half with it.
        cell.flags.contains(Flags::WIDE_CHAR_SPACER)
            || (!matches!(cell.c, ' ' | '\t')
                // The same character again is another one to who asks for origins.
                && (cell.c != new || self.origins.is_some()))
            || cell.zerowidth().is_some_and(|marks| !marks.is_empty())
    }

    /// Whether printing on this cell blanks the one to its left, which the
    /// same run may just have written: `Term` takes it for the other half of
    /// a wide character, also when an insertion or an erase parted the two.
    pub(super) fn takes_left(&self, line: i32, column: usize) -> bool {
        let row = &self.term.grid()[Line(line)];
        let flags = row[Column(column)].flags;
        if flags.contains(Flags::WIDE_CHAR_SPACER) {
            column > 0 && !row[Column(column - 1)].flags.contains(Flags::WIDE_CHAR)
        } else {
            flags.contains(Flags::WIDE_CHAR) && column + 1 == self.cols()
        }
    }

    /// Notes that printing on this cell blanks the one to its left, or sees to it
    /// that it does not.
    fn make_way(&mut self, line: i32, column: usize) {
        if !self.takes_left(line, column) {
            return;
        }
        self.jumps += 1;
        if self.keeps_letters {
            let cell = &mut self.term.grid_mut()[Line(line)][Column(column)];
            cell.flags
                .remove(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER);
        }
    }

    /// Tells what printing `new` is about to destroy. The answer is whether
    /// it scrolls a line away.
    fn before_input(&mut self, new: char, width: usize) -> bool {
        let (mut line, mut column) = self.cursor();
        let grid = self.term.grid();
        // What will be on the screen: a letter can draw a line.
        let new = grid.cursor.charsets[self.shadow.charset].map(new);
        if self.wraps(width) {
            if !grid.cursor.input_needs_wrap {
                // A wide character that does not fit blanks the last column.
                self.make_way(line, column);
                if O::OVERWRITE && self.doomed(line, column, ' ') {
                    self.overwrite(line);
                }
            }
            self.before_linefeed();
            self.jumps += 1;
            if line + 1 == self.region().end {
                // The next row is a new one: nothing on it yet.
                return true;
            }
            (line, column) = ((line + 1).min(self.lines() - 1), 0);
        } else if grid.cursor.input_needs_wrap {
            // Without wrapping, one character after the other lands on the
            // last column, each on top of the one before.
            self.jumps += 1;
        }
        self.make_way(line, column);
        if O::OVERWRITE
            && (self.doomed(line, column, new)
                || (width == 2 && self.doomed(line, column + 1, ' ')))
        {
            self.overwrite(line);
        }
        if self.term.mode().contains(TermMode::INSERT) && column + width < self.cols() {
            let last = self.cols() - width;
            if (last..self.cols()).any(|column| self.doomed(line, column, ' ')) {
                self.tell(Op::InsertBlank, line..line + 1);
            }
        }
        false
    }

    pub(super) fn cursor(&self) -> (i32, usize) {
        let point = self.term.grid().cursor.point;
        (point.line.0, point.column.0)
    }

    pub(super) fn overwrite(&mut self, line: i32) {
        if (line, self.jumps) != self.reported {
            self.reported = (line, self.jumps);
            self.tell(Op::Overwrite, line..line + 1);
        }
    }

    /// Whether a combining mark joins the cell before the cursor. `Term` has
    /// no limit: a program could grow one cell for ever.
    fn mark_fits(&self) -> bool {
        let grid = self.term.grid();
        let row = &grid[grid.cursor.point.line];
        let mut column = grid.cursor.point.column.0;
        if !grid.cursor.input_needs_wrap {
            column = column.saturating_sub(1);
        }
        if row[Column(column)].flags.contains(Flags::WIDE_CHAR_SPACER) {
            column = column.saturating_sub(1);
        }
        let cell = &row[Column(column)];
        // The core joins no mark to a blank.
        !matches!(cell.c, ' ' | '\t')
            && cell.zerowidth().is_none_or(|marks| marks.len() < MAX_MARKS)
    }

    /// Moves the rest of the row along for a character in insert mode, and
    /// leaves that mode. `Term` moves cells without clearing the room it makes,
    /// and half of a wide character left in it blanks the new one.
    fn make_room(&mut self, width: usize) {
        if self.term.grid().cursor.input_needs_wrap {
            // After the last column a tab is only the line break.
            Handler::put_tab(&mut self.term, 1);
        }
        let (_, column) = self.cursor();
        if column + width < self.cols() {
            self.part(column);
            self.part(self.cols() - width);
            Handler::insert_blank(&mut self.term, width);
        }
        Handler::unset_mode(&mut self.term, NamedMode::Insert.into());
    }

    /// Prints one character that takes a place of its own.
    pub(super) fn put(&mut self, new: char, width: usize) {
        #[cfg(test)]
        {
            self.printed += 1;
        }
        if width == 2 && !self.wraps(2) && self.cursor().1 + 1 >= self.cols() {
            // Without wrapping, a wide character does not go over the edge,
            // and nothing else happens. `Term` would break the line later.
            return;
        }
        let (wraps, old) = (self.wraps(width), self.cursor_line());
        let scrolls = self.before_input(new, width);
        let inserts = self.term.mode().contains(TermMode::INSERT);
        if inserts {
            self.make_room(width);
        }
        if self.origins.is_some() {
            self.input_with_origin(new, width, scrolls);
        } else {
            self.print(new, width);
        }
        if inserts {
            Handler::set_mode(&mut self.term, NamedMode::Insert.into());
        }
        // A character that wraps changes the row above. So does one that takes the
        // place of a wide one, and with two columns it can do both.
        let line = self.cursor_line();
        if wraps {
            self.changed(line - 2..line);
        } else if O::MARKS {
            self.marks.renumber(line - 1..line);
        }
        // Below the scroll region the last row goes on in itself.
        if inserts || (wraps && !scrolls && line == old) {
            self.changed(line..line + 1);
        } else {
            self.printed();
        }
    }

    /// Prints a character as wide as the core has it.
    fn print(&mut self, new: char, width: usize) {
        if new.width() == Some(width) {
            Handler::input(&mut self.term, new);
            return;
        }
        // `Term` measures for itself, so another one takes the place first.
        let column = if self.wraps(width) {
            0
        } else {
            self.cursor().1
        };
        let stand_in = if width == 2 { '\u{3000}' } else { ' ' };
        Handler::input(&mut self.term, stand_in);
        let grid = self.term.grid_mut();
        let line = grid.cursor.point.line;
        grid[line][Column(column)].c = new;
    }

    /// Prints with the character's offset in place of the pen's colours.
    fn input_with_origin(&mut self, new: char, width: usize, scrolls: bool) {
        let Some(offset) = self.origins.as_ref().map(|origins| origins.preceding) else {
            return;
        };
        let template = &mut self.term.grid_mut().cursor.template;
        let pen = (template.fg, template.bg);
        (template.fg, template.bg) = marks(offset, Pen::of(pen.0, pen.1));
        self.print(new, width);
        let grid = self.term.grid_mut();
        (grid.cursor.template.fg, grid.cursor.template.bg) = pen;
        if scrolls {
            // The new row was filled while the offset stood in for the pen.
            let line = grid.cursor.point.line;
            for cell in &mut grid[line][..] {
                if cell.fg == PLAIN_FG {
                    cell.bg = pen.1;
                }
            }
        }
    }

    /// Reports the whole row of the cursor.
    fn row_changes(&mut self, op: Op) {
        let line = self.cursor_line();
        self.tell(op, line..line + 1);
        self.jumps += 1;
    }

    fn screen_changes(&mut self, op: Op) {
        self.tell(op, 0..self.lines());
        self.jumps += 1;
    }

    /// Shows the alternate screen.
    fn enter(&mut self, mode: PrivateMode) {
        self.screen_changes(Op::AltEnter);
        let saved = self.term.grid().saved_cursor.clone();
        // `Term` saves the primary screen's cursor, as only mode 1049 does.
        Handler::set_private_mode(&mut self.term, ALTERNATE);
        self.changed(0..self.lines());
        self.shadow.shares_cursor = mode != ALTERNATE;
        self.shadow.primary_saved = (mode != ALTERNATE).then_some(saved);
    }

    /// Shows the primary screen. The older modes leave the cursor where it is
    /// and 1049 puts it where it was saved, whichever mode came first.
    fn leave(&mut self, mode: PrivateMode) {
        self.screen_changes(Op::AltLeave);
        let shadow = &mut self.shadow;
        let was = self.term.grid();
        shadow.alt_saved = was.saved_cursor.clone();
        let cursor = was.cursor.clone();
        Handler::unset_private_mode(&mut self.term, ALTERNATE);
        self.marks.change(0..self.term.screen_lines() as i32);
        let grid = self.term.grid_mut();
        if let Some(saved) = shadow.primary_saved.take() {
            grid.saved_cursor = saved;
        }
        if mode != ALTERNATE {
            grid.cursor = cursor;
            // The core clears the alternate screen first, but for mode 47.
            grid.cursor.input_needs_wrap &= mode != ALTERNATE_1047;
        } else if shadow.shares_cursor {
            grid.cursor = grid.saved_cursor.clone();
        }
        // Else it is the cursor that was saved, moved along by any resize.
        shadow.shares_cursor = false;
    }

    /// `CSI ! p`, which the parser does not know: settings that surprise the
    /// next program, but neither the screen nor the cursor's place.
    pub(super) fn soft_reset(&mut self) {
        let cursor = &self.term.grid().cursor;
        let (point, wraps) = (cursor.point, cursor.input_needs_wrap);
        self.jumps += 1;
        Handler::unset_private_mode(&mut self.term, NamedPrivateMode::Origin.into());
        self.set_scrolling_region(1, None);
        Handler::unset_mode(&mut self.term, NamedMode::Insert.into());
        Handler::set_private_mode(&mut self.term, NamedPrivateMode::LineWrap.into());
        Handler::set_private_mode(&mut self.term, NamedPrivateMode::ShowCursor.into());
        Handler::unset_private_mode(&mut self.term, NamedPrivateMode::CursorKeys.into());
        Handler::unset_keypad_application_mode(&mut self.term);
        self.set_active_charset(CharsetIndex::G0);
        let grid = self.term.grid_mut();
        grid.saved_cursor = Cursor::default();
        grid.cursor = Cursor::default();
        grid.cursor.point = point;
        grid.cursor.input_needs_wrap = wraps;
    }

    /// `CSI 22 J`, which the parser does not know either: the rows down to the
    /// last one in use move into the history, and the cursor goes with them.
    pub(super) fn scroll_away(&mut self) {
        let (line, column) = self.cursor();
        if self.origins.is_some() {
            forget_blank_origins(self.term.grid_mut(), 0);
            self.changed(0..self.lines());
        }
        let grid = self.term.grid();
        let used = |line: &i32| !grid[Line(*line)][..].iter().all(GridCell::is_empty);
        let moved = (0..self.lines())
            .rev()
            .find(used)
            .map_or(0, |last| last + 1);
        if self.alternate() {
            self.clear_screen(ClearMode::All);
        } else {
            self.screen_changes(Op::Scrollback);
            let all = Line(0)..Line(self.lines());
            let grid = self.term.grid_mut();
            grid.scroll_up(&all, moved as usize);
            grid.reset_region(..);
        }
        if line < moved {
            self.place_cursor(0, 0);
        } else {
            self.place_cursor(line - moved, column);
        }
    }

    /// `CSI a` and `CSI e`: right and down, over the edges of the scroll
    /// region. `goto` counts from the region in origin mode; so does the core
    /// here, although the cursor's own place already counts from it.
    pub(super) fn shift(&mut self, lines: usize, columns: usize) {
        let (line, column) = self.cursor();
        let line = line.saturating_add(lines as i32);
        Handler::goto(self, line, column.saturating_add(columns));
    }

    /// The next character goes to the cursor's own cell, not to the next row.
    fn stay(&mut self) {
        self.term.grid_mut().cursor.input_needs_wrap = false;
    }

    /// Blanks both halves of a wide character that lies on both sides of the
    /// edge before `column`, in the cursor's row. `Term` would keep one half,
    /// and with it a character that nobody sees any more.
    pub(super) fn part(&mut self, column: usize) {
        if column == 0 || column >= self.cols() {
            return;
        }
        let line = self.term.grid().cursor.point.line;
        let row = &mut self.term.grid_mut()[line];
        let halves = [Column(column - 1), Column(column)];
        if row[halves[0]].flags.contains(Flags::WIDE_CHAR)
            && row[halves[1]].flags.contains(Flags::WIDE_CHAR_SPACER)
        {
            for half in halves {
                let cell = &row[half];
                // With origins, the colours in the cell are not the program's.
                let marked = self.origins.is_some() && origin(cell).is_some();
                row[half] = match marked {
                    true => Pen::in_mark(cell).background().into(),
                    false => cell.bg.into(),
                };
            }
        }
    }

    /// Both edges of `count` cells from the cursor on.
    fn part_around(&mut self, count: usize) {
        let (_, column) = self.cursor();
        self.part(column);
        self.part(column.saturating_add(count));
    }

    fn place_cursor(&mut self, line: i32, column: usize) {
        let cursor = &mut self.term.grid_mut().cursor;
        cursor.point = Point::new(Line(line), Column(column));
        cursor.input_needs_wrap = false;
    }

    /// Up or down, but not over an edge of the scroll region.
    fn vertical(&mut self, by: i64, column: Option<usize>) {
        self.jumps += 1;
        let (line, own) = self.cursor();
        let region = self.region();
        let top = if line >= region.start {
            region.start.min(line)
        } else {
            0
        };
        let bottom = if line < region.end {
            region.end - 1
        } else {
            self.lines() - 1
        };
        let line = (i64::from(line) + by).clamp(i64::from(top), i64::from(bottom));
        // Between two rows of the screen now.
        self.place_cursor(line as i32, column.unwrap_or(own));
    }
}

impl<O: Observer> Handler for Tap<O> {
    fn input(&mut self, c: char) {
        let width = columns(c);
        if width == 0 {
            if self.mark_fits() {
                Handler::input(&mut self.term, c);
                self.printed();
            }
            return;
        }
        self.shadow.preceding = Some(c);
        if let Some(origins) = &mut self.origins {
            // Also of a character that finds no room now: it can be repeated
            // where there is some.
            origins.preceding = origins.applied;
        }
        self.put(c, width);
    }

    fn linefeed(&mut self) {
        self.before_linefeed();
        self.jumps += 1;
        Handler::linefeed(&mut self.term);
        self.stay();
        // Not for `ESC D`, which is only a line feed.
        if !self.in_sequence && self.term.mode().contains(TermMode::LINE_FEED_NEW_LINE) {
            Handler::carriage_return(&mut self.term);
        }
    }

    fn newline(&mut self) {
        self.linefeed();
    }

    fn put_tab(&mut self, count: u16) {
        // After the last column a tab is a line break.
        if self.term.grid().cursor.input_needs_wrap && self.wraps(1) {
            self.before_linefeed();
        }
        self.jumps += 1;
        let wraps = self.term.grid().cursor.input_needs_wrap;
        Handler::put_tab(&mut self.term, count);
        self.printed();
        if wraps {
            let line = self.cursor_line();
            self.changed(line - 1..line + 1);
        }
    }

    fn reverse_index(&mut self) {
        let start = self.region().start;
        if self.cursor_line() == start {
            self.down(Op::ScrollLost, start, 1);
        } else {
            self.stay();
        }
        self.jumps += 1;
        Handler::reverse_index(&mut self.term);
    }

    fn scroll_up(&mut self, count: usize) {
        let start = self.region().start;
        self.up(Op::ScrollLost, start, count);
        self.jumps += 1;
        Handler::scroll_up(&mut self.term, count);
    }

    fn scroll_down(&mut self, count: usize) {
        let start = self.region().start;
        self.down(Op::ScrollLost, start, count);
        self.jumps += 1;
        Handler::scroll_down(&mut self.term, count);
    }

    fn insert_blank_lines(&mut self, count: usize) {
        let line = self.cursor_line();
        let inside = self.region().contains(&line);
        if inside {
            self.down(Op::InsertLines, line, count);
        }
        self.jumps += 1;
        Handler::insert_blank_lines(&mut self.term, count);
        if inside {
            self.place_cursor(line, 0);
        }
    }

    fn delete_lines(&mut self, count: usize) {
        let line = self.cursor_line();
        let region = self.region();
        if !region.contains(&line) {
            return;
        }
        let count = count.min((region.end - line) as usize) as i32;
        self.tell(Op::DeleteLines, line..line + count);
        if O::MARKS {
            self.marks.up(line..region.end, count);
        }
        self.jumps += 1;
        // `Term` would move lines deleted at the top into the history.
        let grid = self.term.grid_mut();
        for to in line..region.end - count {
            let row = std::mem::take(&mut grid[Line(to + count)]);
            grid[Line(to + count)] = std::mem::replace(&mut grid[Line(to)], row);
        }
        let blank = Cell::from(grid.cursor.template.bg);
        for line in region.end - count..region.end {
            grid[Line(line)][..].fill(blank.clone());
        }
        self.place_cursor(line, 0);
    }

    fn clear_screen(&mut self, mode: ClearMode) {
        let (line, column) = self.cursor();
        if !matches!(mode, ClearMode::Saved) {
            self.stay();
        }
        match mode {
            ClearMode::All => {
                self.screen_changes(Op::ClearAll);
                // `Term` would scroll the primary screen into its history.
                self.term.grid_mut().reset_region(..);
                self.erased(0..self.lines(), 0);
                return;
            }
            ClearMode::Below => {
                self.tell(Op::ClearBelow, line..self.lines());
                self.part(column);
            }
            ClearMode::Above => {
                self.tell(Op::ClearAbove, 0..line + 1);
                self.part(column + 1);
                if line == 1 {
                    // `Term` forgets this one.
                    self.term.grid_mut().reset_region(..Line(1));
                }
            }
            ClearMode::Saved => {
                let history = self.term.history_size() as i32;
                self.tell(Op::ClearSaved, -history..0);
            }
        }
        self.jumps += 1;
        let below = matches!(mode, ClearMode::Below);
        Handler::clear_screen(&mut self.term, mode);
        if below {
            self.erased(line..line + 1, column);
            self.erased(line + 1..self.lines(), 0);
        }
    }

    fn clear_line(&mut self, mode: LineClearMode) {
        self.row_changes(Op::ClearLine);
        let (line, column) = self.cursor();
        // Else `Term` clears nothing to the right of a row that is just full.
        self.stay();
        let blank_from = match mode {
            LineClearMode::Right => {
                self.part(column);
                column
            }
            LineClearMode::Left => {
                self.part(column + 1);
                usize::MAX
            }
            LineClearMode::All => 0,
        };
        Handler::clear_line(&mut self.term, mode);
        self.erased(line..line + 1, blank_from);
    }

    fn erase_chars(&mut self, count: usize) {
        self.row_changes(Op::EraseChars);
        self.stay();
        self.part_around(count);
        Handler::erase_chars(&mut self.term, count);
    }

    fn delete_chars(&mut self, count: usize) {
        self.row_changes(Op::DeleteChars);
        self.stay();
        self.part_around(count);
        // Told to delete more than there is, `Term` blanks the whole row.
        let (_, column) = self.cursor();
        let count = count.min(self.cols() - column);
        Handler::delete_chars(&mut self.term, count);
    }

    fn insert_blank(&mut self, count: usize) {
        self.row_changes(Op::InsertBlank);
        self.stay();
        let (_, column) = self.cursor();
        self.part(column);
        let edge = self.cols().saturating_sub(count);
        if edge > column {
            self.part(edge);
        }
        Handler::insert_blank(&mut self.term, count);
        let line = self.cursor_line();
        self.changed(line..line + 1);
    }

    fn decaln(&mut self) {
        self.screen_changes(Op::Decaln);
        Handler::decaln(&mut self.term);
        self.changed(0..self.lines());
        self.set_scrolling_region(1, None);
        Handler::goto(&mut self.term, 0, 0);
    }

    fn reset_state(&mut self) {
        self.screen_changes(Op::Reset);
        self.shadow = super::Shadow::new(super::Dims {
            cols: self.cols(),
            rows: self.rows(),
        });
        Handler::reset_state(&mut self.term);
        self.changed(0..self.lines());
    }

    fn set_private_mode(&mut self, mode: PrivateMode) {
        self.jumps += 1;
        match mode {
            ALTERNATE if self.alternate() => {
                self.save_cursor_position();
                self.clear_screen(ClearMode::All);
            }
            ALTERNATE_47 | ALTERNATE_1047 if self.alternate() => {}
            ALTERNATE | ALTERNATE_47 | ALTERNATE_1047 => self.enter(mode),
            SAVED_CURSOR => self.save_cursor_position(),
            // A width of 132 columns, which would only clear the screen.
            PrivateMode::Named(NamedPrivateMode::ColumnMode) => {}
            _ => Handler::set_private_mode(&mut self.term, mode),
        }
    }

    fn unset_private_mode(&mut self, mode: PrivateMode) {
        self.jumps += 1;
        match mode {
            ALTERNATE | ALTERNATE_47 | ALTERNATE_1047 if self.alternate() => self.leave(mode),
            ALTERNATE | SAVED_CURSOR => self.restore_cursor_position(),
            PrivateMode::Named(NamedPrivateMode::ColumnMode) => {}
            PrivateMode::Named(NamedPrivateMode::Origin) => {
                Handler::unset_private_mode(&mut self.term, mode);
                Handler::goto(&mut self.term, 0, 0);
            }
            _ => Handler::unset_private_mode(&mut self.term, mode),
        }
    }

    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        let rows = self.rows();
        // Rows count from 1.
        let (top, bottom) = (top.max(1), bottom.unwrap_or(rows).min(rows));
        // `Term` would accept a region wholly below the screen, and then
        // nothing scrolls.
        if top < bottom {
            self.shadow.region = top as i32 - 1..bottom as i32;
            self.jumps += 1;
            Handler::set_scrolling_region(&mut self.term, top, Some(bottom));
        }
    }

    fn set_horizontal_tabstop(&mut self) {
        let (_, column) = self.cursor();
        if let Some(tab) = self.shadow.tabs.get_mut(column) {
            *tab = true;
        }
        Handler::set_horizontal_tabstop(&mut self.term);
    }

    fn clear_tabs(&mut self, mode: TabulationClearMode) {
        let (_, column) = self.cursor();
        match mode {
            TabulationClearMode::Current => {
                if let Some(tab) = self.shadow.tabs.get_mut(column) {
                    *tab = false;
                }
            }
            TabulationClearMode::All => self.shadow.tabs.fill(false),
        }
        Handler::clear_tabs(&mut self.term, mode);
    }

    fn set_tabs(&mut self, _interval: u16) {
        // `CSI ? 5 W`, the only caller: a tab every 8 columns. `Term` ignores
        // it, and sets and clears single tabs only at the cursor.
        let column = self.term.grid().cursor.point.column;
        Handler::clear_tabs(&mut self.term, TabulationClearMode::All);
        for at in 0..self.cols() {
            self.shadow.tabs[at] = default_tab(at);
            if default_tab(at) {
                self.term.grid_mut().cursor.point.column = Column(at);
                Handler::set_horizontal_tabstop(&mut self.term);
            }
        }
        self.term.grid_mut().cursor.point.column = column;
    }

    fn set_active_charset(&mut self, index: CharsetIndex) {
        self.shadow.charset = index;
        Handler::set_active_charset(&mut self.term, index);
    }

    // Titles stay here: `Term` would only report them, and it cannot be asked.

    fn set_title(&mut self, title: Option<String>) {
        self.shadow.title = title.map(|mut title| {
            title.truncate(title.floor_char_boundary(MAX_TITLE));
            // As the parser trims it, so that it survives being set again.
            title.truncate(title.trim_end().len());
            title
        });
    }

    fn push_title(&mut self) {
        let shadow = &mut self.shadow;
        if shadow.titles.len() >= MAX_TITLES {
            shadow.titles.remove(0);
        }
        shadow.titles.push(shadow.title.clone());
    }

    fn pop_title(&mut self) {
        if let Some(title) = self.shadow.titles.pop() {
            self.shadow.title = title;
        }
    }

    fn terminal_attribute(&mut self, attribute: Attr) {
        Handler::terminal_attribute(&mut self.term, attribute);
    }

    fn goto(&mut self, line: i32, column: usize) {
        self.jumps += 1;
        Handler::goto(&mut self.term, line, column);
    }

    fn goto_line(&mut self, line: i32) {
        self.jumps += 1;
        Handler::goto_line(&mut self.term, line);
    }

    fn goto_col(&mut self, column: usize) {
        self.jumps += 1;
        Handler::goto_col(&mut self.term, column);
    }

    fn move_up(&mut self, count: usize) {
        self.vertical(-(count as i64), None);
    }

    fn move_down(&mut self, count: usize) {
        self.vertical(count as i64, None);
    }

    fn move_forward(&mut self, count: usize) {
        self.jumps += 1;
        Handler::move_forward(&mut self.term, count);
    }

    fn move_backward(&mut self, count: usize) {
        self.jumps += 1;
        Handler::move_backward(&mut self.term, count);
    }

    fn move_down_and_cr(&mut self, count: usize) {
        self.vertical(count as i64, Some(0));
    }

    fn move_up_and_cr(&mut self, count: usize) {
        self.vertical(-(count as i64), Some(0));
    }

    fn move_backward_tabs(&mut self, count: u16) {
        self.jumps += 1;
        // `Term` never gets to the first column without a tab there, and looks
        // through the row `count` times on its way.
        let mut column = self.cursor().1;
        for _ in 0..count {
            let tabs = &self.shadow.tabs[..column];
            column = tabs.iter().rposition(|tab| *tab).unwrap_or(0);
            if column == 0 {
                break;
            }
        }
        self.term.grid_mut().cursor.point.column = Column(column);
    }

    fn move_forward_tabs(&mut self, count: u16) {
        self.jumps += 1;
        Handler::move_forward_tabs(&mut self.term, count);
    }

    fn backspace(&mut self) {
        self.jumps += 1;
        Handler::backspace(&mut self.term);
    }

    fn carriage_return(&mut self) {
        self.jumps += 1;
        Handler::carriage_return(&mut self.term);
    }

    fn save_cursor_position(&mut self) {
        Handler::save_cursor_position(&mut self.term);
    }

    fn restore_cursor_position(&mut self) {
        self.jumps += 1;
        Handler::restore_cursor_position(&mut self.term);
    }

    fn set_mode(&mut self, mode: Mode) {
        Handler::set_mode(&mut self.term, mode);
    }

    fn unset_mode(&mut self, mode: Mode) {
        Handler::unset_mode(&mut self.term, mode);
    }

    fn set_keypad_application_mode(&mut self) {
        Handler::set_keypad_application_mode(&mut self.term);
    }

    fn unset_keypad_application_mode(&mut self) {
        Handler::unset_keypad_application_mode(&mut self.term);
    }

    fn configure_charset(&mut self, index: CharsetIndex, charset: StandardCharset) {
        Handler::configure_charset(&mut self.term, index, charset);
    }

    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        Handler::set_cursor_style(&mut self.term, style);
    }

    fn set_cursor_shape(&mut self, shape: CursorShape) {
        Handler::set_cursor_shape(&mut self.term, shape);
    }

    fn set_color(&mut self, index: usize, color: Rgb) {
        Handler::set_color(&mut self.term, index, color);
    }

    fn reset_color(&mut self, index: usize) {
        Handler::reset_color(&mut self.term, index);
    }

    // Queries, the clipboard, the bell, the mouse pointer, keyboard modes and
    // the addresses of links have no effect on what a screen shows: the trait's
    // own empty methods. An address can be 2 KB for each cell.
}

/// How many columns herdr-core gives a character. Letters of flags are wide
/// even next to each other, and a soft hyphen shows.
pub(crate) fn columns(character: char) -> usize {
    match character {
        '\u{1f1e6}'..='\u{1f1ff}' => 2,
        '\u{ad}' => 1,
        _ => character.width().unwrap_or(0),
    }
}

/// A blank cell with at most a background colour.
pub(crate) fn is_blank(cell: &Cell) -> bool {
    cell.c == ' ' && cell.fg == PLAIN_FG && cell.flags.is_empty() && cell.extra.is_none()
}
