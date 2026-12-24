//! What each row of the Hosts list says about its host: it answers, it does
//! not, or its key changed. A host with a live connection answers; any other
//! is asked for its host key when the list opens, as Scan does. That signs in
//! nowhere but on the jumps before it, saves nothing and trusts nothing.
//!
//! The user's tap on Hosts asks. A list that opens by itself at a launch asks
//! only when that launch may dial (`launch_restore`).
use crate::{
    app::Smoke,
    setup::Reply,
    shell::style::{color, metric, text},
    shell::text_size::TextPoints as _,
};
use gpui::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Task};
use gpui::{InteractiveElement as _, div, px, rgb};
use sheprd_client::ssh::HostKeyScan;
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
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
pub(crate) fn state_of(reply: &crate::Result<Reply>) -> Option<HostState> {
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

type Probe = dyn Fn(&str) -> Option<HostState> + Send + Sync;

#[derive(Default)]
pub(crate) struct HostStates {
    known: BTreeMap<String, (HostState, Instant)>,
    /// The list opened and its hosts were not asked yet.
    due: bool,
    /// It opened by a tap.
    tapped: bool,
    /// Dropped with the sheet: no further host is asked.
    asking: Vec<Task<()>>,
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
    pub(super) fn opened(&mut self) {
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
        self.asking.clear();
        self.known
            .retain(|_, (state, _)| *state != HostState::Checking);
    }

    #[cfg(test)]
    fn probe(&self) -> Option<std::sync::Arc<Probe>> {
        self.probe.clone()
    }

    #[cfg(all(target_os = "ios", not(test)))]
    fn probe(&self) -> Option<std::sync::Arc<Probe>> {
        Some(std::sync::Arc::new(|host: &str| {
            use crate::setup::{Job, Pending, execute};
            state_of(&execute(Job::Scan(host.to_owned(), Pending::Saved)))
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

    /// Every draw of the list: asks once for each time it opened.
    pub(super) fn ask_host_states(&mut self, cx: &mut Context<Self>) {
        let states = &self.shell.hosts_sheet.states;
        if !states.due || !(states.tapped || self.launch_may_ask()) {
            return;
        }
        if crate::launch_restore::qa_launch() {
            return;
        }
        let Some(probe) = states.probe() else {
            return;
        };
        self.shell.hosts_sheet.states.due = false;
        let now = Instant::now();
        let mut queue = VecDeque::new();
        for host in self.setup.hosts.clone() {
            if self.host_live(&host) {
                continue;
            }
            let known = &mut self.shell.hosts_sheet.states.known;
            // An earlier answer stays on the row until the new one.
            let (_, at) = known
                .entry(host.clone())
                .or_insert((HostState::Checking, now));
            if *at == now || now.saturating_duration_since(*at) >= FRESH {
                queue.push_back(host);
            }
        }
        let queue = Rc::new(RefCell::new(queue));
        self.shell.hosts_sheet.states.asking = (0..PARALLEL)
            .map(|_| {
                let (queue, probe) = (queue.clone(), probe.clone());
                cx.spawn(async move |weak, cx| {
                    loop {
                        let Some(host) = queue.borrow_mut().pop_front() else {
                            return;
                        };
                        let (asked, probe) = (host.clone(), probe.clone());
                        let state = cx
                            .background_executor()
                            .spawn(async move { probe(&asked) })
                            .await;
                        let updated = weak.update(cx, |this, cx| {
                            let known = &mut this.shell.hosts_sheet.states.known;
                            match state {
                                Some(state) => known.insert(host, (state, Instant::now())),
                                None => known.remove(&host),
                            };
                            cx.notify();
                        });
                        if updated.is_err() {
                            return;
                        }
                    }
                })
            })
            .collect();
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
