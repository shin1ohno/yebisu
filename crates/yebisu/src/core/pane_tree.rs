//! Local representation of a terminal-only row/column layout (N panes).
//!
//! A tab's panes form a tree of rows and columns whose leaves are terminals,
//! the `herdr-app` model restricted to what yebisu draws. There is no product
//! limit on the number of leaves or on the depth: every walk here uses an
//! explicit stack. A shared document keeps fields this model does not know,
//! so the document is never rebuilt from this tree (`herdr_doc_tree.rs`).
//!
//! Leaves are listed in depth-first order, and that order is the tab's pane
//! order (`Saved::ids`): a split puts its new leaf right after the target,
//! and removing a leaf keeps every other leaf's order.
use serde_json::{Value, json};

mod geometry;
pub(crate) use geometry::{Direction, Divider, Layout, across, drag, layout, neighbour, step};

/// `Row` puts children side by side (Split right), `Column` stacks them
/// (Split down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Row,
    Column,
}

impl Axis {
    pub(crate) fn vertical(self) -> bool {
        self == Self::Column
    }

    pub(crate) fn from_vertical(vertical: bool) -> Self {
        if vertical { Self::Column } else { Self::Row }
    }

    pub(crate) fn flipped(self) -> Self {
        match self {
            Self::Row => Self::Column,
            Self::Column => Self::Row,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Row => "row",
            Self::Column => "column",
        }
    }
}

/// A child's share of its parent: a relative weight, or a fixed size in
/// points (`herdr-app`'s `px`).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Extent {
    Weight(f64),
    Pixels(f64),
}

// Compared by bits: a valid tree holds only finite, positive extents, so this
// is an equivalence and the tree can live in `Eq` catalogs.
impl PartialEq for Extent {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Weight(a), Self::Weight(b)) | (Self::Pixels(a), Self::Pixels(b)) => {
                a.to_bits() == b.to_bits()
            }
            _ => false,
        }
    }
}
impl Eq for Extent {}

impl Extent {
    fn value(self) -> f64 {
        match self {
            Self::Weight(value) | Self::Pixels(value) => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Child {
    pub(crate) extent: Extent,
    pub(crate) node: Node,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Terminal {
        id: String,
        terminal: String,
    },
    Split {
        id: String,
        axis: Axis,
        children: Vec<Child>,
    },
}

/// Where a node is: the child index at each level from the root. The root's
/// path is empty.
pub(crate) type Path = Vec<usize>;

impl Node {
    pub(crate) fn leaf(terminal: &str) -> Self {
        Self::Terminal {
            id: format!("p-{terminal}"),
            terminal: terminal.to_owned(),
        }
    }

    /// A row (or a column for `vertical`) of `terminals` with equal
    /// weights: the layout every build before N panes drew.
    pub(crate) fn flat(terminals: &[&str], vertical: bool) -> Self {
        match terminals {
            [one] => Self::leaf(one),
            _ => Self::Split {
                id: "root".into(),
                axis: Axis::from_vertical(vertical),
                children: terminals
                    .iter()
                    .map(|terminal| Child {
                        extent: Extent::Weight(1.0),
                        node: Self::leaf(terminal),
                    })
                    .collect(),
            },
        }
    }

    /// Visit leaves in document order without imposing a product pane limit.
    pub(crate) fn terminals(&self) -> Vec<&str> {
        let mut leaves = Vec::new();
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            match node {
                Self::Terminal { terminal, .. } => leaves.push(terminal.as_str()),
                Self::Split { children, .. } => {
                    pending.extend(children.iter().rev().map(|child| &child.node));
                }
            }
        }
        leaves
    }

    fn ids(&self) -> Vec<&str> {
        let mut ids = Vec::new();
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            match node {
                Self::Terminal { id, .. } => ids.push(id.as_str()),
                Self::Split { id, children, .. } => {
                    ids.push(id.as_str());
                    pending.extend(children.iter().map(|child| &child.node));
                }
            }
        }
        ids
    }

    /// A split is only valid when IDs are distinct, every split has at least
    /// two children and every extent is finite and positive.
    pub(crate) fn valid(&self) -> bool {
        let mut ids = std::collections::HashSet::new();
        let mut terminals = std::collections::HashSet::new();
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            match node {
                Self::Terminal { id, terminal } => {
                    if id.is_empty()
                        || terminal.is_empty()
                        || !ids.insert(id.as_str())
                        || !terminals.insert(terminal.as_str())
                    {
                        return false;
                    }
                }
                Self::Split { id, children, .. } => {
                    if id.is_empty() || !ids.insert(id.as_str()) || children.len() < 2 {
                        return false;
                    }
                    for child in children {
                        let value = child.extent.value();
                        if !value.is_finite() || value <= 0.0 {
                            return false;
                        }
                        pending.push(&child.node);
                    }
                }
            }
        }
        true
    }

