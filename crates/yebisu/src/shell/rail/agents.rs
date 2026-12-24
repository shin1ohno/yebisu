use super::{RailItem, RailItemKind, RailTarget};
use crate::{
    app::Smoke,
    shell::{
        herdr2_frame::sidebar::herdr2_hosts,
        sidebar::{
            model::{HostEntry, order_hosts},
            view::host_entries,
        },
        sidebar_list::sources,
        sidebar_status::SidebarStatus,
    },
    terminal_view::TerminalView,
};

impl Smoke {
    pub(super) fn rail_core_hosts(&self) -> Vec<HostEntry> {
        herdr2_hosts(&self.shell.sidebar, &self.terminal, &self.board.hidden_core)
    }

    pub(super) fn rail_terminal(&self, host: &str) -> Option<&TerminalView> {
        self.board
            .terminals(&self.terminal)
            .find(|terminal| terminal.reconnect.target == host)
    }

    /// The agents of `host` that wait for an answer, in a space or not.
    pub(super) fn rail_host_needs(&self, host: &str) -> usize {
        self.rail_agent_items()
            .iter()
            .filter(|item| {
                item.status == Some(SidebarStatus::NeedsYou)
                    && matches!(&item.target, RailTarget::Agent { id, .. } if id.host == host)
            })
            .count()
    }

    /// How many agents wait and failed on each host row, from the agents'
    /// own rows, so that one in no space counts too. A waiting agent's row
    /// gets the mark that tells it from a failed one.
    pub(super) fn count_rail_needs(items: &mut [RailItem], agents: &mut [RailItem]) {
        for item in items.iter_mut() {
            let RailTarget::Host(host) = &item.target else {
                continue;
            };
            let of = |status: SidebarStatus| {
                let on = |agent: &&RailItem| {
                    let here = agent.agent().is_some_and(|id| id.host == *host);
                    here && agent.status == Some(status)
                };
                agents.iter().filter(on).count()
            };
            (item.needs, item.error) = (of(SidebarStatus::NeedsYou), of(SidebarStatus::Error));
        }
        for agent in agents {
            agent.needs = usize::from(agent.status == Some(SidebarStatus::NeedsYou));
        }
    }

    pub(super) fn rail_agent_items(&self) -> Vec<RailItem> {
        let state = &self.shell.sidebar;
        let mut hosts = sources(
            host_entries(
                state,
                &self.terminal,
                self.board.hidden.iter().chain(&self.board.hidden_core),
            ),
            self.rail_core_hosts(),
        );
        if state.host_order.is_empty() {
            order_hosts(&mut hosts, &self.setup.hosts);
        }
        state
            .ordered_agents(&hosts)
            .into_iter()
            .filter_map(|line| {
                let id = line.row.identity;
                let host = hosts
                    .iter()
                    .find(|host| host.host == id.host && host.kind == id.kind)?;
                Some(RailItem {
                    kind: RailItemKind::Agent,
                    name: line.shown,
                    host: self.setup.host_name(&id.host).to_string(),
                    space: line.space,
                    herdr: id.kind,
                    status: Some(line.row.status),
                    connected: true,
                    current: false,
                    pinned: state.is_agent_pinned(&id, &host.boot),
                    needs: 0,
                    error: 0,
                    boot: host.boot.clone(),
                    generation: host.generation,
                    icon: Some(line.row.icon),
                    target: RailTarget::Agent {
                        id,
                        workspace_id: line.space_id,
                        boot: host.boot.clone(),
                        generation: host.generation,
                    },
                })
            })
            .collect()
    }
}
