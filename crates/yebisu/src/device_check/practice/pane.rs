//! One pane of a practice host: a shell and the terminal it runs in. Every
//! call returns what the program printed, which the terminal has read.
use super::{arrange::Greeting, screen::Screen, shell::Shell};
use std::time::Instant;
use yebisu_check::event::Received;

pub(super) struct Pane {
    shell: Shell,
    pub(super) screen: Screen,
    /// The text printed last to be selected, and where the host last said that
    /// it lies.
    block: Option<(String, Option<Place>)>,
}

/// The row and column of a text on the pane's view, and the pane's columns.
type Place = (u16, u16, u16);

impl Pane {
    /// `name` is the prompt, so the owner sees where he types.
    pub(super) fn new(name: &str, cols: u16, rows: u16, greeting: &Greeting) -> Self {
        let mut pane = Self {
            shell: Shell::new(name, cols, rows, greeting),
            screen: Screen::new(cols, rows),
            block: None,
        };
        pane.read();
        pane
    }

    fn read(&mut self) -> Vec<u8> {
        let printed = self.shell.take();
        self.screen.feed(&printed);
        if let Some(text) = self.shell.take_block() {
            self.block = Some((text, None));
        }
        printed
    }

    /// Where the block lies, when that is new: a resize or more output moves
    /// it, and a selection is judged by the place the host named last.
    pub(super) fn moved_block(&mut self) -> Option<Place> {
        let (text, told) = self.block.as_mut()?;
        let (row, column) = self.screen.find(text)?;
        let place = (row, column, self.screen.cols());
        (told.replace(place) != Some(place)).then_some(place)
    }

    /// `bytes` is what `what` came as, where it came as bytes.
    pub(super) fn input(&mut self, what: &Received, bytes: Option<&[u8]>) -> Vec<u8> {
        self.screen.scroll_to(0);
        self.shell.input(what, bytes);
        self.read()
    }
    pub(super) fn run_from_host(&mut self, line: &str) -> Vec<u8> {
        self.shell.run_from_host(line);
        self.read()
    }
    pub(super) fn indent(&mut self, left: u16) -> Vec<u8> {
        self.shell.indent(left);
        self.read()
    }
    /// A new shell on an empty screen of the same size, and what its viewers
    /// have to read to see it.
    pub(super) fn anew(&mut self, name: &str, greeting: &Greeting) -> Vec<u8> {
        self.shell = Shell::new(name, self.screen.cols(), self.screen.rows(), greeting);
        self.block = None;
        let mut printed = b"\x1bc".to_vec();
        printed.extend(self.shell.take());
        self.screen.feed(&printed);
        printed
    }
    pub(super) fn print(&mut self, text: &str) -> Vec<u8> {
        self.shell.print(text);
        self.read()
    }
    /// A sequence that only changes a mode, past the shell.
    pub(super) fn set_mode(&mut self, sequence: &str) -> Vec<u8> {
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
