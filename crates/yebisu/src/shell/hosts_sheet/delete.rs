//! Delete Host (#250, owner decision 2026-11-27): from the Edit sheet and
//! from a Hosts row's left swipe, both through one confirmation. OK
//! disconnects the host, moves the selection to the next saved host (none
//! left: the first-run screen) and starts `Job::Delete`, which forgets the
//! records on disk (`hosts/delete.rs`). The rules live here; `delete_view`
//! draws them.
use crate::{
    app::Smoke,
    hosts::{SavedHosts, next_selection, pin_owners, routes},
    setup::Job,
    terminal_view::TerminalView,
};
use gpui::{Context, ScrollHandle, point, px};
use std::collections::BTreeMap;

/// The confirmation the user answers before anything is deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeleteConfirm {
    pub(crate) host: String,
    /// The name the Hosts list shows for it.
    pub(crate) name: String,
    /// The host has a connection open, which closes first.
    pub(crate) connected: bool,
    /// Saved hosts that reach others through this one (§3.7): Delete is
    /// refused while any is left.
    pub(crate) jump_for: Vec<String>,
    /// Other saved hosts whose pin name is this host's: its key stays.
    pub(crate) shared: Vec<String>,
}

impl DeleteConfirm {
    /// The confirmation for `host` over `saved`, as saved targets only.
    pub(crate) fn new(saved: &SavedHosts, host: &str, name: String, connected: bool) -> Self {
        let jump_for = saved
            .targets
            .iter()
            .filter(|target| {
                *target != host
                    && saved
                        .options_of(target)
                        .jumps
                        .iter()
                        .any(|jump| jump == host)
            })
            .cloned()
            .collect();
        let shared = routes::pin_name(saved, host)
            .map(|pin_name| {
                pin_owners::owners(saved, &pin_name)
                    .into_iter()
                    .filter(|owner| *owner != host)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            host: host.to_owned(),
            name,
            connected,
            jump_for,
            shared,
        }
    }

    pub(crate) fn title(&self) -> String {
        format!("Delete {}?", self.name)
    }

    /// The host is a jump of another saved host: Delete is refused.
    pub(crate) fn refused(&self) -> bool {
        !self.jump_for.is_empty()
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        if self.refused() {
            // The same text as the store's refusal (`Error::JumpInUse`).
            return vec![
                crate::Error::JumpInUse {
                    target: self.host.clone(),
                    dependants: self.jump_for.join(", "),
                }
                .to_string(),
            ];
        }
        let mut lines = Vec::new();
        if self.connected {
            lines.push("Yebisu disconnects from it first.".to_owned());
        }
        lines.push(
            "This iPad forgets the host, its trusted host key, its saved tabs and what reopens at launch. Adding it again starts with the host key check.".to_owned(),
        );
        if !self.shared.is_empty() {
            lines.push(format!(
                "The key stays pinned: also used by {}",
                self.shared.join(", ")
            ));
        }
        lines.push(
            "This iPad's public key stays in ~/.ssh/authorized_keys on the host. Remove it there if the host no longer needs it.".to_owned(),
        );
        lines
    }
}

/// Each Hosts row scrolls sideways by the width of its Delete button, so a
/// left swipe shows it. GPUI's own scrolling does the work: a vertical pan
/// still scrolls the list, and a fling stops at the row's edge instead of
/// catching the next tap.
#[derive(Debug, Default)]
pub(crate) struct Swipes(BTreeMap<String, ScrollHandle>);

impl Swipes {
    pub(crate) fn handle(&mut self, host: &str) -> ScrollHandle {
        self.0.entry(host.to_owned()).or_default().clone()
    }

    /// Slides every row back over its Delete button.
    pub(crate) fn close_all(&self) {
        for handle in self.0.values() {
            handle.set_offset(point(px(0.), px(0.)));
        }
    }

    pub(crate) fn retain(&mut self, hosts: &[String]) {
        self.0.retain(|host, _| hosts.contains(host));
    }

    #[cfg(test)]
    pub(crate) fn offset(&self, host: &str) -> Option<f32> {
        self.0.get(host).map(|handle| f32::from(handle.offset().x))
    }
}

fn disconnect(view: &mut TerminalView) {
    view.core.take();
    view.link.pause();
    view.input.detach();
    view.open = false;
}

fn has_connection(view: &TerminalView) -> bool {
    view.live.connected || view.core.is_some() || view.link.handle.is_some()
}

impl Smoke {
    /// Delete in a row or Delete Host in the Edit sheet: ask first.
    pub(crate) fn hosts_ask_delete(&mut self, host: &str, cx: &mut Context<Self>) {
        if self.setup.busy || !self.setup.hosts.iter().any(|saved| saved == host) {
            return;
        }
        let saved = super::options_summary::saved_hosts(&self.setup);
        self.shell.hosts_sheet.delete = Some(DeleteConfirm::new(
            &saved,
            host,
            self.setup.host_name(host).display().to_owned(),
            self.host_connected(host),
        ));
        cx.notify();
    }