    /// A node id no node of this tree has: `prefix` and the first free number.
    pub(crate) fn fresh_id(&self, prefix: &str) -> String {
        let ids = self.ids();
        let mut n = ids.len();
        loop {
            let id = format!("{prefix}{n}");
            if !ids.contains(&id.as_str()) {
                return id;
            }
            n += 1;
        }
    }

    /// The node at `path`, if there is one.
    pub(crate) fn at(&self, path: &[usize]) -> Option<&Self> {
        path.iter().try_fold(self, |node, &index| match node {
            Self::Split { children, .. } => children.get(index).map(|child| &child.node),
            Self::Terminal { .. } => None,
        })
    }

    fn at_mut(&mut self, path: &[usize]) -> Option<&mut Self> {
        path.iter().try_fold(self, |node, &index| match node {
            Self::Split { children, .. } => children.get_mut(index).map(|child| &mut child.node),
            Self::Terminal { .. } => None,
        })
    }

    /// The path of the leaf showing `terminal`.
    pub(crate) fn path_of(&self, terminal: &str) -> Option<Path> {
        let mut pending = vec![(self, Vec::new())];
        while let Some((node, path)) = pending.pop() {
            match node {
                Self::Terminal { terminal: leaf, .. } if leaf == terminal => return Some(path),
                Self::Terminal { .. } => {}
                Self::Split { children, .. } => {
                    for (index, child) in children.iter().enumerate() {
                        let mut next = path.clone();
                        next.push(index);
                        pending.push((&child.node, next));
                    }
                }
            }
        }
        None
    }

    /// Puts `new_terminal` beside `target` along `axis`, after it, as the
    /// official app does (`herdr-app` `Node::split`): inside the parent when
    /// that parent runs along `axis`, taking half of the target's weight,
    /// otherwise wrapping the target with its size in a new container.
    pub(crate) fn split(
        &mut self,
        target: &str,
        new_terminal: &str,
        (new_pane, container): (String, String),
        axis: Axis,
    ) -> bool {
        let ids = self.ids();
        if new_terminal.is_empty()
            || new_pane.is_empty()
            || container.is_empty()
            || new_pane == container
            || self.terminals().contains(&new_terminal)
            || ids.contains(&new_pane.as_str())
            || ids.contains(&container.as_str())
        {
            return false;
        }
        let Some(path) = self.path_of(target) else {
            return false;
        };
        let leaf = Self::Terminal {
            id: new_pane,
            terminal: new_terminal.to_owned(),
        };
        if let Some((&index, parent_path)) = path.split_last()
            && let Some(Self::Split {
                axis: parent_axis,
                children,
                ..
            }) = self.at_mut(parent_path)
            && *parent_axis == axis
        {
            let share = match children[index].extent {
                Extent::Weight(weight) => weight,
                Extent::Pixels(_) => 1.0,
            };
            if matches!(children[index].extent, Extent::Weight(_)) {
                children[index].extent = Extent::Weight(share / 2.0);
            }
            children.insert(
                index + 1,
                Child {
                    extent: Extent::Weight(share / 2.0),
                    node: leaf,
                },
            );
            return true;
        }
        let Some(node) = self.at_mut(&path) else {
            return false;
        };
        let old = node.clone();
        *node = Self::Split {
            id: container,
            axis,
            children: vec![
                Child {
                    extent: Extent::Weight(1.0),
                    node: old,
                },
                Child {
                    extent: Extent::Weight(1.0),
                    node: leaf,
                },
            ],
        };
        true
    }

    /// Removes the leaf showing `terminal`. A split left with one child is
    /// replaced by that child, which takes the split's place and size, so the
    /// neighbours of the closed pane grow into its room. The last leaf is
    /// never removed (the tab closes instead).
    pub(crate) fn remove(&mut self, terminal: &str) -> bool {
        let Some(path) = self.path_of(terminal) else {
            return false;
        };
        let Some((&index, parent_path)) = path.split_last() else {
            return false;
        };
        let Some(Self::Split { children, .. }) = self.at_mut(parent_path) else {
            return false;
        };
        children.remove(index);
        if children.len() == 1 {
            let only = children.remove(0).node;
            if let Some(parent) = self.at_mut(parent_path) {
                *parent = only;
            }
        }
        true
    }

    /// The axis of the split holding `terminal`.
    pub(crate) fn parent_axis(&self, terminal: &str) -> Option<Axis> {
        let path = self.path_of(terminal)?;
        let (_, parent) = path.split_last()?;
        match self.at(parent)? {
            Self::Split { axis, .. } => Some(*axis),
            Self::Terminal { .. } => None,
        }
    }

    /// Turns the split nearest to `terminal`: a row becomes a column and
    /// back. Nothing else in the tree changes.
    pub(crate) fn turn_parent(&mut self, terminal: &str) -> Option<(Path, Axis)> {
        let path = self.path_of(terminal)?;
        let (_, parent) = path.split_last()?;
        match self.at_mut(parent)? {
            Self::Split { axis, .. } => {
                *axis = axis.flipped();
                Some((parent.to_vec(), *axis))
            }
            Self::Terminal { .. } => None,
        }
    }

