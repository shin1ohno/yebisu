//! What each row of the Hosts list says about its host: it answers, it does
//! not, or its key changed. A host with a live connection answers; any other
//! is asked for its host key when the list opens, as Scan does. That signs in
//! nowhere, saves nothing and trusts nothing. A host behind jumps can only be
//! asked by signing in on them, so it is asked while each of them has a live
//! connection, and else says nothing: no jump sees a sign-in nobody asked
//! for, or one per host behind it that adds up to a lock-out.
//!
//! The user's tap on Hosts asks. A list that opens by itself at a launch asks
//! only when that launch may dial (`launch_restore`).
use crate::{
    app::Smoke,
    hosts::{SavedHosts, routes},
    setup::{Pending, Reply, RoutedFound, ScanStop},
    shell::style::{color, metric, text},
    shell::text_size::TextPoints as _,
};
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _};
use gpui::{InteractiveElement as _, div, px, rgb};
use sheprd_client::ssh::{HostKeyScan, RouteSpec};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant},
};

/// An answer this new is not asked for again.
const FRESH: Duration = Duration::from_secs(60);
/// Hosts asked at the same time.
const PARALLEL: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostState {
    Checking,
    Reachable,
    KeyChanged,
    NoAnswer,
}

impl HostState {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Checking => "Checking…",
            Self::Reachable => "Reachable",
            Self::KeyChanged => "Host key changed",
            Self::NoAnswer => "No answer",
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Checking | Self::NoAnswer => color::MUTED,
            Self::Reachable => color::GREEN,
            Self::KeyChanged => color::RED,
        }
    }
}

/// What a scan of a saved host says. `None`: it was not asked, for example
/// because its saved route is not valid.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
fn state_of(reply: &crate::Result<Reply>) -> Option<HostState> {
    match reply {
        Ok(Reply::Scanned(_, _, HostKeyScan::New(_) | HostKeyScan::Trusted, _)) => {
            Some(HostState::Reachable)
        }
        Ok(Reply::Scanned(_, _, HostKeyScan::Refused(_), _))
        | Err(crate::Error::RouteFailed { .. }) => Some(HostState::NoAnswer),
        Ok(Reply::Mismatch { .. }) => Some(HostState::KeyChanged),
        Ok(_) | Err(_) => None,
    }
}

/// Asks the saved host `host` once, through its saved route. Without the step
/// that finds words for a failure (`setup::staged`), which dials again.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(super) fn ask(
    saved: &SavedHosts,
    host: &str,
    scanner: impl FnOnce(&RouteSpec) -> Result<RoutedFound, ScanStop>,
) -> Option<HostState> {
    state_of(&crate::setup::scan(
        saved,
        host.to_owned(),
        &Pending::Saved,
        scanner,
    ))
}

type Probe = dyn Fn(&str) -> Option<HostState> + Send + Sync;

#[derive(Default)]
pub(crate) struct HostStates {
    known: BTreeMap<String, (HostState, Instant)>,
    /// The list opened and its hosts were not asked yet.
    due: bool,
    /// It opened by a tap.
    tapped: bool,
    /// Still to be asked; empty once the sheet closed.
    queue: VecDeque<String>,
    /// Asked now, at most [`PARALLEL`], also after the sheet closed: a dial
    /// cannot be called back.
    running: BTreeSet<String>,
    #[cfg(test)]
    pub(crate) probe: Option<std::sync::Arc<Probe>>,
}

impl std::fmt::Debug for HostStates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostStates")
            .field("known", &self.known)
            .finish_non_exhaustive()
    }
}

impl HostStates {
    pub(crate) fn opened(&mut self) {
        self.due = true;
    }

    pub(super) fn tapped(&mut self) {
        self.tapped = true;
    }

    pub(super) fn forget(&mut self, host: &str) {
        self.known.remove(host);
    }

    pub(super) fn closed(&mut self) {
        self.due = false;
        self.tapped = false;
        self.queue.clear();
        let running = &self.running;
        self.known
            .retain(|host, (state, _)| *state != HostState::Checking || running.contains(host));
    }

    /// How many hosts are asked now.
    #[cfg(test)]
    pub(super) fn running(&self) -> usize {
        self.running.len()
    }

    #[cfg(test)]
    fn probe(&self) -> Option<std::sync::Arc<Probe>> {
        self.probe.clone()
    }

    #[cfg(all(target_os = "ios", not(test)))]
    fn probe(&self) -> Option<std::sync::Arc<Probe>> {
        Some(std::sync::Arc::new(|host: &str| {
            let saved = crate::setup::store().and_then(|store| store.load_hosts());
            ask(&saved.ok()?, host, |spec| {
                sheprd_client::ssh::scan_host_key_routed(spec)
                    .map(RoutedFound::from)
                    .map_err(ScanStop::from)
            })
        }))
    }

