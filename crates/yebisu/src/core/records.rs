//! A core's live terminals, followed by its events: the snapshot a
//! subscription starts with, and each change applied to it, are what
//! `terminal.list` would answer, in its order (the terminals' creation).
//! `records_tests.rs` compares the two on a real core. The rules are those of
//! the fork's `CoreChanges` (`PROVENANCE.tsv`), whose records are private.
use super::backend::{Backend, Subscription};
use sheprd_core_client::{
    Result,
    event::{Notice, TerminalChange},
    wire::{Terminal, TerminalState},
};
use std::time::{Duration, Instant};

/// How long one wait for events lasts. The core's heartbeat comes sooner,
/// every 15 s: a wait that ends without one asks whether the link answers.
const EVENT_WAIT: Duration = Duration::from_secs(20);
/// How often the whole list is read again: a change that this client does
/// not know as an event is still seen. Nothing known needs it.
const RELIST: Duration = Duration::from_secs(60);

/// The terminals that have not finished.
pub(super) struct Records {
    terminals: Vec<Terminal>,
    /// The last event in `terminals`.
    seq: u64,
}

impl Records {
    pub(super) fn new(terminals: Vec<Terminal>, seq: u64) -> Self {
        let mut records = Self {
            terminals: Vec::new(),
            seq,
        };
        records.replace(terminals);
        records
    }

    pub(super) fn terminals(&self) -> &[Terminal] {
        &self.terminals
    }

    fn replace(&mut self, mut terminals: Vec<Terminal>) {
        terminals.retain(|terminal| terminal.state != TerminalState::Finished);
        self.terminals = terminals;
    }

    fn upsert(&mut self, record: Terminal) {
        let known = |terminal: &&mut Terminal| terminal.address == record.address;
        if record.state == TerminalState::Finished {
            self.remove(&record.address);
        } else if let Some(terminal) = self.terminals.iter_mut().find(known) {
            *terminal = record;
        } else {
            self.terminals.push(record);
        }
    }

    fn remove(&mut self, address: &str) {
        self.terminals.retain(|known| known.address != address);
    }

    pub(super) fn take(&mut self, notice: Notice) {
        match notice {
            Notice::Doc { .. } | Notice::Heartbeat { .. } => {}
            Notice::Missed { seq, terminals } => {
                self.seq = seq;
                self.replace(terminals);
            }
            // Events from before a snapshot are already in it.
            Notice::Event(event) if event.seq <= self.seq => {}
            Notice::Event(event) => {
                self.seq = event.seq;
                self.change(&event.terminal, event.change);
            }
        }
    }

    /// One event, as herdr-core's API documents it.
    fn change(&mut self, address: &str, change: TerminalChange) {
        match change {
            TerminalChange::Created(record) | TerminalChange::Restarted(record) => {
                self.upsert(*record);
                return;
            }
            TerminalChange::Labels {
                record: Some(record),
                ..
            } => {
                self.upsert(*record);
                return;
            }
            TerminalChange::Finished(_) | TerminalChange::Removed => {
                self.remove(address);
                return;
            }
            _ => {}
        }
        let known = |terminal: &&mut Terminal| terminal.address == address;
        let Some(record) = self.terminals.iter_mut().find(known) else {
            return;
        };
        match change {
            TerminalChange::Foreground(foreground) => record.foreground = foreground,
            TerminalChange::Keep(keep) => record.keep = keep,
            TerminalChange::Labels { labels, .. } => record.labels = labels,
            // A kept terminal stays after its program was lost.
            TerminalChange::Lost(ended) => {
                record.exit_code = ended.exit_code;
                record.reason = ended.reason;
                record.pid = None;
                record.foreground = None;
            }
            TerminalChange::Size { cols, rows } => (record.cols, record.rows) = (cols, rows),
            TerminalChange::Status { status, .. } => record.status = status,
            TerminalChange::Title(title) => record.title = title,
            _ => {}
        }
    }
}

/// The records of one connection, kept up to date by its event stream.
pub(super) struct Follow {
    backend: Backend,
    subscription: Subscription,
    records: Records,
    listed: Instant,
}

impl Follow {
    pub(super) fn start(backend: &Backend) -> Result<Self> {
        let mut subscription = backend.subscribe()?;
        let records = Records::new(subscription.terminals(), subscription.seq());
        Ok(Self {
            backend: backend.clone(),
            subscription,
            records,
            listed: Instant::now(),
        })
    }

    pub(super) fn terminals(&self) -> &[Terminal] {
        self.records.terminals()
    }

    /// Waits for events and applies them; an error is the end of the stream,
    /// or a link that gave no answer.
    pub(super) fn wait(&mut self) -> Result<()> {
        let notices = self.subscription.next(EVENT_WAIT)?;
        let silent = notices.is_empty();
        for notice in notices {
            self.records.take(notice);
        }
        if silent || self.listed.elapsed() >= RELIST {
            // Events the list already shows change nothing when they come.
            self.records.replace(self.backend.list(false)?.terminals);
            self.listed = Instant::now();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
