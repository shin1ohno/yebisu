//! Lifecycle policy contains no I/O. Each selected host owns a session counter;
//! Link's separate monotonic token also fences callbacks across host switches.
use crate::{app::Smoke, live::Live};
use gpui::{AppLifecyclePhase, Context};
use std::collections::BTreeMap;

pub(crate) struct Reconnect {
    pub automatic: bool,
    pub suspended: bool,
    pub target: String,
    pub core_session_on_return: Option<String>,
    generations: BTreeMap<String, u64>,
}
impl Default for Reconnect {
    fn default() -> Self {
        Self {
            automatic: true,
            suspended: false,
            target: String::new(),
            core_session_on_return: None,
            generations: BTreeMap::new(),
        }
    }
}
impl Reconnect {
    pub fn current(&self, host: &str, generation: u64) -> bool {
        self.target == host && self.generations.get(host) == Some(&generation)
    }
    pub fn begin(&mut self, target: String) -> u64 {
        self.target = target;
        let generation = self.generations.entry(self.target.clone()).or_default();
        *generation = generation.wrapping_add(1);
        *generation
    }
}
/// Whether this process is the iPad app running on a Mac.
pub(crate) fn on_mac() -> bool {
    #[cfg(target_os = "ios")]
    {
        herdr_uikit::ios_app_on_mac()
    }
    #[cfg(not(target_os = "ios"))]
    {
        false
    }
}

/// The phase as connections, port forwards and notifications follow it.
/// iPadOS suspends an app soon after Background, so they stop there. A Mac
/// sends Background for a minimised window and keeps the app running, so there
/// it means no more than Inactive. Closing the window still ends them: the
/// window's view is dropped, and Disconnected stays Disconnected.
fn connection_phase(phase: AppLifecyclePhase, on_mac: bool) -> AppLifecyclePhase {
    match phase {
        AppLifecyclePhase::Background if on_mac => AppLifecyclePhase::Inactive,
        phase => phase,
    }
}

impl Smoke {
    pub(crate) fn lifecycle(&mut self, phase: AppLifecyclePhase, cx: &mut Context<Self>) {
        let connections = connection_phase(phase, self.on_mac);
        // An inactive scene (app switcher, Control Center) may never deliver
        // the finger's end: drop a claimed touch range without copying. Here,
        // since `lifecycle_inner` returns early while suspended.
        if phase != AppLifecyclePhase::Active && phase != AppLifecyclePhase::Foreground {
            self.abort_touch_selection(cx);
        }
        self.input_transition(|this| this.lifecycle_inner(phase, connections, cx));
        // Outside `lifecycle_inner`: its early return for a second Background
        // or a Disconnected while already suspended must not skip the flush.
        self.flush_before_suspension(phase);
        // Outside it as well, so that early return cannot keep the display lit.
        self.keep_awake.lifecycle(phase);
        // And so it cannot keep a port forward listening off screen.
        self.forwards_lifecycle(connections);
        self.sync_keep_awake(cx);
    }

