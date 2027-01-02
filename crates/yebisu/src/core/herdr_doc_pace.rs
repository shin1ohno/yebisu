//! When the `herdr-app` reader looks at its core again (`herdr_doc_sync`).
//!
//! The document can be 1 MiB, and fetching it every few seconds when nothing
//! changed costs a phone link more than everything else yebisu reads
//! (issue 1283). A core with an open event stream says when it changed.
use sheprd_core_client::event::{Notice, TerminalChange};
use std::time::{Duration, Instant};

/// With an open event stream and nothing unsettled, the document is read
/// again only every this many poll periods: 60 s. It covers a change of the
/// document alone whose event the core lost without a `missed`, which no known
/// core does; the terminals, listed every period, show any other loss.
pub(super) const SAFETY_POLLS: u32 = 12;

/// What one look at the core reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// The document, then the terminals.
    Document,
    /// The terminals only: the document held is still the latest.
    Terminals,
}

/// Whether `notice` changes what a terminal list says about a pane: that it
/// is live, how it ended, or what it runs. A list is small, but a title or a
/// turn can change many times a second.
pub(super) fn lists_again(notice: &Notice) -> bool {
    let Notice::Event(event) = notice else {
        return false;
    };
    match &event.change {
        TerminalChange::Created(_)
        | TerminalChange::Finished(_)
        | TerminalChange::Foreground(_)
        | TerminalChange::Keep(_)
        | TerminalChange::Lost(_)
        | TerminalChange::Removed
        | TerminalChange::Restarted(_)
        | TerminalChange::Status { .. }
        | TerminalChange::Unknown(_) => true,
        TerminalChange::Labels { .. }
        | TerminalChange::Size { .. }
        | TerminalChange::Title(_)
        | TerminalChange::Turn { .. } => false,
    }
}

/// When the reader looked last, and what waits for the next look.
#[derive(Debug)]
pub(super) struct Pace {
    period: Duration,
    /// The last look at the document.
    read: Option<Instant>,
    /// The last look of either kind.
    looked: Option<Instant>,
    terminals: bool,
}

impl Pace {
    pub(super) fn new(period: Duration) -> Self {
        Self {
            period,
            read: None,
            looked: None,
            terminals: false,
        }
    }

    /// Whether the document is read now without an event asking for it.
    /// `followed`: the event stream is open and nothing is unsettled.
    pub(super) fn due(&self, now: Instant, followed: bool) -> bool {
        let (last, longest) = if followed {
            (self.read, self.period.saturating_mul(SAFETY_POLLS))
        } else {
            (self.looked, self.period)
        };
        last.is_none_or(|at| now.saturating_duration_since(at) >= longest)
    }

    /// An event changed what the terminal list says.
    pub(super) fn terminals_changed(&mut self) {
        self.terminals = true;
    }

    /// What to look at now if no notice asks for the document. The terminals
    /// are listed every period, as before: the list is small, and it shows
    /// when a stream lost events unsaid (`told`).
    pub(super) fn look(&self, now: Instant, followed: bool) -> Option<Look> {
        if self.due(now, followed) {
            Some(Look::Document)
        } else {
            self.due(now, false).then_some(Look::Terminals)
        }
    }

    /// Whether an event said that the next list differs. One that differs
    /// without it comes from a stream that no longer tells everything.
    pub(super) fn told(&self) -> bool {
        self.terminals
    }

    /// The stream lost an event: the document is read, and a new stream
    /// opened, without waiting for the period.
    pub(super) fn distrust(&mut self) {
        self.looked = None;
    }

    pub(super) fn looked(&mut self, now: Instant, look: Look) {
        self.looked = Some(now);
        self.terminals = false;
        if look == Look::Document {
            self.read = Some(now);
        }
    }

    /// Whether the document was read at least once.
    pub(super) fn has_read(&self) -> bool {
        self.read.is_some()
    }
}

#[cfg(test)]
#[path = "herdr_doc_pace_tests.rs"]
mod tests;
