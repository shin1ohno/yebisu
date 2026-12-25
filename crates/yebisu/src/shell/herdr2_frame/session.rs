//! Translate the worker's session catalog and terminal statuses to sidebar rows.
use super::{
    CoreStatus, HERDR2_SESSION, core_status_to_sidebar,
    family::{status_of, waited_for},
    machine_rows::{self, MachineTerminal},
};
use crate::{
    core::{
        DocRows, DocSpace, SessionInfo,
        kin::{Fact, Facts, SessionFacts},
        other_machine,
    },
    shell::{
        HerdrKind,
        sidebar::{
            AgentIdentity, AgentRow, Observed, SidebarState,
            agent_icon::{AgentIcon, app_name},
            model::{AgentLine, HostEntry, HostLink, SpaceEntry, SpaceInput, space_entry},
            notes::Notes,
            terminals::{self, HostTerminal},
            worktrees,
        },
    },
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The legacy shared tab strip continues to use this until C2 connects
/// `Smoke::core_tabs` and the shared command entry points.
pub(crate) fn session_tabs() -> Vec<(String, String, bool)> {
    vec![(HERDR2_SESSION.to_owned(), HERDR2_SESSION.to_owned(), true)]
}

/// An invisible mark that can reorder or hide the text around it. The joiners
/// of emoji and scripts are not among them.
pub(crate) fn reorders(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
}

pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .filter(|c| !reorders(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// What an agent's row calls it: first the name a person gave its tab (not
/// when another agent shares the tab: the rows would start alike), then the
/// one given to its pane, then what it says it does, else its terminal's own
/// title or name; else its program.
pub(crate) fn agent_name(
    status: &CoreStatus,
    fact: Option<&Fact>,
    tab: Option<&str>,
    pane: Option<&str>,
) -> String {
    let report = status.status.as_ref();
    let app = report.map_or("", |report| report.app.as_str());
    let first = |names: &[&str]| {
        let mut names = names.iter().map(|name| one_line(name));
        names.find(|name| !name.is_empty())
    };
    let title = first(&[
        pane.unwrap_or_default(),
        report.map_or("", |report| report.title.as_str()),
        fact.and_then(|fact| fact.task(app)).unwrap_or_default(),
        fact.map_or("", |fact| fact.name.as_str()),
    ]);
    match (tab, title) {
        (Some(tab), Some(title)) if title != tab => format!("{tab} · {title}"),
        (Some(name), _) => name.to_owned(),
        (None, Some(title)) => title,
        (None, None) => {
            let program = fact.map_or("", |fact| fact.program.as_str());
            first(&[&app_name(app), &app_name(program)])
                .unwrap_or_else(|| one_line(&status.address))
        }
    }
}

/// A pane address is local to a core daemon, so named sessions namespace
/// their pane identities. Preserve identities already stored for default.
pub(crate) fn pane_identity(session: &str, address: &str) -> String {
    if session == HERDR2_SESSION {
        address.to_owned()
    } else {
        format!("{session}\0{address}")
    }
}

pub(crate) fn split_pane_identity(identity: &str) -> (&str, &str) {
    identity
        .split_once('\0')
        .unwrap_or((HERDR2_SESSION, identity))
}

/// A document space row is `default\0<space id>`, NUL-namespaced like the
/// agent rows (#144 D2); session names cannot hold NUL (`parse_discovery`).
pub(crate) fn space_identity(space: &str) -> String {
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

/// What a host's connection published last.
#[derive(Clone, Copy)]
pub(crate) struct Published<'a> {
    /// The session it serves; `statuses` are its own.
    pub(crate) current: &'a str,
    pub(crate) catalog: &'a [SessionInfo],
    pub(crate) statuses: &'a [CoreStatus],
    pub(crate) facts: &'a SessionFacts,
}

/// The rows of a host's spaces and agents, and all its terminals.
pub(crate) type Content = (Vec<SpaceEntry>, Vec<AgentLine>, Vec<HostTerminal>);

/// `content` for a host that says no more than its statuses.
#[cfg(test)]
pub(crate) fn catalog_content(
    host: &str,
    generation: u64,
    current: &str,
    catalog: &[SessionInfo],
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> (Vec<SpaceEntry>, Vec<AgentLine>) {
    let published = Published {
        current,
        catalog,
        statuses,
        facts: &SessionFacts::default(),
    };
    let (spaces, agents, _) = content((host, generation), published, state);
    (spaces, agents)
}

/// One observation batch per host includes every confirmed session.
pub(crate) fn content(
    (host, generation): (&str, u64),
    published: Published<'_>,
    state: &SidebarState,
) -> Content {
    let Published {
        current, catalog, ..
    } = published;
    let nothing = Facts::default();
    let mut reported = Vec::new();
    let mut all = Vec::new();
    for session in catalog.iter().filter(|session| session.confirmed) {
        let statuses = if session.name == current {
            published.statuses
        } else {
            &session.statuses
        };
        let facts = published
            .facts
            .get(&session.name)
            .map_or(&nothing, |facts| facts.as_ref());
        let placed = terminals::placed_all(session, statuses, facts);
        let waiting = waited_for(statuses, &placed, facts);
        all.extend(terminals::herdr2(session, statuses, facts, &placed));
        for (entry, place) in statuses.iter().zip(placed) {
            let fact = facts.get(&entry.address);
            let status = status_of(core_status_to_sidebar(Some(entry)), &waiting, entry);
            if status.is_agent() {
                reported.push((session, entry, status, fact, place));
            }
        }
    }
    let observed = reported
        .iter()
        .map(|(session, entry, status, _, _)| Observed {
            pane: pane_identity(&session.name, &entry.address),
            status: *status,
            seq: 0,
        })
        .collect::<Vec<_>>();
    state.observe(host, HerdrKind::Herdr2, &batch_key(generation), &observed);

    // A tab's name names its agent, unless two agents share the tab.
    let mut in_tab = BTreeMap::<(&str, usize), usize>::new();
    for (_, _, _, _, place) in &reported {
        if let Some((place, true)) = place {
            *in_tab
                .entry((place.space_id.as_str(), place.tab))
                .or_default() += 1;
        }
    }
    let rows = reported
        .iter()
        .map(|(session, entry, status, fact, place)| {
            let identity = AgentIdentity {
                host: host.to_owned(),
                kind: HerdrKind::Herdr2,
                pane: pane_identity(&session.name, &entry.address),
            };
            let own = place.as_ref().filter(|(_, own)| *own).map(|(p, _)| p);
            let named = own
                .filter(|place| in_tab.get(&(place.space_id.as_str(), place.tab)) == Some(&1))
                .and_then(|place| place.named.as_deref());
            AgentRow {
                received: state.received(&identity),
                identity,
                name: agent_name(
                    entry,
                    *fact,
                    named,
                    own.and_then(|place| place.pane.as_deref()),
                ),
                tab: own.map_or(0, |place| place.tab as u64 + 1),
                status: *status,
                icon: AgentIcon::from_app(entry.status.as_ref().map(|s| s.app.as_str())),
            }
        })
        .collect::<Vec<_>>();
    let lines = rows
        .iter()
        .zip(&reported)
        .map(|(row, (_, entry, _, fact, place))| {
            let own = place.as_ref().filter(|(_, own)| *own);
            let tab_name = own.and_then(|(place, _)| place.named.clone());
            let report = entry.status.as_ref();
            let (says, app) = report.map_or(("", ""), |s| (&s.msg, &s.app));
            let notes = Notes::new(&one_line(says), app, *fact);
            let (space_id, space) = match place {
                Some((place, _)) => (Some(place.space_id.clone()), Some(place.space.clone())),
                None => (
                    None,
                    other_machine(&entry.address).map(|(machine, _)| one_line(machine)),
                ),
            };
            AgentLine {
                shown: crate::shell::sidebar::display_name(row, &rows),
                space,
                space_id,
                tab_name,
                notes,
                row: row.clone(),
            }
        })
        .collect::<Vec<_>>();
    (project_spaces(current, catalog, &lines), lines, all)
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
/// per document space in its order (a linked worktree's under its
/// repository's), then the iPad-only tabs as `default`
/// while there are any. An unreadable document is one `default` row.
fn doc_rows<'a>(
    entry: &SessionInfo,
    doc: &'a crate::core::DocCatalog,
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
    let tree = |space: &'a DocSpace| {
        let tree = space.tree.as_ref()?;
        Some((tree.repository.as_str(), tree.linked))
    };
    let mut rows = worktrees::ordered(spaces, tree)
        .into_iter()
        .map(|(space, nested)| {
            let id = space_identity(&space.id);
            let agents = agents_in(&id);
            let mut row = space_entry(
                HerdrKind::Herdr2,
                SpaceInput {
                    id,
                    name: space.name.clone(),
                    tabs: space.tabs.len(),
                    branch: None,
                    current: current && doc.selected.as_deref() == Some(space.id.as_str()),
                },
                agents,
            );
            row.nested = nested;
            row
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

/// `describe` for a host that says no more than its statuses.
#[cfg(test)]
pub(crate) fn host_entry(
    entry: HostEntry,
    current: &str,
    (catalog, listed): (&[SessionInfo], &[SessionInfo]),
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> HostEntry {
    let published = Published {
        current,
        catalog,
        statuses,
        facts: &SessionFacts::default(),
    };
    describe(entry, published, listed, state)
}

/// A Herdr 2 host keeps its identity when disconnected and forgets its
/// agents and receive order until a new connection publishes them. Its
/// spaces stay as `listed` last had them, each not connected, so a tap can
/// open one again (`sidebar::Listed`).
pub(crate) fn describe(
    mut entry: HostEntry,
    published: Published<'_>,
    listed: &[SessionInfo],
    state: &SidebarState,
) -> HostEntry {
    if entry.link != HostLink::Connected {
        state.forget(&entry.host, HerdrKind::Herdr2);
        entry.spaces = listed_spaces(published.current, listed);
        return entry;
    }
    let place = (entry.host.as_str(), entry.generation);
    let (spaces, agents, terminals) = content(place, published, state);
    entry.spaces = spaces;
    entry.agents = agents;
    entry.terminals = terminals;
    entry.machine_terminals = machine_terminals(
        &entry,
        published.current,
        published.catalog,
        published.statuses,
    );
    entry
}

/// The plain terminals of other machines that no tab of this host shows.
fn machine_terminals(
    entry: &HostEntry,
    current: &str,
    catalog: &[SessionInfo],
    statuses: &[CoreStatus],
) -> Vec<MachineTerminal> {
    // `entry.terminals` knows already which of them a tab here holds.
    let in_tabs = entry
        .terminals
        .iter()
        .filter(|terminal| terminal.tab > 0)
        .map(|terminal| terminal.pane.as_str())
        .collect::<HashSet<_>>();
    let of = |session: &SessionInfo| {
        let listed = if session.name == current {
            statuses
        } else {
            &session.statuses
        };
        listed
            .iter()
            .map(|status| (pane_identity(&session.name, &status.address), status))
            .filter(|(pane, _)| !in_tabs.contains(pane.as_str()))
            .filter_map(|(pane, status)| machine_rows::plain(entry, pane, status))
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
