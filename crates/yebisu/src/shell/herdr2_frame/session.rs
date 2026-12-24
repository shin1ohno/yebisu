//! Translate the worker's session catalog and terminal statuses to sidebar rows.
use super::{
    CoreStatus, HERDR2_SESSION, core_status_to_sidebar,
    machine_rows::{self, MachineTerminal},
};
use crate::{
    core::{DocRows, SessionInfo, TabInfo, other_machine},
    shell::{
        HerdrKind,
        sidebar::{
            AgentIdentity, AgentRow, Observed, SidebarState,
            agent_icon::AgentIcon,
            model::{AgentLine, HostEntry, HostLink, SpaceEntry, SpaceInput, space_entry},
        },
    },
};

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

/// The tab of `address` in `session`: in a document space, else among the
/// session's own tabs (the iPad-only ones of a session with the document).
/// `None` for a terminal in no tab. The core lists those too: one another
/// client runs, and every terminal of the machines it added (`box/t7`).
fn place(session: &SessionInfo, address: &str) -> Option<Place> {
    let holds = |panes: &[String]| panes.iter().any(|pane| pane == address);
    let in_tabs = |tabs: &[TabInfo]| tabs.iter().position(|tab| holds(&tab.panes));
    let own = match &session.doc {
        None => in_tabs(&session.tabs),
        Some(doc) => {
            if let DocRows::Readable(spaces) = &doc.state
                && let Some((space, tab)) = spaces
                    .iter()
                    .find_map(|space| Some((space, in_tabs(&space.tabs)?)))
            {
                return Some(Place {
                    space_id: space_identity(&space.id),
                    space: space.name.clone(),
                    tab,
                });
            }
            doc.local.iter().position(|panes| holds(panes))
        }
    };
    own.map(|tab| Place {
        space_id: session.name.clone(),
        space: one_line(&session.name),
        tab,
    })
}

/// The agents whose tab is in the space row `id`.
fn agents_in(lines: &[AgentLine], id: &str) -> Vec<AgentRow> {
    lines
        .iter()
        .filter(|line| line.space_id.as_deref() == Some(id))
        .map(|line| line.row.clone())
        .collect()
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
            statuses
                .iter()
                .map(move |entry| ((session, entry), core_status_to_sidebar(Some(entry))))
        })
        .filter(|(_, status)| status.is_agent())
        .collect::<Vec<_>>();
    let observed = reported
        .iter()
        .map(|((session, entry), status)| Observed {
            pane: pane_identity(&session.name, &entry.address),
            status: *status,
            seq: 0,
        })
        .collect::<Vec<_>>();
    state.observe(host, HerdrKind::Herdr2, &batch_key(generation), &observed);

    let places = reported
        .iter()
        .map(|((session, entry), _)| place(session, &entry.address))
        .collect::<Vec<_>>();
    let rows = reported
        .into_iter()
        .zip(&places)
        .map(|(((session, entry), status), place)| {
            let identity = AgentIdentity {
                host: host.to_owned(),
                kind: HerdrKind::Herdr2,
                pane: pane_identity(&session.name, &entry.address),
            };
            AgentRow {
                received: state.received(&identity),
                identity,
                name: agent_name(entry),
                tab: place.as_ref().map_or(0, |place| place.tab as u64 + 1),
                status,
                icon: AgentIcon::from_app(entry.status.as_ref().map(|s| s.app.as_str())),
            }
        })
        .collect::<Vec<_>>();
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
    catalog
        .iter()
        .flat_map(|entry| {
            if let Some(doc) = &entry.doc {
                return doc_rows(entry, doc, lines, entry.name == current);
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
                &agents_in(lines, &entry.name),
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
fn doc_rows(
    entry: &SessionInfo,
    doc: &crate::core::DocCatalog,
    lines: &[AgentLine],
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
            &agents_in(lines, &entry.name),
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
            let agents = agents_in(lines, &id);
            space_entry(
                HerdrKind::Herdr2,
                SpaceInput {
                    id,
                    name: space.name.clone(),
                    tabs: space.tabs.len(),
                    branch: None,
                    current: current && doc.selected.as_deref() == Some(space.id.as_str()),
                },
                &agents,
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
        tabs: vec![TabInfo {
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
    entry.machine_terminals = machine_terminals(&entry, current, catalog, statuses);
    entry
}

/// The plain terminals of other machines that no tab of this host shows.
fn machine_terminals(
    entry: &HostEntry,
    current: &str,
    catalog: &[SessionInfo],
    statuses: &[CoreStatus],
) -> Vec<MachineTerminal> {
    let of = |session: &SessionInfo| {
        let listed = if session.name == current {
            statuses
        } else {
            &session.statuses
        };
        listed
            .iter()
            .filter(|status| place(session, &status.address).is_none())
            .filter_map(|status| {
                let pane = pane_identity(&session.name, &status.address);
                machine_rows::plain(entry, pane, status)
            })
            .collect::<Vec<_>>()
    };
    let sessions = catalog.iter().filter(|session| session.confirmed);
    sessions.flat_map(of).collect()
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
