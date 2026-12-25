//! Next Agent and Previous Agent: they follow AGENTS as it is drawn now, over
//! every connected host: its headings, its helpers below their agent, and
//! without what is folded away.
use super::{
    AgentIdentity, family_rows,
    model::{AgentLine, HostEntry},
};
use crate::{Error, Result, app::Smoke, settings::sidebar_view::SidebarView};
use gpui::Context;
use sheprd_commands::Command;

/// The agent `command` goes to from `shown`, in `lines` as drawn. `shown` is
/// looked up as itself, never as the agent that started it: a helper with a
/// row has a place of its own. Without a row of its own the round starts at
/// its beginning.
pub(crate) fn step<'a>(
    lines: &'a [AgentLine],
    shown: Option<&AgentIdentity>,
    command: Command,
) -> Result<&'a AgentLine> {
    let count = lines.len();
    let at = shown.and_then(|id| lines.iter().position(|line| line.row.identity == *id));
    let next = match (command, at) {
        (Command::NextAgent, Some(at)) => (at + 1) % count,
        (Command::PreviousAgent, Some(at)) => (at + count - 1) % count,
        (Command::PreviousAgent, None) => count.wrapping_sub(1),
        _ => 0,
    };
    lines
        .get(next)
        .ok_or_else(|| Error::Settings("There are no agents in the list".into()))
}

/// The agent whose place `front` has: its own, or for a helper that is
/// folded away the one of the nearest agent above it that is drawn.
fn place<'a>(
    front: &AgentIdentity,
    lines: &'a [AgentLine],
    hosts: &[HostEntry],
) -> Option<&'a AgentIdentity> {
    let host = hosts
        .iter()
        .find(|host| host.host == front.host && host.kind == front.kind);
    let mut pane = front.pane.as_str();
    for _ in 0..=yebisu_parity::family::MAX_DEPTH {
        let drawn = lines
            .iter()
            .map(|line| &line.row.identity)
            .find(|id| id.pane == pane && id.host == front.host && id.kind == front.kind);
        if drawn.is_some() {
            return drawn;
        }
        let mut terminals = host?.terminals.iter();
        pane = terminals
            .find(|terminal| terminal.pane == pane)?
            .parent
            .as_deref()?;
    }
    None
}

impl Smoke {
    /// The rows of AGENTS as they are drawn, top to bottom: those of the rail,
    /// or of the list with its view, groups and filter. A compact window's
    /// drawer has that list also while it is closed. `every` also gives the
    /// agents that the Inbox folds into their tab's row.
    pub(super) fn agents_in_order(&mut self, every: bool) -> (Vec<AgentLine>, Vec<HostEntry>) {
        if !self.sidebar_list_drawn() && !self.compact_active() {
            let rows = self.sidebar_rows("");
            return (rows.agents, rows.hosts);
        }
        let query = self.sidebar_filter().to_owned();
        let rows = self.sidebar_rows(&query);
        let (hosts, lines) = (rows.hosts, rows.agents);
        if self.shell.sidebar.view == SidebarView::Inbox {
            let order = self.inbox_order(&lines, every).into_iter();
            let line = |id| lines.iter().find(|line| line.row.identity == id).cloned();
            return (order.filter_map(line).collect(), hosts);
        }
        let by = self.shell.sidebar.agent_groups;
        let name = |host: &str| self.setup.host_name(host);
        let groups = family_rows::grouped(rows.families, by, &hosts, name);
        let rows = groups.into_iter().flat_map(|(_, rows)| rows);
        (rows.map(|row| row.line).collect(), hosts)
    }

    /// Opens the agent's terminal as a tap on its row does.
    pub(crate) fn run_agent_command(
        &mut self,
        command: Command,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.actions.key_status = None;
        if self.input_modal() || self.new_space_open() {
            return Err(Error::Settings("Close the sheet first".into()));
        }
        if command == Command::WorkspacePicker {
            self.toggle_sidebar_cursor()?;
            cx.notify();
            return Ok(());
        }
        let (mut agents, hosts) = self.agents_in_order(true);
        // A plain shell below an agent is drawn too, but it is none.
        agents.retain(|line| line.row.status.is_agent());
        let front = self.pane_in_front();
        // A helper that was only looked at since is where the person is.
        let looked = front.as_ref().and_then(|f| self.shell.sidebar.looked_at(f));
        let mut from = looked.iter().chain(&front);
        let shown = from.find_map(|id| place(id, &agents, &hosts));
        let id = step(&agents, shown, command)?.row.identity.clone();
        let host = hosts
            .iter()
            .find(|host| host.host == id.host && host.kind == id.kind)
            .ok_or_else(|| Error::Ssh("The agent's host is gone".into()))?;
        let (boot, generation) = (host.boot.clone(), host.generation);
        self.open_agent(&id, &boot, generation, cx)?;
        cx.notify();
        Ok(())
    }
}
