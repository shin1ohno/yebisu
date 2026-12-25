//! The document's spaces and tabs as the catalog's rows, and the names of
//! those without one of their own.
use super::super::{
    DocSpace, TabInfo,
    herdr_doc::{Drawable, SpaceView, TabView},
    kin,
    seen::Seen,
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

/// What a tab is called, and whether that is automatic: its own name, else
/// what its terminal `lead` is called (`seen`), else the name a client made up
/// (`generated`), else its position (Design E). A name that only repeats the
/// agent's program was given by the official app, not by a person, so it gives
/// way to the agent's title too.
pub(super) fn tab_name(
    doc: &TabView,
    index: usize,
    lead: Option<&str>,
    seen: &Seen,
) -> (String, bool) {
    let name = one_line(&doc.name);
    let title = lead.and_then(|lead| title(doc, lead, seen));
    let program = || lead.is_some_and(|lead| seen.is_program(lead, &name));
    let made_up = generated(&name);
    match title {
        Some(title) if made_up || program() => (title.to_owned(), true),
        _ if name.is_empty() => ((index + 1).to_string(), true),
        _ => (name, made_up),
    }
}

/// What the terminal `address` calls its tab. The `user@host: folder` that a
/// shell sets at its prompt says nothing about the tab (herdr-app #1031).
pub(super) fn title<'a>(doc: &'a TabView, address: &str, seen: &'a Seen) -> Option<&'a str> {
    // The pane's own name in the document is the first of all (#1401).
    let given = doc.blocks.titles.get(address).map(String::as_str);
    given.or_else(|| seen.title(address).filter(|title| !kin::at_prompt(title)))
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
