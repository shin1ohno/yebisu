//! Commands that go to another agent or space by its place in the sidebar:
//! the host's `focus_agent`, `next_agent`, `switch_workspace` and the like,
//! and Option-Command-1 to 9 for the agents as the sidebar lists them (#891).
//! They need every host's rows, so they are outside the catalog, which knows
//! one terminal.
use super::{
    HerdrKind,
    herdr2_frame::{session::split_pane_identity, sidebar::CoreRow},
    sidebar::{AgentIdentity, model::HostEntry, view::SidebarTap},
    sidebar_list::{ListRow, ListSpace, merge},
};
use crate::{app::Smoke, board::snapshot};
use gpui::Context;
use sheprd_commands::Command;

pub(crate) fn is_jump(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        AgentNumber(1..=9)
            | NextAgent
            | PreviousAgent
            | WorkspaceNumber(1..=9)
            | NextWorkspace
            | PreviousWorkspace
    )
}

/// The place `command` names among `count`, `current` being the one in use.
fn place(command: Command, current: Option<usize>, count: usize) -> Option<usize> {
    use Command::*;
    let place = match (command, current) {
        (AgentNumber(number) | WorkspaceNumber(number), _) => usize::from(number).checked_sub(1)?,
        (NextAgent | NextWorkspace, Some(at)) => (at + 1).checked_rem(count)?,
        (PreviousAgent | PreviousWorkspace, Some(at)) => {
            (at + count).checked_sub(1)?.checked_rem(count)?
        }
        (NextAgent | NextWorkspace, None) => 0,
        (PreviousAgent | PreviousWorkspace, None) => count.checked_sub(1)?,
        _ => return None,
    };
    (place < count).then_some(place)
}

fn unavailable(command: Command, what: &str, count: usize) -> crate::Error {
    crate::Error::Ssh(match command.number() {
        Some(number) => format!("No {what} {number}; {count} here"),
        None => format!("No other {what}"),
    })
}

impl Smoke {
    /// The focused pane, if it is `agent`'s.
    fn is_focused_agent(&self, agent: &AgentIdentity) -> bool {
        if agent.host != self.terminal.reconnect.target || agent.kind != self.terminal.herdr_kind()
        {
            return false;
        }
        match agent.kind {
            HerdrKind::Herdr1 => snapshot(&self.terminal.live)
                .is_some_and(|shown| shown.focused_pane_id.as_ref() == Some(&agent.pane)),
            HerdrKind::Herdr2 => {
                let (session, address) = split_pane_identity(&agent.pane);
                self.terminal
                    .core
                    .as_ref()
                    .is_some_and(|core| core.name() == session)
                    && self
                        .core_tabs()
                        .iter()
                        .find(|tab| tab.active)
                        .and_then(|tab| tab.panes.get(tab.focused_pane))
                        .is_some_and(|pane| pane == address)
            }
        }
    }

    pub(crate) fn jump(&mut self, command: Command, cx: &mut Context<Self>) -> crate::Result<()> {
        if self.input_modal() || self.new_space_open() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        // As drawn, so a number is the row the user counts to.
        let query = self.sidebar_filter().to_owned();
        let rows = self.sidebar_rows(&query);
        if matches!(
            command,
            Command::AgentNumber(_) | Command::NextAgent | Command::PreviousAgent
        ) {
            let agents = self.drawn_agents(&rows);
            let current = agents.iter().position(|id| self.is_focused_agent(id));
            let id = place(command, current, agents.len())
                .and_then(|at| agents.get(at).cloned())
                .ok_or_else(|| unavailable(command, "agent", agents.len()))?;
            let host = rows
                .hosts
                .iter()
                .find(|host| host.host == id.host && host.kind == id.kind)
                .ok_or_else(|| unavailable(command, "agent", agents.len()))?;
            return match id.kind {
                HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                    host: id.host,
                    pane: id.pane,
                    boot: host.boot.clone(),
                    generation: host.generation,
                }),
                HerdrKind::Herdr2 => self.open_herdr2_row(
                    &id.host,
                    &host.boot,
                    host.generation,
                    CoreRow::Agent(id.pane),
                    cx,
                ),
            };
        }
        let kind = self.terminal.herdr_kind();
        let target = &self.terminal.reconnect.target;
        let host = rows
            .hosts
            .iter()
            .find(|host| host.host == *target && host.kind == kind)
            .ok_or_else(|| unavailable(command, "space", 0))?;
        let spaces = self.drawn_spaces(host);
        let current = spaces.iter().position(|space| space.entry.current);
        let space = place(command, current, spaces.len())
            .and_then(|at| spaces.get(at))
            .ok_or_else(|| unavailable(command, "space", spaces.len()))?;
        let (name, id) = (host.host.clone(), space.entry.id.clone());
        match kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Space {
                host: name,
                id,
                boot: host.boot.clone(),
                generation: host.generation,
            }),
            HerdrKind::Herdr2 => {
                self.open_herdr2_row(&name, &host.boot, host.generation, CoreRow::Space(id), cx)
            }
        }
    }

    /// The spaces of `host` as its rows stand, its groups first: without the
    /// ones hidden on this iPad or folded away.
    fn drawn_spaces(&self, host: &HostEntry) -> Vec<ListSpace> {
        let mut rows = merge(std::slice::from_ref(host), &self.setup);
        rows.retain(|row| match row {
            ListRow::Space(space) => {
                space.kind != HerdrKind::Herdr2
                    || !(self.shell.hidden_spaces).hides(&space.host, &space.entry.id)
            }
            _ => true,
        });
        self.shell.sidebar.groups.drawn_order(rows)
    }

    /// The jump a key asked for; what stops it stays until the next key.
    pub(crate) fn jump_by_key(&mut self, command: Command, cx: &mut Context<Self>) {
        self.actions.key_status = self.jump(command, cx).err().map(|error| {
            crate::actions::KeyStatus::new(error.to_string(), &self.terminal, self.board.selection)
        });
        cx.notify();
    }
}

#[cfg(test)]
#[path = "jump_tests.rs"]
mod tests;
