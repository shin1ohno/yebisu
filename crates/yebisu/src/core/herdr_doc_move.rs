//! Moving what runs from one place of the layout to another without ending
//! it (herdr-app #1648): a whole tab with its rows and columns, or one pane,
//! goes to one side of another pane. The moved nodes stay as they are, with
//! the fields yebisu does not know; only their `size` belongs to the place
//! they leave. A tab without panes goes, and a space without tabs, as the
//! official app removes them.
//!
//! `moved` is the same move for a tab only the iPad has: one set of rules.
use super::{
    herdr_doc::{
        Applied, Axis, DocError, TabView, View, block_terminal, holds_terminal, locate_mut,
        parse_view, root_at, split, tab_index,
    },
    herdr_doc_prune::prune_space,
    herdr_doc_tree::{MAX_DEPTH, document_tree, project},
    pane_tree::{Direction, Node},
};
use serde_json::{Value, json};

/// What moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    /// The tab with this id.
    Tab(String),
    /// The pane of this terminal.
    Pane(String),
}

/// The side of the pane it goes to.
pub(crate) type Side = Direction;

fn axis(side: Side) -> Axis {
    match side {
        Direction::Left | Direction::Right => Axis::Row,
        Direction::Up | Direction::Down => Axis::Column,
    }
}

/// The tab `what` is, or is in.
fn source(view: &View, what: &Moved) -> Option<(usize, usize)> {
    tab_index(view, |tab| match what {
        Moved::Tab(id) => tab.id == *id,
        Moved::Pane(terminal) => holds(tab, terminal),
    })
}

fn holds(tab: &TabView, terminal: &str) -> bool {
    tab.terminals.iter().any(|known| known == terminal)
}

/// The move, on the latest document `next`. A tab the iPad may not change
/// neither gives nor takes. What is beside itself already moves nowhere.
pub(super) fn apply(
    mut next: Value,
    view: &View,
    what: &Moved,
    (beside, side): (&str, Side),
    container: &str,
) -> Result<Applied, DocError> {
    let (i, j) = source(view, what).ok_or(DocError::Missing("tab"))?;
    let (to_i, to_j) =
        tab_index(view, |tab| holds(tab, beside)).ok_or(DocError::Missing("terminal"))?;
    let (from, to) = (&view.spaces[i].tabs[j], &view.spaces[to_i].tabs[to_j]);
    if from.tree.is_none() || !to.writable {
        return Err(DocError::Undrawable);
    }
    let itself = match what {
        Moved::Tab(_) => (i, j) == (to_i, to_j),
        Moved::Pane(terminal) => terminal == beside,
    };
    if itself {
        return Ok(Applied::Unchanged);
    }
    let root = locate_mut(&mut next, &root_at(i, j)).ok_or(DocError::Missing("tab"))?;
    let (rest, taken) = match what {
        Moved::Tab(_) => (None, unwrapped(root.take())),
        Moved::Pane(terminal) => without(root, terminal)?,
    };
    let gone = rest.is_none();
    if let Some(rest) = rest {
        *root = rest;
    }
    let to = locate_mut(&mut next, &root_at(to_i, to_j)).ok_or(DocError::Missing("terminal"))?;
    graft(to, beside, side, taken, container)?;
    if gone {
        remove_tab(&mut next, i, j).ok_or(DocError::Missing("tab"))?;
    }
    Ok(Applied::Changed(next))
}

/// A tab's root as a node of another tab: a row of one pane is that pane,
/// unless the row has something of its own to keep.
fn unwrapped(mut root: Value) -> Value {
    let plain = root.as_object().is_some_and(|object| {
        let mut keys = object.keys();
        keys.all(|key| matches!(key.as_str(), "id" | "type" | "children"))
    });
    match root.get_mut("children").and_then(Value::as_array_mut) {
        Some(children) if plain && children.len() == 1 => children.remove(0),
        _ => root,
    }
}

/// The tree `root` without the pane of `terminal` (`None` when that was its
/// last), and that pane's block.
fn without(root: &Value, terminal: &str) -> Result<(Option<Value>, Value), DocError> {
    let block = find(root, terminal).ok_or(DocError::Missing("terminal"))?;
    // The pruning of ended panes, on this tab alone.
    let tab = json!({"tabs": [{"id": root.get("id"), "root": root}]});
    let mut left = prune_space(&tab, &[terminal.to_owned()].into_iter().collect());
    let tab = left["tabs"].get_mut(0).filter(|tab| !tab.is_null());
    Ok((tab.map(|tab| tab["root"].take()), block))
}

fn find(node: &Value, terminal: &str) -> Option<Value> {
    if block_terminal(node) == Some(terminal) {
        return Some(node.clone());
    }
    let children = node.get("children")?.as_array()?;
    children.iter().find_map(|child| find(child, terminal))
}

/// Puts `node` to one `side` of `beside`'s pane, sharing its room.
fn graft(
    root: &mut Value,
    beside: &str,
    side: Side,
    mut node: Value,
    container: &str,
) -> Result<(), DocError> {
    if let Some(node) = node.as_object_mut() {
        node.shift_remove("size");
    }
    split(root, beside, axis(side), node, container)?;
    if matches!(side, Direction::Left | Direction::Up) {
        swap_with_next(root, beside);
    }
    match project(root) {
        Some(tree) if tree.depth() > MAX_DEPTH => Err(DocError::TooDeep),
        Some(tree) if tree.valid() => Ok(()),
        _ => Err(DocError::Undrawable),
    }
}

