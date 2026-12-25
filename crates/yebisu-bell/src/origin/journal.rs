//! The owner task's lines in the host record. A line that must come before an
//! effect and cannot be written forbids the effect. A line about something that
//! already happened is owed: it is written before the next line that can be.

use crate::{
    Result,
    record::{Disk, RecordHandle},
};
use yebisu_bell_core::{record::Event, report::RECORD_GAP};

const MAX_OWED: usize = 1_024;

pub(super) struct Journal {
    record: RecordHandle,
    owed: Vec<Event>,
}

impl Journal {
    pub(super) fn new(record: RecordHandle) -> Self {
        Self {
            record,
            owed: Vec::new(),
        }
    }

    /// Writes `events` before their effect. On an error none of them is in the
    /// record and the effect must not happen.
    pub(super) async fn require(&mut self, events: Vec<Event>) -> Result<()> {
        let mut lines = self.owed.clone();
        lines.extend(events);
        self.record.append_all(lines).await?;
        self.owed.clear();
        Ok(())
    }

    /// Writes what has happened, now or as soon as the disk works again.
    pub(super) async fn note(&mut self, events: Vec<Event>) {
        self.owe(events);
        let lines = self.owed.clone();
        if self.record.append_all(lines).await.is_ok() {
            self.owed.clear();
        }
    }

    /// Tries once more to write what is owed.
    pub(super) async fn settle(&mut self) {
        if !self.owed.is_empty() {
            self.note(Vec::new()).await;
        }
    }

    pub(super) fn disk(&self) -> Disk {
        self.record.disk()
    }

    /// Keeps what has happened for the next line that can be written.
    pub(super) fn owe(&mut self, events: Vec<Event>) {
        self.owed.extend(events);
        if self.owed.len() > MAX_OWED {
            let lost = self.owed.len() - MAX_OWED;
            self.owed.drain(..=lost);
            self.owed.insert(
                0,
                Event::Gap {
                    source: RECORD_GAP.to_owned(),
                },
            );
        }
    }
}
