#[cfg(test)]
use crate::actions::catalog;
use crate::{app::Smoke, board::snapshot};
#[cfg(any(
    test,
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
use sheprd_commands::Command;

impl Smoke {
    /// The small line under a disabled palette row (issue #143 AC15): on
    /// Herdr 2 the Rename rows say why they are disabled (Rename Pane
    /// always; Rename Space and Rename Tab without the document's, #144 D3).
    #[cfg(any(
        test,
        all(target_os = "ios", target_abi = "sim", feature = "test-support")
    ))]
    pub(crate) fn palette_reason(&self, command: Command, enabled: bool) -> Option<&'static str> {
        let rename = matches!(
            command,
            Command::RenamePane | Command::RenameTab | Command::RenameWorkspace
        );
        if !rename || enabled || !self.terminal.core_mode {
            return None;
        }
        crate::shell::rename::herdr2::command_unavailable(&self.terminal, command)
            .or(Some(crate::shell::rename::HERDR2))
    }

    /// The commands the palette list shows (the whole supported catalog
    /// but the palette itself).
    #[cfg(test)]
    pub(crate) fn palette_commands(&self) -> Vec<Command> {
        catalog(&self.terminal)
            .into_iter()
            .map(|a| a.info.command)
            .filter(|c| *c != Command::Palette)
            .collect()
    }

    /// Asks the connected Herdr 1 host for `method`. Its answer, or why it
    /// refused, ends the navigation as every other command's does.
    pub(crate) fn herdr1_request(
        &mut self,
        boot: &str,
        method: sheprd_client::Method,
        params: serde_json::Value,
    ) -> crate::Result<()> {
        self.input_transition(|this| {
            let terminal = &mut this.terminal;
            let mut live = terminal
                .link
                .inbox
                .try_lock()
                .map_err(|_| crate::Error::Ssh("Host busy".into()))?;
            let shown = snapshot(&live).filter(|shown| shown.boot_id == boot);
            let revision = shown
                .map(|shown| shown.revision)
                .filter(|_| {
                    live.connected
                        && live.version_mismatch.get().is_none()
                        && terminal.navigating.is_none()
                        && method.advertised_in(&live.methods)
                })
                .ok_or_else(|| crate::Error::Ssh(crate::shell::tab_row::HOST_UNAVAILABLE.into()))?;
            let handle = terminal.link.handle.as_ref();
            let handle = handle.ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
            let request = handle
                .request(boot, method, params)
                .map_err(|error| crate::Error::Ssh(error.to_string()))?;
            terminal.navigating = Some(crate::board::Navigation {
                boot: boot.to_owned(),
                revision,
                target: crate::board::Target::Command,
                request: request.clone(),
            });
            terminal.input.detach();
            live.pending_request = Some(request);
            live.completed_request = None;
            live.failed_request = None;
            Ok(())
        })
    }

    pub(crate) fn focus_tab(
        &mut self,
        host: &str,
        id: &str,
        boot: &str,
        generation: u64,
    ) -> crate::Result<()> {
        if self.terminal.reconnect.target != host || self.terminal.link.generation != generation {
            return Err(crate::Error::Ssh("Stale tab; tap again".into()));
        }
        let here = snapshot(&self.terminal.live).is_some_and(|shown| {
            let mut tabs = shown.tabs.iter();
            tabs.any(|tab| {
                tab.tab_id == id && Some(&tab.workspace_id) == shown.focused_workspace_id.as_ref()
            })
        });
        if !here {
            return Err(crate::Error::Ssh("Tab unavailable".into()));
        }
        self.focus_any_tab(host, id, boot, generation)
    }

    /// `focus_tab` for a tab of any space of the host.
    pub(crate) fn focus_any_tab(
        &mut self,
        host: &str,
        id: &str,
        boot: &str,
        generation: u64,
    ) -> crate::Result<()> {
        if self.terminal.reconnect.target != host || self.terminal.link.generation != generation {
            return Err(crate::Error::Ssh("Stale tab; tap again".into()));
        }
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host busy".into()))?;
        let s = snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        if !live.connected
            || live.surface.as_ref().is_some_and(|s| s.popup.is_some())
            || terminal.navigating.is_some()
            || s.boot_id != boot
            || !s.tabs.iter().any(|t| t.tab_id == id)
        {
            return Err(crate::Error::Ssh("Tab unavailable".into()));
        }
        let handle = terminal
            .link
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = handle
            .focus_tab(boot, id)
            .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        terminal.navigating = Some(crate::board::Navigation {
            boot: boot.into(),
            revision: s.revision,
            target: crate::board::Target::Command,
            request: request.clone(),
        });
        terminal.input.detach();
        live.pending_request = Some(request);
        live.completed_request = None;
        live.failed_request = None;
        self.actions.palette.retire();
        Ok(())
    }
}
