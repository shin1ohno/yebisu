//! Close Space from a sidebar space row's menu (#231). Owner: L3.
//!
//! The menu (`sidebar/long_press.rs`, opened by a long press or a secondary
//! click) lists Close Space beside Rename. Close asks first, as the official
//! app does (F25), unless nothing could be lost:
//!
//! - Herdr 2: it names what runs when a live terminal of the space reported
//!   a status of its own (an agent) or runs a program other than a shell in
//!   its foreground (`core/running.rs`). Shells alone ask too, unless
//!   Settings › Sidebar closes them at once, as every build before did
//!   (owner decision 2026-11-26). A space whose terminals ended never asks.
//! - Herdr 1: its snapshot names agents, never the foreground program, so a
//!   pane is never known to be an idle shell. Close asks whenever the space
//!   has a pane (controller decision 2026-11-26: fail safe; an agent, or
//!   anything unknown, asks).
//!
//! The close itself is the daemon's own: Herdr 1's `workspace.close`, sent
//! like a tab's `tab.close` (`tab_row.rs`), and on Herdr 2 the space leaves
//! the `herdr-app` document through the checked write path
//! (`Intent::RemoveSpace`) before its terminals end (`doc_tabs.rs`
//! `close_space`).
//!
//! A Herdr 2 `space-<ms>` row is a server of its own (#249). The connected
//! one closes: its live terminals end and its server is stopped as an empty
//! space's is (`core/named_close.rs`, `core/vacate.rs`), asking first by the
//! same rule from the status poll's busy terminals. Another `space-<ms>` row
//! closes from the discovery poll's snapshot: the checked stop ends the live
//! terminals that were seen, and refuses if another one runs. `default`
//! never closes.
use super::{
    HerdrKind,
    close_ask::Runs,
    herdr2_frame::session::split_space_identity,
    host_menus::{MenuScope, menu_name},
    style::{color, metric, radius, shadow, text},
    tab_row::HOST_UNAVAILABLE,
};
use crate::shell::text_size::TextPoints as _;
use crate::{app::Smoke, board::snapshot, core::DocSpace};
use gpui::{
    AnyElement, Context, Pixels, Point, Role, anchored, deferred, div, prelude::*, px, rgb,
};
use sheprd_client::{Method, protocol::ClientShellSnapshot};

const CONFIRM_WIDTH: f32 = 280.;
/// Why a Herdr 1 host that advertises no `workspace.close` cannot close.
pub(crate) const NO_CLOSE_METHOD: &str = "This host can't close spaces";
/// Why a close shown for a space that is gone or moved is refused.
pub(crate) const CLOSE_TARGET_CHANGED: &str = "This space changed; open its menu again";
/// Why the row of the terminals in no space cannot close.
pub(crate) const NOT_A_SPACE: &str = "These terminals are in no space; close their tabs";
/// Why a connected `space-<ms>` row's close waits: no list answered yet.
pub(crate) const NO_LIST_YET: &str = "Waiting for this space's terminals; try again";

/// What may be lost, as the confirmation says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Running {
    /// Herdr 2: this many terminals run a program or an agent.
    Programs(usize),
    /// Herdr 1: this many agents; other programs are not reported.
    Agents(usize),
    /// Herdr 2: shells with nothing in their foreground.
    Shells,
    /// Herdr 2 has not listed every terminal yet.
    Unknown,
}

/// Why Close Space asks first, and what it closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Question {
    pub(crate) tabs: usize,
    pub(crate) running: Running,
}

impl Question {
    /// "Close 2 tabs of this space?"
    pub(crate) fn title(&self) -> String {
        match self.tabs {
            0 => "Close this space?".to_owned(),
            1 => "Close 1 tab of this space?".to_owned(),
            n => format!("Close {n} tabs of this space?"),
        }
    }

    /// What runs there, as far as the host tells.
    pub(crate) fn detail(&self) -> String {
        match self.running {
            Running::Programs(1) => "A program is running in it and will end.".to_owned(),
            Running::Programs(n) => format!("{n} programs are running in it and will end."),
            Running::Agents(0) => "Herdr 1 can't tell whether a program is running.".to_owned(),
            Running::Agents(1) => "An agent is running in it and will end.".to_owned(),
            Running::Agents(n) => format!("{n} agents are running in it and will end."),
            Running::Shells => "Only shells are running in it. They will end.".to_owned(),
            Running::Unknown => "Its terminals end, with anything running in them.".to_owned(),
        }
    }
}

