//! The document's spaces and tabs as the catalog's rows, and the names of
//! those without one of their own.
use super::{
    DocSpace, TabInfo,
    herdr_doc::{Drawable, SpaceView, TabView},
    seen::Seen,
};
use crate::shell::herdr2_frame::{names, session::one_line};
use std::collections::{BTreeMap, HashSet};

/// What a tab is called, and whether that is automatic: its own name, else
/// what its terminal `lead` is called (`seen`), else its position (Design E). A name
/// that only repeats the agent's program was given by the official app, not
/// by a person, so it gives way to the agent's title too.
pub(super) fn tab_name(
    doc: &TabView,
    index: usize,
    lead: Option<&str>,
    seen: &Seen,
) -> (String, bool) {
    let name = one_line(&doc.name);
    // The pane's own name in the document is the first of all (#1401).
    let given = lead.and_then(|lead| doc.blocks.titles.get(lead));
    let title = given.map(String::as_str);
    let title = title.or_else(|| lead.and_then(|lead| seen.title(lead)));
    let program = || lead.is_some_and(|lead| seen.is_program(lead, &name));
    match title {
        Some(title) if name.is_empty() || program() => (title.to_owned(), true),
        _ if name.is_empty() => ((index + 1).to_string(), true),
        _ => (name, false),
    }
}

/// `leads` gives the focused terminal of a tab that is drawn.
pub(super) fn doc_space(
    space: &SpaceView,
    (names, busy, seen): (&BTreeMap<String, String>, &HashSet<String>, &Seen),
    leads: impl Fn(&TabView) -> Option<String>,
) -> DocSpace {
    let name = one_line(&space.name);
    let auto_name = name.is_empty();
    let (folder, confirmed) = seen.space_folder(space);
    DocSpace {
        id: space.id.clone(),
        name: if auto_name {
            names::display(&folder, names)
        } else {
            name
        },
        auto_name,
        unconfirmed: auto_name && !confirmed,
        folder,
        tabs: space
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let (label, auto_name) = tab_name(tab, index, leads(tab).as_deref(), seen);
                let shown = tab.terminals.len() - tab.hidden.len();
                TabInfo {
                    id: tab.id.clone(),
                    label,
                    auto_name,
                    panes: tab.terminals.clone(),
                    active: false,
                    focused_pane: 0,
                    vertical: matches!(tab.drawable, Drawable::Two { vertical: true }),
                    tree: tab.tree.clone().filter(|_| shown > 1),
                    zoomed: false,
                    protected: tab.drawable == Drawable::Not || !tab.writable,
                    blocks: tab.blocks.clone(),
                }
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
