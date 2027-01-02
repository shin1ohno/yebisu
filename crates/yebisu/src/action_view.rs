#[cfg(test)]
use crate::actions::catalog;
use crate::{app::Smoke, board::snapshot, kept::Kind};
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
        let inbox = self.terminal.link.inbox.clone();
        let Some(mut live) = self.free_state(&inbox)? else {
            let (host, id, boot) = (host.to_owned(), id.to_owned(), boot.to_owned());
            return self.keep(Kind::Moves, move |this, _, _| {
                this.focus_tab(&host, &id, &boot, generation)
            });
        };
        let terminal = &mut self.terminal;
        let s = snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        if !live.connected
            || live.surface.as_ref().is_some_and(|s| s.popup.is_some())
            || terminal.navigating.is_some()
            || s.boot_id != boot
            || !s
                .tabs
                .iter()
                .any(|t| t.tab_id == id && Some(&t.workspace_id) == s.focused_workspace_id.as_ref())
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
        let navigation = crate::board::Navigation {
            boot: boot.into(),
            revision: s.revision,
            target: crate::board::Target::Tab(id.into()),
            request,
        };
        let state = (&mut terminal.navigating, &mut terminal.switch);
        navigation.begin(handle, &mut live, state, true);
        self.actions.palette.retire();
        Ok(())
    }
}
