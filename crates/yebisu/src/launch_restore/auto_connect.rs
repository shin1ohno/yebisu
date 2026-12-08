//! Auto-connect (owner decision 2026-12-06): every saved host whose
//! herdr-core server already answers gets a hidden Herdr 2 connection, so
//! its spaces stay listed and live whichever host is shown. It runs after a
//! launch restore and on a return to the foreground, only under `Return:
//! Automatic`, never on a Simulator QA launch or a device history run.
//!
//! No server is started for it. `hc connect` starts a server that is
//! absent, so the host is first asked by the discovery poll's read-only
//! query which servers answer, and only one of those is dialed: `default`,
//! else the newest `space-<ms>`, else the first other name. A host where
//! none answers, or that cannot be asked, gets no row and no notice. The
//! same question comes before every later dial of such a view (the redial,
//! Reconnect and a return to the foreground), so a server stopped on the
//! host stays stopped.
//!
//! A view opened here is the app's, not the user's, until the user selects
//! it: the launch record leaves it out, and the next launch asks again. Its
//! space becomes the host's selected one, so a later dial of the host never
//! falls back to `default`. A return whose question fails keeps the space
//! for `core_redial`, which asks again.
use super::Place;
use crate::{app::Smoke, shell::herdr2_frame::HERDR2_SESSION};
use gpui::Context;
use std::collections::BTreeSet;

/// The space to open of those whose server answered.
pub(super) fn pick(running: &BTreeSet<String>) -> Option<String> {
    if running.contains(HERDR2_SESSION) {
        return Some(HERDR2_SESSION.to_owned());
    }
    let newest = running
        .iter()
        .filter_map(|name| Some((name.strip_prefix("space-")?.parse::<u64>().ok()?, name)))
        .max()
        .map(|(_, name)| name.clone());
    newest.or_else(|| running.first().cloned())
}

fn probe_running_spaces(host: &str) -> crate::Result<BTreeSet<String>> {
    #[cfg(target_os = "ios")]
    {
        crate::core::probe_running_spaces(host)
    }
    #[cfg(not(target_os = "ios"))]
    {
        Err(crate::Error::Ssh(format!(
            "SSH unavailable in host test: {host}"
        )))
    }
}

impl Smoke {
    /// A new view only under `Return: Automatic` with no host being added; a
    /// view opened here is dialed again by Reconnect too (`again`). Never
    /// while a host job (add, delete) runs.
    fn auto_connect_allowed(&self, again: bool) -> bool {
        #[cfg(all(target_os = "ios", not(target_abi = "sim")))]
        if crate::history_device::active().is_some() {
            return false;
        }
        let open =
            again || (self.terminal.reconnect.automatic && self.shell.hosts_sheet.add.is_none());
        open && !self.terminal.reconnect.suspended && !self.setup.busy && !super::qa_launch()
    }

    fn has_herdr2_view(&self, host: &str) -> bool {
        (self.terminal.reconnect.target == host && self.terminal.core_mode)
            || self.board.hidden_core.contains_key(host)
    }

    /// Every saved host with no Herdr 2 view and none being restored
    /// (`restored`) is asked which servers answer.
    pub(crate) fn auto_connect_hosts(
        &mut self,
        restored: &BTreeSet<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.auto_connect_allowed(false) {
            return;
        }
        for host in self.setup.hosts.clone() {
            if !restored.contains(&host) && !self.has_herdr2_view(&host) {
                self.auto_connect(host, None, cx);
            }
        }
    }

    /// A return from Background, on a Mac of a minimised window: hosts whose
    /// server started meanwhile, once the launch restore is over, its spaces
    /// listed too (it asks its own hosts first).
    pub(crate) fn auto_connect_on_return(&mut self, cx: &mut Context<Self>) {
        if matches!(self.launch.phase, super::Phase::Done) && self.launch.pending == 0 {
            self.auto_connect_hosts(&BTreeSet::new(), cx);
        }
    }

    /// Dials a hidden view again: one opened here only while its server
    /// answers, any other at once.
    pub(crate) fn redial_hidden_core(
        &mut self,
        host: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .board
            .hidden_core
            .get(&host)
            .is_some_and(|view| view.auto_connected)
        {
            self.auto_connect(host, Some(name), cx);
        } else {
            self.resume_hidden_core(host, name, cx);
        }
    }

    /// Asks `host` which servers answer, then dials `space`, or for `None`
    /// the pick, only if its server is one of them.
    pub(crate) fn auto_connect(
        &mut self,
        host: String,
        space: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.launch.probing.insert(host.clone()) {
            return;
        }
        #[cfg(test)]
        let probe = self.launch.running_probe.clone();
        let asked = host.clone();
        let running = cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(probe) = probe {
                return probe(&asked);
            }
            probe_running_spaces(&asked)
        });
        cx.spawn(async move |weak, cx| {
            let running = running.await;
            let _ = weak.update(cx, |this, cx| {
                this.launch.probing.remove(&host);
                let chosen = match (&running, &space) {
                    (Ok(running), Some(space)) => running.contains(space).then(|| space.clone()),
                    (Ok(running), None) => pick(running),
                    (Err(_), _) => None,
                };
                let again = space.is_some();
                let dialed = chosen
                    .is_some_and(|name| this.open_auto_connected(host.clone(), name, again, cx));
                this.observation.record(serde_json::json!({
                    "kind": "auto-connect", "host": host, "again": again,
                    "answered": running.as_ref().map_or(0, BTreeSet::len),
                    "failed": running.is_err(), "dialed": dialed,
                }));
                cx.notify();
            });
        })
        .detach();
    }

    /// Dials `name` on `host` as a hidden view, unless the user or another
    /// dial took the host while its servers were asked. True if it dialed.
    fn open_auto_connected(
        &mut self,
        host: String,
        name: String,
        again: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.auto_connect_allowed(again) || !self.setup.hosts.contains(&host) {
            return false;
        }
        if self.terminal.reconnect.target == host && self.terminal.core_mode {
            return false;
        }
        let space = name.clone();
        match self.board.hidden_core.get(&host) {
            // A redial or a return: only while the view still waits for it.
            Some(view) => {
                let waiting = view.auto_connected
                    && !view.live.connected
                    && view.core.as_ref().is_none_or(|core| core.finished());
                if !again || !waiting {
                    return false;
                }
                self.resume_hidden_core(host.clone(), name, cx);
            }
            // The view went (selected, deleted) while its servers were asked.
            None if again => return false,
            None => self.open_restored_space(&host, name, None, Place::Hidden, cx),
        }
        if let Some(view) = self.board.hidden_core.get_mut(&host) {
            view.auto_connected = true;
        }
        // A later dial of the host (Reconnect once it is selected) goes to
        // this space, never to a `default` whose server did not answer.
        self.shell.herdr2.confirm_session(&host, &space);
        true
    }
}

#[cfg(test)]
#[path = "auto_connect_tests.rs"]
mod tests;
