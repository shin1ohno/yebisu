//! What a terminal is and says of itself: recorded when it changes, never twice.

use super::terminal::{Desk, Tracked};
use crate::core::wire::{Change, Terminal};
use yebisu_recall::model::{Event, Foreground, GapCause, Record, Status};

/// The facts a recording has; `None` when nobody can say what it has.
pub(super) struct Facts {
    pub record: Record,
    /// `record` is not the recorded one, or may not be.
    unsure: bool,
    title: Option<String>,
    status: Option<Option<Status>>,
    turn: Option<u64>,
    foreground: Option<Option<Foreground>>,
}

impl Facts {
    /// Before anything is recorded: no title, no status, no turn.
    pub fn new(record: Record) -> Self {
        Self {
            record,
            unsure: true,
            title: Some(String::new()),
            status: Some(None),
            turn: Some(0),
            foreground: Some(None),
        }
    }

    /// After a recording was taken up again, or a sink refused an event.
    pub fn forget(&mut self) {
        self.unsure = true;
        self.title = None;
        self.status = None;
        self.turn = None;
        self.foreground = None;
    }
}

impl Tracked {
    /// Takes over what the core lists, where the recording has it otherwise.
    pub fn know(&mut self, desk: &mut Desk<'_>, listed: &Terminal) {
        let mut record = listed.record(&self.facts.record.session, &self.facts.record.core);
        // Sizes are events of their own.
        (record.cols, record.rows) = (self.facts.record.cols, self.facts.record.rows);
        self.pid = listed.pid;
        self.note(desk, record);
        self.title(desk, listed.title.clone());
        self.status(desk, listed.status.as_ref().map(|report| report.status()));
        self.turn(desk, listed.turn);
        let program = listed.foreground.as_ref();
        self.foreground(desk, program.map(|program| program.foreground()));
    }

    /// One fact that has changed.
    pub fn change(&mut self, desk: &mut Desk<'_>, change: Change) {
        self.hurry();
        if !matches!(change, Change::Size { .. }) {
            self.release(desk);
        }
        match change {
            Change::Title(title) => self.title(desk, title),
            Change::Status(report) => self.status(desk, report.map(|report| report.status())),
            Change::Turn(turn) => self.turn(desk, turn),
            Change::Foreground(program) => {
                self.foreground(desk, program.map(|program| program.foreground()));
            }
            Change::Labels(labels) => {
                let mut record = self.facts.record.clone();
                record.labels = labels;
                self.note(desk, record);
            }
            Change::Size { cols, rows } => {
                self.led = Some(desk.at);
                // A stream that carries its own sizes says when they happened.
                if self.main.as_ref().is_none_or(|main| !main.sizes) {
                    self.turned(desk, cols, rows);
                }
                if self.aside.is_some() {
                    self.open(desk);
                }
            }
            Change::Lost(end) => self.end = Some((end, false)),
            Change::Finished(end) => self.end = Some((end, true)),
            Change::Removed => self.removed(),
            Change::Restarted(listed) => {
                self.restarted(desk, &listed, GapCause::BeforeRecording);
                self.sit_down(desk, &listed, true);
            }
            // The worker has made it.
            Change::Created(_) => {}
        }
    }

    // What the sink refuses is forgotten, and comes again when the terminal is
    // taken up again: so each is kept as recorded only after it was.

    /// Records the terminal's own record unless the recording has it.
    fn note(&mut self, desk: &mut Desk<'_>, record: Record) {
        if self.fresh {
            // The first event of a recording waits for the first gap or drawing.
            self.facts.record = record;
        } else if self.facts.unsure || record != self.facts.record {
            self.facts.record = record.clone();
            self.facts.unsure = !self.put(desk, Event::Record(Box::new(record)));
        }
    }

    /// Starts the recording with what the terminal is. False when that was not
    /// kept.
    pub fn introduce(&mut self, desk: &mut Desk<'_>) -> bool {
        let record = self.facts.record.clone();
        let kept = self.write(desk, Event::Record(Box::new(record)));
        self.facts.unsure = !kept;
        self.fresh = !kept;
        kept
    }

    fn title(&mut self, desk: &mut Desk<'_>, title: String) {
        if self.facts.title.as_ref() != Some(&title) && self.put(desk, Event::Title(title.clone()))
        {
            self.facts.title = Some(title);
        }
    }

    fn status(&mut self, desk: &mut Desk<'_>, status: Option<Status>) {
        if self.facts.status.as_ref() != Some(&status)
            && self.put(desk, Event::Status(status.clone().map(Box::new)))
        {
            self.facts.status = Some(status);
        }
    }

    fn turn(&mut self, desk: &mut Desk<'_>, turn: u64) {
        if self.facts.turn != Some(turn) && self.put(desk, Event::Turn(turn)) {
            self.facts.turn = Some(turn);
        }
    }

    fn foreground(&mut self, desk: &mut Desk<'_>, program: Option<Foreground>) {
        if self.facts.foreground.as_ref() != Some(&program)
            && self.put(desk, Event::Foreground(program.clone().map(Box::new)))
        {
            self.facts.foreground = Some(program);
        }
    }
}
