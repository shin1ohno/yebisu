//! A look at an agent that has no tab (a helper, or another machine's
//! agent) opened from AGENTS (herdr-app issue 170). Its terminal is drawn as
//! a tab, but Close Tab, Close Pane and the tab's × go back to where the
//! person was and leave the agent running. Esc is the agent's. Going to
//! another tab or splitting the tab keeps it as a tab of its own.
use crate::{app::Smoke, core::Command};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Peek {
    host: String,
    session: String,
    generation: u64,
    address: String,
    back: String,
}

impl Smoke {
    /// Before a move to `address` in the session on screen: the look it
    /// starts when no tab holds that terminal.
    pub(crate) fn peek_at(&self, address: &str) -> Option<Peek> {
        if let Some(peek) = self.peek().filter(|peek| peek.address == address) {
            return Some(peek.clone());
        }
        let core = self.terminal.core.as_ref()?;
        let row = crate::actions::current_core_session(&self.terminal)?;
        let holds = |panes: &Vec<String>| panes.iter().any(|pane| pane == address);
        let in_doc = row.doc.as_ref().is_some_and(|doc| {
            let spaces = match &doc.state {
                crate::core::DocRows::Readable(spaces) => spaces.as_slice(),
                crate::core::DocRows::Unreadable => &[],
            };
            let mut tabs = spaces.iter().flat_map(|space| &space.tabs);
            tabs.any(|tab| holds(&tab.panes)) || doc.local.iter().any(holds)
        });
        if in_doc || row.tabs.iter().any(|tab| holds(&tab.panes)) {
            return None;
        }
        // One look after another goes back to the start of the first.
        let back = match self.peek() {
            Some(peek) => peek.back.clone(),
            None => crate::board::snapshot(&self.terminal.live)?
                .focused_pane_id
                .clone()?,
        };
        Some(Peek {
            host: self.terminal.reconnect.target.clone(),
            session: core.name().to_owned(),
            generation: self.terminal.link.generation,
            address: address.to_owned(),
            back,
        })
    }

    /// The look on screen, on the connection it began on.
    pub(crate) fn peek(&self) -> Option<&Peek> {
        let core = self.terminal.core.as_ref()?;
        self.shell.peek.as_ref().filter(|peek| {
            self.terminal.core_mode
                && peek.host == self.terminal.reconnect.target
                && peek.generation == self.terminal.link.generation
                && peek.session == core.name()
        })
    }

    /// Whether the tab of `panes` is only looked at.
    pub(crate) fn peeks_at(&self, panes: &[String]) -> bool {
        self.peek()
            .is_some_and(|peek| matches!(panes, [only] if *only == peek.address))
    }

    /// Goes back from the tab of `panes`; `None` when it is no look.
    pub(crate) fn leave_peek(&mut self, panes: &[String]) -> Option<crate::Result<()>> {
        let peek = self.peeks_at(panes).then(|| self.peek().cloned())??;
        let left = self.try_core_command(Command::Leave {
            address: peek.address,
            back: peek.back,
        });
        if left.is_ok() {
            self.note_close();
        }
        Some(left)
    }
}

/// Whether the look ends, or its tab stays, once `command` is sent.
pub(crate) fn ends(command: &Command) -> bool {
    matches!(
        command,
        Command::SelectTab(_)
            | Command::SelectDocSpace(_)
            | Command::FocusAddress(_)
            | Command::NewTab
            | Command::NewDocSpace
            | Command::Split
            | Command::SplitInDirection(_)
            | Command::Leave { .. }
    )
}
