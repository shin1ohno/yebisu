//! The search panel's results: the rows the sidebar list shows for the
//! query (`Smoke::sidebar_rows`), as SPACES and AGENTS, then every other
//! terminal of the connected hosts (`terminals.rs`), each with the target it
//! opens. A row's target is the one it was drawn with (host, boot ID and
//! link generation), so a tap on a row drawn before a reconnect is refused
//! as stale, as in the sidebar.
use super::{
    HINT, SearchEmpty, SearchItem, SearchResults, SearchSection,
    terminals::{TERMINALS, find},
};
use crate::{
    app::Smoke,
    shell::{
        HerdrKind, filter,
        herdr2_frame::sidebar::CoreRow,
        sidebar::{
            accessibility_name,
            model::{HostLink, host_link},
            view::SidebarTap,
        },
        sidebar_list::ListRow,
    },
};
use gpui::Context;
use std::collections::HashMap;

pub(crate) const HOSTS: &str = "HOSTS";
pub(crate) const SPACES: &str = "SPACES";
pub(crate) const AGENTS: &str = "AGENTS";

/// A Herdr 2 row's target (`CoreRow` derives only `Clone`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CoreTarget {
    Space(String),
    Agent(String),
}

impl CoreTarget {
    pub(crate) fn core(&self) -> CoreRow {
        match self {
            Self::Space(session) => CoreRow::Space(session.clone()),
            Self::Agent(pane) => CoreRow::Agent(pane.clone()),
        }
    }
}

/// What a result opens, as the sidebar row it mirrors would.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowTarget {
    /// A saved host with no space to show: a tap connects it.
    Host(String),
    Herdr1(SidebarTap),
    Herdr2 {
        host: String,
        boot: String,
        generation: u64,
        row: CoreTarget,
    },
}

type Shown = (u64, HashMap<u64, RowTarget>);

/// `(revision, id) -> target` for the results on screen and the ones they
/// just replaced: a tap UIKit sent before it showed the new list resolves.
#[derive(Debug, Default)]
pub(crate) struct RowTable {
    /// Ids are numbered once per session and never reused.
    next_id: u64,
    current: Option<Shown>,
    previous: Option<Shown>,
}

impl RowTable {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// `revision`'s rows are on screen now; the ones before stay one more.
    pub(crate) fn replace(&mut self, revision: u64, rows: Vec<(u64, RowTarget)>) {
        let shown = (revision, rows.into_iter().collect());
        self.previous = self.current.replace(shown);
    }