    /// UIKit may suspend the process right after Inactive or Background, and
    /// a suspended app can be killed or terminated: records still queued die
    /// with it and the next process cannot tell. Put them in the file first;
    /// a writer that is not done in time is said, in stderr and in a record
    /// sent without waiting for room. QA writers only (`Observation::flush`).
    fn flush_before_suspension(&self, phase: AppLifecyclePhase) {
        if !matches!(
            phase,
            AppLifecyclePhase::Inactive
                | AppLifecyclePhase::Background
                | AppLifecyclePhase::Disconnected
        ) {
            return;
        }
        if let Err(pending) = self.observation.flush(crate::observation::LIFECYCLE_FLUSH) {
            eprintln!(
                "smoke observation flush timed out: {pending} records unwritten at {phase:?}"
            );
            self.observation.record_without_waiting(serde_json::json!({
                "kind": "observation-flush-timeout",
                "phase": format!("{phase:?}"),
                "pending": pending,
            }));
        }
    }
    /// `connections` is `phase` through `connection_phase`.
    fn lifecycle_inner(
        &mut self,
        phase: AppLifecyclePhase,
        connections: AppLifecyclePhase,
        cx: &mut Context<Self>,
    ) {
        self.settings_lifecycle(phase);
        self.notification_lifecycle(connections);
        crate::diagnostics::record(match phase {
            AppLifecyclePhase::Active => "active",
            AppLifecyclePhase::Foreground => "foreground",
            AppLifecyclePhase::Inactive => "inactive",
            AppLifecyclePhase::Background => "background",
            AppLifecyclePhase::Disconnected => "scene_disconnected",
        });
        match connections {
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => {
                if self.terminal.reconnect.suspended {
                    return;
                }
                self.handoff.cancel();
                self.handoff.selection = None;
                self.terminal.reconnect.suspended = true;
                for terminal in self
                    .board
                    .hidden
                    .values_mut()
                    .chain(self.board.hidden_core.values_mut())
                {
                    terminal.reconnect_pending = false;
                    let held = terminal.core.take().map(|core| core.name().to_owned());
                    // A view opened by auto-connect that still waits for its
                    // space (`core_redial`) keeps it.
                    terminal.reconnect.core_session_on_return = if terminal.auto_connected {
                        held.or_else(|| terminal.reconnect.core_session_on_return.take())
                    } else {
                        held
                    };
                    terminal.link.pause();
                    terminal.input.detach();
                    terminal.live.connected = false;
                    terminal.restore_stop_reason();
                    if terminal.live.version_mismatch.get().is_none() {
                        terminal.live.status = "Paused".into();
                    }
                    terminal.reconnect.suspended = true;
                    terminal.navigating = None;
                    terminal.link.inbox =
                        std::sync::Arc::new(std::sync::Mutex::new(terminal.live.clone()));
                }
                if self.terminal.open || !self.terminal.reconnect.target.is_empty() {
                    let mismatch = self.terminal.link.stop_reason.clone();
                    self.terminal.reconnect_pending = false;
                    self.terminal.core.take();
                    self.terminal.link.pause();
                    self.terminal
                        .input
                        .sync(&Live::default(), self.terminal.link.generation, None);
                    self.terminal.live = Live::default();
                    self.terminal.live.version_mismatch = mismatch;
                    self.terminal.live.status =
                        "Paused · input discarded · reconnect on return".into();
                    self.terminal.restore_stop_reason();
                    self.terminal.link.inbox =
                        std::sync::Arc::new(std::sync::Mutex::new(self.terminal.live.clone()));
                    self.terminal.size = None;
                }
            }
            AppLifecyclePhase::Active => {
                self.terminal.restore_stop_reason();
                for terminal in self
                    .board
                    .hidden
                    .values_mut()
                    .chain(self.board.hidden_core.values_mut())
                {
                    terminal.restore_stop_reason();
                }
                let returned = std::mem::replace(&mut self.terminal.reconnect.suspended, false);
                // A minimised Mac window suspends nothing, but its return too
                // starts over what was given up meanwhile.
                let start_over = std::mem::take(&mut self.minimised) || returned;
                // On a Mac every return, from another app too, starts the
                // attempts over; a live link is not touched. An iPad's
                // Inactive keeps what it had.
                if start_over || self.on_mac {
                    self.reset_redials();
                }
                // Capture only hosts suspended before connect_terminal creates new entries.
                let hosts = self
                    .board
                    .hidden
                    .iter_mut()
                    .filter_map(|(host, t)| {
                        let suspended = std::mem::replace(&mut t.reconnect.suspended, false);
                        (returned
                            && suspended
                            && t.reconnect.automatic
                            && t.live.version_mismatch.get().is_none())
                        .then(|| host.clone())
                    })
                    .collect::<Vec<_>>();
                let core_sessions = self
                    .board
                    .hidden_core
                    .iter_mut()
                    .filter_map(|(host, terminal)| {
                        let auto = terminal.auto_connected;
                        let reconnect = &mut terminal.reconnect;
                        let suspended = std::mem::replace(&mut reconnect.suspended, false);
                        // An auto-connected view keeps its space until a dial
                        // starts: `core_redial` retries one whose servers
                        // could not be asked yet.
                        let name = if auto {
                            reconnect.core_session_on_return.clone()
                        } else {
                            reconnect.core_session_on_return.take()
                        }?;
                        (returned
                            && suspended
                            && reconnect.automatic
                            && terminal.live.version_mismatch.get().is_none())
                        .then(|| (host.clone(), name))
                    })
                    .collect::<Vec<_>>();
                if returned
                    && self.terminal.open
                    && self.terminal.reconnect.automatic
                    && self.terminal.live.version_mismatch.get().is_none()
                {
                    self.connect_terminal(cx);
                }
                for host in hosts {
                    self.start_herdr1_connection(host, cx);
                }
                for (host, name) in core_sessions {
                    self.redial_hidden_core(host, name, cx);
                }
                if start_over {
                    self.auto_connect_on_return(cx);
                }
            }
            // Losing scene focus is not backgrounding: retain both transports,
            // their input destinations and any staged clipboard ownership.
            AppLifecyclePhase::Inactive | AppLifecyclePhase::Foreground => {
                // A minimised window draws no frame, and only a frame reports
                // a lost focus. Herdr 1 holds back the notifications of the
                // tab a focused client shows, so say it here.
                if phase == AppLifecyclePhase::Background {
                    self.minimised = true;
                    self.terminal.report_surface_focus(false);
                }
            }
        }
        self.observation.record(serde_json::json!({"kind":"lifecycle","phase":format!("{phase:?}"),"generation":self.terminal.link.generation,"suspended":self.terminal.reconnect.suspended,"connected":self.terminal.live.connected,"herdr1":self.terminal.link.handle.is_some(),"core":self.terminal.core.is_some()}));
        cx.notify();
    }
}

#[cfg(test)]
#[path = "reconnect_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "inactive_tests.rs"]
mod inactive_tests;

#[cfg(test)]
#[path = "mac_minimise_tests.rs"]
mod mac_minimise_tests;

#[cfg(test)]
#[path = "return_space_tests.rs"]
mod return_space_tests;
