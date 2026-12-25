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
    /// When an extra probe, sent by `check_now()`, counts as unanswered. It
    /// has its own deadline, so a probe sent just before the clock's own
    /// deadline still gets its full wait (review 7d32a9f0, item 2).
    probe: Option<Instant>,
}

impl KeepAlive {
    /// A stopped clock with `interval` between probes.
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            deadline: None,
            waiting: false,
            probe: None,
        }
    }

    /// Starts the clock: the first probe is due one interval after `now`.
    pub fn start(&mut self, now: Instant) {
        self.deadline = Some(now + self.interval);
        self.waiting = false;
        self.probe = None;
    }

    /// Stops the clock, as when the connection goes away.
    pub fn stop(&mut self) {
        self.deadline = None;
        self.waiting = false;
        self.probe = None;
    }

    /// Whether the clock runs.
    pub fn running(&self) -> bool {
        self.deadline.is_some()
    }

    /// Whether a probe awaits its answer.
    pub fn waiting(&self) -> bool {
        self.waiting || self.probe.is_some()
    }

    /// When the clock next needs attention: at its own deadline, or when an
    /// extra probe counts as unanswered, whichever comes first.
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline.into_iter().chain(self.probe).min()
    }

    /// An authenticated packet arrived: the link is alive
    /// (ET:src/terminal/TerminalClient.cpp:621, :642-643).
    pub fn received(&mut self, now: Instant) {
        if self.deadline.is_some() {
            self.deadline = Some(now + self.interval);
            self.waiting = false;
            self.probe = None;
        }
    }

    /// A probe was sent outside the clock at `now`, as `check_now()` does:
    /// unless an authenticated packet arrives within `wait`, the connection
    /// is lost. The clock's own deadline stays where it was.
    pub fn probed(&mut self, now: Instant, wait: Duration) {
        if self.deadline.is_some() && self.probe.is_none() {
            self.probe = Some(now + wait);
        }
    }

    /// What to do at `now`.
    pub fn poll(&mut self, now: Instant) -> Due {
        if let Some(probe) = self.probe
            && now >= probe
        {
            self.probe = None;
            return Due::Missed;
        }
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
