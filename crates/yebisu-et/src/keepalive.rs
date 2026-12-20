//! The client's liveness clock, as ET:src/terminal/TerminalClient.cpp:687-702
//! runs it: when an interval passes without an authenticated packet, the
//! client sends a KEEP_ALIVE; when the next interval passes and still none has
//! arrived, the connection is lost. Sending never extends the clock (ET master
//! 1e7a769), so a peer that swallows packets cannot keep a dead link alive.
//!
//! The clock starts only once etserver's INITIAL_RESPONSE has arrived: the
//! first packet a new session sends must be the INITIAL_PAYLOAD
//! (ET:src/terminal/TerminalServer.cpp:796-799).

use std::time::{Duration, Instant};

/// ET's client keep-alive interval (ET:src/base/Headers.hpp:225).
pub const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(5);

/// What the clock asks for at a given instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Nothing yet.
    Wait,
    /// Send a KEEP_ALIVE now.
    Send,
    /// The last KEEP_ALIVE went unanswered: the connection is lost.
    Missed,
}

/// The keep-alive clock of one connection.
#[derive(Debug)]
pub struct KeepAlive {
    interval: Duration,
    deadline: Option<Instant>,
    waiting: bool,
}

impl KeepAlive {
    /// A stopped clock with `interval` between probes.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            deadline: None,
            waiting: false,
        }
    }

    /// Starts the clock: the first probe is due one interval after `now`.
    pub fn start(&mut self, now: Instant) {
        self.deadline = Some(now + self.interval);
        self.waiting = false;
    }

    /// Stops the clock, as when the connection goes away.
    pub fn stop(&mut self) {
        self.deadline = None;
        self.waiting = false;
    }

    /// Whether the clock runs.
    pub fn running(&self) -> bool {
        self.deadline.is_some()
    }

    /// Whether a probe awaits its answer.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// When the clock next needs attention.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// An authenticated packet arrived: the link is alive
    /// (ET:src/terminal/TerminalClient.cpp:621, :642-643).
    pub fn received(&mut self, now: Instant) {
        if self.deadline.is_some() {
            self.deadline = Some(now + self.interval);
            self.waiting = false;
        }
    }

    /// A probe was sent outside the clock, as `check_now()` does: its answer
    /// is now awaited, and the deadline stays where it was.
    pub fn probed(&mut self) {
        if self.deadline.is_some() {
            self.waiting = true;
        }
    }

    /// What to do at `now`.
    pub fn poll(&mut self, now: Instant) -> Due {
        match self.deadline {
            Some(deadline) if now >= deadline => {
                self.deadline = Some(now + self.interval);
                if self.waiting {
                    Due::Missed
                } else {
                    self.waiting = true;
                    Due::Send
                }
            }
            _ => Due::Wait,
        }
    }
}