/// `split` puts the new node after the pane; the left and upper sides are
/// before it.
fn swap_with_next(node: &mut Value, terminal: &str) {
    let Some(Value::Array(children)) = node.get_mut("children") else {
        return;
    };
    let at = children
        .iter()
        .position(|child| block_terminal(child) == Some(terminal));
    if let Some(at) = at {
        if at + 1 < children.len() {
            children.swap(at, at + 1);
        }
        return;
    }
    let inner = children
        .iter_mut()
        .find(|child| holds_terminal(child, terminal));
    if let Some(child) = inner {
        swap_with_next(child, terminal);
    }
}

fn remove_tab(document: &mut Value, i: usize, j: usize) -> Option<()> {
    let spaces = document.get_mut("spaces")?.as_array_mut()?;
    let tabs = spaces.get_mut(i)?.get_mut("tabs")?.as_array_mut()?;
    if j >= tabs.len() {
        return None;
    }
    tabs.remove(j);
    if tabs.is_empty() {
        spaces.remove(i);
    }
    Some(())
}

/// The write gate: nothing but the two tabs differs, byte for byte, and
/// every terminal is still there once.
pub(super) fn only_moved(original: &Value, candidate: &Value, what: &Moved, beside: &str) -> bool {
    let (Ok(old), Ok(new)) = (parse_view(original), parse_view(candidate)) else {
        return false;
    };
    let (Some(from), Some(to)) = (source(&old, what), tab_index(&old, |t| holds(t, beside))) else {
        return false;
    };
    let id = |(i, j): (usize, usize)| old.spaces[i].tabs[j].id.clone();
    let touched = [id(from), id(to)];
    let terminals = |view: &View| {
        let tabs = view.spaces.iter().flat_map(|space| &space.tabs);
        let mut all: Vec<_> = tabs.flat_map(|tab| tab.terminals.clone()).collect();
        all.sort_unstable();
        all
    };
    // A space whose only tab moved away is gone with it.
    let emptied =
        old.spaces[from.0].tabs.len() == 1 && source(&new, &Moved::Tab(id(from))).is_none();
    let rest = |document: &Value, emptied: Option<usize>| {
        let mut document = document.clone();
        let spaces = document.get_mut("spaces")?.as_array_mut()?;
        if let Some(i) = emptied {
            spaces.remove(i);
        }
        for space in spaces.iter_mut() {
            if let Some(tabs) = space.get_mut("tabs").and_then(Value::as_array_mut) {
                tabs.retain(|tab| {
                    let id = tab.get("id").and_then(Value::as_str);
                    !touched.iter().any(|touched| id == Some(touched))
                });
            }
        }
        serde_json::to_vec(&document).ok()
    };
    let before = rest(original, emptied.then_some(from.0));
    before.is_some() && before == rest(candidate, None) && terminals(&old) == terminals(&new)
}

/// The same move between two trees of tabs only the iPad has: what is left
/// of `from`, and `to` with it. `None` for `from` is one tab moved within
/// itself (`to` then holds both panes).
pub(super) fn moved(
    from: Option<&Node>,
    to: &Node,
    what: &Moved,
    (beside, side): (&str, Side),
) -> Result<(Option<Node>, Node), DocError> {
    let container = to.clone().fresh_id("s");
    let mut target = rooted(to);
    let (rest, taken) = match (from, what) {
        (Some(from), Moved::Tab(_)) => (None, document_tree(from)),
        (from, Moved::Pane(terminal)) => without(&rooted(from.unwrap_or(to)), terminal)?,
        (None, Moved::Tab(_)) => return Err(DocError::Undrawable),
    };
    let mut taken = taken;
    if from.is_some() {
        // Each saved tree counts its own ids; the moved ones get new ones.
        let used = target.to_string();
        let fresh = |n: &usize| !used.contains(&format!("\"m{n}-"));
        let prefix = (0..).find(fresh).unwrap_or_default();
        rename(&mut taken, prefix, &mut 0);
    } else {
        target = rest.clone().ok_or(DocError::Undrawable)?;
    }
    graft(&mut target, beside, side, taken, &container)?;
    let rest = rest.filter(|_| from.is_some());
    let rest = rest.as_ref().and_then(project);
    Ok((rest, project(&target).ok_or(DocError::Undrawable)?))
}

fn rename(node: &mut Value, prefix: usize, count: &mut usize) {
    node["id"] = json!(format!("m{prefix}-{count}"));
    *count += 1;
    let children = node.get_mut("children").and_then(Value::as_array_mut);
    for child in children.into_iter().flatten() {
        rename(child, prefix, count);
    }
}

/// A tab of one pane as a row of it, as the document keeps one.
fn rooted(tree: &Node) -> Value {
    match tree {
        Node::Terminal { .. } => {
            json!({"id": "root", "type": "row", "children": [document_tree(tree)]})
        }
        Node::Split { .. } => document_tree(tree),
    }
}

#[cfg(test)]
#[path = "herdr_doc_move_tests.rs"]
mod tests;
