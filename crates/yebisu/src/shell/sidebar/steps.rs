//! Next Agent and Previous Agent: they follow AGENTS as it is drawn now, over
//! every connected host: its headings, its helpers below their agent, and
//! without what is folded away.
use super::{
    AgentIdentity,
    family_rows::{self, FamilyRow},
    model::{AgentLine, HostEntry},
    view::SidebarTap,
};
use crate::{
    Error, Result,
    app::Smoke,
    shell::{HerdrKind, herdr2_frame::sidebar::CoreRow},
};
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
        .ok_or_else(|| Error::Settings("No agents on your connected hosts".into()))
}

impl Smoke {
    /// The agents of `families` from top to bottom. A plain shell below an
    /// agent is drawn too, but it is none.
    fn drawn_agents(&self, families: Vec<FamilyRow>, hosts: &[HostEntry]) -> Vec<AgentLine> {
        let by = self.shell.sidebar.agent_groups;
        let name = |host: &str| self.setup.host_name(host);
        family_rows::grouped(families, by, hosts, name)
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(|row| row.line)
            .filter(|line| line.row.status.is_agent())
            .collect()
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
        let rows = self.sidebar_rows("");
        let agents = self.drawn_agents(rows.families, &rows.hosts);
        let shown = agents
            .iter()
            .map(|line| &line.row.identity)
            .find(|id| self.agent_in_front(id));
        let id = step(&agents, shown, command)?.row.identity.clone();
        let host = rows
            .hosts
            .iter()
            .find(|host| host.host == id.host && host.kind == id.kind)
            .ok_or_else(|| Error::Ssh("The agent's host is gone".into()))?;
        match id.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                host: id.host,
                pane: id.pane,
                boot: host.boot.clone(),
                generation: host.generation,
            })?,
            HerdrKind::Herdr2 => self.open_herdr2_row(
                &id.host,
                &host.boot,
                host.generation,
                CoreRow::Agent(id.pane),
                cx,
            )?,
        }
        cx.notify();
        Ok(())
    }
}