/// Herdr 1's space `id`: `None` closes at once (a space with no pane),
/// else the question (any pane may run a program the snapshot does not
/// name).
pub(crate) fn herdr1_question(snapshot: &ClientShellSnapshot, id: &str) -> Option<Question> {
    if !snapshot.panes.iter().any(|pane| pane.workspace_id == id) {
        return None;
    }
    Some(Question {
        tabs: snapshot
            .tabs
            .iter()
            .filter(|tab| tab.workspace_id == id)
            .count(),
        running: Running::Agents(
            snapshot
                .agents
                .iter()
                .filter(|agent| agent.workspace_id == id)
                .count(),
        ),
    })
}

/// Herdr 2's document space: `None` without a busy terminal, when
/// `quiet_question` decides.
pub(crate) fn herdr2_question(space: &DocSpace) -> Option<Question> {
    (!space.busy.is_empty()).then_some(Question {
        tabs: space.tabs.len(),
        running: Running::Programs(space.busy.len()),
    })
}

/// Which `space-<ms>` row a Herdr 2 row that is no document space is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NamedRow {
    /// The session this connection serves.
    Connected,
    /// Another session of the host, known from the discovery poll.
    Listed,
}

/// Which `space-<ms>` row `row` is while `connected` is the session this
/// connection serves (#249), or why it is none: `default` never closes.
pub(crate) fn named_close_gate(
    row: &str,
    connected: Option<&str>,
) -> Result<NamedRow, &'static str> {
    match split_space_identity(row) {
        (_, Some(crate::core::UNPLACED)) => Err(NOT_A_SPACE),
        (_, Some(_)) => Err(CLOSE_TARGET_CHANGED),
        (session, None) if session == super::herdr2_frame::HERDR2_SESSION => {
            Err(crate::core::NAMED_CLOSE_PROTECTED)
        }
        (session, None) if connected == Some(session) => Ok(NamedRow::Connected),
        _ => Ok(NamedRow::Listed),
    }
}

/// How a `space-<ms>` row closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NamedClose {
    /// Through this connection's worker (`Command::CloseNamedSpace`).
    Connected,
    /// Through the checked stop, as the discovery poll last saw it.
    Listed(crate::core::Listed),
}

/// A connected `space-<ms>` session with `tabs` tabs: `None` closes at once
/// (shells only), else the question about its `busy` terminals.
pub(crate) fn named_question(tabs: usize, busy: &[String]) -> Option<Question> {
    (!busy.is_empty()).then_some(Question {
        tabs,
        running: Running::Programs(busy.len()),
    })
}

/// The space a Close was shown for, on the connection it was shown on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseTarget {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    /// The row's id: Herdr 1's workspace id, Herdr 2's `default\0<space>`.
    pub(crate) space: String,
    pub(crate) name: String,
    /// The terminals the space had when Close was chosen.
    pub(crate) terminals: Vec<String>,
    /// A `space-<ms>` close: the busy terminals the question named, which
    /// the worker may end (`Command::CloseNamedSpace`).
    pub(crate) asked: Vec<String>,
    /// A listed `space-<ms>` close: the server and live terminals seen when
    /// the question was asked, which the stop checks and ends.
    pub(crate) listed: Option<crate::core::vacate::Expect>,
}

/// An open confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseConfirm {
    pub(crate) target: CloseTarget,
    pub(crate) question: Question,
    pub(crate) at: Point<Pixels>,
}

impl Smoke {
    /// The question for a Herdr 2 space of `tabs` tabs with no busy
    /// terminal among `terminals` (F25): shells ask too unless Settings
    /// says otherwise, and a space whose terminals all ended never does.
    fn quiet_question(&self, tabs: usize, terminals: &[String]) -> Option<Question> {
        let runs = self.core_runs(terminals);
        if terminals.is_empty() || !self.close_asks(runs) {
            return None;
        }
        Some(Question {
            tabs,
            running: match runs {
                Runs::Shells | Runs::Ended => Running::Shells,
                Runs::Programs(n) => Running::Programs(n),
                Runs::Agents(n) => Running::Agents(n),
                Runs::Unknown => Running::Unknown,
            },
        })
    }

