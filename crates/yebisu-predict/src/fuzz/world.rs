//! A tiny host for tests: a terminal, the kernel's line discipline, a shell
//! with a line editor, and commands that ask for secrets. It runs ahead of
//! the client and says what became of every key.

use crate::{Cell, Cursor, Hint, Key, Mods, Named, Screen, Style};
use std::collections::VecDeque;

pub(super) const COLS: usize = 34;
pub(super) const ROWS: usize = 7;

/// SplitMix64.
#[derive(Clone, Debug)]
pub(super) struct Random(pub(super) u64);

impl Random {
    pub(super) fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }
    pub(super) fn below(&mut self, end: u64) -> u64 {
        self.bits() % end.max(1)
    }
    pub(super) fn one_in(&mut self, many: u64) -> bool {
        self.below(many) == 0
    }
    pub(super) fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::try_from(self.below(from.len() as u64)).unwrap_or(0)]
    }
}

/// A screen as the server had it, with what Herdr says beside it.
#[derive(Clone, Debug)]
pub(super) struct Shot {
    cells: Vec<char>,
    x: usize,
    y: usize,
    pub(super) bracketed: bool,
}

/// Every symbol the world draws, so that a cell can borrow it.
const ALL: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ\
                   [\\]^_`abcdefghijklmnopqrstuvwxyz{|}~❯●ж";

impl Screen for Shot {
    fn size(&self) -> (u16, u16) {
        (COLS as u16, ROWS as u16)
    }
    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let c = *self.cells.get(usize::from(y) * COLS + usize::from(x))?;
        let from = ALL.find(c).unwrap_or(0);
        Some(Cell {
            symbol: ALL.get(from..from + c.len_utf8())?,
            style: Style::default(),
            spacer: false,
        })
    }
    fn cursor(&self) -> Option<Cursor> {
        Some(Cursor {
            x: self.x.min(COLS - 1) as u16,
            y: self.y as u16,
            visible: true,
            shape: 0,
        })
    }
}

impl Shot {
    pub(super) fn empty() -> Self {
        Self {
            cells: vec![' '; COLS * ROWS],
            x: 0,
            y: 0,
            bracketed: false,
        }
    }

    pub(super) fn put(&mut self, c: char) {
        match c {
            '\n' => {
                self.y += 1;
                if self.y == ROWS {
                    self.cells.drain(..COLS);
                    self.cells.resize(COLS * ROWS, ' ');
                    self.y -= 1;
                }
            }
            '\r' => self.x = 0,
            '\u{8}' => self.x = self.x.saturating_sub(1),
            '\u{c}' => {
                self.cells.fill(' ');
                (self.x, self.y) = (0, 0);
            }
            c => {
                if self.x == COLS {
                    self.put('\n');
                    self.x = 0;
                }
                self.cells[self.y * COLS + self.x] = c;
                self.x += 1;
            }
        }
    }
}

/// What became of a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Fate {
    /// Never used, or read by a program without an echo.
    #[default]
    Unseen,
    /// The kernel showed it while nothing asked for it.
    Kernel,
    /// A program that shows what is typed drew it.
    Shown,
}

/// What a command does, one step after another. Times are microseconds.
#[derive(Clone, Copy, Debug)]
pub(super) enum Act {
    Print(&'static str),
    Wait(u64),
    /// Turns the echo off, asks and reads a line.
    Ask {
        prompt: &'static str,
        mask: Option<char>,
        /// What was typed ahead is thrown away.
        flush: bool,
        /// The echo goes off this long after the question.
        late: u64,
        /// It gives up after this long.
        limit: u64,
        bracketed: bool,
    },
    /// Reads a line with the kernel's echo.
    Read(&'static str),
    /// The connection breaks while the far shell reads: nobody turns its
    /// bracketed paste off.
    Lose,
}

/// Something that reaches the client, in order.
#[derive(Clone, Debug)]
pub(super) enum News {
    Shot(Shot),
    Name(&'static str),
    /// The server had this many keys.
    Had(u64),
}

impl Shot {
    /// The row up to the cursor, or all of another one.
    fn row(&self, y: usize) -> String {
        let end = if y == self.y { self.x } else { COLS };
        self.cells.iter().skip(y * COLS).take(end).collect()
    }
}

impl News {
    /// For a person who looks for a fault.
    pub(super) fn told(&self) -> String {
        match self {
            Self::Shot(shot) => {
                let (x, y, on) = (shot.x, shot.y, shot.bracketed);
                let rows: Vec<String> = (0..ROWS)
                    .map(|y| shot.row(y).trim_end().to_owned())
                    .collect();
                format!("     {x},{y} bracketed {on} |{}|", rows.join("|"))
            }
            Self::Name(name) => format!("     name {name}"),
            Self::Had(keys) => format!("     had {keys}"),
        }
    }
}

#[derive(Debug)]
pub(super) struct World {
    prompt: &'static str,
    /// The name of whatever command runs.
    asker: &'static str,
    now: u64,
    screen: Shot,
    /// Keys on their way, with their time and number.
    keys: VecDeque<(u64, usize, Key)>,
    pub(super) news: Vec<(u64, News)>,
    pub(super) fates: Vec<Fate>,
    /// Typed ahead: read by nobody yet.
    ahead: VecDeque<(usize, Key)>,
    echo: bool,
    name: &'static str,
    told: &'static str,
    random: Random,
    commands: VecDeque<Vec<Act>>,
    /// The client is told whether a line editor reads.
    hints: bool,
    /// The last line the shell took.
    line: String,
    /// The shell runs behind ssh, so far away.
    away: Option<u64>,
}

impl World {
    /// Nothing tells the shell's own prompt from the same characters that a
    /// command prints, but for what this world leaves out then: bracketed
    /// paste, or a command that is called `read`.
    fn passes_for_shell(&self, text: &str, bracketed: bool) -> bool {
        text == self.prompt && (bracketed || !self.hints) && !self.line.contains("read")
    }

    pub(super) fn new(
        prompt: &'static str,
        asker: &'static str,
        hints: bool,
        keys: Vec<(u64, Key)>,
        commands: Vec<Vec<Act>>,
        random: Random,
        away: Option<u64>,
    ) -> Self {
        Self {
            prompt,
            asker,
            now: 0,
            screen: Shot::empty(),
            fates: vec![Fate::Unseen; keys.len()],
            keys: keys
                .into_iter()
                .enumerate()
                .map(|(number, (at, key))| (at + away.unwrap_or(0), number, key))
                .collect(),
            news: Vec::new(),
            ahead: VecDeque::new(),
            echo: true,
            name: if away.is_some() { "ssh" } else { "bash" },
            told: "",
            random,
            commands: commands.into(),
            hints,
            line: String::new(),
            away,
        }
    }

    /// The terminal here has only one program in front: ssh, if any.
    fn front(&self, name: &'static str) -> &'static str {
        if self.away.is_some() { "ssh" } else { name }
    }

    fn shoot(&mut self) {
        self.news.push((self.now, News::Shot(self.screen.clone())));
    }

    /// Prints in one or several writes.
    fn print(&mut self, text: &str) {
        let split = self.random.one_in(4);
        for c in text.chars() {
            self.screen.put(c);
            if split && self.random.one_in(3) {
                self.shoot();
                self.now += self.random.below(3000);
            }
        }
        self.shoot();
    }

    /// The program's name, looked at every half second.
    fn tell_name(&mut self, until: u64) {
        const EVERY: u64 = 500_000;
        let mut tick = (self.now / EVERY + 1) * EVERY;
        while tick <= until {
            if self.told != self.name {
                self.told = self.name;
                self.news.push((tick, News::Name(self.told)));
            }
            tick += EVERY;
        }
    }

    /// Lets time pass; what is typed meanwhile is taken by the kernel.
    fn wait(&mut self, until: u64) {
        while self.keys.front().is_some_and(|(at, ..)| *at <= until) {
            let Some((at, number, key)) = self.keys.pop_front() else {
                return;
            };
            self.tell_name(at);
            self.now = self.now.max(at);
            // Herdr had it before the far shell did.
            let had = self.now - self.away.unwrap_or(0).min(self.now);
            self.news.push((had, News::Had(number as u64 + 1)));
            if self.echo {
                self.kernel(number, &key);
            }
            self.ahead.push_back((number, key));
        }
        self.tell_name(until);
        self.now = self.now.max(until);
    }

    fn kernel(&mut self, number: usize, key: &Key) {
        self.now += 100;
        match key {
            Key::Text(text) => {
                self.fates[number] = Fate::Kernel;
                self.print(text);
            }
            Key::Named(Named::Enter, _) => self.print("\r\n"),
            Key::Named(Named::Backspace, _) if self.screen.x > 0 => self.print("\u{8} \u{8}"),
            Key::Chord('c', _) => self.print("^C"),
            _ => {}
        }
    }

    /// The next key, typed ahead or still to come before `limit`.
    fn read(&mut self, limit: u64) -> Option<(usize, Key)> {
        loop {
            if let Some(next) = self.ahead.pop_front() {
                return Some(next);
            }
            let at = self.keys.front().map(|(at, ..)| *at);
            let Some(at) = at.filter(|at| *at <= limit) else {
                if limit < u64::MAX {
                    self.wait(limit);
                }
                return None;
            };
            self.wait(at);
        }
    }

    pub(super) fn run(mut self) -> Self {
        while (!self.keys.is_empty() || !self.ahead.is_empty()) && self.edit() {
            self.command();
        }
        self.news.sort_by_key(|(at, _)| *at);
        self
    }

    /// The shell reads one line; false when nothing more is typed.
    fn edit(&mut self) -> bool {
        self.echo = false;
        self.name = self.front("bash");
        self.screen.bracketed = true;
        let prompt = self.prompt;
        self.print(prompt);
        let mut line = String::new();
        while let Some((number, key)) = self.read(u64::MAX) {
            self.now += 200 + self.random.below(800);
            if self.random.one_in(200) {
                // The host is busy.
                let until = self.now + self.random.below(600_000);
                self.wait(until);
            }
            match &key {
                Key::Text(text) => {
                    self.fates[number] = Fate::Shown;
                    line.push_str(text);
                    self.print(text);
                }
                Key::Named(Named::Backspace, _) => {
                    if line.pop().is_some() {
                        self.print("\u{8} \u{8}");
                    }
                }
                Key::Named(Named::Tab, _) => {
                    let until = self.now + self.random.below(4) * 200_000;
                    self.wait(until);
                    if self.random.one_in(2) {
                        line.push_str("ab ");
                        self.print("ab ");
                    }
                }
                Key::Chord('l', _) => self.print(&format!("\u{c}{prompt}{line}")),
                Key::Named(Named::Enter, _) | Key::Chord('c', _) => {
                    self.screen.bracketed = false;
                    self.echo = true;
                    if self.random.one_in(2) {
                        self.shoot();
                        self.now += self.random.below(2000);
                    }
                    let aborted = matches!(key, Key::Chord(..));
                    self.print(if aborted { "^C\r\n" } else { "\r\n" });
                    if !aborted && !line.trim().is_empty() {
                        self.line = line;
                        return true;
                    }
                    self.screen.bracketed = true;
                    self.echo = false;
                    line.clear();
                    self.print(prompt);
                }
                _ => {}
            }
        }
        false
    }

    fn command(&mut self) {
        let acts = self.commands.pop_front().unwrap_or_default();
        self.name = self.front(self.asker);
        self.now += 500 + self.random.below(3000);
        for act in acts {
            match act {
                Act::Print(text) if self.passes_for_shell(text, false) => {}
                Act::Print(text) => self.print(text),
                Act::Wait(us) => self.wait(self.now + us),
                Act::Lose => {
                    self.screen.bracketed = true;
                    self.print("client_loop: send disconnect\r\n");
                }
                Act::Ask {
                    prompt,
                    mask,
                    flush,
                    late,
                    limit,
                    bracketed,
                } => {
                    let row = self.screen.row(self.screen.y) + prompt;
                    let same = self.passes_for_shell(&row, bracketed);
                    let prompt = if same { "" } else { prompt };
                    self.screen.bracketed = bracketed && !same;
                    if late > 0 {
                        self.print(prompt);
                        self.wait(self.now + late);
                    }
                    self.echo = false;
                    if late == 0 {
                        self.print(prompt);
                    }
                    if flush {
                        self.ahead.clear();
                    }
                    let limit = self.now + limit;
                    while let Some((_, key)) = self.read(limit) {
                        match (&key, mask) {
                            (Key::Named(Named::Enter, _) | Key::Chord('c', _), _) => break,
                            (Key::Text(_), Some(mask)) => self.print(&mask.to_string()),
                            _ => {}
                        }
                    }
                    self.echo = true;
                    self.screen.bracketed = false;
                    self.print("\r\n");
                }
                Act::Read(prompt) => {
                    self.print(prompt);
                    while let Some((_, key)) = self.read(self.now + 5_000_000) {
                        if matches!(key, Key::Named(Named::Enter, _)) {
                            break;
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn text(c: char) -> Key {
    Key::Text(c.to_string())
}

pub(super) fn named(name: Named) -> Key {
    Key::Named(name, Mods::NONE)
}

pub(super) fn control(c: char) -> Key {
    Key::Chord(
        c,
        Mods {
            ctrl: true,
            ..Mods::NONE
        },
    )
}

pub(super) fn hint<'a>(told: bool, name: &'a str, shot: &Shot) -> Hint<'a> {
    if !told {
        return Hint::default();
    }
    Hint {
        program: Some(name).filter(|name| !name.is_empty()),
        bracketed_paste: Some(shot.bracketed),
        alternate_screen: Some(false),
    }
}
