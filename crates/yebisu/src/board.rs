//! Snapshot-only board. Hidden hosts retain their sole event reader and mailbox.
use crate::{app::Smoke, live::Live, shell::HerdrKind, terminal_view::TerminalView};
use gpui::{AnyElement, Context, div, prelude::*, rgb};
use sheprd_client::protocol::{AgentStatus, ClientShellSnapshot};
use std::{collections::BTreeMap, sync::Arc};

/// The board keeps one height; the Dense / Roomy toggle is gone (q7).
pub(crate) const BOARD_HEIGHT: f32 = 180.;
#[derive(Default)]
pub(crate) struct Board {
    pub hidden: BTreeMap<String, TerminalView>,
    pub hidden_core: BTreeMap<String, TerminalView>,
    pub selection: u64,
}
impl Board {
    /// App-wide view traversal starts with the selected terminal.
    pub(crate) fn terminals<'a>(
        &'a self,
        selected: &'a TerminalView,
    ) -> impl Iterator<Item = &'a TerminalView> {
        std::iter::once(selected)
            .chain(self.hidden.values())
            .chain(self.hidden_core.values())
    }

    /// Mutable form of `terminals`, in the same order.
    pub(crate) fn terminals_mut<'a>(
        &'a mut self,
        selected: &'a mut TerminalView,
    ) -> impl Iterator<Item = &'a mut TerminalView> {
        std::iter::once(selected)
            .chain(self.hidden.values_mut())
            .chain(self.hidden_core.values_mut())
    }
}

/// What the lists draw of a host whose terminal is not on screen. Its
/// terminal output is not part of it, so a busy program there costs no frame
/// (issue 1064).
#[derive(PartialEq)]
pub(crate) struct Drawn {
    generation: u64,
    connected: bool,
    status: String,
    boot: Option<String>,
    /// Herdr 1's rows. Herdr 2 makes a new snapshot for each output, and its
    /// rows come from `core`.
    snapshot: Option<Arc<ClientShellSnapshot>>,
    navigating: Option<String>,
    rename: Option<crate::shell::rename::RenameTicket>,
    core: Option<DrawnCore>,
}

/// Herdr 2's part of `Drawn`, from the mailboxes beside its snapshot.
#[derive(PartialEq)]
struct DrawnCore {
    sessions: Vec<crate::core::SessionInfo>,
    statuses: Option<Vec<crate::shell::herdr2_frame::CoreStatus>>,
    /// Which agents have a row also depends on these two.
    pids: BTreeMap<String, i32>,
    views: BTreeMap<String, String>,
    /// The names of terminals, and which helper is under which agent.
    facts: crate::core::kin::SessionFacts,
}

impl Drawn {
    fn of(terminal: &TerminalView) -> Self {
        let live = &terminal.live;
        let latest = live.pending_snapshot.as_ref().or(live.snapshot.as_ref());
        Self {
            generation: terminal.link.generation,
            connected: live.connected,
            status: live.status.clone(),
            boot: latest.map(|snapshot| snapshot.boot_id.clone()),
            snapshot: latest.filter(|_| !terminal.core_mode).cloned(),
            navigating: terminal.navigating.as_ref().map(|n| n.request.clone()),
            rename: live.rename.clone(),
            core: terminal.core.as_ref().map(|core| DrawnCore {
                sessions: core.sessions(live.input_epoch),
                statuses: core.statuses(),
                pids: core.pids(),
                views: core.views(),
                facts: core.facts(),
            }),
        }
    }
}

impl TerminalView {
    /// Takes the latest state of a host whose terminal is not drawn.
    /// `Some(true)` when the lists must draw it again.
    pub(crate) fn take_undrawn_update(&mut self) -> Option<bool> {
        self.link.output.hide();
        let mut live = self.link.take_update()?;
        // Clipboard effects are consumed, never replayed on selection.
        live.drop_clipboard();
        let notified =
            !live.notifications.pending.is_empty() || live.notifications.failure.is_some();
        // Taken while the terminal was shown, and not collected yet.
        let earlier = std::mem::take(&mut self.live.notifications);
        live.notifications.follow(earlier);
        self.live = live;
        self.note_listed();
        finish_navigation(self);
        let now = Drawn::of(self);
        let changed = notified || self.drawn.as_ref() != Some(&now);
        self.drawn = Some(now);
        Some(changed)
    }

