//! The search panel's results: the rows the sidebar list shows for the
//! query (`Smoke::sidebar_rows`), as SPACES and AGENTS, each with the target
//! it opens. A row's target is the one it was drawn with (host, boot ID and
//! link generation), so a tap on a row drawn before a reconnect is refused
//! as stale, as in the sidebar.
use super::HINT;
use crate::{
    app::Smoke,
    shell::{
        HerdrKind, filter,
        herdr2_frame::sidebar::CoreRow,
        sidebar::{accessibility_name, view::SidebarTap},
        sidebar_list::ListRow,
    },
};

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
    Herdr1(SidebarTap),
    Herdr2 {
        host: String,
        boot: String,
        generation: u64,
        row: CoreTarget,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchResults {
    pub(crate) status: String,
    pub(crate) sections: Vec<SearchSection>,
    pub(crate) empty: Option<SearchEmpty>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchSection {
    pub(crate) title: &'static str,
    pub(crate) items: Vec<SearchItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchItem {
    pub(crate) target: RowTarget,
    pub(crate) title: String,
    pub(crate) detail: String,
    /// The status dot's color (`0xrrggbb`).
    pub(crate) dot: u32,
    pub(crate) accessibility_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchEmpty {
    pub(crate) message: String,
    pub(crate) clear_label: &'static str,
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The results for `query`, each row with what it opens.
pub(crate) fn build(app: &mut Smoke, query: &str) -> SearchResults {
    let shown = app.sidebar_rows(query);
    let mut spaces = Vec::new();
    for row in &shown.rows {
        let ListRow::Space(space) = row else {
            continue;
        };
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
        spaces.push(SearchItem {
            target,
            title: space.entry.name.clone(),
            detail: format!("{host} · {tabs}"),
            dot: space.entry.dot.dot_color(),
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
        agents.push(SearchItem {
            target,
            title: line.shown.clone(),
            detail: line.place(&host),
            dot: line.row.status.dot_color(),
            accessibility_label: format!("Open {}", accessibility_name(&line.row, &host)),
        });
    }
    let blank = query.trim().is_empty();
    let status = if blank {
        HINT.to_owned()
    } else {
        format!(
            "{} · {}",
            plural(spaces.len(), "space", "spaces"),
            plural(agents.len(), "agent", "agents")
        )
    };
    let empty = (!blank && spaces.is_empty() && agents.is_empty()).then(|| SearchEmpty {
        message: format!("No matches for “{}”", query.trim()),
        clear_label: filter::CLEAR_LABEL,
    });
    let sections = [(SPACES, spaces), (AGENTS, agents)]
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(title, items)| SearchSection { title, items })
        .collect();
    SearchResults {
        status,
        sections,
        empty,
    }
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
