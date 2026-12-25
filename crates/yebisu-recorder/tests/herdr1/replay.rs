//! A recording in memory, and an emulator that replays it.

use alacritty_terminal::{
    Term,
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, cell::Flags},
    vte::ansi::Processor,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use yebisu_recall::model::{Event, Gap, Moment, Record, TerminalUid};
use yebisu_recorder::{
    Error, Result,
    capture::{Known, Sink},
};

pub type Entry = (Moment, Event);

#[derive(Default)]
pub struct Store {
    pub terminals: BTreeMap<TerminalUid, Vec<Entry>>,
    pub ended: Vec<TerminalUid>,
    /// What an earlier recorder left.
    pub known: BTreeMap<TerminalUid, Known>,
    /// Refuses this many of the next events.
    pub refuse: usize,
}

#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<Store>>);

impl Memory {
    pub fn lock(&self) -> MutexGuard<'_, Store> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The recording of the pane that has this workspace name.
    pub fn of(&self, workspace: &str) -> Vec<Entry> {
        self.all(workspace).into_iter().flatten().collect()
    }

    /// Every recording of that workspace, in the order they began.
    pub fn all(&self, workspace: &str) -> Vec<Vec<Entry>> {
        let store = self.lock();
        let mut found: Vec<Vec<Entry>> = store
            .terminals
            .values()
            .filter(|entries| record(entries).is_some_and(|record| record.session == workspace))
            .cloned()
            .collect();
        found.sort_by_key(|entries| entries.first().map(|(at, _)| *at));
        found
    }
}

pub fn record(entries: &[Entry]) -> Option<&Record> {
    entries.iter().rev().find_map(|(_, event)| match event {
        Event::Record(record) => Some(&**record),
        _ => None,
    })
}

pub fn gaps(entries: &[Entry]) -> Vec<Gap> {
    let gaps = entries.iter().filter_map(|(_, event)| match event {
        Event::Gap(gap) => Some(*gap),
        _ => None,
    });
    gaps.collect()
}

pub fn bytes(entries: &[Entry]) -> usize {
    let bytes = entries.iter().map(|(_, event)| match event {
        Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.len(),
        _ => 0,
    });
    bytes.sum()
}

impl Sink for Memory {
    fn known(&mut self, uid: TerminalUid) -> Result<Option<Known>> {
        Ok(self.lock().known.get(&uid).cloned())
    }

    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> Result<()> {
        let mut store = self.lock();
        if store.refuse > 0 {
            store.refuse -= 1;
            return Err(Error::Protocol("test event"));
        }
        store.terminals.entry(uid).or_default().push((at, event));
        Ok(())
    }

    fn ended(&mut self, uid: TerminalUid) -> Result<()> {
        self.lock().ended.push(uid);
        Ok(())
    }
}

struct Size(usize, usize);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

/// An emulator with a long history.
pub struct Player {
    term: Term<VoidListener>,
    parser: Processor,
    /// Lines that scrolled out before the last fresh drawing.
    past: Vec<String>,
    size: (u16, u16),
}

impl Player {
    pub fn new(cols: u16, rows: u16) -> Self {
        let config = Config {
            scrolling_history: 1_000_000,
            ..Config::default()
        };
        let size = Size(cols.into(), rows.into());
        Self {
            term: Term::new(config, &size, VoidListener),
            parser: Processor::new(),
            past: Vec::new(),
            size: (cols, rows),
        }
    }

    pub fn play(entries: &[Entry]) -> Self {
        let mut player = Self::new(80, 24);
        for (_, event) in entries {
            player.event(event);
        }
        player
    }

    pub fn event(&mut self, event: &Event) {
        match event {
            // A drawing of the whole screen follows a new size.
            Event::Size { cols, rows } => self.restart(*cols, *rows),
            Event::Paint { bytes, .. } => {
                self.restart(self.size.0, self.size.1);
                self.feed(bytes);
            }
            Event::Output(bytes) => self.feed(bytes),
            _ => {}
        }
    }

    /// What scrolled out is history for good. The rows of the screen are not:
    /// the next drawing may well show them again.
    fn restart(&mut self, cols: u16, rows: u16) {
        let mut past = std::mem::take(&mut self.past);
        past.extend(self.between(-self.above(), 0));
        *self = Self::new(cols, rows);
        self.past = past;
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    fn row(&self, line: i32) -> (String, bool) {
        let row = &self.term.grid()[Line(line)];
        let mut text = String::new();
        let mut wraps = false;
        for column in 0..usize::from(self.size.0) {
            let cell = &row[Column(column)];
            wraps |= cell.flags.contains(Flags::WRAPLINE);
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(cell.c);
            text.extend(cell.zerowidth().into_iter().flatten());
        }
        (text, wraps)
    }

    fn above(&self) -> i32 {
        i32::try_from(self.term.grid().history_size()).unwrap_or(i32::MAX)
    }

    /// Every line of the history and the screen, soft wraps joined.
    pub fn lines(&self) -> Vec<String> {
        self.between(-self.above(), self.size.1.into())
    }

    fn between(&self, from: i32, to: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for at in from..to {
            let (text, wraps) = self.row(at);
            line.push_str(&text);
            if !wraps {
                lines.push(line.trim_end().to_owned());
                line.clear();
            }
        }
        lines
    }

    /// Every line that ever scrolled out, and the last screen.
    pub fn everything(&self) -> Vec<String> {
        let mut lines = self.past.clone();
        lines.extend(self.lines());
        lines
    }

    pub fn screen(&self) -> Vec<String> {
        (0..i32::from(self.size.1))
            .map(|at| self.row(at).0.trim_end().to_owned())
            .collect()
    }

    /// The cells of the screen with their colours, for an exact comparison.
    pub fn cells(&self) -> Vec<String> {
        let grid = self.term.grid();
        let mut cells = Vec::new();
        for line in 0..i32::from(self.size.1) {
            for column in 0..usize::from(self.size.0) {
                let cell = &grid[Line(line)][Column(column)];
                let flags = cell.flags - Flags::WRAPLINE - Flags::LEADING_WIDE_CHAR_SPACER;
                let marks: String = cell.zerowidth().into_iter().flatten().collect();
                // The colour of a letter that is not there cannot be seen.
                let fg = (cell.c != ' ' || !flags.is_empty()).then_some(cell.fg);
                cells.push(format!(
                    "{line},{column} {:?}{marks} {fg:?} {:?} {flags:?}",
                    cell.c, cell.bg
                ));
            }
        }
        cells
    }

    /// The screen that an ANSI answer of `pane.read` shows, drawn row by row.
    pub fn of_answer(answer: &str, cols: u16, rows: u16) -> Self {
        let mut player = Self::new(cols, rows);
        player.feed(b"\x1b[?7l");
        for (at, row) in answer.split("\r\n").enumerate() {
            player.feed(format!("\x1b[{};1H{row}", at + 1).as_bytes());
        }
        player
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }
}
