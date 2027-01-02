//! One pane of a practice host: a shell and the terminal it runs in. Every
//! call returns what the program printed, which the terminal has read.
use super::{arrange::Greeting, screen::Screen, shell::Shell};
use std::time::Instant;
use yebisu_check::{
    catalog::{Row, Where},
    event::Received,
};

pub(super) struct Pane {
    shell: Shell,
    pub(super) screen: Screen,
    /// The text printed last to be selected.
    block: Option<Block>,
    /// The prompt's name and what the shell began with, until anything is asked
    /// of it.
    start: Option<(String, Greeting)>,
}

/// The row and column of a text on the pane's view, and the pane's columns from
/// there on.
type Place = (u16, u16, u16);

struct Block {
    text: String,
    /// The column its lines begin in.
    indent: u16,
    /// Where the host last said that it lies.
    told: Option<Place>,
}

impl Pane {
    /// `name` is the prompt, so the owner sees where he types.
    pub(super) fn new(name: &str, cols: u16, rows: u16, greeting: &Greeting) -> Self {
        let mut pane = Self {
            shell: Shell::new(name, cols, rows, greeting),
            screen: Screen::new(cols, rows),
            block: None,
            start: Some((name.to_owned(), greeting.clone())),
        };
        pane.read();
        pane
    }

    fn read(&mut self) -> Vec<u8> {
        let printed = self.shell.take();
        self.screen.feed(&printed);
        if let Some((text, indent)) = self.shell.take_block() {
            self.block = Some(Block {
                text,
                indent,
                told: None,
            });
        }
        printed
    }

    /// Where the block lies, when that is new: a resize or more output moves
    /// it, and a selection is judged by the place the host named last.
    pub(super) fn moved_block(&mut self) -> Option<Place> {
        let block = self.block.as_mut()?;
        let (row, column) = self.screen.find(&block.text, block.indent)?;
        let place = (row, column, self.screen.cols().saturating_sub(column));
        (block.told.replace(place) != Some(place)).then_some(place)
    }

    /// What the block says.
    pub(super) fn block_text(&self) -> Option<String> {
        self.block.as_ref().map(|block| block.text.clone())
    }

    /// `bytes` is what `what` came as, where it came as bytes.
    pub(super) fn input(&mut self, what: &Received, bytes: Option<&[u8]>) -> Vec<u8> {
        self.start = None;
        self.screen.scroll_to(0);
        self.shell.input(what, bytes);
        self.read()
    }
    pub(super) fn run_from_host(&mut self, line: &str) -> Vec<u8> {
        self.start = None;
        self.shell.run_from_host(line);
        self.read()
    }
    pub(super) fn indent(&mut self, left: u16) -> Vec<u8> {
        self.start = None;
        self.shell.indent(left);
        self.read()
    }
    /// A new shell on an empty screen of the same size, and what its viewers
    /// have to read to see it.
    pub(super) fn anew(&mut self, name: &str, greeting: &Greeting) -> Vec<u8> {
        self.shell = Shell::new(name, self.screen.cols(), self.screen.rows(), greeting);
        self.block = None;
        self.start = Some((name.to_owned(), greeting.clone()));
        let mut printed = b"\x1bc".to_vec();
        printed.extend(self.shell.take());
        self.screen.feed(&printed);
        printed
    }
    pub(super) fn print(&mut self, text: &str) -> Vec<u8> {
        self.start = None;
        self.shell.print(text);
        self.read()
    }
    /// Whether `at` is a place of this pane now.
    pub(super) fn has_room(&self, at: &Where) -> bool {
        match &at.row {
            Row::At(row) => *row < self.screen.rows(),
            Row::Over(text) => self.screen.row_of(text).is_some(),
            _ => true,
        }
    }
    /// Prints `text` at a place that [`Pane::has_room`] found.
    pub(super) fn print_at(&mut self, text: &str, at: &Where) -> Vec<u8> {
        self.start = None;
        let over = match &at.row {
            Row::Over(text) => self.screen.row_of(text),
            _ => None,
        };
        self.shell.print_at(text, at, over);
        self.read()
    }
    /// A sequence that only changes a mode, past the shell.
    pub(super) fn set_mode(&mut self, sequence: &str) -> Vec<u8> {
        self.start = None;
        self.screen.feed(sequence.as_bytes());
        sequence.as_bytes().to_vec()
    }
    pub(super) fn resize(&mut self, cols: u16, rows: u16) -> Vec<u8> {
        if (cols, rows) == (self.screen.cols(), self.screen.rows()) {
            return Vec::new();
        }
        self.screen.resize(cols, rows);
        self.shell.resize(self.screen.cols(), self.screen.rows());
        self.read()
    }
    /// [`Pane::resize`] where the host itself draws. A shell of which nothing was
    /// asked yet shows what it would have if it had begun with this size: the
    /// way a terminal folds its lines over depends on the size before, and an
    /// arrangement has to look the same in every attempt.
    pub(super) fn fit(&mut self, cols: u16, rows: u16) {
        let before = (self.screen.cols(), self.screen.rows());
        self.resize(cols, rows);
        let resized = before != (self.screen.cols(), self.screen.rows());
        let begins = resized && self.screen.offset() == 0;
        if let Some((name, greeting)) = self.start.take_if(|_| begins) {
            self.anew(&name, &greeting);
        }
    }
    pub(super) fn step(&mut self, now: Instant) -> Vec<u8> {
        self.shell.step(now);
        self.read()
    }
    /// When `step` has something to print.
    pub(super) fn due(&self) -> Option<Instant> {
        self.shell.due()
    }
    pub(super) fn exited(&self) -> bool {
        self.shell.exited()
    }
    pub(super) fn program(&self) -> &'static str {
        self.shell.program()
    }
}
