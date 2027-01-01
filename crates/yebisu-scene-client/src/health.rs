//! Whether the host is still there. The times are passed in; nothing here
//! looks at a clock.

use std::{collections::VecDeque, time::Duration, time::Instant};

use crate::Timing;

/// Unanswered pings that are remembered. The oldest says since when the host is
/// behind, the newest how long an answer takes.
const MAX_WAITING: usize = 4;

/// What to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beat {
    Rest,
    /// Send this ping.
    Ping(u32),
    /// Close the connection.
    Dead,
}

/// The ping clock of one connection.
#[derive(Clone, Debug)]
pub(crate) struct Health {
    timing: Timing,
    /// The last byte from the host, or the start.
    heard: Instant,
    ticked: Instant,
    next_ping: Instant,
    /// Unanswered pings, oldest first.
    waiting: VecDeque<(u32, Instant)>,
    last: u32,
}

impl Health {
    pub fn new(timing: Timing, now: Instant) -> Self {
        Self {
            timing,
            heard: now,
            ticked: now,
            next_ping: now,
            waiting: VecDeque::new(),
            last: 0,
        }
    }

    /// Any byte from the host. A large picture on a slow link can hold up the
    /// answer to a ping for longer than a dead host is given, so bytes count.
    pub fn heard(&mut self, now: Instant) {
        self.heard = self.heard.max(now);
    }

    /// The answer to ping `n`, and with it to all earlier ones. How long it
    /// took, unless nobody waits for this answer.
    pub fn pong(&mut self, n: u32, now: Instant) -> Option<Duration> {
        let mut took = None;
        while let Some((id, sent)) = self.waiting.pop_front_if(|(id, _)| *id <= n) {
            if id == n {
                took = Some(now.saturating_duration_since(sent));
            }
        }
        took
    }

    /// Call at [`due`](Self::due) or earlier.
    pub fn tick(&mut self, now: Instant) -> Beat {
        let late = now.saturating_duration_since(self.ticked) > self.timing.ping * 2;
        self.ticked = now;
        if late {
            // This process was stopped, not the host. What the host sent
            // meanwhile is still unread.
            self.heard = now;
        }
        if now.saturating_duration_since(self.heard) >= self.timing.silent {
            return Beat::Dead;
        }
        if now < self.next_ping {
            return Beat::Rest;
        }
        // Also while answers are overdue: the host listens for them, and hangs up
        // on a client that is silent while a large picture is on its way.
        self.next_ping = now + self.timing.ping;
        if self.waiting.len() >= MAX_WAITING {
            self.waiting.pop_back();
        }
        self.last = self.last.wrapping_add(1);
        self.waiting.push_back((self.last, now));
        Beat::Ping(self.last)
    }

    /// When the next tick can change something.
    pub fn due(&self) -> Instant {
        let mut due = self.next_ping.min(self.heard + self.timing.silent);
        if let Some(stalled) = self.stalled_from().filter(|at| *at > self.ticked) {
            due = due.min(stalled);
        }
        due
    }

    /// Since when an answer is overdue, if one is.
    pub fn stalled(&self, now: Instant) -> Option<Instant> {
        let from = self.stalled_from()?;
        (now >= from).then_some(self.waiting.front()?.1)
    }

    fn stalled_from(&self) -> Option<Instant> {
        self.waiting
            .front()
            .map(|(_, sent)| *sent + self.timing.stalled)
    }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