    #[cfg(not(any(target_os = "ios", test)))]
    fn probe(&self) -> Option<std::sync::Arc<Probe>> {
        None
    }
}

impl Smoke {
    /// A connection of `host` works now; one that dials says nothing yet.
    fn host_live(&self, host: &str) -> bool {
        (self.terminal.live.connected && self.terminal.reconnect.target == host)
            || [&self.board.hidden, &self.board.hidden_core]
                .iter()
                .any(|views| views.get(host).is_some_and(|view| view.live.connected))
    }

    /// What the row of `host` says; `None` before anything is known.
    pub(crate) fn host_state(&self, host: &str) -> Option<HostState> {
        if self.host_live(host) {
            return Some(HostState::Reachable);
        }
        let states = &self.shell.hosts_sheet.states;
        states.known.get(host).map(|(state, _)| *state)
    }

    /// Whether asking `host` signs in nowhere: it has no jumps, or a
    /// connection works on each, so this iPad's key is welcome there.
    fn askable(&self, saved: &SavedHosts, host: &str) -> bool {
        saved.targets.iter().any(|saved| saved == host)
            && routes::chain(saved, host)
                .is_ok_and(|jumps| jumps.iter().all(|jump| self.host_live(jump)))
    }

    /// Every draw of the list: asks once for each time it opened.
    pub(super) fn ask_host_states(&mut self, cx: &mut Context<Self>) {
        let states = &self.shell.hosts_sheet.states;
        if states.due && (states.tapped || self.launch_may_ask()) {
            if crate::launch_restore::qa_launch() || states.probe().is_none() {
                return;
            }
            self.shell.hosts_sheet.states.due = false;
            self.queue_host_states();
        }
        self.next_host_states(cx);
    }

    fn queue_host_states(&mut self) {
        let saved = self.setup.saved();
        let now = Instant::now();
        for host in &saved.targets {
            if self.host_live(host) {
                continue;
            }
            let askable = self.askable(&saved, host);
            let states = &mut self.shell.hosts_sheet.states;
            if states.running.contains(host) {
                continue;
            }
            if !askable {
                states.known.remove(host);
                continue;
            }
            // An earlier answer stays on the row until the new one.
            let known = states.known.get(host);
            if known.is_none_or(|(_, at)| now.saturating_duration_since(*at) >= FRESH) {
                states
                    .known
                    .entry(host.clone())
                    .or_insert((HostState::Checking, now));
                states.queue.push_back(host.clone());
            }
        }
    }

    /// Asks the next hosts while fewer than [`PARALLEL`] are asked and the
    /// app is in front; the rest wait for its return, which draws the list.
    fn next_host_states(&mut self, cx: &mut Context<Self>) {
        if self.launch.away {
            return;
        }
        let Some(probe) = self.shell.hosts_sheet.states.probe() else {
            return;
        };
        while self.shell.hosts_sheet.states.running.len() < PARALLEL {
            let Some(host) = self.shell.hosts_sheet.states.queue.pop_front() else {
                return;
            };
            let askable = self.askable(&self.setup.saved(), &host);
            let states = &mut self.shell.hosts_sheet.states;
            if !askable {
                states.known.remove(&host);
                continue;
            }
            states.running.insert(host.clone());
            let (asked, probe) = (host.clone(), probe.clone());
            let answer = cx.background_executor().spawn(async move { probe(&asked) });
            cx.spawn(async move |weak, cx| {
                let state = answer.await;
                let _ = weak.update(cx, |this, cx| {
                    let saved = this.setup.hosts.contains(&host);
                    let states = &mut this.shell.hosts_sheet.states;
                    states.running.remove(&host);
                    match state.filter(|_| saved) {
                        Some(state) => states.known.insert(host, (state, Instant::now())),
                        None => states.known.remove(&host),
                    };
                    this.next_host_states(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// The line under a row's name.
    pub(super) fn host_state_line(&self, index: usize, host: &str) -> Option<AnyElement> {
        let state = self.host_state(host)?;
        Some(
            div()
                .id(("host-state", index))
                .debug_selector(move || format!("host-state-{index}-{}", state.text()))
                .flex()
                .items_center()
                .gap(px(metric::ROW_GAP))
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(
                    div()
                        .flex_none()
                        .size(px(metric::SMALL_DOT))
                        .rounded_full()
                        .bg(rgb(state.color())),
                )
                .child(state.text())
                .into_any_element(),
        )
    }
}
