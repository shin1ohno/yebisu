//! The rows a document space gives the sidebar and the tab bar.
use super::super::{
    DocSpace, TabInfo,
    herdr_doc::{Drawable, SpaceView},
};
use crate::shell::herdr2_frame::{names, session::one_line};
use std::collections::{BTreeMap, HashSet};

/// Whether nobody chose `name`: it is empty, or the `tab 5` that a client
/// stored when it made the tab (herdr-app #2157). The tab then follows its
/// program's title.
pub(super) fn generated(name: &str) -> bool {
    let name = one_line(name);
    name.is_empty()
        || name.split_once(' ').is_some_and(|(word, number)| {
            word.eq_ignore_ascii_case("tab")
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Design E: a named tab shows its name, an unnamed one its position.
pub(super) fn tab_name(name: &str, index: usize) -> String {
    let name = one_line(name);
    if name.is_empty() {
        (index + 1).to_string()
    } else {
        name
    }
}

pub(super) fn doc_space(
    space: &SpaceView,
    names: &BTreeMap<String, String>,
    busy: &HashSet<String>,
) -> DocSpace {
    let name = one_line(&space.name);
    let auto_name = name.is_empty();
    DocSpace {
        id: space.id.clone(),
        name: if auto_name {
            names::display(&space.folder, names)
        } else {
            name
        },
        auto_name,
        folder: space.folder.clone(),
        tabs: space
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| TabInfo {
                id: tab.id.clone(),
                label: tab_name(&tab.name, index),
                auto_name: generated(&tab.name),
                panes: tab.terminals.clone(),
                active: false,
                focused_pane: 0,
                vertical: matches!(tab.drawable, Drawable::Two { vertical: true }),
                tree: tab.tree.clone().filter(|_| tab.terminals.len() > 1),
                zoomed: false,
                protected: tab.drawable == Drawable::Not || !tab.writable,
            })
            .collect(),
        busy: space
            .tabs
            .iter()
            .flat_map(|tab| &tab.terminals)
            .filter(|address| busy.contains(*address))
            .cloned()
            .collect(),
    }
}
