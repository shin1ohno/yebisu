//! Plain text, a run at a time. Nearly all output is that, printed on cells
//! where nothing special is; one character after another costs five times more.

use super::{Observer, Pen, Tap, handler::columns, marks};
use alacritty_terminal::{
    index::Column,
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::StandardCharset,
};

const HALVES: Flags = Flags::WIDE_CHAR.union(Flags::WIDE_CHAR_SPACER);

/// Half a wide character, or marks and colours outside the cell itself.
fn is_special(cell: &Cell) -> bool {
    cell.flags.intersects(HALVES) || cell.extra.is_some()
}

/// Columns of a character that is printed and nothing else; 0 for any other.
fn width_of(character: char) -> usize {
    match character {
        ' '..='~' | '\u{2500}'..='\u{259f}' => 1,
        _ if character.is_control() => 0,
        _ => columns(character),
    }
}

impl<O: Observer> Tap<O> {
    /// Prints the start of `text` as printing its characters one by one would,
    /// and returns how many bytes it was. The last column and all that is special
    /// is left to that.
    pub(super) fn print_plain(&mut self, text: &str) -> usize {
        let columns = self.cols();
        let grid = self.term.grid();
        let cursor = &grid.cursor;
        let (line, column) = (cursor.point.line, cursor.point.column.0);
        let room = (columns - 1).saturating_sub(column);
        if room == 0
            || cursor.input_needs_wrap
            || self.term.mode().contains(TermMode::INSERT)
            || cursor.charsets[self.shadow.charset] != StandardCharset::Ascii
        {
            return 0;
        }
        // What stands there is reported when the first of it is about to go,
        // and only once: nothing below makes the cursor jump.
        let mut told = !O::OVERWRITE || (line.0, self.jumps) == self.reported;
        let mut lost = None;
        let origins = self.origins.is_some();
        let cells = &grid[line][Column(column)..Column(column + room)];
        let (mut end, mut used) = (0, 0);
        for character in text.chars() {
            let width = width_of(character);
            let Some(under) = cells.get(used..used + width).filter(|_| width > 0) else {
                break;
            };
            if under.iter().any(is_special) {
                break;
            }
            if !told {
                // The second half of a wide character is a blank.
                let mut new = std::iter::once(character).chain(std::iter::once(' '));
                told = under.iter().any(|cell| {
                    let new = new.next();
                    !matches!(cell.c, ' ' | '\t') && (origins || Some(cell.c) != new)
                });
                lost = told.then_some(end);
            }
            end += character.len_utf8();
            used += width;
        }
        let first = lost.unwrap_or(end);
        self.write_plain(&text[..first]);
        if lost.is_some() {
            self.overwrite(line.0);
            self.write_plain(&text[first..end]);
        }
        if let Some(last) = text[..end].chars().next_back() {
            self.shadow.preceding = Some(last);
        }
        end
    }

    /// Puts `text` on the cells from the cursor on, for which there is room.
    fn write_plain(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let grid = self.term.grid_mut();
        let mut new = grid.cursor.template.clone();
        let flags = new.flags;
        let pen = Pen::of(new.fg, new.bg);
        let (line, start) = (grid.cursor.point.line, grid.cursor.point.column.0);
        let room = grid[line].len();
        let cells = &mut grid[line][Column(start)..Column(room.min(start + text.len()))];
        let mut at = 0;
        if text.is_ascii() && new.extra.is_none() {
            for (cell, byte) in cells.iter_mut().zip(text.bytes()) {
                if let Some(origins) = &mut self.origins {
                    (new.fg, new.bg) = marks(origins.applied, pen);
                    origins.applied += 1;
                }
                // Neither has anything outside the cell itself.
                (cell.c, cell.flags) = (char::from(byte), flags);
                (cell.fg, cell.bg) = (new.fg, new.bg);
            }
            at = text.len();
            if let Some(origins) = &mut self.origins {
                origins.preceding = origins.applied - 1;
            }
        }
        for character in text[at..].chars() {
            if let Some(origins) = &mut self.origins {
                (new.fg, new.bg) = marks(origins.applied, pen);
                origins.preceding = origins.applied;
                origins.applied += character.len_utf8() as u64;
            }
            new.c = character;
            let wide = !character.is_ascii() && width_of(character) == 2;
            new.flags = if wide {
                flags | Flags::WIDE_CHAR
            } else {
                flags
            };
            cells[at].clone_from(&new);
            at += 1;
            if wide {
                new.c = ' ';
                new.flags = flags | Flags::WIDE_CHAR_SPACER;
                cells[at].clone_from(&new);
                at += 1;
            }
        }
        grid.cursor.point.column += at;
        self.printed();
    }
}
