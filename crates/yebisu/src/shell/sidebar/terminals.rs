//! Every terminal of a host, agents and plain shells alike: what search
//! finds by any of its words and what nests a helper under the agent that
//! started it. The AGENTS rows stay the ones the status rules make.
use super::model::CAPTION_LIMIT;
use crate::{
    core::{DocRows, SessionInfo, kin, other_machine},
    shell::{
        herdr2_frame::{
            CoreStatus, core_status_to_sidebar,
            session::{one_line, pane_identity, space_identity},
        },
        sidebar_status::{SidebarStatus, from_agent_status},
    },
};
use sheprd_client::{
    protocol::ClientShellSnapshot,
    text::{caption, safe_text},
};
use std::collections::HashMap;

/// Where a terminal's tab is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The space row (`SpaceEntry::id`) and its name.
    pub(crate) space_id: String,
    pub(crate) space: String,
    /// The tab's position there, from 0.
    pub(crate) tab: usize,
    /// The tab's name when a person gave it one.
    pub(crate) named: Option<String>,
    /// The name a person gave the pane.
    pub(crate) pane: Option<String>,
}

/// One terminal of a host. Texts are one line and bounded; an empty one is
/// not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostTerminal {
    /// `AgentIdentity::pane`: the pane id, or the address with its session.
    pub(crate) pane: String,
    /// The `pane` of the terminal that started this one.
    pub(crate) parent: Option<String>,
    pub(crate) status: SidebarStatus,
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) program: String,
    pub(crate) folder: String,
    /// The space it counts in, or the other machine that runs it.
    pub(crate) space: Option<String>,
    /// From 1; 0 for a terminal in no tab.
    pub(crate) tab: u64,
    /// The tab's name when a person gave it one.
    pub(crate) tab_name: String,
}

impl HostTerminal {
    /// What a list calls it: the name given to it or to its tab, its title,
    /// its program, else the last part of its folder.
    pub(crate) fn label(&self) -> &str {
        let folder = self.folder.trim_end_matches('/');
        [
            self.name.as_str(),
            self.tab_name.as_str(),
            self.title.as_str(),
            self.program.as_str(),
            folder.rsplit('/').next().unwrap_or_default(),
        ]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or("Shell")
    }

    /// Everything a query can name it by, except its host.
    pub(crate) fn words(&self) -> String {
        [
            self.name.as_str(),
            self.title.as_str(),
            self.program.as_str(),
            self.folder.as_str(),
            self.space.as_deref().unwrap_or_default(),
            self.tab_name.as_str(),
            // The address, or the pane id, without its session.
            self.pane.rsplit('\0').next().unwrap_or_default(),
        ]
        .join(" ")
    }
}

/// The tab of each terminal of `session`: in a document space, else among
/// the session's own tabs (the iPad-only ones of a session with the
/// document). A terminal in no tab has none. The core lists those too: one
/// another client runs, and every terminal of the machines it added
/// (`box/t7`).
///
/// One pass over the tabs: looking every agent up in every space of a large
/// host takes agents x panes steps on each rebuild (issue 486).
pub(crate) fn places(session: &SessionInfo) -> HashMap<&str, Place> {
    let mut places = HashMap::new();
    if let Some(doc) = &session.doc
        && let DocRows::Readable(spaces) = &doc.state
    {
        for space in spaces {
            for (index, tab) in space.tabs.iter().enumerate() {
                for pane in &tab.panes {
                    pane_read();
                    places.entry(pane.as_str()).or_insert_with(|| Place {
                        space_id: space_identity(&space.id),
                        space: space.name.clone(),
                        tab: index,
                        named: (!tab.auto_name)
                            .then(|| one_line(&tab.label))
                            .filter(|name| !name.is_empty()),
                        pane: space.pane_names.get(pane).cloned(),
                    });
                }
            }
        }
    }
    let own = match &session.doc {
        None => session.tabs.iter().map(|tab| &tab.panes).collect(),
        Some(doc) => doc.local.iter().collect::<Vec<_>>(),
    };
    for (index, panes) in own.into_iter().enumerate() {
        for pane in panes {
            pane_read();
            places.entry(pane.as_str()).or_insert_with(|| Place {
                space_id: session.name.clone(),
                space: one_line(&session.name),
                tab: index,
                named: None,
                pane: None,
            });
        }
    }
    places
}

