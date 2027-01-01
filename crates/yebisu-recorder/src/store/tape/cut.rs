//! Cuts output into events that hold less than a screen of lines each, so that
//! every line that ran through stands on the screen after one of them. Without
//! this it could be neither shown nor proven.

/// Bytes of one event: a program can draw several screens without a line feed.
const MOST: usize = 4 << 10;
/// A sequence is not cut below this: an image can be one.
const LONGEST: usize = 1 << 20;

/// Where in a sequence the last output ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    /// Bytes that are missing of a character.
    Character(u8),
    Escape,
    /// ESC and a byte that wants one more.
    Charset,
    /// A control sequence, and its first number.
    Control(u16, bool),
    /// A title, a link, an image: up to BEL or ESC \.
    Text,
    TextEscape,
}

#[derive(Default)]
pub(super) struct Cutter {
    state: State,
    /// Cells used in the row, at least.
    cells: usize,
    /// Rows that the line under the cursor has above it.
    above: usize,
}

impl Cutter {
    /// The ends of the parts, the last of them the end of `bytes`. A part ends
    /// between two characters and never inside a sequence.
    pub fn cut(&mut self, bytes: &[u8], (cols, rows): (u16, u16)) -> Vec<usize> {
        let most = usize::from(rows).saturating_sub(1).max(1);
        let cols = usize::from(cols).max(1);
        let mut ends = Vec::new();
        // A line that was begun before has to be seen whole, too.
        let begun = |above: usize| above.min(most - 1);
        let (mut start, mut used) = (0, begun(self.above));
        for (at, byte) in bytes.iter().enumerate() {
            let whole = self.state == State::Ground && (used >= most || at - start >= MOST);
            if whole || at - start >= LONGEST {
                ends.push(at);
                (start, used) = (at, begun(self.above));
            }
            used += self.take(*byte, cols);
        }
        ends.push(bytes.len());
        ends
    }

    /// Rows that this byte may push off the screen.
    fn take(&mut self, byte: u8, cols: usize) -> usize {
        let (state, rows) = match (self.state, byte) {
            (State::Character(left), 0x80..=0xbf) if left > 1 => (State::Character(left - 1), 0),
            (State::Character(_), 0x80..=0xbf) => (State::Ground, 0),
            (State::Text, 0x07) => (State::Ground, 0),
            (State::Text, 0x1b) => (State::TextEscape, 0),
            (State::Text, 0x18 | 0x1a) => (State::Ground, 0),
            (State::Text, _) => (State::Text, 0),
            (State::TextEscape, b'\\') => (State::Ground, 0),
            // Whatever is no end of the text begins a sequence of its own.
            (State::Escape | State::TextEscape, _) => match byte {
                b'[' => (State::Control(0, false), 0),
                b']' | b'P' | b'X' | b'^' | b'_' => (State::Text, 0),
                0x20..=0x2f => (State::Charset, 0),
                b'D' | b'E' | b'M' => (State::Ground, 1),
                0x1b => (State::Escape, 0),
                _ => (State::Ground, 0),
            },
            (State::Charset, 0x20..=0x2f) => (State::Charset, 0),
            (State::Charset, _) => (State::Ground, 0),
            (State::Control(number, over), 0x20..=0x3f) => match byte {
                b'0'..=b'9' if !over => {
                    let digit = u16::from(byte - b'0');
                    let number = number.saturating_mul(10).saturating_add(digit);
                    (State::Control(number, false), 0)
                }
                _ => (State::Control(number, true), 0),
            },
            // Scrolls, and lines put in or taken out.
            (State::Control(number, _), b'S' | b'T' | b'L' | b'M') => {
                (State::Ground, usize::from(number.max(1)))
            }
            (State::Control(..), 0x40..=0x7e | 0x18 | 0x1a) => (State::Ground, 0),
            (State::Control(..), 0x1b) => (State::Escape, 0),
            // The terminal obeys a line feed inside a sequence, too.
            (state @ State::Control(..), 0x0a..=0x0c) => (state, 1),
            (state @ State::Control(..), _) => (state, 0),
            (State::Ground | State::Character(_), _) => return self.show(byte, cols),
        };
        self.state = state;
        rows
    }

    /// A byte outside of any sequence.
    fn show(&mut self, byte: u8, cols: usize) -> usize {
        self.state = State::Ground;
        let cells = match byte {
            0x0a..=0x0c => {
                self.above = 0;
                return 1;
            }
            b'\r' => {
                self.cells = 0;
                return 0;
            }
            0x1b => {
                self.state = State::Escape;
                return 0;
            }
            // To the next stop, at most.
            b'\t' => 8,
            0x00..=0x1f | 0x7f..=0xbf => return 0,
            0x20..=0x7e => 1,
            0xc0..=0xdf => {
                self.state = State::Character(1);
                1
            }
            // It may be a wide one.
            0xe0..=0xef => {
                self.state = State::Character(2);
                2
            }
            0xf0..=0xff => {
                self.state = State::Character(3);
                2
            }
        };
        self.cells += cells;
        if self.cells <= cols {
            return 0;
        }
        self.cells = cells;
        self.above += 1;
        1
    }
}

#[cfg(test)]
#[path = "cut_tests.rs"]
mod tests;
