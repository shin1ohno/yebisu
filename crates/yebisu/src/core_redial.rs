//! Redial a Herdr 1 or Herdr 2 view whose link ended on its own (owner,
//! 2026-12-06: every space of every host stays connected). Only under `Return:
//! Automatic`, with backoff: 1, 2, 5, 10, 30 and 60 s between attempts, and
//! after 6 attempts without a connection that lasted 30 s the view waits for
//! Reconnect, or for the network to come back or change (`network_path.rs`),
//! which starts the attempts over. After a herdr-core that the host could not
//! start it waits after 3 attempts in a row. An incompatible server or a Herdr 1 version mismatch is never
//! redialed. A Herdr 1 link ended on its own when its event reader drained
//! with no stop reason (`link.rs`); a failed dial drains it too. A view stopped on
//! purpose (Detach, Background on an iPad, its space removed, another host
//! chosen while it was selected and then left) holds no ended worker, so it
//! is never a candidate. A view auto-connect opened is dialed only while its
//! server answers (`launch_restore/auto_connect.rs`).
use crate::{app::Smoke, terminal_view::TerminalView};
use gpui::Context;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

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
/// The end code of a herdr-core that the host could not start.
const NOT_STARTED: &str = "herdr2_start_failed";
/// Attempts in a row after such an end, 8 s in all: time for an update or a
/// restart on the host. More would only repeat what the host refused.
const NOT_STARTED_ATTEMPTS: u32 = 3;

/// Whether the app redials at all. Off in host tests unless a test turns it
/// on, and in Simulator QA launches, whose fixtures end links on purpose.
pub(crate) struct Policy {
    pub(crate) enabled: bool,
    /// This device's network, looked up while redials are on.
    pub(crate) path: crate::network_path::PathWatch,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test) && !crate::launch_restore::qa_launch(),
            path: Default::default(),
        }
    }
}

/// One view's attempts since it last stayed connected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Redial {
    attempts: u32,
    /// Of them, those in a row after a core that did not start.
    not_started: u32,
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
            self.not_started = 0;
        }
    }

    /// [`Self::due`] for a link whose core did not start.
    fn due_not_started(&mut self, now: Instant) -> bool {
        let tried = self.not_started;
        let due = tried < NOT_STARTED_ATTEMPTS && self.due(now);
        self.not_started = tried + u32::from(due);
        due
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
        self.not_started = 0;
        self.next_at = None;
        true
    }

    /// The link ended and was dialed again since it last stayed connected.
    pub(crate) fn retried(&self) -> bool {
        self.attempts > 0
    }

    /// The view waits for Reconnect: every attempt was made.
    #[cfg(test)]
    pub(crate) fn gave_up(&self) -> bool {
        self.attempts >= GIVE_UP
    }

    /// Reconnect or a return from Background starts over, on a Mac the
    /// return of a minimised window.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Where a view stands for the redial.
enum State {
    Connected,
    /// Its link ended on its own: what to dial again.
    Ended(Dial),
    /// Dialing, stopped on purpose, or not to be redialed.
    Other,
}

enum Dial {
    /// The Herdr 2 space the ended worker held.
    Core(String),
    Herdr1,
}

impl TerminalView {
    fn redial_due(&mut self, now: Instant) -> bool {
        if self.core.as_ref().and_then(|core| core.ended()) == Some(NOT_STARTED) {
            self.redial.due_not_started(now)
        } else {
            self.redial.due(now)
        }
    }
}

fn state(view: &TerminalView) -> State {
    if !view.reconnect.automatic || view.reconnect.suspended {
        return State::Other;
    }
    if view.core_mode {
        core_state(view)
    } else {
        herdr1_state(view)
    }
}

fn herdr1_state(view: &TerminalView) -> State {
    // A view never dialed, or paused on purpose, holds an undrained link. A
    // drained one is over whatever its last status said.
    if !view.link.drained.load(Ordering::Acquire) {
        return if view.live.connected {
            State::Connected
        } else {
            State::Other
        };
    }
    let ended = view.link.stop_reason.get().is_none()
        && view.live.version_mismatch.get().is_none()
        && !view.reconnect_pending;
    if ended {
        State::Ended(Dial::Herdr1)
    } else {
        State::Other
    }
}

fn core_state(view: &TerminalView) -> State {
    let Some(core) = view.core.as_ref() else {
        // An auto-connected view whose dial after a return waits for its
        // servers to answer keeps the space to dial (`reconnect.rs`).
        return match &view.reconnect.core_session_on_return {
            Some(name) if view.auto_connected && view.live.version_mismatch.get().is_none() => {
                State::Ended(Dial::Core(name.clone()))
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
        Some(code) if code != INCOMPATIBLE => State::Ended(Dial::Core(core.name().to_owned())),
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
        self.redial.path.start();
        if self.redial.path.take_new_way_out() {
            self.reset_redials();
        }
        let mut hidden = Vec::new();
        for (host, view) in self
            .board
            .hidden_core
            .iter_mut()
            .chain(&mut self.board.hidden)
        {
            match state(view) {
                State::Connected => view.redial.connected(now),
                State::Ended(dial) if view.redial_due(now) => hidden.push((host.clone(), dial)),
                State::Ended(_) | State::Other => {}
            }
        }
        let selected = match state(&self.terminal) {
            State::Connected => {
                self.terminal.redial.connected(now);
                false
            }
            State::Ended(_) => self.terminal.open && self.terminal.redial_due(now),
            State::Other => false,
        };
        for (host, dial) in hidden {
            let core = matches!(dial, Dial::Core(_));
            self.observation.record(
                serde_json::json!({"kind":"redial","host":host,"selected":false,"core":core}),
            );
            match dial {
                Dial::Core(name) => self.redial_hidden_core(host, name, cx),
                Dial::Herdr1 => self.start_herdr1_connection(host, cx),
            }
        }
        if selected {
            let host = self.terminal.reconnect.target.clone();
            let core = self.terminal.core_mode;
            self.observation.record(
                serde_json::json!({"kind":"redial","host":host,"selected":true,"core":core}),
            );
            // The same dial as Reconnect for the shown view.
            if core {
                self.connect_core(cx);
            } else {
                self.start_herdr1_connection(host, cx);
            }
        }
    }

    /// Reconnect, a return from Background, a network that came back or
    /// changed and, on a Mac, every Active start every view's attempts over. A live link is not touched.
    pub(crate) fn reset_redials(&mut self) {
        self.terminal.redial.reset();
        for view in self
            .board
            .hidden_core
            .values_mut()
            .chain(self.board.hidden.values_mut())
        {
            view.redial.reset();
        }
    }
}

#[cfg(test)]
#[path = "core_redial_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "core_redial_herdr1_tests.rs"]
mod herdr1_tests;
