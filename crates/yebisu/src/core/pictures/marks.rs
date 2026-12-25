//! What pictures leave in the emulator's grid, so that the grid itself moves
//! them: scrolling, scroll regions, reflow, clearing and the alternate screen
//! need no second bookkeeping.
//!
//! - A mark: three characters without width, added to the first cell a
//!   picture covers in each of its rows. They name the mark by number, and
//!   are taken out of every cell before anyone else sees it.
//! - The protocol's own Unicode placeholders (`U=1`): cells a program prints
//!   where its picture goes.
//!
//! A program can print either itself. That only moves its own pictures within
//! its own terminal.
use sheprd_client::protocol::CellData;

/// Code points without a character and without width; each of the three digits
/// has 1,024 of its own.
const DIGITS: [u32; 3] = [0xe0200, 0xe0600, 0xe0a00];
const BASE: u32 = 1024;
/// How many marks there are before their numbers are used again.
pub(super) const MARKS: u32 = BASE * BASE * BASE;
/// The bytes of a mark, and of the shortest symbol carrying one.
const MARK_BYTES: usize = 12;

const PLACEHOLDER: char = '\u{10eeee}';

/// The combining characters that number a placeholder's row and column, as
/// runs of (first, count): kitty's `rowcolumn-diacritics.txt`.
const NUMBERS: &[(u32, u32)] = &[
    (0x0305, 1),
    (0x030d, 2),
    (0x0310, 1),
    (0x0312, 1),
    (0x033d, 3),
    (0x0346, 1),
    (0x034a, 3),
    (0x0350, 3),
    (0x0357, 1),
    (0x035b, 1),
    (0x0363, 13),
    (0x0483, 5),
    (0x0592, 4),
    (0x0597, 3),
    (0x059c, 6),
    (0x05a8, 2),
    (0x05ab, 2),
    (0x05af, 1),
    (0x05c4, 1),
    (0x0610, 8),
    (0x0657, 5),
    (0x065d, 2),
    (0x06d6, 7),
    (0x06df, 4),
    (0x06e4, 1),
    (0x06e7, 2),
    (0x06eb, 2),
    (0x0730, 1),
    (0x0732, 2),
    (0x0735, 2),
    (0x073a, 1),
    (0x073d, 1),
    (0x073f, 3),
    (0x0743, 1),
    (0x0745, 1),
    (0x0747, 1),
    (0x0749, 2),
    (0x07eb, 7),
    (0x07f3, 1),
    (0x0816, 4),
    (0x081b, 9),
    (0x0825, 3),
    (0x0829, 5),
    (0x0951, 1),
    (0x0953, 2),
    (0x0f82, 2),
    (0x0f86, 2),
    (0x135d, 3),
    (0x17dd, 1),
    (0x193a, 1),
    (0x1a17, 1),
    (0x1a75, 8),
    (0x1b6b, 1),
    (0x1b6d, 7),
    (0x1cd0, 3),
    (0x1cda, 2),
    (0x1ce0, 1),
    (0x1dc0, 2),
    (0x1dc3, 7),
    (0x1dcb, 2),
    (0x1dd1, 22),
    (0x1dfe, 1),
    (0x20d0, 2),
    (0x20d4, 4),
    (0x20db, 2),
    (0x20e1, 1),
    (0x20e7, 1),
    (0x20e9, 1),
    (0x20f0, 1),
    (0x2cef, 3),
    (0x2de0, 32),
    (0xa66f, 1),
    (0xa67c, 2),
    (0xa6f0, 2),
    (0xa8e0, 18),
    (0xaab0, 1),
    (0xaab2, 2),
    (0xaab7, 2),
    (0xaabe, 2),
    (0xaac1, 1),
    (0xfe20, 7),
    (0x10a0f, 1),
    (0x10a38, 1),
    (0x1d185, 5),
    (0x1d1aa, 4),
    (0x1d242, 3),
];

fn number(mark: char) -> Option<u32> {
    let mark = mark as u32;
    let mut before = 0;
    for (first, count) in NUMBERS {
        if (*first..first + count).contains(&mark) {
            return Some(before + mark - first);
        }
        before += count;
    }
    None
}

/// Adds mark `id` to `output`, as the emulator is to read it.
pub(super) fn write(id: u32, output: &mut Vec<u8>) {
    let digits = [id / (BASE * BASE) % BASE, id / BASE % BASE, id % BASE];
    for (digit, first) in digits.into_iter().zip(DIGITS) {
        if let Some(mark) = char::from_u32(first + digit) {
            output.extend_from_slice(mark.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
}

fn digit(mark: char) -> Option<(usize, u32)> {
    let mark = mark as u32;
    DIGITS
        .iter()
        .position(|first| (*first..first + BASE).contains(&mark))
        .map(|place| (place, mark - DIGITS[place]))
}

/// The mark a cell's symbol carries; the newest when there are several.
pub(super) fn of(symbol: &str) -> Option<u32> {
    if symbol.len() < MARK_BYTES {
        return None;
    }
    let mut digits = symbol.chars().rev().filter_map(digit);
    let ((2, low), (1, middle), (0, high)) = (digits.next()?, digits.next()?, digits.next()?)
    else {
        return None;
    };
    Some((high * BASE + middle) * BASE + low)
}

/// One placeholder cell. A number the program left out follows from the cell
/// before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Holder {
    pub(super) column: u16,
    /// The low bits of the image's id, from the text colour.
    pub(super) image: u32,
    pub(super) row: Option<u32>,
    pub(super) col: Option<u32>,
    pub(super) high: Option<u32>,
}

/// What one row of cells says of pictures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Row {
    pub(super) marks: Vec<(u16, u32)>,
    pub(super) holders: Vec<Holder>,
}

fn holder(column: u16, cell: &CellData) -> Option<Holder> {
    let mut rest = cell.symbol.strip_prefix(PLACEHOLDER)?.chars().map(number);
    let image = match cell.fg >> 24 {
        2 => cell.fg & 0x00ff_ffff,
        1 => cell.fg & 0xff,
        _ => (cell.fg & 0xff).saturating_sub(1),
    };
    let mut next = || rest.next().flatten();
    Some(Holder {
        column,
        image,
        row: next(),
        col: next(),
        high: next(),
    })
}

/// Takes the marks out of one row and shows placeholders as blanks.
pub(super) fn take(cells: &mut [CellData]) -> Row {
    let mut row = Row::default();
    for (column, cell) in cells.iter_mut().enumerate() {
        let column = u16::try_from(column).unwrap_or(u16::MAX);
        if let Some(id) = of(&cell.symbol) {
            row.marks.push((column, id));
        }
        if cell.symbol.len() > MARK_BYTES {
            cell.symbol.retain(|c| digit(c).is_none());
        }
        if let Some(holder) = holder(column, cell) {
            row.holders.push(holder);
            cell.symbol.clear();
            cell.symbol.push(' ');
        }
    }
    row
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
