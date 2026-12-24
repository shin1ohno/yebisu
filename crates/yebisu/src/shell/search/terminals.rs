//! TERMINALS in the search panel: every terminal of every connected host that
//! has no AGENTS row, plain shells included. The matching and the order are
//! `yebisu_parity::jump`'s.
use super::results::{CoreTarget, RowTarget};
use crate::{
    app::Smoke,
    board::snapshot,
    core::kin::Facts,
    shell::{
        HerdrKind,
        herdr2_frame::session::split_pane_identity,
        sidebar::{
            model::HostEntry,
            terminals::{self, HostTerminal},
            view::SidebarTap,
        },
        sidebar_status::SidebarStatus,
    },
};
use std::collections::HashSet;
use yebisu_parity::jump::{Entry, LIMIT, search};

pub(crate) const TERMINALS: &str = "TERMINALS";

/// One terminal the panel lists.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) spoken: String,
    pub(crate) status: SidebarStatus,
    pub(crate) target: RowTarget,
}

/// What a terminal's row says after its name: its folder and where it is.
fn detail(terminal: &HostTerminal, parent: Option<&str>, host: &str) -> String {
    let mut parts = Vec::new();
    if let Some(parent) = parent {
        parts.push(format!("from {parent}"));
    }
    let folder = terminal.folder.trim_end_matches('/');
    if !folder.is_empty() && folder != terminal.label() {
        parts.push(folder.to_owned());
    }
    parts.extend(terminal.space.clone());
    parts.push(host.to_owned());
    parts.join(" · ")
}

fn target(host: &HostEntry, terminal: &HostTerminal) -> RowTarget {
    let pane = terminal.pane.clone();
    match host.kind {
        HerdrKind::Herdr1 => RowTarget::Herdr1(SidebarTap::Agent {
            host: host.host.clone(),
            pane,
            boot: host.boot.clone(),
            generation: host.generation,
        }),
        HerdrKind::Herdr2 => RowTarget::Herdr2 {
            host: host.host.clone(),
            boot: host.boot.clone(),
            generation: host.generation,
            row: CoreTarget::Agent(pane),
        },
    }
}

/// The terminals of `hosts` that `query` finds and AGENTS does not list, the
/// best match first; without a query the last used ones first.
pub(crate) fn find(app: &Smoke, hosts: &[HostEntry], query: &str) -> Vec<Found> {
    let mut entries = Vec::new();
    let mut terminals = Vec::new();
    for host in hosts {
        let name = app.setup.host_name(&host.host).to_string();
        let agents: HashSet<&str> = host
            .agents
            .iter()
            .map(|line| line.row.identity.pane.as_str())
            .collect();
        for terminal in &host.terminals {
            if agents.contains(terminal.pane.as_str()) {
                continue;
            }
            // Herdr 1 pane ids live as long as the daemon's boot.
            let (session, address) = match host.kind {
                HerdrKind::Herdr1 => (host.boot.as_str(), terminal.pane.as_str()),
                HerdrKind::Herdr2 => split_pane_identity(&terminal.pane),
            };
            let recents = &app.shell.search.recent.recents;
            entries.push(Entry {
                key: terminals.len() as u64,
                name: terminal.name.clone(),
                title: terminal.title.clone(),
                program: terminal.program.clone(),
                folder: terminal.folder.clone(),
                space: terminal.space.clone().unwrap_or_default(),
                tab: terminal.tab_name.clone(),
                // Its saved name and the address it is reached at.
                host: format!("{name} {}", host.host),
                address: address.to_owned(),
                mark: terminal.status.mark(),
                parent: None,
                last_used_ms: recents.last_used(&host.host, session, address),
            });
            terminals.push((host, terminal, name.clone()));
        }
    }
    search(&entries, query, LIMIT)
        .into_iter()
        .filter_map(|hit| terminals.get(usize::try_from(hit.key).ok()?))
        .map(|(host, terminal, name)| {
            let parent = terminal.parent.as_ref().and_then(|parent| {
                host.terminals
                    .iter()
                    .find(|known| &known.pane == parent)
                    .map(HostTerminal::label)
            });
            let detail = detail(terminal, parent, name);
            let label = terminal.label();
            Found {
                title: match parent {
                    Some(_) => format!("↳ {label}"),
                    None => label.to_owned(),
                },
                spoken: format!("Open {label}, {detail}"),
                detail,
                status: terminal.status,
                target: target(host, terminal),
            }
        })
        .collect()
}

impl HostTerminal {
    /// What a tab is called by its lead pane: the tab's own name, then what
    /// the terminal does, then its name and its program.
    fn tab_title(&self) -> Option<&str> {
        [&self.tab_name, &self.title, &self.name, &self.program]
            .into_iter()
            .map(String::as_str)
            .find(|text| !text.is_empty())
    }
}

impl Smoke {
    /// Every terminal of the session on the screen.
    pub(crate) fn shown_terminals(&self) -> Vec<HostTerminal> {
        if !self.terminal.core_mode {
            return snapshot(&self.terminal.live).map_or_else(Vec::new, terminals::herdr1);
        }
        let Some(core) = &self.terminal.core else {
            return Vec::new();
        };
        let sessions = core.sessions(self.terminal.live.input_epoch);
        let Some(session) = sessions.iter().find(|row| row.name == core.name()) else {
            return Vec::new();
        };
        let facts = core.facts();
        let nothing = Facts::default();
        let facts = facts
            .get(core.name())
            .map_or(&nothing, |facts| facts.as_ref());
        let places = terminals::places(session);
        terminals::herdr2(
            session,
            &core.statuses().unwrap_or_default(),
            facts,
            &places,
        )
    }

    /// What each tab of the row is called, in its order.
    pub(crate) fn tab_titles(&self) -> Vec<Option<String>> {
        let shown = self.shown_terminals();
        let title = |pane: Option<&str>| {
            let known = shown
                .iter()
                .find(|terminal| Some(split_pane_identity(&terminal.pane).1) == pane)?;
            known.tab_title().map(str::to_owned)
        };
        if self.terminal.core_mode {
            return self
                .core_tabs()
                .iter()
                .map(|tab| title(tab.panes.get(tab.focused_pane).map(String::as_str)))
                .collect();
        }
        let Some(snapshot) = snapshot(&self.terminal.live) else {
            return Vec::new();
        };
        snapshot
            .tabs
            .iter()
            .filter(|tab| Some(&tab.workspace_id) == snapshot.focused_workspace_id.as_ref())
            .map(|tab| {
                let lead = snapshot
                    .panes
                    .iter()
                    .filter(|pane| pane.tab_id == tab.tab_id)
                    .min_by_key(|pane| !pane.focused);
                title(lead.map(|pane| pane.pane_id.as_str()))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod tests;