    /// Why Close Space cannot run on the Herdr 2 row `shown` that the
    /// document does not hold, or `None` when it is the connected
    /// `space-<ms>` session's row.
    pub(crate) fn named_close_unavailable(&self, shown: &MenuScope) -> Option<&'static str> {
        self.named_close(shown).err()
    }

    /// How the Herdr 2 row `shown` that the document does not hold closes,
    /// or why it cannot: a listed space's server must answer, and have been
    /// seen for `vacate::GRACE` (#249 B).
    pub(crate) fn named_close(&self, shown: &MenuScope) -> Result<NamedClose, &'static str> {
        let row = shown.space.as_deref().ok_or(CLOSE_TARGET_CHANGED)?;
        let core = self.terminal.core.as_ref();
        match named_close_gate(row, core.map(|core| core.name()))? {
            NamedRow::Connected => Ok(NamedClose::Connected),
            NamedRow::Listed => {
                let listed = core.and_then(|core| core.listed(row));
                crate::core::listed_closable(listed.as_ref(), std::time::Instant::now())?;
                listed
                    .map(NamedClose::Listed)
                    .ok_or(crate::core::NAMED_CLOSE_NOT_ANSWERING)
            }
        }
    }

    /// The tabs the selected host's catalog lists for the session `name`.
    fn listed_tabs(&self, name: &str) -> usize {
        self.terminal.core.as_ref().map_or(0, |core| {
            core.sessions(self.terminal.live.input_epoch)
                .iter()
                .find(|row| row.name == name)
                .map_or(0, |row| row.tabs.len())
        })
    }

    /// The document space a Herdr 2 row names, as the drawn `default`
    /// session last read it.
    pub(crate) fn doc_space(&self, identity: &str) -> Option<DocSpace> {
        let (session, Some(id)) = split_space_identity(identity) else {
            return None;
        };
        if session != super::herdr2_frame::HERDR2_SESSION {
            return None;
        }
        self.doc_names()?
            .spaces
            .into_iter()
            .find(|space| space.id == id)
    }

    /// Close Space picked from the menu shown for `shown` at `at`: closes
    /// at once, or opens the confirmation (module docs).
    pub(crate) fn begin_space_close(
        &mut self,
        shown: &MenuScope,
        name: &str,
        at: Point<Pixels>,
    ) -> crate::Result<()> {
        let space = shown
            .space
            .clone()
            .ok_or(crate::Error::NativeMenu("no space was shown"))?;
        let changed = || crate::Error::Ssh(CLOSE_TARGET_CHANGED.into());
        let shown_snapshot = snapshot(&self.terminal.live).ok_or_else(changed)?;
        let kind = self.terminal.herdr_kind();
        let mut target = CloseTarget {
            host: shown.host.clone(),
            kind,
            boot: shown_snapshot.boot_id.clone(),
            generation: self.terminal.link.generation,
            space: space.clone(),
            name: name.to_owned(),
            terminals: self.space_close_terminals(kind, &space),
            asked: Vec::new(),
            listed: None,
        };
        let question = match kind {
            HerdrKind::Herdr1 => herdr1_question(shown_snapshot, &space),
            HerdrKind::Herdr2 => match self.doc_space(&space) {
                Some(doc) => herdr2_question(&doc).or_else(|| {
                    let terminals = doc.tabs.iter().flat_map(|tab| tab.panes.clone());
                    self.quiet_question(doc.tabs.len(), &terminals.collect::<Vec<_>>())
                }),
                None => {
                    let named = self
                        .named_close(shown)
                        .map_err(|reason| crate::Error::Ssh(reason.into()))?;
                    let (tabs, busy, quiet) = match named {
                        NamedClose::Connected => {
                            let session = crate::actions::current_core_session(&self.terminal);
                            let tabs = session.map_or_else(Vec::new, |row| row.tabs);
                            let mut terminals = target.terminals.clone();
                            // Its tabs can be unknown for a moment, but its
                            // server's live terminals end with it.
                            if let Some(core) = &self.terminal.core {
                                terminals.extend(core.lives().0);
                            }
                            (
                                tabs.len(),
                                self.terminal
                                    .core
                                    .as_ref()
                                    .and_then(|core| core.busy())
                                    .ok_or_else(|| crate::Error::Ssh(NO_LIST_YET.into()))?,
                                self.quiet_question(tabs.len(), &terminals),
                            )
                        }
                        NamedClose::Listed(listed) => {
                            let tabs = self.listed_tabs(&space).max(1);
                            // The discovery poll names its live terminals.
                            let runs = if listed.expect.end.is_empty() {
                                Runs::Ended
                            } else {
                                Runs::Shells
                            };
                            let quiet = self.close_asks(runs).then_some(Question {
                                tabs,
                                running: Running::Shells,
                            });
                            target.listed = Some(listed.expect);
                            (tabs, listed.busy, quiet)
                        }
                    };
                    target.asked = busy.clone();
                    named_question(tabs, &busy).or(quiet)
                }
            },
        };
        match question {
            None => self.close_space_now(&target),
            Some(question) => {
                crate::qa_ax::count("space_close_asked");
                self.shell.sidebar.close_confirm = Some(CloseConfirm {
                    target,
                    question,
                    at,
                });
                Ok(())
            }
        }
    }

    /// The confirmation's Close.
    pub(crate) fn confirm_space_close(&mut self) -> crate::Result<()> {
        let confirm = self
            .shell
            .sidebar
            .close_confirm
            .take()
            .ok_or(crate::Error::NativeMenu("no close to confirm"))?;
        self.close_space_now(&confirm.target)
    }

    /// The terminals of the space `space` of the connected host, as far as
    /// this connection lists them (a listed `space-<ms>` server's are in
    /// `CloseTarget::listed`).
    fn space_close_terminals(&self, kind: HerdrKind, space: &str) -> Vec<String> {
        match kind {
            HerdrKind::Herdr1 => snapshot(&self.terminal.live).map_or_else(Vec::new, |shown| {
                let panes = shown.panes.iter().filter(|pane| pane.workspace_id == space);
                panes.map(|pane| pane.pane_id.clone()).collect()
            }),
            HerdrKind::Herdr2 => {
                let tabs = self.core_space_tabs(space);
                tabs.into_iter().flat_map(|tab| tab.panes).collect()
            }
        }
    }

    /// Closes `target` if it is still the selected host's, on the same
    /// connection, still there and with the same terminals.
    pub(crate) fn close_space_now(&mut self, target: &CloseTarget) -> crate::Result<()> {
        if self.terminal.reconnect.target != target.host
            || self.terminal.link.generation != target.generation
            || self.terminal.herdr_kind() != target.kind
            || self.space_close_terminals(target.kind, &target.space) != target.terminals
        {
            return Err(crate::Error::Ssh(CLOSE_TARGET_CHANGED.into()));
        }
        match target.kind {
            HerdrKind::Herdr1 => self.input_transition(|this| this.close_workspace(target))?,
            HerdrKind::Herdr2 => match self.doc_space(&target.space) {
                Some(space) => {
                    self.try_core_command(crate::core::Command::CloseDocSpace(space.id))?;
                }
                None => {
                    let shown = MenuScope {
                        host: target.host.clone(),
                        space: Some(target.space.clone()),
                    };
                    let named = self
                        .named_close(&shown)
                        .map_err(|reason| crate::Error::Ssh(reason.into()))?;
                    let command = match (named, &target.listed) {
                        (NamedClose::Connected, None) => crate::core::Command::CloseNamedSpace {
                            asked: target.asked.clone(),
                        },
                        (NamedClose::Listed(now), Some(seen)) => {
                            // The same server, and nothing busy that the
                            // question did not name; the stop itself
                            // refuses a live terminal it was not told of.
                            if now.expect.core_id != seen.core_id || now.expect.pid != seen.pid {
                                return Err(crate::Error::Ssh(CLOSE_TARGET_CHANGED.into()));
                            }
                            if now.busy.iter().any(|t| !target.asked.contains(t)) {
                                return Err(crate::Error::Ssh(
                                    crate::core::NAMED_CLOSE_STARTED_SINCE.into(),
                                ));
                            }
                            crate::core::Command::CloseListedSpace {
                                name: target.space.clone(),
                                expect: seen.clone(),
                            }
                        }
                        _ => return Err(crate::Error::Ssh(CLOSE_TARGET_CHANGED.into())),
                    };
                    self.try_core_command(command)?;
                }
            },
        }
        crate::qa_ax::count("space_close_sent");
        self.observation.record(serde_json::json!({
            "kind": "space-close",
            "herdr": match target.kind {
                HerdrKind::Herdr1 => 1,
                HerdrKind::Herdr2 => 2,
            },
        }));
        Ok(())
    }

    /// Herdr 1's `workspace.close`, with the checks a tab's close has
    /// (`close_tab_by_id_inner`).
    fn close_workspace(&mut self, target: &CloseTarget) -> crate::Result<()> {
        if self.input_modal() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        if self.terminal.reconnect.suspended || self.terminal.live.version_mismatch.get().is_some()
        {
            return Err(crate::Error::Ssh(HOST_UNAVAILABLE.into()));
        }
        self.handoff.cancel();
        self.handoff.selection = None;
        self.actions.palette.retire();
        self.note_close();
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host busy".into()))?;
        let shown =
            snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        if !Method::WorkspaceClose.advertised_in(&live.methods) {
            return Err(crate::Error::Ssh(NO_CLOSE_METHOD.into()));
        }
        if !live.connected
            || live.surface.as_ref().is_some_and(|s| s.popup.is_some())
            || terminal.navigating.is_some()
        {
            return Err(crate::Error::Ssh(HOST_UNAVAILABLE.into()));
        }
        if shown.boot_id != target.boot
            || !shown
                .workspaces
                .iter()
                .any(|w| w.workspace_id == target.space)
        {
            return Err(crate::Error::Ssh(CLOSE_TARGET_CHANGED.into()));
        }
        let revision = shown.revision;
        let handle = terminal
            .link
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = handle
            .request(
                &target.boot,
                Method::WorkspaceClose,
                serde_json::json!({ "workspace_id": target.space }),
            )
            .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        terminal.navigating = Some(crate::board::Navigation {
            boot: target.boot.clone(),
            revision,
            target: crate::board::Target::Command,
            request: request.clone(),
        });
        terminal.input.detach();
        live.pending_request = Some(request);
        live.completed_request = None;
        live.failed_request = None;
        Ok(())
    }

    /// The open confirmation, drawn over everything where the menu was.
    pub(crate) fn render_space_close_confirm(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let confirm = self.shell.sidebar.close_confirm.clone()?;
        let button = |id: &'static str, label: &'static str, ink: u32| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Button)
                .aria_label(label)
                .relative()
                .flex()
                .items_center()
                .h(px(metric::MENU_ITEM))
                .px(px(metric::SIDE))
                .text_color(rgb(ink))
                .child(label)
        };
        let card = div()
            .id("sidebar-space-close")
            .debug_selector(|| "sidebar-space-close".into())
            .role(Role::Dialog)
            .aria_label(confirm.question.title())
            .w(px(CONFIRM_WIDTH))
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.sidebar.close_confirm = None;
                cx.notify();
            }))
            .child(
                div()
                    .px(px(metric::SIDE))
                    .py(px(metric::MENU_PADDING))
                    .child(confirm.question.title())
                    .child(
                        div()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(format!(
                                "{} {}",
                                menu_name(&confirm.target.name),
                                confirm.question.detail()
                            )),
                    ),
            )
            .child(
                button("sidebar-space-close-cancel", "Cancel", color::TEXT)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SIDEBAR_SPACE_CLOSE_CANCEL,
                        "Cancel close",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.sidebar.close_confirm = None;
                        cx.notify();
                    })),
            )
            .child(
                button("sidebar-space-close-confirm", "Close Space", color::RED)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::SIDEBAR_SPACE_CLOSE_CONFIRM,
                        "Close space",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Err(error) = this.confirm_space_close() {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    })),
            );
        // In a compact window it is over the terminal, whose touches it takes.
        let layer =
            crate::front_layer::front_layer(card.into_any_element(), self.front_layers.clone());
        Some(
            deferred(
                anchored()
                    .position(confirm.at)
                    .snap_to_window()
                    .child(layer),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "space_close_tests.rs"]
mod tests;