    /// Sets the extents of the split at `path` to `weights`, one per child.
    pub(crate) fn set_weights(&mut self, path: &[usize], weights: &[f64]) -> bool {
        if weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
            return false;
        }
        match self.at_mut(path) {
            Some(Self::Split { children, .. }) if children.len() == weights.len() => {
                for (child, weight) in children.iter_mut().zip(weights) {
                    child.extent = Extent::Weight(*weight);
                }
                true
            }
            _ => false,
        }
    }

    /// The split's own id at `path`.
    pub(crate) fn split_id(&self, path: &[usize]) -> Option<&str> {
        match self.at(path)? {
            Self::Split { id, .. } => Some(id),
            Self::Terminal { .. } => None,
        }
    }

    /// The tree without the leaves whose terminal `keep` refuses, collapsing
    /// splits as `remove` does. `None` when no leaf is left.
    pub(crate) fn retain(&self, keep: impl Fn(&str) -> bool) -> Option<Self> {
        let mut tree = self.clone();
        let gone = tree
            .terminals()
            .into_iter()
            .filter(|terminal| !keep(terminal))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for terminal in gone {
            if !tree.remove(&terminal) {
                return None;
            }
        }
        Some(tree)
    }

    /// How many splits deep the deepest leaf is (a lone leaf is 0).
    pub(crate) fn depth(&self) -> usize {
        let mut deepest = 0;
        let mut pending = vec![(self, 0)];
        while let Some((node, depth)) = pending.pop() {
            deepest = deepest.max(depth);
            if let Self::Split { children, .. } = node {
                pending.extend(children.iter().map(|child| (&child.node, depth + 1)));
            }
        }
        deepest
    }

    /// The tree as the iPad's layout file keeps it (version 3): its nodes in
    /// depth-first order, each naming its parent's place in the list, so the
    /// file's nesting does not grow with the tree's depth (a JSON reader
    /// refuses documents nested past 128 levels).
    pub(crate) fn to_json(&self) -> Value {
        let mut nodes = Vec::new();
        let mut pending: Vec<(&Self, Option<(usize, Extent)>)> = vec![(self, None)];
        while let Some((node, parent)) = pending.pop() {
            let mut entry = match node {
                Self::Terminal { id, terminal } => json!({"id": id, "terminal": terminal}),
                Self::Split { id, axis, .. } => json!({"id": id, "type": axis.as_str()}),
            };
            if let Some((parent, extent)) = parent {
                entry["parent"] = json!(parent);
                entry["size"] = match extent {
                    Extent::Weight(weight) => json!({"weight": weight}),
                    Extent::Pixels(px) => json!({"px": px}),
                };
            }
            let at = nodes.len();
            nodes.push(entry);
            if let Self::Split { children, .. } = node {
                pending.extend(
                    children
                        .iter()
                        .rev()
                        .map(|child| (&child.node, Some((at, child.extent)))),
                );
            }
        }
        Value::Array(nodes)
    }

    /// Reads `to_json`'s form back; `None` for anything else. The caller
    /// checks `valid`.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let entries = value.as_array()?;
        // Each node's children, in order; every parent comes before them.
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
        let mut extents = vec![Extent::Weight(1.0); entries.len()];
        for (at, entry) in entries.iter().enumerate() {
            match (entry.get("parent"), at) {
                (None, 0) => {}
                (Some(parent), 1..) => {
                    let parent = usize::try_from(parent.as_u64()?).ok()?;
                    if parent >= at || entries[parent].get("terminal").is_some() {
                        return None;
                    }
                    children[parent].push(at);
                    let size = entry.get("size")?;
                    extents[at] = match (size.get("weight"), size.get("px")) {
                        (Some(weight), None) => Extent::Weight(weight.as_f64()?),
                        (None, Some(px)) => Extent::Pixels(px.as_f64()?),
                        _ => return None,
                    };
                }
                _ => return None,
            }
        }
        // Built from the last node back, so each child exists before its parent.
        let mut built: Vec<Option<Self>> = vec![None; entries.len()];
        for at in (0..entries.len()).rev() {
            let entry = &entries[at];
            let id = entry.get("id")?.as_str()?.to_owned();
            built[at] = Some(match entry.get("terminal") {
                Some(terminal) => Self::Terminal {
                    id,
                    terminal: terminal.as_str()?.to_owned(),
                },
                None => Self::Split {
                    id,
                    axis: match entry.get("type")?.as_str()? {
                        "row" => Axis::Row,
                        "column" => Axis::Column,
                        _ => return None,
                    },
                    children: children[at]
                        .iter()
                        .map(|&child| {
                            Some(Child {
                                extent: extents[child],
                                node: built[child].take()?,
                            })
                        })
                        .collect::<Option<Vec<_>>>()?,
                },
            });
        }
        built.first_mut()?.take()
    }
}