    pub(crate) fn herdr_kind(&self) -> HerdrKind {
        if self.core_mode {
            HerdrKind::Herdr2
        } else {
            HerdrKind::Herdr1
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Space(String),
    Agent(String),
    Command,
}
#[derive(Clone)]
pub(crate) struct Navigation {
    pub boot: String,
    pub revision: u64,
    pub target: Target,
    pub request: String,
}
impl Navigation {
    pub fn matches(&self, s: &ClientShellSnapshot) -> bool {
        s.boot_id == self.boot
            && s.revision >= self.revision
            && match &self.target {
                Target::Space(id) => s.focused_workspace_id.as_ref() == Some(id),
                Target::Agent(id) => s.focused_pane_id.as_ref() == Some(id),
                Target::Command => false,
            }
    }
}
#[derive(Clone)]
pub(crate) struct Row {
    pub label: String,
    pub status: AgentStatus,
    pub target: Target,
}
pub(crate) fn snapshot(live: &Live) -> Option<&ClientShellSnapshot> {
    live.pending_snapshot
        .as_deref()
        .or(live.snapshot.as_deref())
}
pub(crate) fn rows(live: &Live) -> Vec<Row> {
    let Some(snapshot) = snapshot(live) else {
        return vec![];
    };
    let mut rows = Vec::new();
    for space in &snapshot.workspaces {
        rows.push(Row {
            label: format!("Space {} · {}", space.number, space.label),
            status: space.agent_status,
            target: Target::Space(space.workspace_id.clone()),
        });
        for agent in snapshot
            .agents
            .iter()
            .filter(|a| a.workspace_id == space.workspace_id)
        {
            rows.push(agent_row(agent));
        }
    }
    // Do not silently lose an agent if a daemon snapshot omits its workspace.
    for agent in snapshot.agents.iter().filter(|a| {
        !snapshot
            .workspaces
            .iter()
            .any(|w| w.workspace_id == a.workspace_id)
    }) {
        rows.push(agent_row(agent));
    }
    rows
}
fn agent_row(agent: &sheprd_client::protocol::ClientShellAgent) -> Row {
    Row {
        label: format!(
            "  [{}] {}",
            agent
                .display_agent
                .as_deref()
                .or(agent.agent.as_deref())
                .unwrap_or("Unknown harness"),
            agent
                .name
                .as_deref()
                .or(agent.title.as_deref())
                .unwrap_or(&agent.pane_id)
        ),
        status: agent.agent_status,
        target: Target::Agent(agent.pane_id.clone()),
    }
}
fn status(status: AgentStatus) -> (&'static str, u32) {
    match status {
        AgentStatus::Idle => ("Idle", 0x9ca3af),
        AgentStatus::Working => ("Working", 0x88c0d0),
        AgentStatus::Blocked => ("Blocked", 0xebcb8b),
        AgentStatus::Done => ("Done", 0xa3be8c),
        AgentStatus::Unknown => ("Unknown", 0xb48ead),
    }
}
pub(crate) fn finish_navigation(terminal: &mut TerminalView) {
    let Some(nav) = &terminal.navigating else {
        return;
    };
    let coherent = terminal
        .live
        .snapshot
        .as_ref()
        .zip(terminal.live.surface.as_ref())
        .filter(|(s, f)| crate::live::coherent(s, f) && s.boot_id == nav.boot);
    let confirmed = coherent.is_some_and(|(s, _)| {
        let observed = terminal
            .live
            .observed_navigation
            .as_ref()
            .filter(|(request, _)| request == &nav.request)
            .map(|(_, revision)| *revision);
        let current = nav.matches(s).then_some(s.revision);
        observed.or(current).is_some_and(|revision| {
            s.revision >= revision
                && (revision > nav.revision
                    || terminal.live.completed_request.as_ref() == Some(&nav.request))
        })
    });
    // P7 commands have no board target; retain their correlated receipt contract.
    let command_ack = nav.target == Target::Command
        && terminal.live.completed_request.as_ref() == Some(&nav.request);
    if confirmed
        || command_ack
        || !terminal.live.connected
        || terminal.live.failed_request.as_ref() == Some(&nav.request)
    {
        terminal.navigating = None;
        terminal.restore_keys = true;
    }
}

impl Smoke {
    pub(crate) fn select_host(&mut self, host: &str) {
        self.input_transition(|this| this.select_host_inner(host))
    }
    pub(crate) fn select_host_inner(&mut self, host: &str) {
        let kind = if self.terminal.reconnect.target == host {
            self.terminal.herdr_kind()
        } else if !self.board.hidden.contains_key(host) && self.board.hidden_core.contains_key(host)
        {
            HerdrKind::Herdr2
        } else {
            HerdrKind::Herdr1
        };
        self.select_host_kind_inner(host, kind);
    }

    pub(crate) fn select_host_kind(&mut self, host: &str, kind: HerdrKind) {
        self.input_transition(|this| this.select_host_kind_inner(host, kind))
    }

    /// Tells every Herdr 2 worker whether its terminal is the open one.
    pub(crate) fn tell_shown_core(&self) {
        for hidden in self.board.hidden_core.values() {
            if let Some(core) = &hidden.core {
                core.show(false);
            }
        }
        if let Some(core) = &self.terminal.core {
            core.show(self.terminal.open);
        }
    }

    pub(crate) fn terminal_for(&self, host: &str, kind: HerdrKind) -> Option<&TerminalView> {
        if self.terminal.reconnect.target == host && self.terminal.herdr_kind() == kind {
            Some(&self.terminal)
        } else {
            match kind {
                HerdrKind::Herdr1 => self.board.hidden.get(host),
                HerdrKind::Herdr2 => self.board.hidden_core.get(host),
            }
        }
    }

    pub(crate) fn herdr1_terminal_mut(&mut self, host: &str) -> Option<&mut TerminalView> {
        if self.terminal.reconnect.target == host && !self.terminal.core_mode {
            Some(&mut self.terminal)
        } else {
            self.board.hidden.get_mut(host)
        }
    }

    fn select_host_kind_inner(&mut self, host: &str, kind: HerdrKind) {
        if !self.terminal.open {
            let marked = if self.smoke_mode {
                self.input.marked.is_some()
            } else {
                self.setup_input.marked.is_some()
            };
            self.terminal.input.retain_discard(marked);
        }
        self.handoff.cancel();
        self.handoff.selection = None;
        if self.terminal.reconnect.target == host && self.terminal.herdr_kind() == kind {
            self.terminal.open = true;
            return;
        }
        if self.terminal.reconnect.target != host {
            // Every host stays connected (owner, 2026-12-06): leaving a
            // destination keeps its Herdr 2 worker and tunnel. Its queued
            // input is cancelled here and its paste by `handoff.cancel`
            // above; keys the worker already handed to the SDK still reach
            // that host, never this one.
            let previous_core = if self.terminal.core_mode {
                Some(&mut self.terminal)
            } else {
                self.board
                    .hidden_core
                    .get_mut(&self.terminal.reconnect.target)
            };
            if let Some(previous) = previous_core {
                previous.note_listed();
                if let Some(core) = &previous.core {
                    core.invalidate_input();
                }
            }
            // The left host's key copy stays bound, so its settings read
            // stops here rather than at the next draw.
            if self.host_entry_field.is_some() {
                self.invalidate_host_entry();
            }
        } else if let Some(core) = &self.terminal.core {
            core.invalidate_input();
        }
        self.terminal.input.detach();
        let discarded = self.terminal.input.requires_gesture();
        let mut next = match kind {
            HerdrKind::Herdr1 => self.board.hidden.remove(host),
            HerdrKind::Herdr2 => self.board.hidden_core.remove(host),
        }
        .unwrap_or_default();
        next.core_mode = kind == HerdrKind::Herdr2;
        // Selected, the view is the user's: the launch record keeps it, and
        // its space waits for the user's dial, not the app's.
        if std::mem::take(&mut next.auto_connected) {
            next.reconnect.core_session_on_return = None;
        }
        next.input.retain_discard(discarded);
        self.carry_terminal_settings(&mut next);
        let mut previous = std::mem::replace(&mut self.terminal, next);
        previous.input.detach();
        previous.leave_screen();
        if !previous.reconnect.target.is_empty() {
            let hidden = if previous.core_mode {
                &mut self.board.hidden_core
            } else {
                &mut self.board.hidden
            };
            hidden.insert(previous.reconnect.target.clone(), previous);
        }
        self.terminal.reconnect.target = host.to_owned();
        self.terminal.session_returned();
        self.terminal.input.detach();
        self.terminal.size = None;
        self.terminal.open = true;
        self.terminal.needs_focus = true;
        self.terminal.restore_keys = true;
        self.board.selection = self.board.selection.wrapping_add(1);
        self.tell_shown_core();
    }
    /// The app-wide settings a terminal view takes from the one it replaces.
    pub(crate) fn carry_terminal_settings(&self, next: &mut TerminalView) {
        if self.settings.is_some() {
            next.compact = self.terminal.compact;
            next.margin = self.terminal.margin;
            next.font = self.terminal.font.clone();
            // SH1-157 L1: app-wide Input options and Return (settings_view.rs).
            next.input.options.option_alt = self.terminal.input.options.option_alt;
            next.input.options.command_control = self.terminal.input.options.command_control;
            next.input.options.caret_anchor = self.terminal.input.options.caret_anchor;
            next.input.options.control_j_ime = self.terminal.input.options.control_j_ime;
            next.reconnect.automatic = self.terminal.reconnect.automatic;
        }
    }

    pub(crate) fn record_board(&self, host: &str, live: &Live) {
        // Every reader update reaches here, drawn or not: the sidebar's
        // AGENTS receive order is recorded now, not when the list renders.
        self.record_board_connection(host, self.terminal.herdr_kind(), live);
    }

    fn record_board_connection(&self, host: &str, kind: HerdrKind, live: &Live) {
        crate::shell::sidebar::model::record_live(&self.shell.sidebar, host, kind, live);
        self.note_inbox_update();
        self.observation.record(serde_json::json!({"kind":"board", "host":host, "selected":host == self.terminal.reconnect.target && kind == self.terminal.herdr_kind(), "revision":snapshot(live).map(|s|s.revision), "rows":rows(live).iter().map(|r|r.label.clone()).collect::<Vec<_>>(), "states":rows(live).iter().map(|r|status(r.status).0).collect::<Vec<_>>() }));
    }
    pub(crate) fn poll_hidden(&mut self, cx: &mut Context<Self>) {
        let mut updates = Vec::new();
        let mut changed = false;
        self.release_hidden_images(std::time::Instant::now(), cx);
        for (host, terminal) in self
            .board
            .hidden
            .iter_mut()
            .chain(&mut self.board.hidden_core)
        {
            if terminal.core_mode && terminal.core.is_none() {
                continue;
            }
            if let Some(drawn) = terminal.take_undrawn_update() {
                changed |= drawn;
                updates.push((host.clone(), terminal.herdr_kind()));
            }
        }
        for (host, kind) in &updates {
            if let Some(terminal) = self.terminal_for(host, *kind) {
                self.record_board_connection(host, *kind, &terminal.live);
            }
        }
        if changed {
            cx.notify();
        }
    }
    pub(crate) fn navigate_board(
        &mut self,
        host: &str,
        target: Target,
        boot: &str,
        generation: u64,
    ) -> crate::Result<()> {
        self.input_transition(|this| this.navigate_board_inner(host, target, boot, generation))
    }
    pub(crate) fn navigate_board_inner(
        &mut self,
        host: &str,
        target: Target,
        boot: &str,
        generation: u64,
    ) -> crate::Result<()> {
        if self.terminal_for(host, HerdrKind::Herdr1).is_none() {
            return Err(crate::Error::Ssh("Stale board row; tap again".into()));
        }
        self.select_host_kind_inner(host, HerdrKind::Herdr1);
        self.terminal.input.detach();
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host state busy; tap again".into()))?;
        if !live.connected || terminal.navigating.is_some() {
            return Err(crate::Error::Ssh(
                "Host unavailable or navigation pending".into(),
            ));
        }
        let s = snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        if s.boot_id != boot || terminal.link.generation != generation {
            return Err(crate::Error::Ssh("Stale board row; tap again".into()));
        }
        // Any pane can be opened, not only one that runs an agent.
        let known = match &target {
            Target::Space(id) => s.workspaces.iter().any(|space| &space.workspace_id == id),
            Target::Agent(id) => s.panes.iter().any(|pane| &pane.pane_id == id),
            Target::Command => false,
        };
        if !known && !rows(&live).iter().any(|row| row.target == target) {
            return Err(crate::Error::Ssh("Target no longer exists".into()));
        }
        let handle = terminal
            .link
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = match &target {
            Target::Space(id) => handle.focus_workspace(&s.boot_id, id),
            Target::Agent(id) => handle.focus_pane(&s.boot_id, id),
            Target::Command => return Err(crate::Error::Ssh("Not a board target".into())),
        }
        .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        self.observation.record(serde_json::json!({"kind":"navigation", "host":host, "boot":s.boot_id, "generation":generation, "revision":s.revision, "pane": match &target { Target::Space(id) => s.panes.iter().find(|p| &p.workspace_id == id).map(|p| p.pane_id.as_str()).unwrap_or_default(), Target::Agent(id) => id.as_str(), Target::Command => "" }}));
        terminal.navigating = Some(Navigation {
            boot: s.boot_id.clone(),
            revision: s.revision,
            target,
            request: request.clone(),
        });
        live.begin_navigation(terminal.navigating.clone());
        Ok(())
    }
    pub(crate) fn render_board(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut hosts = self
            .board
            .hidden
            .iter()
            .map(|(host, t)| (host.clone(), &t.live, t.link.generation))
            .collect::<Vec<_>>();
        hosts.push((
            self.terminal.reconnect.target.clone(),
            &self.terminal.live,
            self.terminal.link.generation,
        ));
        hosts.sort_by(|a, b| a.0.cmp(&b.0));
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .px_4()
                    .py_2()
                    .bg(rgb(0x434c5e))
                    .child(crate::shell::sidebar::view::HOSTS_HEADING),
            )
            .child(
                div()
                    .id("status-board")
                    .h(gpui::px(BOARD_HEIGHT))
                    .overflow_y_scroll()
                    .children(hosts.into_iter().enumerate().map(
                        |(i, (host, live, generation))| {
                            let selected = host == self.terminal.reconnect.target;
                            let choose = host.clone();
                            div()
                                .flex()
                                .flex_col()
                                .px_4()
                                .child(
                                    div()
                                        .id(("board-host", i))
                                        .py_2()
                                        .child(format!(
                                            "{}{} · {}",
                                            if selected { "▸ " } else { "" },
                                            host,
                                            live.status
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.select_host(&choose);
                                            window.dismiss_virtual_keyboard();
                                            cx.notify();
                                        })),
                                )
                                .children(rows(live).into_iter().enumerate().map(|(j, row)| {
                                    let host = host.clone();
                                    let boot = snapshot(live)
                                        .map(|s| s.boot_id.clone())
                                        .unwrap_or_default();
                                    let (label, color) = status(row.status);
                                    div()
                                        .id(("board-row", i * 65536 + j))
                                        .py(gpui::px(4.))
                                        .text_color(rgb(color))
                                        .child(format!("● {} · {}", row.label, label))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            window.dismiss_virtual_keyboard();
                                            if let Err(e) = this.navigate_board(
                                                &host,
                                                row.target.clone(),
                                                &boot,
                                                generation,
                                            ) {
                                                this.terminal.live.status = e.to_string();
                                            }
                                            cx.notify();
                                        }))
                                }))
                        },
                    )),
            )
            .into_any_element()
    }
}
#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
