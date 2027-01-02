//! A space row kept from a link that ended names the core that listed it.
//! When the host answers with another core (it was set up again, or its state
//! was removed), the dial ends before anything is attached, and the row would
//! be refused at every tap: nothing refreshes it while the host is offline.
//! The row then forgets the old core, and the space is dialed once more
//! without its id and without the document space that was tapped: ids of the
//! old document mean nothing in the new one. The SSH host and its pinned key
//! are the same; only the server on it is new.
use crate::{app::Smoke, core::CORE_CHANGED, terminal_view::TerminalView};
use gpui::Context;

impl TerminalView {
    /// The space whose kept row met another core, once.
    fn take_changed_core(&mut self) -> Option<String> {
        if !self.kept_row_dial {
            return None;
        }
        let core = self.core.as_ref()?;
        if !core.finished() {
            return None;
        }
        self.kept_row_dial = false;
        if core.ended() != Some(CORE_CHANGED) {
            return None;
        }
        let name = core.name().to_owned();
        self.listed.core_changed(&name);
        Some(name)
    }
}

impl Smoke {
    /// Every poll: dials again the views whose tapped row met another core.
    pub(crate) fn poll_changed_core(&mut self, cx: &mut Context<Self>) {
        if self.terminal.reconnect.suspended {
            return;
        }
        if let Some(name) = self.terminal.take_changed_core() {
            let host = self.terminal.reconnect.target.clone();
            // A refusal is in the status already.
            let _ = self.connect_named_core(host, name, None, cx);
        }
        let hidden = self
            .board
            .hidden_core
            .iter_mut()
            .filter_map(|(host, view)| Some((host.clone(), view.take_changed_core()?)))
            .collect::<Vec<_>>();
        for (host, name) in hidden {
            self.resume_hidden_core(host, name, cx);
        }
    }
}
