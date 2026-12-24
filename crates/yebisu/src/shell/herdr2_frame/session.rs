//! Translate the worker's session catalog and terminal statuses to sidebar rows.
use super::{CoreStatus, HERDR2_SESSION, core_status_to_sidebar};
use crate::{
    core::{DocRows, DocSpace, SessionInfo, other_machine},
    shell::{
        HerdrKind,
        sidebar::{
            AgentIdentity, AgentRow, Observed, SidebarState,
            agent_icon::AgentIcon,
            model::{AgentLine, HostEntry, HostLink, SpaceEntry, SpaceInput, space_entry},
        },
    },
};
use std::collections::HashMap;

/// The legacy shared tab strip continues to use this until C2 connects
/// `Smoke::core_tabs` and the shared command entry points.
pub(crate) fn session_tabs() -> Vec<(String, String, bool)> {
    vec![(HERDR2_SESSION.to_owned(), HERDR2_SESSION.to_owned(), true)]
}

pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn agent_name(status: &CoreStatus) -> String {
    status
        .status
        .as_ref()
        .into_iter()
        .flat_map(|s| [s.title.as_str(), s.app.as_str()])
        .map(one_line)
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| one_line(&status.address))
}

/// A pane address is local to a core daemon, so named sessions namespace
/// their pane identities. Preserve identities already stored for default.
fn pane_identity(session: &str, address: &str) -> String {
    if session == HERDR2_SESSION {
        address.to_owned()
    } else {
        format!("{session}\0{address}")
    }
}

pub(super) fn split_pane_identity(identity: &str) -> (&str, &str) {
    identity
        .split_once('\0')
        .unwrap_or((HERDR2_SESSION, identity))
}

/// A document space row is `default\0<space id>`, NUL-namespaced like the
/// agent rows (#144 D2); session names cannot hold NUL (`parse_discovery`).
fn space_identity(space: &str) -> String {
    format!("{HERDR2_SESSION}\0{space}")
}

/// A space row's session, and its document space when it is one.
pub(crate) fn split_space_identity(identity: &str) -> (&str, Option<&str>) {
    match identity.split_once('\0') {
        Some((session, space)) => (session, Some(space)),
        None => (identity, None),
    }
}

/// The detail of a space listed before its host's session ended.
pub(crate) const NOT_CONNECTED: &str = "Not connected";
/// The detail of a row this core's official app never shows (decision 3).
const IPAD_ONLY: &str = "iPad only";
/// The `default` row of a document the official app could not read (Q1).
const UNREADABLE: &str = "Can't read the herdr-app layout";

/// Where a terminal's tab is: its space row, and its position there.
struct Place {
    space_id: String,
    space: String,
    tab: usize,
}

/// Where each terminal of one session is, read from its tabs once: looking
/// every agent up in every space of a large host takes agents x panes steps
/// on each rebuild of the sidebar (issue 486).
struct Places<'a> {
    session: &'a SessionInfo,
    /// The document space, if any, and the position of the tab there.
    tabs: HashMap<&'a str, (Option<&'a DocSpace>, usize)>,
}

impl<'a> Places<'a> {
    /// A document space's tab goes before an iPad-only one, and the first of
    /// two tabs that name a terminal has it.
    fn new(session: &'a SessionInfo) -> Self {
        let mut tabs = HashMap::new();
        let mut hold = |space: Option<&'a DocSpace>, tab: usize, panes: &'a [String]| {
            for pane in panes {
                #[cfg(test)]
                PANES_READ.with(|read| read.set(read.get() + 1));
                tabs.entry(pane.as_str()).or_insert((space, tab));
            }
        };
        match &session.doc {
            None => {
                for (index, tab) in session.tabs.iter().enumerate() {
                    hold(None, index, &tab.panes);
                }
            }
            Some(doc) => {
                if let DocRows::Readable(spaces) = &doc.state {
                    for space in spaces {
                        for (index, tab) in space.tabs.iter().enumerate() {
                            hold(Some(space), index, &tab.panes);
                        }
                    }
                }
                for (index, panes) in doc.local.iter().enumerate() {
                    hold(None, index, panes);
                }
            }
        }
        Self { session, tabs }
    }

    /// The tab of `address`: in a document space, else among the session's
    /// own tabs (the iPad-only ones of a session with the document). `None`
    /// for a terminal in no tab. The core lists those too: one another
    /// client runs, and every terminal of the machines it added (`box/t7`).
    fn of(&self, address: &str) -> Option<Place> {
        #[cfg(test)]
        PANES_READ.with(|read| read.set(read.get() + 1));
        let (space, tab) = *self.tabs.get(address)?;
        let (space_id, space) = match space {
            Some(space) => (space_identity(&space.id), space.name.clone()),
            None => (self.session.name.clone(), one_line(&self.session.name)),
        };
        Some(Place {
            space_id,
            space,
            tab,
        })
    }
}

