//! The rows a Herdr 2 session gives the sidebar, the tab row and the search:
//! its tabs, and the spaces of the `herdr-app` document.
use super::{herdr_doc_blocks, pane_tree};

/// The terminal panes and title that C2's tab row can draw for one tab.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TabInfo {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) panes: Vec<String>,
    pub(crate) active: bool,
    pub(crate) focused_pane: usize,
    pub(crate) vertical: bool,
    /// A document tab that nobody named: `label` is its position (#144), or
    /// the `tab 5` that a client stored for it.
    pub(crate) auto_name: bool,
    /// The rows and columns of `panes` (N panes); `None` for a flat row or
    /// column of them, as `vertical` says.
    pub(crate) tree: Option<pane_tree::Node>,
    pub(crate) zoomed: bool,
    /// A document layout yebisu cannot edit: no split, close or resize.
    pub(crate) protected: bool,
    /// The names given to its panes, and its panes without a terminal.
    pub(crate) blocks: herdr_doc_blocks::Blocks,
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
    /// The terminals in no space at all, one tab each (`UNPLACED`).
    pub(crate) unplaced: Option<DocSpace>,
    /// The version of the document read: a rename's name counts as shown
    /// once a later version is read (#144 D3, the optimistic label).
    pub(crate) version: u64,
    /// The last `NewDocSpace` ticket carried out, and its space's id.
    pub(crate) made: Option<(u64, String)>,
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
    /// The last list did not say where the terminal `name` comes from is.
    pub(crate) unconfirmed: bool,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InitialDocSelection {
    Space(String),
    Local,
}