#[cfg(test)]
thread_local! {
    /// How many panes `places` read or `placed` looked up on this thread.
    pub(crate) static PANES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts for the test of issue 486; nothing in the app.
fn pane_read() {
    #[cfg(test)]
    PANES_READ.with(|read| read.set(read.get() + 1));
}

/// The place `address` counts in, and whether its own tab is there: a
/// terminal in no tab counts where the nearest one that started it has a tab.
fn placed(
    places: &HashMap<&str, Place>,
    facts: &kin::Facts,
    address: &str,
) -> Option<(Place, bool)> {
    pane_read();
    if let Some(place) = places.get(address) {
        return Some((place.clone(), true));
    }
    kin::above(facts, address)
        .into_iter()
        .find_map(|parent| places.get(parent))
        .map(|place| (place.clone(), false))
}

/// `placed` for each of `statuses`, in their order.
pub(crate) fn placed_all(
    session: &SessionInfo,
    statuses: &[CoreStatus],
    facts: &kin::Facts,
) -> Vec<Option<(Place, bool)>> {
    let places = places(session);
    statuses
        .iter()
        .map(|entry| placed(&places, facts, &entry.address))
        .collect()
}

/// The terminals of one confirmed Herdr 2 session; `placed` is `placed_all`'s.
pub(crate) fn herdr2(
    session: &SessionInfo,
    statuses: &[CoreStatus],
    facts: &kin::Facts,
    placed: &[Option<(Place, bool)>],
) -> Vec<HostTerminal> {
    let unknown = kin::Fact::default();
    statuses
        .iter()
        .zip(placed)
        .map(|(entry, place)| {
            let address = entry.address.as_str();
            let fact = facts.get(address).unwrap_or(&unknown);
            let own = place.as_ref().filter(|(_, own)| *own).map(|(p, _)| p);
            let title = entry
                .status
                .as_ref()
                .map(|status| one_line(&status.title))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| fact.title.clone());
            HostTerminal {
                pane: pane_identity(&session.name, address),
                parent: fact
                    .parent
                    .as_deref()
                    .map(|parent| pane_identity(&session.name, parent)),
                status: core_status_to_sidebar(Some(entry)),
                name: fact.name.clone(),
                title,
                program: fact.program.clone(),
                folder: fact.folder.clone(),
                tab: own.map_or(0, |place| place.tab as u64 + 1),
                tab_name: own
                    .and_then(|place| place.named.clone())
                    .unwrap_or_default(),
                space: place
                    .as_ref()
                    .map(|(place, _)| place.space.clone())
                    .or_else(|| other_machine(address).map(|(machine, _)| one_line(machine))),
            }
        })
        .collect()
}

/// Every pane of a Herdr 1 snapshot, in its order. The daemon does not say
/// which pane started which, nor what a plain shell runs.
pub(crate) fn herdr1(snapshot: &ClientShellSnapshot) -> Vec<HostTerminal> {
    let text = |value: Option<&str>| {
        value
            .and_then(caption)
            .map(|value| safe_text(value, CAPTION_LIMIT).trim().to_owned())
            .unwrap_or_default()
    };
    snapshot
        .panes
        .iter()
        .map(|pane| {
            let agent = snapshot.agents.iter().find(|a| a.pane_id == pane.pane_id);
            let tab = snapshot.tabs.iter().find(|t| t.tab_id == pane.tab_id);
            let space = snapshot
                .workspaces
                .iter()
                .find(|w| w.workspace_id == pane.workspace_id);
            let title = agent.and_then(|agent| {
                [
                    agent.title.as_deref(),
                    agent.terminal_title_stripped.as_deref(),
                    agent.name.as_deref(),
                ]
                .into_iter()
                .flatten()
                .find(|title| !title.trim().is_empty())
            });
            let program =
                agent.and_then(|agent| agent.display_agent.as_deref().or(agent.agent.as_deref()));
            HostTerminal {
                pane: pane.pane_id.clone(),
                parent: None,
                status: agent.map_or(SidebarStatus::NoStatus, |agent| {
                    from_agent_status(agent.agent_status)
                }),
                name: text(pane.label.as_deref()),
                title: text(title),
                program: text(program),
                folder: text(pane.foreground_cwd.as_deref().or(pane.cwd.as_deref())),
                space: space.map(|space| super::model::space_name(space.number, &space.label)),
                tab: tab.map_or(0, |tab| tab.number as u64),
                tab_name: text(
                    tab.filter(|tab| tab.custom_label)
                        .map(|tab| tab.label.as_str()),
                ),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod tests;
