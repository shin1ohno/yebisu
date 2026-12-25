//! Whole tabs of the `herdr-app` document: another place in their space
//! (herdr-app #1003), and a closed tab or pane put back (#1243).
//!
//! A closed tab keeps its place in the document while its terminals are
//! only finished, and leaves it when an app removes it. So a tab is put back
//! by naming the new terminals where the old ones were, and is written anew
//! only when nothing of it is left.
use super::herdr_doc::{
    Applied, Axis, DocError, Step, View, block_terminal, locate, locate_mut, push, split, tab_index,
};
use serde_json::{Value, json};

/// A closed tab, or one closed pane of a tab, whose terminals run again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Returning {
    /// The space it was in: its id, name and folder, for when that is gone.
    pub(crate) space: (String, String, String),
    pub(crate) tab_id: String,
    pub(crate) name: String,
    /// The tab's place in its space.
    pub(crate) index: usize,
    /// The tab's whole tree, with the new terminals in it.
    pub(crate) root: Value,
    /// Each terminal that ended, and the one that runs in its place.
    pub(crate) panes: Vec<(String, String)>,
    /// Where a lone pane goes when its own place is gone.
    pub(crate) beside: Option<(String, Axis)>,
    /// The ids a pane set beside another gets: its own, and a container's.
    pub(crate) fresh: (String, String),
}

fn tabs_at(space: usize) -> [Step; 3] {
    ["spaces".into(), space.into(), "tabs".into()]
}

fn tabs_mut(value: &mut Value, space: usize) -> Option<&mut Vec<Value>> {
    locate_mut(value, &tabs_at(space))?.as_array_mut()
}

/// Tab `id` goes just before (or `after`) tab `to` of the same space.
/// Nothing to do when either is gone or it is there already.
pub(super) fn reorder(
    mut next: Value,
    view: &View,
    (id, to, after): (&str, &str, bool),
) -> Result<Applied, DocError> {
    let found = view.spaces.iter().enumerate().find_map(|(i, space)| {
        let place = |wanted: &str| space.tabs.iter().position(|tab| tab.id == wanted);
        Some((i, place(id)?, place(to)?))
    });
    let Some((space, from, to)) = found.filter(|_| !id.is_empty() && id != to) else {
        return Ok(Applied::Unchanged);
    };
    let place = to + usize::from(after) - usize::from(from < to + usize::from(after));
    if place == from {
        return Ok(Applied::Unchanged);
    }
    let tabs = tabs_mut(&mut next, space).ok_or(DocError::Missing("tab"))?;
    let tab = tabs.remove(from);
    tabs.insert(place, tab);
    Ok(Applied::Changed(next))
}

/// Undoes `reorder`: tab `id` goes back to where the original has it.
pub(super) fn unreorder(view: &View, undone: &mut Value, id: &str) -> bool {
    let Some((space, from)) = tab_index(view, |tab| tab.id == id) else {
        return false;
    };
    let Some(tabs) = tabs_mut(undone, space) else {
        return false;
    };
    let now = tabs.iter().position(|tab| tab["id"] == *id);
    match now.filter(|_| from < tabs.len()) {
        Some(now) => {
            let tab = tabs.remove(now);
            tabs.insert(from, tab);
            true
        }
        None => false,
    }
}

/// Puts `closed` back: in its tab, in its space, or in a space made again.
pub(super) fn put_back(
    mut next: Value,
    view: &View,
    closed: &Returning,
) -> Result<Applied, DocError> {
    let (space, name, folder) = &closed.space;
    if let Some((i, j)) = tab_index(view, |tab| tab.id == closed.tab_id) {
        let root = locate_mut(&mut next, &super::herdr_doc::root_at(i, j));
        return_to(root.ok_or(DocError::Missing("tab"))?, closed)?;
        return Ok(Applied::Changed(next));
    }
    let tab = json!({"id": closed.tab_id, "name": closed.name, "root": closed.root});
    let Some(i) = view.spaces.iter().position(|known| known.id == *space) else {
        if next.is_null() {
            next = json!({});
        }
        let space = json!({"id": space, "name": name, "folder": folder, "tabs": [tab]});
        push(&mut next, "spaces", space)?;
        return Ok(Applied::Changed(next));
    };
    match tabs_mut(&mut next, i) {
        Some(tabs) => tabs.insert(closed.index.min(tabs.len()), tab),
        None => {
            let space = locate_mut(&mut next, &["spaces".into(), i.into()]);
            push(space.ok_or(DocError::Missing("space"))?, "tabs", tab)?;
        }
    }
    Ok(Applied::Changed(next))
}

/// Each new terminal takes the old one's place in the tree, or a place
/// beside a pane that is still there.
fn return_to(root: &mut Value, closed: &Returning) -> Result<(), DocError> {
    for (place, (old, new)) in closed.panes.iter().enumerate() {
        if replace(root, old, new) {
            continue;
        }
        let known = closed.beside.as_ref();
        let known = known.filter(|(pane, _)| super::herdr_doc::holds_terminal(root, pane));
        let (beside, axis) = match known {
            Some((pane, axis)) => (pane.clone(), *axis),
            None => (
                first_terminal(root).ok_or(DocError::Undrawable)?.to_owned(),
                Axis::Row,
            ),
        };
        let (pane, container) = &closed.fresh;
        let block = json!({"id": format!("{pane}{place}"), "type": "block",
            "content": {"terminal": new}});
        split(root, &beside, axis, block, &format!("{container}{place}"))?;
    }
    Ok(())
}

fn first_terminal(node: &Value) -> Option<&str> {
    block_terminal(node).or_else(|| {
        let children = node.get("children")?.as_array()?;
        children.iter().find_map(first_terminal)
    })
}

/// Names `new` in every block of `old`, floating ones too.
fn replace(node: &mut Value, old: &str, new: &str) -> bool {
    let mut found = false;
    if block_terminal(node) == Some(old) {
        node["content"]["terminal"] = json!(new);
        found = true;
    }
    for key in ["children", "floating"] {
        let nodes = node.get_mut(key).and_then(Value::as_array_mut);
        for child in nodes.into_iter().flatten() {
            found |= replace(child, old, new);
        }
    }
    found
}

/// Undoes `put_back`: the tab as it was, or without the tab or space added.
pub(super) fn unput(original: &Value, view: &View, undone: &mut Value, closed: &Returning) -> bool {
    if let Some((i, j)) = tab_index(view, |tab| tab.id == closed.tab_id) {
        let at = super::herdr_doc::root_at(i, j);
        return match (locate(original, &at), locate_mut(undone, &at)) {
            (Some(old), Some(new)) => {
                *new = old.clone();
                true
            }
            _ => false,
        };
    }
    let space = view.spaces.iter().position(|s| s.id == closed.space.0);
    let Some(i) = space else {
        let undone_top = super::herdr_doc::unpush(original, undone, &[], "spaces");
        if original.is_null() && undone.as_object().is_some_and(serde_json::Map::is_empty) {
            *undone = Value::Null;
        }
        return undone_top;
    };
    let old = locate(original, &tabs_at(i)).and_then(Value::as_array);
    if old.is_none_or(Vec::is_empty) {
        let at = ["spaces".into(), i.into()];
        return super::herdr_doc::unpush(original, undone, &at, "tabs");
    }
    let Some(tabs) = tabs_mut(undone, i) else {
        return false;
    };
    let place = tabs.iter().position(|tab| tab["id"] == closed.tab_id);
    place.map(|place| tabs.remove(place)).is_some()
}

#[cfg(test)]
#[path = "herdr_doc_tabs_tests.rs"]
mod tests;
