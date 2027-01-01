//! `edit`: one buffer, a normal and an insert mode as in vi, and the mode on
//! the first row. On the last one the session's card would lie over what it
//! asks the owner to look at.
use super::super::line::shown;
use unicode_width::UnicodeWidthChar;
use yebisu_check::event::Received;

/// The alternate screen on and off.
pub(super) const ENTER: &str = "\x1b[?1049h";
pub(super) const LEAVE: &str = "\x1b[0 q\x1b[?1049l";

pub(super) struct Editor {
    text: Vec<Vec<char>>,
    row: usize,
    column: usize,
    insert: bool,
    /// The typed `:` command.
    command: Option<String>,
    /// The last keys that are no text, as they arrived.
    chords: Vec<String>,
}

/// As many as the first row has room for on any iPad.
const CHORDS: usize = 6;

impl Default for Editor {
    fn default() -> Self {
        Self {
            text: vec![Vec::new()],
            row: 0,
            column: 0,
            insert: false,
            command: None,
            chords: Vec::new(),
        }
    }
}

impl Editor {
    /// Takes one input and draws; `true` once the editor ended.
    pub(super) fn input(
        &mut self,
        what: &Received,
        cols: u16,
        rows: u16,
        out: &mut String,
    ) -> bool {
        let done = match what {
            Received::Text(text) | Received::Paste(text) => {
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                text.chars().any(|c| match c {
                    '\n' => self.key("enter"),
                    c => self.character(c),
                })
            }
            Received::Key { chord, .. } if chord == "space" => self.character(' '),
            Received::Key { chord, .. } => {
                let mut one = chord.chars();
                match (one.next(), one.next()) {
                    (Some(c), None) => self.character(c),
                    _ => {
                        self.chords.push(chord.clone());
                        let old = self.chords.len().saturating_sub(CHORDS);
                        self.chords.drain(..old);
                        self.key(chord)
                    }
                }
            }
            Received::Image { .. } | Received::Raw(_) => false,
        };
        if done {
            out.push_str(LEAVE);
        } else {
            self.draw(cols, rows, out);
        }
        done
    }

    fn line(&mut self) -> &mut Vec<char> {
        // Every move keeps `row` inside the text.
        &mut self.text[self.row]
    }

    fn character(&mut self, c: char) -> bool {
        if let Some(command) = &mut self.command {
            command.push(c);
        } else if self.insert {
            let column = self.column;
            self.line().insert(column, c);
            self.column += 1;
        } else {
            match c {
                'i' => self.insert = true,
                'a' => {
                    self.insert = true;
                    self.column = (self.column + 1).min(self.line().len());
                }
                'o' => {
                    self.insert = true;
                    self.row += 1;
                    self.text.insert(self.row, Vec::new());
                    self.column = 0;
                }
                'x' if self.column < self.line().len() => {
                    let column = self.column;
                    self.line().remove(column);
                }
                'h' => return self.key("left"),
                'j' => return self.key("down"),
                'k' => return self.key("up"),
                'l' => return self.key("right"),
                ':' => self.command = Some(String::new()),
                'q' => return true,
                _ => {}
            }
        }
        false
    }

    fn key(&mut self, chord: &str) -> bool {
        if let Some(command) = &mut self.command {
            match chord {
                "enter" => return self.command.take().is_some_and(|c| c.contains('q')),
                "escape" => self.command = None,
                "backspace" => {
                    command.pop();
                }
                _ => {}
            }
            return false;
        }
        match chord {
            "escape" => {
                if self.insert {
                    self.column = self.column.saturating_sub(1);
                }
                self.insert = false;
            }
            "ctrl-c" if !self.insert => return true,
            "ctrl-c" => self.insert = false,
            "enter" if self.insert => {
                let column = self.column;
                let rest = self.line().split_off(column);
                self.row += 1;
                self.text.insert(self.row, rest);
                self.column = 0;
            }
            "enter" | "down" => self.row = (self.row + 1).min(self.text.len() - 1),
            "up" => self.row = self.row.saturating_sub(1),
            "left" => self.column = self.column.saturating_sub(1),
            "right" => self.column += 1,
            "home" => self.column = 0,
            "end" => self.column = usize::MAX,
            "backspace" if self.insert && self.column > 0 => {
                self.column -= 1;
                let column = self.column;
                self.line().remove(column);
            }
            "backspace" if self.insert && self.row > 0 => {
                let rest = self.text.remove(self.row);
                self.row -= 1;
                self.column = self.line().len();
                self.line().extend(rest);
            }
            _ => {}
        }
        self.column = self.column.min(self.line().len());
        false
    }

    pub(super) fn draw(&mut self, cols: u16, rows: u16, out: &mut String) {
        let cols = usize::from(cols).max(2);
        let lines = usize::from(rows).max(2) - 1;
        let top = (self.row + 1).saturating_sub(lines);
        // A line longer than the screen moves left until the cursor shows,
        // with room for a wide character under it.
        let before = &self.text[self.row][..self.column];
        let (mut left, mut column) = (before.len(), 0);
        while let Some(c) = left.checked_sub(1).map(|index| before[index]) {
            let wider = column + width(&[c]);
            if wider + 2 > cols {
                break;
            }
            (left, column) = (left - 1, wider);
        }
        out.push_str("\x1b[H");
        out.push_str(&match &self.command {
            Some(command) => format!(":{command}\x1b[K"),
            None if self.insert => "\x1b[7m-- INSERT --\x1b[0m\x1b[K".to_owned(),
            // The help would take a second row.
            None if cols < 36 => "\x1b[7mNORMAL\x1b[0m\x1b[K".to_owned(),
            None => "\x1b[7mNORMAL\x1b[0m  i 入力  Esc 戻る  q 終わり\x1b[K".to_owned(),
        });
        let chords = self.chords.join(" ");
        // At the right edge, where neither mode has text.
        if self.command.is_none() && !chords.is_empty() && chords.len() + 40 <= cols {
            let column = cols - chords.len() + 1;
            out.push_str(&format!("\x1b[{column}G{chords}"));
        }
        for index in top..top + lines {
            out.push_str("\r\n");
            match self.text.get(index) {
                Some(line) => {
                    let mut room = cols;
                    for c in line.iter().skip(left) {
                        let needed = width(&[*c]);
                        if needed > room {
                            break;
                        }
                        room -= needed;
                        out.push_str(&shown(*c));
                    }
                }
                None => out.push('~'),
            }
            out.push_str("\x1b[K");
        }
        let (row, column) = match &self.command {
            Some(command) => (1, width(&command.chars().collect::<Vec<_>>()) + 2),
            None => (self.row - top + 2, column + 1),
        };
        if self.command.is_none() {
            let shape = if self.insert { 6 } else { 2 };
            out.push_str(&format!("\x1b[{shape} q"));
        }
        out.push_str(&format!("\x1b[{row};{column}H"));
    }
}

fn width(chars: &[char]) -> usize {
    chars
        .iter()
        .map(|c| {
            shown(*c)
                .chars()
                .filter_map(UnicodeWidthChar::width)
                .sum::<usize>()
        })
        .sum()
}
