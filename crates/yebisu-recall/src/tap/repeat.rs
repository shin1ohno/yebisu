//! `CSI b`, a row at a time: eight bytes can ask for 65535 characters, and
//! printing them one by one takes longer than the core needs.

use super::{Observer, Op, Tap, handler::columns};
use alacritty_terminal::{
    index::{Column, Line},
    term::{TermMode, cell::Flags},
    vte::ansi::Handler,
};
use std::ops::Range;

impl<O: Observer> Tap<O> {
    /// Prints the last character `count` times more.
    pub(super) fn repeat(&mut self, count: usize) {
        let Some(character) = self.shadow.preceding else {
            return;
        };
        let width = columns(character);
        let in_row = self.cols() / width;
        // Once every row of the screen and its history was made and filled by
        // this, one row more changes nothing: down to the last row first, then
        // all of them. What is left over decides where the cursor ends.
        let all = (2 * self.rows() + self.history + 2) * in_row;
        let count = match count.checked_sub(all) {
            Some(more) => all + more % in_row,
            None => count,
        };
        let mut done = 0;
        while done < count {
            self.put(character, width);
            done += 1;
            done += self.same_again(width, count - done);
            if done >= in_row {
                done += self.same_rows(width, count - done);
            }
        }
    }

    /// Copies the character just printed to the places after it in the row, at
    /// most `left` times, and returns how often. The result is what printing
    /// gives; 0 leaves the special cases to that.
    fn same_again(&mut self, width: usize, left: usize) -> usize {
        let (line, column) = self.cursor();
        if self.term.grid().cursor.input_needs_wrap {
            // Without wrapping, the rest lands on the last column, all alike: one
            // more is enough. A tab back can have moved the cursor elsewhere.
            let stays = !self.wraps(width) && column + 1 == self.cols();
            return if stays { left.saturating_sub(1) } else { 0 };
        }
        let mut count = left.min((self.cols() - column) / width);
        let mut end = column + count * width;
        // Nor may the last one cut a wide character: that blanks the cell
        // after it.
        while count > 0 && end < self.cols() && self.is_first_half(line, end - 1) {
            count -= 1;
            end -= width;
        }
        // The first two columns of a row can change the end of the row above,
        // and half of a wide character changes what is before it.
        if count == 0 || column < 2 || self.has_halves(line, column..end) {
            return 0;
        }
        if self.term.mode().contains(TermMode::INSERT) {
            let kept = self.cols() - count * width;
            if (kept..self.cols()).any(|at| self.doomed(line, at, ' ')) {
                self.tell(Op::InsertBlank, line..line + 1);
            }
            self.part(kept);
            Handler::insert_blank(&mut self.term, count * width);
        } else if O::OVERWRITE {
            let new = self.term.grid()[Line(line)][Column(column - width)].c;
            let lost = |at| self.doomed(line, at, if width == 1 { new } else { ' ' });
            if (column..end).any(lost) {
                self.overwrite(line);
            }
        }
        let last = self.cols() - 1;
        let grid = self.term.grid_mut();
        let (printed, after) = grid[Line(line)][..].split_at_mut(column);
        let printed = &printed[column - width..];
        for cells in after[..end - column].chunks_exact_mut(width) {
            cells.clone_from_slice(printed);
        }
        grid.cursor.point.column = Column(end.min(last));
        grid.cursor.input_needs_wrap = end > last;
        self.changed(line..line + 1);
        count
    }

    /// The same for whole rows below the one that was just filled, if that is
    /// where the screen scrolls. Returns how often the character was printed.
    fn same_rows(&mut self, width: usize, left: usize) -> usize {
        let (line, region) = (self.cursor_line(), self.region());
        let in_row = self.cols() / width;
        let full = self.term.grid().cursor.input_needs_wrap && self.cols() == in_row * width;
        if left < in_row || !full || !self.wraps(width) || line + 1 != region.end {
            return 0;
        }
        let row = self.term.grid()[Line(line)][..].to_vec();
        let last = Column(row.len() - 1);
        let mut rows = left / in_row;
        while rows > 0 {
            let count = rows.min((region.end - region.start) as usize);
            rows -= count;
            #[cfg(test)]
            {
                self.printed += 1;
            }
            self.term.grid_mut()[Line(line)][last]
                .flags
                .insert(Flags::WRAPLINE);
            self.changed(line..line + 1);
            self.up(Op::ScrollLost, region.start, count);
            Handler::scroll_up(&mut self.term, count);
            let grid = self.term.grid_mut();
            for new in region.end - count as i32..region.end {
                grid[Line(new)][..].clone_from_slice(&row);
                if new != line {
                    grid[Line(new)][last].flags.insert(Flags::WRAPLINE);
                }
            }
            self.changed(region.clone());
        }
        self.jumps += 1;
        left / in_row * in_row
    }

    fn is_first_half(&self, line: i32, column: usize) -> bool {
        let cell = &self.term.grid()[Line(line)][Column(column)];
        cell.flags.contains(Flags::WIDE_CHAR)
    }

    /// Whether one of these cells is such a half.
    fn has_halves(&self, line: i32, columns: Range<usize>) -> bool {
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER;
        let cells = &self.term.grid()[Line(line)][Column(columns.start)..Column(columns.end)];
        cells.iter().any(|cell| cell.flags.intersects(wide)) && { columns }
            .any(|column| self.takes_left(line, column))
    }
}