#[cfg(test)]
thread_local! {
    /// How many panes `Places` read or looked up on this thread.
    pub(super) static PANES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The agents of each space row, by its id.
type SpaceAgents<'a> = HashMap<&'a str, Vec<AgentRow>>;

fn agents_by_space(lines: &[AgentLine]) -> SpaceAgents<'_> {
    let mut spaces = SpaceAgents::new();
    for line in lines {
        if let Some(id) = &line.space_id {
            spaces.entry(id).or_default().push(line.row.clone());
        }
    }
    spaces
}

fn batch_key(generation: u64) -> String {
    format!("herdr2-{generation}")
}

/// One observation batch per host includes every confirmed session.
pub(crate) fn catalog_content(
    host: &str,
    generation: u64,
    current: &str,
    catalog: &[SessionInfo],
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> (Vec<SpaceEntry>, Vec<AgentLine>) {
    let reported = catalog
        .iter()
        .filter(|session| session.confirmed)
        .flat_map(|session| {
            let statuses = if session.name == current {
                statuses
            } else {
                &session.statuses
            };
            let agents = statuses
                .iter()
                .map(|entry| (entry, core_status_to_sidebar(Some(entry))))
                .filter(|(_, status)| status.is_agent())
                .collect::<Vec<_>>();
            let places = (!agents.is_empty()).then(|| Places::new(session));
            agents.into_iter().map(move |(entry, status)| {
                let place = places.as_ref().and_then(|places| places.of(&entry.address));
                ((session, entry, place), status)
            })
        })
        .collect::<Vec<_>>();
    let observed = reported
        .iter()
        .map(|((session, entry, _), status)| Observed {
            pane: pane_identity(&session.name, &entry.address),
            status: *status,
            seq: 0,
        })
        .collect::<Vec<_>>();
    state.observe(host, HerdrKind::Herdr2, &batch_key(generation), &observed);

    let (rows, places): (Vec<_>, Vec<_>) = reported
        .into_iter()
        .map(|((session, entry, place), status)| {
            let identity = AgentIdentity {
                host: host.to_owned(),
                kind: HerdrKind::Herdr2,
                pane: pane_identity(&session.name, &entry.address),
            };
            let row = AgentRow {
                received: state.received(&identity),
                identity,
                name: agent_name(entry),
                tab: place.as_ref().map_or(0, |place| place.tab as u64 + 1),
                status,
                icon: AgentIcon::from_app(entry.status.as_ref().map(|s| s.app.as_str())),
            };
            (row, place)
        })
        .unzip();
    let lines = rows
        .iter()
        .zip(places)
        .map(|(row, place)| {
            let (space_id, space) = match place {
                Some(place) => (Some(place.space_id), Some(place.space)),
                None => {
                    let (_, address) = split_pane_identity(&row.identity.pane);
                    (
                        None,
                        other_machine(address).map(|(machine, _)| one_line(machine)),
                    )
                }
            };
            AgentLine {
                shown: crate::shell::sidebar::display_name(row, &rows),
                space,
                space_id,
                row: row.clone(),
            }
        })
        .collect::<Vec<_>>();
    (project_spaces(current, catalog, &lines), lines)
}

fn project_spaces(current: &str, catalog: &[SessionInfo], lines: &[AgentLine]) -> Vec<SpaceEntry> {
    let documented = catalog
        .iter()
        .find(|entry| entry.name == HERDR2_SESSION && entry.doc.is_some());
    let agents = agents_by_space(lines);
    let agents_in = |id: &str| agents.get(id).map_or(&[][..], Vec::as_slice);
    catalog
        .iter()
        .flat_map(|entry| {
            if let Some(doc) = &entry.doc {
                return doc_rows(entry, doc, &agents_in, entry.name == current);
            }
            let mut space = space_entry(
                HerdrKind::Herdr2,
                SpaceInput {
                    id: entry.name.clone(),
                    name: one_line(&entry.name),
                    tabs: entry.tabs.len(),
                    branch: None,
                    current: entry.name == current,
                },
                agents_in(&entry.name),
            );
            if !entry.confirmed {
                space.detail = "Session unconfirmed".into();
            } else if documented.is_some() {
                space.detail = IPAD_ONLY.into();
            }
            vec![space]
        })
        .collect()
}

/// The `default` session's rows when it read the document (Design F): one
/// per document space in its order, then the iPad-only tabs as `default`
/// while there are any. An unreadable document is one `default` row.
fn doc_rows<'a>(
    entry: &SessionInfo,
    doc: &crate::core::DocCatalog,
    agents_in: &impl Fn(&str) -> &'a [AgentRow],
    current: bool,
) -> Vec<SpaceEntry> {
    let local = |tabs: usize, detail: &str| {
        let mut space = space_entry(
            HerdrKind::Herdr2,
            SpaceInput {
                id: entry.name.clone(),
                name: one_line(&entry.name),
                tabs,
                branch: None,
                current: current && doc.selected.is_none(),
            },
            agents_in(&entry.name),
        );
        space.detail = detail.into();
        space
    };
    let DocRows::Readable(spaces) = &doc.state else {
        return vec![local(entry.tabs.len(), UNREADABLE)];
    };
    let mut rows = spaces
        .iter()
        .map(|space| {
            let id = space_identity(&space.id);
            let agents = agents_in(&id);
            space_entry(
                HerdrKind::Herdr2,
                SpaceInput {
                    id,
                    name: space.name.clone(),
                    tabs: space.tabs.len(),
                    branch: None,
                    current: current && doc.selected.as_deref() == Some(space.id.as_str()),
                },
                agents,
            )
        })
        .collect::<Vec<_>>();
    if !doc.local.is_empty() {
        rows.push(local(doc.local.len(), IPAD_ONLY));
    }
    rows
}

