//! A look at an agent that has no tab (a helper, or another machine's
//! agent) opened from AGENTS (herdr-app issue 170). Its terminal is drawn as
//! a tab, but Close Tab, Close Pane and the tab's × go back to where the
//! person was and leave the agent running. Esc is the agent's. Going to
//! another tab or splitting the tab keeps it as a tab of its own. A link that
//! drops does not: the look is on the core it began on, not on a connection.
use crate::{
    app::Smoke,
    core::{Command, DocRows, SessionInfo},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Peek {
    host: String,
    session: String,
    /// The core's own id: its terminal addresses mean the same on every
    /// connection to it, and nothing on another core.
    core: String,
    address: String,
    back: String,
    /// Close was sent; the look is over once its tab is gone.
    leaving: bool,
}

/// Whether a tab of the session, drawn or in its document, has `address`.
fn has_tab(row: &SessionInfo, address: &str) -> bool {
    let holds = |panes: &Vec<String>| panes.iter().any(|pane| pane == address);
    let in_doc = row.doc.as_ref().is_some_and(|doc| {
        let spaces = match &doc.state {
            DocRows::Readable(spaces) => spaces.as_slice(),
            DocRows::Unreadable => &[],
        };
        let mut tabs = spaces.iter().flat_map(|space| &space.tabs);
        tabs.any(|tab| holds(&tab.panes)) || doc.local.iter().any(holds)
    });
    in_doc || row.tabs.iter().any(|tab| holds(&tab.panes))
}

/// The look that opening `address` starts in the session `row` of `host`,
/// which is not on screen: it goes back to that session's own tab. A session
/// without one goes to any other tab it gets.
pub(crate) fn elsewhere(host: &str, row: &SessionInfo, address: &str) -> Option<Peek> {
    if has_tab(row, address) {
        return None;
    }
    let front = row.tabs.iter().find(|tab| tab.active);
    let back = front.and_then(|tab| tab.panes.get(tab.focused_pane));
    Some(Peek {
        host: host.to_owned(),
        session: row.name.clone(),
        core: row.core_id.clone()?,
        address: address.to_owned(),
        back: back.cloned().unwrap_or_default(),
        leaving: false,
    })
}

impl Smoke {
    /// Before a move to `address` in the session on screen: the look it
    /// starts when no tab holds that terminal.
    pub(crate) fn peek_at(&self, address: &str) -> Option<Peek> {
        if let Some(peek) = self.peek().filter(|peek| peek.address == address) {
            let leaving = false;
            return Some(Peek {
                leaving,
                ..peek.clone()
            });
        }
        let core = self.terminal.core.as_ref()?;
        let row = crate::actions::current_core_session(&self.terminal)?;
        if has_tab(&row, address) {
            return None;
        }
        // One look after another goes back to the start of the first.
        let front = crate::board::snapshot(&self.terminal.live)?
            .focused_pane_id
            .clone()?;
        let back = match self.peek().filter(|peek| peek.address == front) {
            Some(peek) => peek.back.clone(),
            None => front,
        };
        Some(Peek {
            host: self.terminal.reconnect.target.clone(),
            session: core.name().to_owned(),
            core: core.core_id()?,
            address: address.to_owned(),
            back,
            leaving: false,
        })
    }

    /// The look on screen, on the core it began on.
    pub(crate) fn peek(&self) -> Option<&Peek> {
        let core = self.terminal.core.as_ref()?;
        self.shell.peek.as_ref().filter(|peek| {
            self.terminal.core_mode
                && peek.host == self.terminal.reconnect.target
                && peek.session == core.name()
                && core.core_id().as_ref() == Some(&peek.core)
        })
    }

    /// Whether the tab of `panes` is only looked at.
    pub(crate) fn peeks_at(&self, panes: &[String]) -> bool {
        self.peek()
            .is_some_and(|peek| matches!(panes, [only] if *only == peek.address))
    }

    /// Goes back from the tab of `panes`; `None` when it is no look. It stays
    /// one until its tab is gone, so no second press can end the agent.
    pub(crate) fn leave_peek(&mut self, panes: &[String]) -> Option<crate::Result<()>> {
        let peek = self.peeks_at(panes).then(|| self.peek().cloned())??;
        let left = self.try_core_command(Command::Leave {
            address: peek.address,
            back: peek.back,
        });
        if left.is_ok() {
            self.note_close();
            if let Some(peek) = self.shell.peek.as_mut() {
                peek.leaving = true;
            }
        }
        Some(left)
    }

    /// Forgets a look that was left once its tab is gone.
    pub(crate) fn poll_peek(&mut self) {
        let left = self.peek().filter(|peek| peek.leaving);
        let gone = left.is_some_and(|peek| {
            crate::actions::current_core_session(&self.terminal).is_some_and(|row| {
                let mut panes = row.tabs.iter().flat_map(|tab| &tab.panes);
                !panes.any(|pane| *pane == peek.address)
            })
        });
        if gone {
            self.shell.peek = None;
        }
    }

    /// Whether the look ends, and its tab stays, once `command` is sent.
    pub(crate) fn ends_peek(&self, command: &Command) -> bool {
        match command {
            // Its own tab is where the person is already.
            Command::SelectTab(id) => {
                let mut tabs = self.core_tabs().into_iter();
                !tabs.any(|tab| tab.id == *id && self.peeks_at(&tab.panes))
            }
            Command::SelectDocSpace(_)
            | Command::FocusAddress(_)
            | Command::NewTab
            | Command::NewDocSpace
            | Command::Split
            | Command::SplitInDirection(_) => true,
            _ => false,
        }
    }
}
