//! The edited line of the practice shell and where it lies on the screen.
use unicode_width::UnicodeWidthChar;

/// The text being edited and the cursor in it, in characters.
#[derive(Default)]
pub(super) struct Line {
    pub(super) chars: Vec<char>,
    pub(super) cursor: usize,
}

impl Line {
    pub(super) fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }
    pub(super) fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub(super) fn insert(&mut self, text: &str) {
        let before = self.chars.len();
        self.chars.splice(self.cursor..self.cursor, text.chars());
        self.cursor += self.chars.len() - before;
    }

    /// Edits on `chord` as a shell does. `false` when it is no editing key.
    pub(super) fn edit(&mut self, chord: &str) -> bool {
        match chord {
            "left" | "ctrl-b" => self.cursor = self.cursor.saturating_sub(1),
            "right" | "ctrl-f" => self.cursor = (self.cursor + 1).min(self.chars.len()),
            "home" | "ctrl-a" => self.cursor = 0,
            "end" | "ctrl-e" => self.cursor = self.chars.len(),
            "backspace" | "ctrl-h" => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.chars.remove(self.cursor);
                }
            }
            "delete" => {
                if self.cursor < self.chars.len() {
                    self.chars.remove(self.cursor);
                }
            }
            "ctrl-u" => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            "ctrl-k" => self.chars.truncate(self.cursor),
            "ctrl-w" | "alt-backspace" => {
                let word = word_start(&self.chars[..self.cursor]);
                self.chars.drain(word..self.cursor);
                self.cursor = word;
            }
            _ => return false,
        }
        true
    }
}

/// Where the last word of `chars` begins.
pub(super) fn word_start(chars: &[char]) -> usize {
    let end = chars.iter().rposition(|c| !c.is_whitespace());
    let word = end.and_then(|end| chars[..end].iter().rposition(|c| c.is_whitespace()));
    match (end, word) {
        (None, _) | (_, None) => 0,
        (_, Some(blank)) => blank + 1,
    }
}

/// `c` as a line shows it: a control character in caret notation.
pub(super) fn shown(c: char) -> String {
    match c {
        '\u{7f}' => "^?".to_owned(),
        c if c.is_ascii_control() => {
            format!("^{}", char::from_u32(u32::from(c) + 0x40).unwrap_or('?'))
        }
        c => c.to_string(),
    }
}

/// Counts the rows and columns text takes, as a terminal wraps it.
pub(super) struct Place {
    cols: usize,
    pub(super) row: usize,
    pub(super) column: usize,
}

impl Place {
    pub(super) fn new(cols: u16) -> Self {
        Self {
            cols: usize::from(cols).max(2),
            row: 0,
            column: 0,
        }
    }
    pub(super) fn after(mut self, text: &str) -> Self {
        for width in text.chars().filter_map(UnicodeWidthChar::width) {
            if width > 0 {
                self.make_room(width);
                self.column += width;
            }
        }
        self
    }
    /// The place where the next character, `width` columns wide, goes.
    pub(super) fn before(mut self, width: usize) -> Self {
        self.make_room(width);
        self
    }
    /// A character that does not fit on the row starts the next one.
    fn make_room(&mut self, width: usize) {
        if self.column + width > self.cols {
            self.row += 1;
            self.column = 0;
        }
    }
}