    pub(crate) fn hosts_cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.shell.hosts_sheet.delete = None;
        self.shell.hosts_sheet.swipes.close_all();
        cx.notify();
    }

    /// OK: disconnect, move the selection, then delete in the background.
    pub(crate) fn hosts_confirm_delete(&mut self, cx: &mut Context<Self>) {
        // A jump of another host is refused before anything disconnects.
        // So does a write of its variables, which must not land after it.
        if self.setup.busy
            || self.shell.hosts_sheet.env.busy()
            || self
                .shell
                .hosts_sheet
                .delete
                .as_ref()
                .is_some_and(DeleteConfirm::refused)
        {
            return;
        }
        let Some(confirm) = self.shell.hosts_sheet.delete.take() else {
            return;
        };
        let sheet = &mut self.shell.hosts_sheet;
        sheet.swipes.close_all();
        // The Edit sheet's host is going: back to the list under it.
        if sheet.add.take().is_some() {
            sheet.list_open = true;
            sheet.name = None;
            // As Cancel: a device-key read that waits for the sheet is dropped.
            self.setup.epoch = self.setup.epoch.wrapping_add(1);
        }
        self.forget_host_connections(&confirm.host, cx);
        self.start_job(Job::Delete(confirm.host), cx);
    }

    /// Any view of `host`, shown or hidden, has a connection open.
    pub(crate) fn host_connected(&self, host: &str) -> bool {
        let shown = self.terminal.reconnect.target == host && has_connection(&self.terminal);
        shown
            || [
                self.board.hidden.get(host),
                self.board.hidden_core.get(host),
            ]
            .into_iter()
            .flatten()
            .any(has_connection)
    }

    /// Closes every connection of `host` and forgets what memory holds for
    /// it. A shown terminal of it gives way to the next saved host, or, with
    /// none left (or when it was not on screen), to no terminal at all.
    pub(crate) fn forget_host_connections(&mut self, host: &str, cx: &mut Context<Self>) {
        // While its connections still say which machine it is.
        self.hand_inbox_on(host, cx);
        if self.terminal.reconnect.target == host {
            let index = self.setup.hosts.iter().position(|saved| saved == host);
            let remaining: Vec<String> = self
                .setup
                .hosts
                .iter()
                .filter(|saved| *saved != host)
                .cloned()
                .collect();
            let next = index.map_or_else(String::new, |index| next_selection(&remaining, index));
            if self.terminal.open && !next.is_empty() {
                // As a sidebar tap: the deleted host's view moves to the
                // hidden ones and is closed below.
                self.select_host(&next);
            } else {
                self.terminal.painter.retire_images(cx);
                self.input_transition(Self::clear_selected_terminal);
            }
        }
        for mut view in [
            self.board.hidden.remove(host),
            self.board.hidden_core.remove(host),
        ]
        .into_iter()
        .flatten()
        {
            view.painter.retire_images(cx);
            disconnect(&mut view);
        }
        self.shell.herdr2.forget_host(host);
        self.shell.hosts_sheet.states.forget(host);
        self.forget_sidebar_host(host, cx);
        self.forget_hidden_spaces(host, cx);
        cx.notify();
    }

    fn clear_selected_terminal(&mut self) {
        self.handoff.cancel();
        self.handoff.selection = None;
        self.terminal.input.detach();
        let mut next = TerminalView::default();
        self.carry_terminal_settings(&mut next);
        let mut previous = std::mem::replace(&mut self.terminal, next);
        disconnect(&mut previous);
        self.board.selection = self.board.selection.wrapping_add(1);
        self.smoke_mode = false;
    }

    /// Reply hook (`apply_setup_result`): the host is gone from disk.
    pub(crate) fn hosts_after_delete(&mut self, hosts: &SavedHosts, deleted: &str) {
        if self.setup_input.text.trim() == deleted {
            self.setup_input.set_text(hosts.selected.clone());
        }
        let sheet = &mut self.shell.hosts_sheet;
        sheet.swipes.retain(&hosts.targets);
        if hosts.targets.is_empty() && !self.terminal.open {
            // The first-run screen, as at a first launch: the Add host
            // sheet opens by itself.
            sheet.close();
            sheet.auto_opened = false;
        }
    }
}

#[cfg(test)]
#[path = "delete_tests.rs"]
mod tests;