/// One session whose one tab holds every listed terminal of its own core.
#[cfg(test)]
pub(super) fn bootstrap_catalog(name: &str, statuses: &[CoreStatus]) -> Vec<SessionInfo> {
    vec![SessionInfo {
        name: name.to_owned(),
        confirmed: true,
        core_id: None,
        created: 0,
        statuses: Vec::new(),
        doc: None,
        tabs: vec![crate::core::TabInfo {
            id: name.to_owned(),
            label: name.to_owned(),
            active: true,
            panes: statuses
                .iter()
                .map(|entry| entry.address.clone())
                .filter(|address| other_machine(address).is_none())
                .collect(),
            focused_pane: 0,
            vertical: false,
            auto_name: false,
            tree: None,
            zoomed: false,
            protected: false,
        }],
    }]
}

/// A Herdr 2 host keeps its identity when disconnected and forgets its
/// agents and receive order until a new connection publishes them. Its
/// spaces stay as `listed` last had them, each not connected, so a tap can
/// open one again (`sidebar::Listed`).
pub(crate) fn host_entry(
    mut entry: HostEntry,
    current: &str,
    (catalog, listed): (&[SessionInfo], &[SessionInfo]),
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> HostEntry {
    if entry.link != HostLink::Connected {
        state.forget(&entry.host, HerdrKind::Herdr2);
        entry.spaces = listed_spaces(current, listed);
        return entry;
    }
    let (spaces, agents) = catalog_content(
        &entry.host,
        entry.generation,
        current,
        catalog,
        statuses,
        state,
    );
    entry.spaces = spaces;
    entry.agents = agents;
    entry
}

/// One row per confirmed space a host listed last, without agents: drawn
/// while the host has no connected session.
fn listed_spaces(current: &str, listed: &[SessionInfo]) -> Vec<SpaceEntry> {
    let confirmed = listed
        .iter()
        .filter(|row| row.confirmed)
        .cloned()
        .collect::<Vec<_>>();
    project_spaces(current, &confirmed, &[])
        .into_iter()
        .map(|mut space| {
            space.detail = NOT_CONNECTED.into();
            space
        })
        .collect()
}

pub(super) fn offline_target<'a>(
    identity: &str,
    listed: &'a [SessionInfo],
) -> Option<(&'a SessionInfo, Option<crate::core::InitialDocSelection>)> {
    let (name, suffix) = split_space_identity(identity);
    if name.is_empty() || suffix.is_some_and(|id| id.is_empty() || id.contains('\0')) {
        return None;
    }
    let row = listed
        .iter()
        .find(|row| row.confirmed && row.name == name)?;
    if !listed_spaces("", listed)
        .iter()
        .any(|space| space.id == identity)
    {
        return None;
    }
    let selection = match suffix {
        Some(id) => Some(crate::core::InitialDocSelection::Space(id.to_owned())),
        None if name == HERDR2_SESSION
            && matches!(
                row.doc.as_ref().map(|doc| &doc.state),
                Some(DocRows::Readable(_))
            ) =>
        {
            Some(crate::core::InitialDocSelection::Local)
        }
        None => None,
    };
    Some((row, selection))
}
