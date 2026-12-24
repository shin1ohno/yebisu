//! What a session's row shows of the `herdr-app` document.
use super::TabInfo;
use crate::shell::herdr2_frame::names::Tree;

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
    /// The repository of `folder`, once the host said so.
    pub(crate) tree: Option<Tree>,
    /// Every tab of the space; `panes` are all its terminals in order.
    pub(crate) tabs: Vec<TabInfo>,
    /// Its live terminals that run a program or an agent: Close Space
    /// asks first when there is one (#231).
    pub(crate) busy: Vec<String>,
    /// The names its panes were given, by terminal.
    pub(crate) pane_names: std::collections::BTreeMap<String, String>,
}
