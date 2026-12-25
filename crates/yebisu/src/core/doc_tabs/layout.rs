//! How a document tab is drawn on this iPad, moved unchanged out of
//! `doc_tabs.rs` to keep it under the 1,000-line rule.
use crate::core::{
    herdr_doc::{Drawable, TabView},
    pane_tree::Node,
    store::Saved,
};
use sheprd_backend::TerminalId;
use std::collections::HashSet;

/// The layout a document tab draws from its live terminals `ids`.
pub(super) fn drawn_layout(
    doc: &TabView,
    ids: Vec<TerminalId>,
    kept: Option<&Saved>,
    live: &HashSet<String>,
) -> Saved {
    let tree = doc
        .tree
        .as_ref()
        .and_then(|tree| tree.retain(|terminal| live.contains(terminal)))
        .filter(|tree| {
            tree.terminals()
                .into_iter()
                .eq(ids.iter().map(TerminalId::as_str))
        });
    let vertical = match (doc.drawable, &tree) {
        (Drawable::Two { vertical }, _) => vertical,
        (_, Some(Node::Split { axis, .. })) => axis.vertical(),
        _ => kept.is_some_and(|saved| saved.vertical),
    };
    let protected = doc.drawable == Drawable::Not || !doc.writable;
    let focused = kept
        .and_then(|saved| saved.ids.get(saved.active))
        .and_then(|focused| ids.iter().position(|id| id == focused));
    // Its terminal left the tab: the pane now in its place.
    let nearest = || kept.map_or(0, |saved| saved.active.min(ids.len().saturating_sub(1)));
    Saved {
        active: focused.unwrap_or_else(nearest),
        zoomed: kept.is_some_and(|saved| saved.zoomed) && focused.is_some() && ids.len() > 1,
        tree: tree.filter(|_| !protected && ids.len() > 1),
        protected,
        ids,
        vertical,
        watched: None,
    }
}