    pub(crate) fn lookup(&self, revision: u64, id: u64) -> Option<&RowTarget> {
        [self.current.as_ref(), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .find(|(shown, _)| *shown == revision)
            .and_then(|(_, rows)| rows.get(&id))
    }

    /// The revisions the table still resolves, newest first.
    #[cfg(test)]
    pub(crate) fn revisions(&self) -> Vec<u64> {
        [self.current.as_ref(), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .map(|(revision, _)| *revision)
            .collect()
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The results for `query`, with fresh ids from `table`, and each id's target.
pub(crate) fn build(
    app: &mut Smoke,
    query: &str,
    table: &mut RowTable,
) -> (SearchResults, Vec<(u64, RowTarget)>) {
    let shown = app.sidebar_rows(query);
    let mut targets = Vec::new();
    let mut spaces = Vec::new();
    for row in &shown.rows {
        let ListRow::Space(space) = row else {
            continue;
        };
        let id = table.next_id();
        let host = app.setup.host_name(&space.host);
        let tabs = plural(space.entry.tabs, "tab", "tabs");
        let target = match space.kind {
            HerdrKind::Herdr1 => RowTarget::Herdr1(space.tap()),
            HerdrKind::Herdr2 => RowTarget::Herdr2 {
                host: space.host.clone(),
                boot: space.boot.clone(),
                generation: space.generation,
                row: CoreTarget::Space(space.entry.id.clone()),
            },
        };
        targets.push((id, target));
        spaces.push(SearchItem {
            id,
            title: space.entry.name.clone(),
            detail: format!("{host} · {tabs}"),
            dot: Some(space.entry.dot.dot_color()),
            accessibility_label: format!(
                "Open {}, {host}, {tabs}, {}",
                space.entry.name,
                space.entry.dot.label()
            ),
        });
    }
    let mut agents = Vec::new();
    for line in &shown.agents {
        let identity = &line.row.identity;
        let Some(entry) = shown
            .hosts
            .iter()
            .find(|h| h.host == identity.host && h.kind == identity.kind)
        else {
            continue;
        };
        let id = table.next_id();
        let host = app.setup.host_name(&identity.host);
        let target = match identity.kind {
            HerdrKind::Herdr1 => RowTarget::Herdr1(SidebarTap::Agent {
                host: identity.host.clone(),
                pane: identity.pane.clone(),
                boot: entry.boot.clone(),
                generation: entry.generation,
            }),
            HerdrKind::Herdr2 => RowTarget::Herdr2 {
                host: identity.host.clone(),
                boot: entry.boot.clone(),
                generation: entry.generation,
                row: CoreTarget::Agent(identity.pane.clone()),
            },
        };
        targets.push((id, target));
        agents.push(SearchItem {
            id,
            title: line.shown.clone(),
            detail: line.place(&host),
            dot: Some(line.row.status.dot_color()),
            accessibility_label: format!("Open {}", accessibility_name(&line.row, &host)),
        });
    }
    let mut terminals = Vec::new();
    for found in find(app, &shown.hosts, query) {
        let id = table.next_id();
        targets.push((id, found.target));
        terminals.push(SearchItem {
            id,
            title: found.title,
            detail: found.detail,
            dot: Some(found.status.dot_color()),
            accessibility_label: found.spoken,
        });
    }
    let blank = query.trim().is_empty();
    // A host whose spaces are not known has no other row to be found by.
    let mut hosts = Vec::new();
    for row in shown.rows.iter().filter(|_| !blank) {
        let ListRow::Host(host) = row else {
            continue;
        };
        let target = host.name.destination();
        let listed = |row: &ListRow| matches!(row, ListRow::Space(space) if space.host == target);
        if shown.rows.iter().any(listed) || !filter::matches(query, &app.setup.host_text(target)) {
            continue;
        }
        let id = table.next_id();
        let detail = host.connection_detail();
        targets.push((id, RowTarget::Host(target.to_owned())));
        hosts.push(SearchItem {
            id,
            title: host.name.to_string(),
            accessibility_label: format!("Open {}, {detail}", host.name),
            detail,
            dot: None,
        });
    }
    let status = if blank {
        HINT.to_owned()
    } else {
        let mut counts = Vec::new();
        if !hosts.is_empty() {
            counts.push(plural(hosts.len(), "host", "hosts"));
        }
        counts.extend([
            plural(spaces.len(), "space", "spaces"),
            plural(agents.len(), "agent", "agents"),
        ]);
        if !terminals.is_empty() {
            counts.push(plural(terminals.len(), "terminal", "terminals"));
        }
        counts.join(" · ")
    };
    let nothing =
        hosts.is_empty() && spaces.is_empty() && agents.is_empty() && terminals.is_empty();
    let empty = (!blank && nothing).then(|| SearchEmpty {
        message: format!("No matches for “{}”", query.trim()),
        clear_label: filter::CLEAR_LABEL.to_owned(),
    });
    let sections = [
        (HOSTS, hosts),
        (SPACES, spaces),
        (AGENTS, agents),
        (TERMINALS, terminals),
    ]
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .map(|(title, items)| SearchSection {
        title: title.to_owned(),
        items,
    })
    .collect();
    (
        SearchResults {
            status: Some(status),
            message: None,
            sections,
            empty,
        },
        targets,
    )
}

impl Smoke {
    /// A tap on a found host, as on its sidebar row: it is selected, and
    /// connected when it is not.
    pub(super) fn open_found_host(
        &mut self,
        host: String,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.sidebar_tap(SidebarTap::Host(host.clone()))?;
        if matches!(host_link(&self.terminal.live), HostLink::Offline(_)) {
            self.start_host_connection(host, cx);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
