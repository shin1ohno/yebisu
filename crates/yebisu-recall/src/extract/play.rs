//! A program that plays before the extractor, for the tests.

use super::{Extractor, Line};
use crate::{
    model::{Entry, Event, Moment, TerminalUid},
    normal::fold,
    screen::Screen,
};
use std::collections::HashMap;

/// When a program begins.
pub const START: u64 = 1_000_000;

/// Plays a program: each step is bytes and the time they stood.
pub struct Play {
    pub extractor: Extractor,
    pub lines: Vec<Line>,
    pub now: u64,
    pub seq: u64,
    /// What is shown is skimmed only.
    pub skims: bool,
    /// Everything that was shown.
    pub entries: Vec<Entry>,
}

impl Play {
    pub fn new(cols: u16, rows: u16) -> Self {
        let mut play = Self {
            extractor: Extractor::new(TerminalUid([1; 16])),
            lines: Vec::new(),
            now: START,
            seq: 0,
            skims: false,
            entries: Vec::new(),
        };
        play.event(Event::Size { cols, rows }, 0);
        play
    }

    pub fn event(&mut self, event: Event, stood: u64) -> &mut Self {
        let entry = Entry {
            at: Moment(self.now),
            seq: self.seq,
            event,
        };
        self.entries.push(entry.clone());
        self.seq += 1;
        self.now += stood;
        if self.skims {
            self.extractor.skim(&entry);
            return self;
        }
        let lines = &mut self.lines;
        self.extractor.feed(&entry, &mut |line| lines.push(line));
        self
    }

    pub fn show(&mut self, bytes: impl AsRef<[u8]>, stood: u64) -> &mut Self {
        self.event(Event::Output(bytes.as_ref().to_vec()), stood)
    }

    /// For a search while the program runs.
    pub fn publish(&mut self) -> &mut Self {
        let lines = &mut self.lines;
        self.extractor
            .publish(Moment(self.now), &mut |line| lines.push(line));
        self
    }

    pub fn end(&mut self) -> &[Line] {
        let lines = &mut self.lines;
        self.extractor
            .flush(Moment(self.now), &mut |line| lines.push(line));
        &self.lines
    }

    pub fn texts(&mut self) -> Vec<String> {
        self.end().iter().map(|line| line.text.clone()).collect()
    }

    /// The folded text as search joins it.
    pub fn book(&mut self) -> String {
        let mut book = String::new();
        for line in self.end() {
            fold(&line.text, &mut book);
            if !line.joins_next {
                book.push('\n');
            }
        }
        book
    }
}

pub fn folded(text: &str) -> String {
    let mut out = String::new();
    fold(text, &mut out);
    out
}

impl Play {
    /// Whether a phrase is found, typed on one line.
    pub fn finds(&mut self, typed: &str) -> bool {
        self.book().contains(&folded(typed))
    }

    /// Lines that are not on the screen which their place opens.
    pub fn hidden(&mut self) -> Vec<(u64, String)> {
        let entries = std::mem::take(&mut self.entries);
        let (mut screen, mut shown) = (Screen::new(80, 24), HashMap::new());
        for entry in &entries {
            screen.apply(&entry.event);
            shown.insert(entry.seq, folded(&screen.text().concat()));
        }
        let lines = self.end().iter();
        lines
            .filter(|line| !shown[&line.place.seq].contains(&folded(&line.text)))
            .map(|line| (line.place.seq, line.text.clone()))
            .collect()
    }

    /// From when to when each line with these words was on the screen.
    pub fn spans(&mut self, words: &str) -> Vec<(u64, u64)> {
        let began = START;
        self.end()
            .iter()
            .filter(|line| line.text.contains(words))
            .map(|line| (line.place.at.0 - began, line.until.0 - began))
            .collect()
    }
}

/// A small deterministic generator: tests need no crate for it.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }
}
