//! What is drawn of the document: the tabs of its selected space, each with
//! the layout its live terminals give it, or the iPad-only tabs.
use super::{
    super::{
        herdr_doc::{Drawable, SpaceView, TabView},
        pane_tree::Node,
        store::{Saved, Tab, Workspace},
    },
    DocTabs, Taken, rows,
};
use sheprd_backend::TerminalId;
use std::collections::HashSet;

impl DocTabs {
    pub(super) fn draw(&mut self, space: Option<String>, workspace: &mut Workspace) {
        let local = self.local_tabs(workspace) > 0;
        self.recent.drawn(space.as_ref(), local);
        if self.local.is_some() {
            workspace.doc_panes.note(&workspace.tabs);
        }
        let built = space.as_deref().and_then(|id| self.space(id)).map(|view| {
            let tabs = self.space_tabs(view, workspace);
            let chosen = workspace.doc_view.tabs.get(&view.id);
            // Nothing chosen yet: the drawn tab, wherever it moved to, or the
            // first tab the iPad can draw.
            let drawn = workspace.tabs.get(workspace.active).map(|tab| &tab.id);
            let place = |known: &dyn Fn(&Tab) -> bool| tabs.iter().position(known);
            let first = || {
                place(&|tab| Some(&tab.id) == drawn)
                    .or_else(|| place(&|tab| !tab.layout.ids.is_empty()))
            };
            let active = chosen
                .map(|id| self.shown_for(id, &tabs, &workspace.tabs))
                .or_else(first)
                .unwrap_or(0);
            // A drawn tab that is gone: the one shown for it is chosen now.
            // A tab not drawn yet (a new one) stays chosen.
            let gone = chosen.is_some_and(|id| {
                workspace.tabs.iter().any(|tab| tab.id == *id)
                    && !tabs.iter().any(|tab| tab.id == *id)
            });
            (tabs, active, gone)
        });
        match built {
            Some((tabs, active, gone)) => {
                if gone && let (Some(space), Some(tab)) = (&space, tabs.get(active)) {
                    let chosen = &mut workspace.doc_view.tabs;
                    chosen.insert(space.clone(), tab.id.clone());
                }
                if self.local.is_none() {
                    self.local = Some((std::mem::take(&mut workspace.tabs), workspace.active));
                }
                workspace.tabs = tabs;
                workspace.active = active;
                workspace.doc_view.space = space;
            }
            None => {
                if let Some((tabs, active)) = self.local.take() {
                    workspace.tabs = tabs;
                    workspace.active = active;
                }
                workspace.doc_view.space = None;
            }
        }
    }

    /// The place in `tabs` of the chosen tab `id`, or of the tab to show
    /// for it: when it was drawn (in `before`) and is gone, as after a
    /// close; when it is not drawn yet, the tab it was opened from.
    fn shown_for(&self, id: &str, tabs: &[Tab], before: &[Tab]) -> usize {
        let place = |tabs: &[Tab]| tabs.iter().position(|tab| tab.id == id);
        place(tabs)
            .or_else(|| place(before).map(|index| self.openers.after(id, index, tabs)))
            .or_else(|| self.openers.place(id, tabs))
            .unwrap_or(0)
    }

    /// A tab per document tab with a live terminal, or with panes only the
    /// computer shows (no terminal then, #1210): all its live terminals
    /// in depth-first order, as its own tree when that is terminals in rows
    /// and columns (N panes); any other tree is drawn one terminal at a time
    /// and protected from changes (Design F). The focus stays on its
    /// terminal when panes come or go around it (herdr-app #1392), and Zoom
    /// with it; so does the direction of a tree yebisu cannot draw.
    fn space_tabs(&self, view: &SpaceView, workspace: &Workspace) -> Vec<Tab> {
        let Some(Taken::Readable { live, .. }) = &self.taken else {
            return Vec::new();
        };
        view.tabs
            .iter()
            .enumerate()
            .filter_map(|(index, doc)| {
                let alive = |terminals: Vec<&String>| {
                    let ids = terminals.into_iter().cloned();
                    ids.filter_map(|address| TerminalId::new(address).ok())
                        .collect::<Vec<_>>()
                };
                let ids = match &self.shown {
                    Some((tab, address))
                        if *tab == doc.id
                            && live.contains(address)
                            && !self.closed_here.contains(address) =>
                    {
                        let mut own = doc.terminals.iter();
                        alive(own.find(|own| *own == address).into_iter().collect())
                    }
                    _ => alive(self.shown_terminals(doc).collect()),
                };
                // A tab of panes only the computer shows is still a tab.
                if doc.id.is_empty() || (ids.is_empty() && doc.blocks.others.is_empty()) {
                    return None;
                }
                let drawn = workspace.tabs.iter().find(|tab| tab.id == doc.id);
                let left = workspace.doc_panes.kept(&doc.id);
                let kept = drawn.map(|tab| &tab.layout).or(left.as_ref());
                let layout = drawn_layout(doc, ids, kept, live);
                let focused = layout.ids.get(layout.active).map(TerminalId::as_str);
                let lead = self.named_after(doc, focused);
                Some(Tab {
                    id: doc.id.clone(),
                    label: rows::tab_name(doc, index, lead, &self.seen).0,
                    layout,
                })
            })
            .collect()
    }
}

/// The layout a document tab draws from its live terminals `ids`.
fn drawn_layout(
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

/// The drawn tab's id and panes, to tell whether it must attach again.
pub(in crate::core) fn drawn(workspace: &Workspace) -> Option<(String, Vec<String>)> {
    let tab = workspace.tabs.get(workspace.active)?;
    let ids = tab.layout.ids.iter().map(|id| id.as_str().to_owned());
    Some((tab.id.clone(), ids.collect()))
}

/// How the drawn tab's panes share the frame: its tree, or one pane alone.
/// Panes that stay in the same order can still be given other sizes by
/// another app (herdr-app #1696).
pub(in crate::core) fn arranged(workspace: &Workspace) -> Option<(Option<Node>, bool, bool)> {
    let layout = &workspace.tabs.get(workspace.active)?.layout;
    Some((layout.layout(), layout.zoomed, layout.protected))
}
