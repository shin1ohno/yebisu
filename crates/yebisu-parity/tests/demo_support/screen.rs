//! A screen that understands only what the demo may send. Anything else is
//! an error, so a sequence that a real terminal could read differently fails
//! the test.
use unicode_width::UnicodeWidthChar;

pub struct Screen {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<String>>,
    pub history: Vec<String>,
    x: usize,
    y: usize,
    wrap: bool,
    pub bracketed: bool,
    rest: Vec<u8>,
}

impl Screen {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            grid: vec![vec![" ".to_owned(); cols]; rows],
            history: Vec::new(),
            x: 0,
            y: 0,
            wrap: false,
            bracketed: false,
            rest: Vec::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.rest.extend_from_slice(bytes);
        let text = match std::str::from_utf8(&self.rest) {
            Ok(text) => text.to_owned(),
            Err(error) => {
                if error.error_len().is_some() {
                    return Err("the demo sent bytes that are not UTF-8".into());
                }
                String::from_utf8_lossy(&self.rest[..error.valid_up_to()]).into_owned()
            }
        };
        let mut used = 0;
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            if c != '\x1b' {
                self.put(c)?;
                used = at + c.len_utf8();
                continue;
            }
            let Some(end) = text[at + 1..].find(|c: char| c.is_ascii_alphabetic()) else {
                break;
            };
            let end = at + 1 + end;
            self.control(&text[at + 1..=end])?;
            used = end + 1;
            while chars.peek().is_some_and(|(next, _)| *next <= end) {
                chars.next();
            }
        }
        self.rest.drain(..used);
        Ok(())
    }

    fn put(&mut self, c: char) -> Result<(), String> {
        match c {
            '\r' => {
                self.x = 0;
                self.wrap = false;
            }
            '\n' => {
                self.wrap = false;
                self.down();
            }
            c if c.is_control() => return Err(format!("control character {c:?}")),
            c => {
                let width = c.width().unwrap_or(0);
                if width == 0 {
                    let x = if self.wrap {
                        self.x
                    } else {
                        self.x.saturating_sub(1)
                    };
                    self.grid[self.y][x].push(c);
                    return Ok(());
                }
                if self.wrap || self.x + width > self.cols {
                    self.x = 0;
                    self.wrap = false;
                    self.down();
                }
                self.grid[self.y][self.x] = c.to_string();
                for extra in 1..width.min(self.cols) {
                    self.grid[self.y][self.x + extra] = String::new();
                }
                self.x += width;
                if self.x >= self.cols {
                    self.x = self.cols - 1;
                    self.wrap = true;
                }
            }
        }
        Ok(())
    }

    fn down(&mut self) {
        if self.y + 1 < self.rows {
            self.y += 1;
            return;
        }
        let top = self.grid.remove(0);
        self.history.push(top.concat().trim_end().to_owned());
        self.grid.push(vec![" ".to_owned(); self.cols]);
    }

    fn control(&mut self, sequence: &str) -> Result<(), String> {
        let blank = " ".to_owned();
        match sequence {
            "[H" => (self.x, self.y, self.wrap) = (0, 0, false),
            "[2J" => self.grid.iter_mut().for_each(|row| row.fill(blank.clone())),
            "[3J" => self.history.clear(),
            "[J" => {
                self.grid[self.y][self.x..].fill(blank.clone());
                self.grid[self.y + 1..]
                    .iter_mut()
                    .for_each(|row| row.fill(blank.clone()));
            }
            "[?2004h" => self.bracketed = true,
            "[?25h" => {}
            other => {
                let digits = other
                    .strip_prefix('[')
                    .ok_or_else(|| format!("escape {other:?}"))?;
                let (digits, last) = digits.split_at(digits.len() - 1);
                let count: usize = digits.parse().map_err(|_| format!("escape {other:?}"))?;
                match last {
                    "m" if [0, 1, 2, 31, 32, 33, 36].contains(&count) => {}
                    "A" if count > 0 => {
                        self.y = self.y.saturating_sub(count);
                        self.wrap = false;
                    }
                    _ => return Err(format!("escape {other:?}")),
                }
            }
        }
        Ok(())
    }

    /// The rows from the top to the last one with something on it.
    pub fn text(&self) -> Vec<String> {
        let mut rows: Vec<String> = self
            .grid
            .iter()
            .map(|row| row.concat().trim_end().to_owned())
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    /// The column and row of the cursor.
    pub fn cursor(&self) -> (usize, usize) {
        (self.x, self.y)
    }

    pub fn contains(&self, text: &str) -> bool {
        self.text().join("\n").contains(text)
    }
}
