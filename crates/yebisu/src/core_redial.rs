//! Redial a Herdr 2 view whose link ended on its own (owner, 2026-12-06:
//! every space of every host stays connected). Only under `Return:
//! Automatic`, with backoff: 1, 2, 5, 10, 30 and 60 s between attempts, and
//! after 6 attempts without a connection that lasted 30 s the view waits for
//! Reconnect. An incompatible server is never redialed. A view stopped on
//! purpose (Detach, Background, its space removed, another host chosen
//! while it was selected and then left) holds no ended worker, so it is
//! never a candidate. A view auto-connect opened is dialed only while its
//! server answers (`launch_restore/auto_connect.rs`).
use crate::{app::Smoke, terminal_view::TerminalView};
use gpui::Context;
use std::time::{Duration, Instant};

/// The wait before each attempt, by the number of attempts already made.
const SCHEDULE: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// Attempts after which a view waits for Reconnect.
#[cfg(test)]
pub(crate) const GIVE_UP: u32 = SCHEDULE.len() as u32;
/// A connection that lasts this long counts as recovered.
pub(crate) const SETTLED: Duration = Duration::from_secs(30);
/// The end code the redial never retries (`core::ended_code`).
const INCOMPATIBLE: &str = "herdr2_incompatible";

/// Whether the app redials at all. Off in host tests unless a test turns it
/// on, and in Simulator QA launches, whose fixtures end links on purpose.
pub(crate) struct Policy {
    pub(crate) enabled: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test) && !crate::launch_restore::qa_launch(),
        }
    }
}

/// One view's attempts since it last stayed connected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Redial {
    attempts: u32,
    next_at: Option<Instant>,
    connected_since: Option<Instant>,
}

impl Redial {
    /// The view is connected at `now`; 30 s of it clears the attempts.
    pub(crate) fn connected(&mut self, now: Instant) {
        self.next_at = None;
        let since = *self.connected_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= SETTLED {
            self.attempts = 0;
        }
    }

    /// The view's link has ended at `now`: whether an attempt is due now.
    /// The first observation schedules it; an attempt counts when it is due.
    pub(crate) fn due(&mut self, now: Instant) -> bool {
        self.connected_since = None;
        let Some(wait) = SCHEDULE.get(self.attempts as usize) else {
            return false;
        };
        let next = *self.next_at.get_or_insert(now + *wait);
        if now < next {
            return false;
        }
        self.attempts += 1;
        self.next_at = None;
        true
    }

    /// The view waits for Reconnect: every attempt was made.
    #[cfg(test)]
    pub(crate) fn gave_up(&self) -> bool {
        self.attempts >= GIVE_UP
    }

    /// Reconnect or a return to the foreground starts over.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Where a view stands for the redial.
enum State {
    Connected,
    /// Its worker ended on its own: the session to dial again.
    Ended(String),
    /// Dialing, stopped on purpose, or not to be redialed.
    Other,
}

fn state(view: &TerminalView) -> State {
    if !view.core_mode || !view.reconnect.automatic || view.reconnect.suspended {
        return State::Other;
    }
    let Some(core) = view.core.as_ref() else {
        // An auto-connected view whose dial after a return waits for its
        // servers to answer keeps the space to dial (`reconnect.rs`).
        return match &view.reconnect.core_session_on_return {
            Some(name) if view.auto_connected && view.live.version_mismatch.get().is_none() => {
                State::Ended(name.clone())
            }
            _ => State::Other,
        };
    };
    if view.live.connected {
        return State::Connected;
    }
    if view.live.version_mismatch.get().is_some() || core.removal().is_some() {
        return State::Other;
    }
    match core.ended() {
        Some(code) if code != INCOMPATIBLE => State::Ended(core.name().to_owned()),
        _ => State::Other,
    }
}

impl Smoke {
    /// Every poll (`poll_terminal`), after removed spaces are handled.
    pub(crate) fn poll_core_redial(&mut self, cx: &mut Context<Self>) {
        self.poll_core_redial_at(Instant::now(), cx);
    }

    pub(crate) fn poll_core_redial_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        if !self.redial.enabled || self.terminal.reconnect.suspended || self.setup.busy {
            return;
        }
        #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
        if crate::history_device::active().is_some() {
            return;
        }
        let mut hidden = Vec::new();
        for (host, view) in &mut self.board.hidden_core {
            match state(view) {
                State::Connected => view.redial.connected(now),
                State::Ended(name) if view.redial.due(now) => hidden.push((host.clone(), name)),
                State::Ended(_) | State::Other => {}
            }
        }
        let selected = match state(&self.terminal) {
            State::Connected => {
                self.terminal.redial.connected(now);
                false
            }
            State::Ended(_) => self.terminal.open && self.terminal.redial.due(now),
            State::Other => false,
        };
        for (host, name) in hidden {
            self.observation
                .record(serde_json::json!({"kind":"redial","host":host,"selected":false}));
            self.redial_hidden_core(host, name, cx);
        }
        if selected {
            let host = self.terminal.reconnect.target.clone();
            self.observation
                .record(serde_json::json!({"kind":"redial","host":host,"selected":true}));
            // The same dial as Reconnect for the shown Herdr 2 view.
            self.connect_core(cx);
        }
    }

    /// Reconnect and a return to the foreground start every view's attempts
    /// over.
    pub(crate) fn reset_redials(&mut self) {
        self.terminal.redial.reset();
        for view in self.board.hidden_core.values_mut() {
            view.redial.reset();
        }
    }
}

#[cfg(test)]
#[path = "core_redial_tests.rs"]
mod tests;
