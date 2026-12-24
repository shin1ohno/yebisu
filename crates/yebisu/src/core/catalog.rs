//! The spaces and tabs the views draw of a Herdr 2 host (`SessionInfo`), and
//! the publications of them a session keeps for the view that still draws an
//! older one (`SessionLists`).
use super::{named_close::Listed, pane_tree, vacate};

/// The terminal panes and title that C2's tab row can draw for one tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabInfo {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) panes: Vec<String>,
    pub(crate) active: bool,
    pub(crate) focused_pane: usize,
    pub(crate) vertical: bool,
    /// A document tab without a name: `label` is its position (#144).
    pub(crate) auto_name: bool,
    /// The rows and columns of `panes` (N panes); `None` for a flat row or
    /// column of them, as `vertical` says.
    pub(crate) tree: Option<pane_tree::Node>,
    pub(crate) zoomed: bool,
    /// A document layout yebisu cannot edit: no split, close or resize.
    pub(crate) protected: bool,
}

impl TabInfo {
    /// The tab's tree: `tree`, or the flat row (column) of `panes`.
    pub(crate) fn layout(&self) -> Option<pane_tree::Node> {
        let panes = self.panes.iter().map(String::as_str).collect::<Vec<_>>();
        if panes.is_empty() {
            return None;
        }
        match &self.tree {
            Some(tree) if tree.terminals() == panes => Some(tree.clone()),
            _ => Some(pane_tree::Node::flat(&panes, self.vertical)),
        }
    }
}

/// What the `herdr-app` document adds to the `default` session's row
/// (#144 D2). `None` on `SessionInfo` until the first read answered, and
/// for every other session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DocCatalog {
    pub(crate) state: DocRows,
    /// The document space drawn; `None` while the iPad-only tabs are.
    pub(crate) selected: Option<String>,
    /// The terminals of each iPad-only tab: they are in no document block.
    pub(crate) local: Vec<Vec<String>>,
    /// The version of the document read: a rename's name counts as shown
    /// once a later version is read (#144 D3, the optimistic label).
    pub(crate) version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DocRows {
    /// The document's spaces in its order.
    Readable(Vec<DocSpace>),
    Unreadable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DocSpace {
    pub(crate) id: String,
    pub(crate) name: String,
    /// No name of its own: `name` is the folder's checkout (decision 9).
    pub(crate) auto_name: bool,
    pub(crate) folder: String,
    /// Every tab of the space; `panes` are all its terminals in order.
    pub(crate) tabs: Vec<TabInfo>,
    /// Its live terminals that run a program or an agent: Close Space
    /// asks first when there is one (#231).
    pub(crate) busy: Vec<String>,
}

/// The machine and its own terminal address, for a terminal of another
/// machine this core added (`box/t7`); `None` for this core's own.
pub(crate) fn other_machine(address: &str) -> Option<(&str, &str)> {
    address.split_once('/')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SessionInfo {
    pub(crate) name: String,
    pub(crate) tabs: Vec<TabInfo>,
    pub(crate) confirmed: bool,
    pub(crate) core_id: Option<String>,
    pub(crate) statuses: Vec<crate::shell::herdr2_frame::CoreStatus>,
    pub(crate) created: u64,
    pub(crate) doc: Option<DocCatalog>,
}

impl SessionInfo {
    pub(super) fn mark_unconfirmed(&mut self) {
        self.confirmed = false;
        self.core_id = None;
        self.statuses.clear();
    }
}

/// Publications a view may still be drawing. The worker publishes the catalog
/// with the Live of the same epoch, but the view keeps drawing the Live it
/// took last until its next poll (every 33 ms, app.rs), so it can be several
/// publications behind. Each publication is one epoch change (a command or an
/// ended pane), so 64 covers far more than any view lags between two polls.
const PUBLICATION_BOUND: usize = 64;

#[derive(Default)]
pub(super) struct SessionLists {
    /// Oldest first; epochs only increase within one session.
    pub(super) published: std::collections::VecDeque<(u64, Vec<SessionInfo>)>,
    pub(super) discovery: Discovery,
    /// The session the worker serves: its layout and row are the worker's own.
    pub(super) current: String,
    /// A failed stop, shown until the space is removed or the user acts: the
    /// worker puts it over every screen it publishes (`worker.rs`).
    pub(super) notice: Option<String>,
}

impl SessionLists {
    pub(super) fn latest(&self) -> Option<&[SessionInfo]> {
        self.published.back().map(|(_, rows)| rows.as_slice())
    }

    /// Rows for a new epoch, or new rows for the epoch already published:
    /// a document read that changes no drawn pane keeps its epoch (#144), so
    /// input aimed at that surface is not dropped as stale.
    pub(super) fn publish(&mut self, epoch: u64, rows: Vec<SessionInfo>) {
        if let Some((latest, current)) = self.published.back_mut()
            && *latest == epoch
        {
            *current = rows;
            return;
        }
        if self.published.len() == PUBLICATION_BOUND {
            self.published.pop_front();
        }
        self.published.push_back((epoch, rows));
    }

    /// The rows published with `viewed_epoch`. A view only takes a newer Live
    /// after drawing this one, so older publications are dropped.
    pub(super) fn viewed(&mut self, viewed_epoch: u64) -> Option<&[SessionInfo]> {
        let index = self
            .published
            .iter()
            .position(|(epoch, _)| *epoch == viewed_epoch)?;
        self.published.drain(..index);
        self.published.front().map(|(_, rows)| rows.as_slice())
    }
}

#[derive(Clone, Default)]
pub(crate) struct Discovery {
    pub(super) rows: Option<Vec<SessionInfo>>,
    pub(super) failed: bool,
    /// Spaces the poll found vacant, to stop once they stay so (`vacate.rs`).
    pub(super) vacancies: vacate::Vacancies,
    /// Spaces stopped here, with the pid of the server stopped: kept off the
    /// rows while their server does not answer (or is that same server), and
    /// back once another client has started it again and it runs a terminal.
    pub(super) removed: std::collections::BTreeMap<String, Option<u64>>,
    /// Spaces the last successful poll found absent (no socket, nothing
    /// listening) though their state remains: two in a row delete the layout.
    pub(super) unanswered: std::collections::BTreeSet<String>,
    /// The answering `space-<ms>` spaces, for Close Space (#249 B).
    pub(super) listed: std::collections::BTreeMap<String, Listed>,
}

pub(super) type Observations = std::collections::BTreeMap<String, Option<ExternalObservation>>;

pub(super) struct ExternalObservation {
    pub(super) core_id: String,
    pub(super) terminals: Vec<sheprd_core_client::wire::Terminal>,
    /// The server's pid, to tell a restarted server from the one seen.
    pub(super) pid: Option<u64>,
}

pub(super) fn merged_sessions(
    lists: &SessionLists,
    own: &str,
    rows: &[SessionInfo],
) -> Vec<SessionInfo> {
    let Some(external) = &lists.discovery.rows else {
        return rows.to_vec();
    };
    let mut merged = rows
        .iter()
        .filter(|row| row.name == own)
        .chain(external.iter().filter(|row| row.name != own))
        .cloned()
        .collect::<Vec<_>>();
    sort_sessions(&mut merged);
    merged
}

pub(super) fn sort_sessions(rows: &mut [SessionInfo]) {
    rows.sort_by(|left, right| {
        (left.created == 0, left.created, &left.name).cmp(&(
            right.created == 0,
            right.created,
            &right.name,
        ))
    });
}
