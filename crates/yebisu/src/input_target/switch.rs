//! The switch of terminal the person asked for: what is typed meanwhile is
//! for the terminal that answers it.
use super::dest::place;
use crate::live::Live;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// One counter for every view, so an answer of one never counts for another.
static NEXT: AtomicU64 = AtomicU64::new(1);
/// How long a Herdr 1 host may take to show what was asked for. Herdr's own
/// client gives it the same time (`ACTIVATION_TIMEOUT`).
const PROJECTION: Duration = Duration::from_secs(5);
/// The same for the Herdr 2 worker, which waits up to 10 s for an attach.
const COMMAND: Duration = Duration::from_secs(12);

/// What answers a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Until {
    /// Herdr 1: the projection that shows the request's result
    /// (`board::finish_navigation`).
    Projection,
    /// Herdr 2: what the worker published after this command.
    Command(u64),
    /// Another host or space: the first terminal its connection names.
    Frame,
}

#[derive(Clone, Copy, Debug)]
struct Asked {
    id: u64,
    until: Until,
    deadline: Option<Instant>,
}

/// The last switch asked for in a view, and the last one answered.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Switch {
    asked: Option<Asked>,
    answered: Option<u64>,
}

impl Switch {
    /// A newer switch takes the place of one still waiting.
    pub(crate) fn ask(&mut self, until: Until, now: Instant) -> u64 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let limit = match until {
            Until::Projection => Some(PROJECTION),
            Until::Command(_) => Some(COMMAND),
            // Bounded by the dial.
            Until::Frame => None,
        };
        self.asked = Some(Asked {
            id,
            until,
            deadline: limit.and_then(|limit| now.checked_add(limit)),
        });
        id
    }
    pub(crate) fn asked(&self) -> Option<u64> {
        self.asked.map(|asked| asked.id)
    }
    pub(crate) fn answered(&self) -> Option<u64> {
        self.answered
    }
    /// The last one asked for, answered or not: another number means that
    /// the person went to another terminal since.
    pub(crate) fn latest(&self) -> Option<u64> {
        self.asked().or(self.answered)
    }
    /// Whether a Herdr 1 request waits for its projection.
    pub(crate) fn awaits_projection(&self) -> bool {
        self.asked
            .is_some_and(|asked| asked.until == Until::Projection)
    }
    pub(crate) fn expired(&self, now: Instant) -> bool {
        self.asked
            .and_then(|asked| asked.deadline)
            .is_some_and(|deadline| now >= deadline)
    }
    /// What is drawn from now on is the answer.
    pub(crate) fn answer(&mut self) {
        if let Some(asked) = self.asked.take() {
            self.answered = Some(asked.id);
        }
    }
    /// It did not happen: what was typed for it has no terminal.
    pub(crate) fn fail(&mut self) {
        self.asked = None;
    }
    /// The connection a request was made on is gone. A switch to another
    /// host waits for whatever connection the view gets.
    pub(crate) fn disconnected(&mut self) {
        if self.asked.is_some_and(|asked| asked.until != Until::Frame) {
            self.fail();
        }
    }
    /// Ends the wait once `live`, the state drawn from now on, answers it or
    /// nothing can. `coming`: the view has a connection or is dialing one.
    /// A projection is judged by `board::finish_navigation`.
    pub(crate) fn settle(&mut self, live: &Live, coming: bool, now: Instant) {
        let Some(asked) = self.asked else {
            return;
        };
        match asked.until {
            Until::Projection => {}
            Until::Command(serial) => {
                if live.core.answered >= serial {
                    if live.core.refused == serial {
                        self.fail();
                    } else {
                        self.answer();
                    }
                } else if !coming || (live.core.published && self.expired(now)) {
                    // Before its first state the worker still dials.
                    self.fail();
                }
            }
            Until::Frame => {
                // Herdr 1 connects first and names its terminals after.
                let empty = live.connected && (live.snapshot.is_some() || live.core.published);
                if place(live, 0).is_some() {
                    self.answer();
                } else if !coming || empty {
                    self.fail();
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "switch_tests.rs"]
mod tests;
