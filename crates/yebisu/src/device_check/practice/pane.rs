//! One pane of a practice host: a shell and the terminal it runs in. Every
//! call returns what the program printed, which the terminal has read.
use super::{screen::Screen, shell::Shell};
use std::time::Instant;
use yebisu_check::event::Received;

pub(super) struct Pane {
    shell: Shell,
    pub(super) screen: Screen,
}

impl Pane {
    /// `name` is the prompt, so the owner sees where he types.
    pub(super) fn new(name: &str, cols: u16, rows: u16) -> Self {
        let mut pane = Self {
            shell: Shell::new(name, cols, rows),
            screen: Screen::new(cols, rows),
        };
        pane.read();
        pane
    }

    fn read(&mut self) -> Vec<u8> {
        let printed = self.shell.take();
        self.screen.feed(&printed);
        printed
    }

    pub(super) fn input(&mut self, what: &Received) -> Vec<u8> {
        self.screen.scroll_to(0);
        self.shell.input(what);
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
    pub(super) fn anew(&mut self, name: &str) -> Vec<u8> {
        self.shell = Shell::new(name, self.screen.cols(), self.screen.rows());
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
