//! A `herdr-app` document that holds one space id more than once, as
//! herdr-app #1560 found one: an unnamed and a named copy of eight spaces.
//!
//! The official app draws each copy as a row of its own, all of them current
//! at once. yebisu draws one space (`merged`) and lets a rename and Close
//! Space reach every copy, so that none comes back under the old name or
//! outlives its terminals. A read never repairs the document.
use super::herdr_doc::{Applied, DocError, SpaceView, Step, View, locate, locate_mut};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// `view` with each space id once, at its first place: with the first name
/// and folder any copy has, and every tab of every copy, the first of one id
/// before the others. That is the copy an intent on a tab changes. A space
/// without an id is nobody's copy.
pub(super) fn merged(view: View) -> View {
    let mut spaces = Vec::<SpaceView>::with_capacity(view.spaces.len());
    let mut known = HashMap::<String, (usize, HashSet<String>)>::new();
    for space in view.spaces {
        if space.id.is_empty() {
            spaces.push(space);
            continue;
        }
        if let Some((at, tabs)) = known.get_mut(&space.id)
            && let Some(first) = spaces.get_mut(*at)
        {
            if first.name.trim().is_empty() {
                first.name = space.name;
            }
            if first.folder.is_empty() {
                first.folder = space.folder;
            }
            let more = space.tabs.into_iter();
            first
                .tabs
                .extend(more.filter(|tab| tabs.insert(tab.id.clone())));
            continue;
        }
        let tabs = space.tabs.iter().map(|tab| tab.id.clone()).collect();
        known.insert(space.id.clone(), (spaces.len(), tabs));
        spaces.push(space);
    }
    View { spaces }
}

/// Where each copy of space `id` is. An empty id names no space in
/// particular: the first one, as before.
pub(super) fn spaces(view: &View, id: &str) -> Vec<usize> {
    let most = if id.is_empty() { 1 } else { usize::MAX };
    let found = view.spaces.iter().enumerate();
    found
        .filter(|(_, space)| space.id == id)
        .map(|(i, _)| i)
        .take(most)
        .collect()
}

pub(super) fn space_paths(view: &View, id: &str) -> Vec<Vec<Step>> {
    let found = spaces(view, id).into_iter();
    found.map(|i| vec!["spaces".into(), i.into()]).collect()
}

/// Where each copy of tab `id` is.
pub(super) fn tab_paths(view: &View, id: &str) -> Vec<Vec<Step>> {
    let most = if id.is_empty() { 1 } else { usize::MAX };
    let tabs = view.spaces.iter().enumerate().flat_map(|(i, space)| {
        let tabs = space.tabs.iter().enumerate();
        tabs.map(move |(j, tab)| (i, j, tab))
    });
    tabs.filter(|(_, _, tab)| tab.id == id)
        .map(|(i, j, _)| vec!["spaces".into(), i.into(), "tabs".into(), j.into()])
        .take(most)
        .collect()
}

/// The copy of space `id` that is `space`, byte for byte.
pub(super) fn same(view: &View, value: &Value, id: &str, space: &Value) -> Option<usize> {
    let raw = value.get("spaces")?;
    let mut found = view.spaces.iter().enumerate();
    found
        .find(|(i, known)| known.id == id && raw.get(*i) == Some(space))
        .map(|(i, _)| i)
}

/// Sets the `name` under each of `paths` to `name` trimmed; `""` is the
/// automatic name.
pub(super) fn rename(value: &Value, mut next: Value, paths: &[Vec<Step>], name: &str) -> Applied {
    let name = name.trim();
    let mut changed = false;
    for at in paths {
        let current = locate(value, at)
            .and_then(|item| item.get("name"))
            .filter(|current| !current.is_null());
        if current.and_then(Value::as_str).unwrap_or_default() == name
            && (current.is_some() || name.is_empty())
        {
            continue;
        }
        if let Some(Value::Object(item)) = locate_mut(&mut next, at) {
            item.insert("name".into(), json!(name));
            changed = true;
        }
    }
    if changed {
        Applied::Changed(next)
    } else {
        Applied::Unchanged
    }
}

/// Puts the original `name` back under each of `paths` (or removes an added
/// one). False when there is nothing there.
pub(super) fn unrename(original: &Value, undone: &mut Value, paths: &[Vec<Step>]) -> bool {
    !paths.is_empty()
        && paths.iter().all(|at| {
            let old = locate(original, at)
                .and_then(|item| item.get("name"))
                .cloned();
            let Some(Value::Object(item)) = locate_mut(undone, at) else {
                return false;
            };
            match old {
                Some(old) => {
                    item.insert("name".into(), old);
                }
                None => {
                    item.shift_remove("name");
                }
            }
            true
        })
}

/// Takes the spaces at `places` (in document order) out.
pub(super) fn remove(mut next: Value, places: &[usize]) -> Result<Applied, DocError> {
    if places.is_empty() {
        return Ok(Applied::Unchanged);
    }
    let Some(Value::Array(spaces)) = next.get_mut("spaces") else {
        return Err(DocError::Missing("space"));
    };
    let gone = places.iter().collect::<HashSet<_>>();
    let mut place = 0..;
    spaces.retain(|_| place.next().is_none_or(|place| !gone.contains(&place)));
    Ok(Applied::Changed(next))
}

/// Undoes a removal: each of the original's spaces at `places` is put back
/// where it was, so the candidate must hold every other space as it was.
pub(super) fn unremove(original: &Value, undone: &mut Value, places: &[usize]) -> bool {
    let Some(Value::Array(spaces)) = undone.get_mut("spaces") else {
        return false;
    };
    let old = original.get("spaces").and_then(Value::as_array);
    let Some(old) = old.filter(|old| old.len() == spaces.len() + places.len()) else {
        return false;
    };
    let gone = places.iter().collect::<HashSet<_>>();
    let mut kept = std::mem::take(spaces).into_iter();
    for (place, space) in old.iter().enumerate() {
        if gone.contains(&place) {
            spaces.push(space.clone());
        } else if let Some(space) = kept.next() {
            spaces.push(space);
        }
    }
    !places.is_empty()
}
