//! Recordings in memory as a source of reports: for built nights, and for
//! nights that tests/night/night.py recorded from real programs.

use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use yebisu_recall::{
    Result,
    codec::Reader,
    event_code::Cursor,
    extract::{Extractor, Line},
    model::{Entry, Event, Moment, Place, TerminalUid},
    report::{Known, Repositories, Source, session::Session},
    screen::Screen,
};

pub struct Tape {
    pub known: Known,
    pub entries: Vec<Entry>,
}

#[derive(Default)]
pub struct Tapes {
    pub tapes: Vec<Tape>,
    /// What the agents' records say, and Git.
    pub sessions: Vec<Session>,
    pub git: Repositories,
    /// The screen shown last, for the next place is mostly a later one.
    shown: Option<(TerminalUid, usize, Screen)>,
    /// How often and how long the report asked for screens and lines.
    pub screens: Cell<u32>,
    pub drawing: Cell<Duration>,
    pub reading: Cell<Duration>,
}

impl Tapes {
    pub fn new(tapes: Vec<Tape>) -> Self {
        Self {
            tapes,
            ..Self::default()
        }
    }

    fn tape(&self, uid: TerminalUid) -> Option<&Tape> {
        self.tapes.iter().find(|tape| tape.known.uid == uid)
    }

    /// Reads what capture.py wrote: entries one after the other.
    #[allow(dead_code, reason = "only the example reads files")]
    pub fn decode(host: &str, uid: TerminalUid, bytes: &[u8]) -> Result<Option<Tape>> {
        let mut from = Reader::new(bytes);
        let mut cursor = Cursor::default();
        let mut entries = Vec::new();
        while !from.is_empty() {
            entries.extend(cursor.read(&mut from)?.known());
        }
        let record = entries.iter().find_map(|entry| match &entry.event {
            Event::Record(record) => Some((**record).clone()),
            _ => None,
        });
        Ok(record.map(|record| Tape {
            known: Known {
                uid,
                record,
                host: host.to_owned(),
            },
            entries,
        }))
    }
}

impl Source for Tapes {
    fn terminals(&mut self) -> Vec<Known> {
        self.tapes.iter().map(|tape| tape.known.clone()).collect()
    }

    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        if let Some(tape) = self.tape(uid) {
            tape.entries
                .iter()
                .filter(|entry| entry.at >= from && entry.at <= to)
                .for_each(each);
        }
        Ok(())
    }

    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        let began = Instant::now();
        let mut lines = Vec::new();
        if let Some(tape) = self.tape(uid) {
            let mut extractor = Extractor::new(uid);
            for entry in tape.entries.iter().take_while(|entry| entry.at <= to) {
                extractor.feed(entry, &mut |line| lines.push(line));
            }
            extractor.flush(to, &mut |line| lines.push(line));
        }
        lines.retain(|line| line.place.at >= from);
        lines.sort_by_key(|line| line.place);
        self.reading.set(self.reading.get() + began.elapsed());
        Ok(lines)
    }

    fn sessions(&mut self, _: Moment, _: Moment) -> Vec<Session> {
        self.sessions.clone()
    }

    fn repositories(&mut self, _: &[String], _: Moment, _: Moment) -> Repositories {
        self.git.clone()
    }

    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        let began = Instant::now();
        let tape = self.tapes.iter().find(|tape| tape.known.uid == place.uid)?;
        let end = tape
            .entries
            .partition_point(|entry| (entry.at, entry.seq) <= (place.at, place.seq));
        let (mut next, mut screen) = match self.shown.take() {
            Some((uid, next, screen)) if uid == place.uid && next <= end => (next, screen),
            _ => {
                let record = &tape.known.record;
                (0, Screen::new(record.cols.max(2), record.rows.max(2)))
            }
        };
        for entry in &tape.entries[next..end] {
            screen.apply(&entry.event);
        }
        next = end;
        let rows = screen.text();
        self.shown = Some((place.uid, next, screen));
        self.screens.set(self.screens.get() + 1);
        self.drawing.set(self.drawing.get() + began.elapsed());
        Some(rows)
    }
}
