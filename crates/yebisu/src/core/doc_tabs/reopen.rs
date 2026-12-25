//! Reopen (herdr-app #1243): the tab or pane closed last comes back where
//! it was, with its name, its rows and columns and new shells in the same
//! folders. What ran in it is not started again.
use super::{DocTabs, NO_DOCUMENT_TO_REOPEN, UNPLACED, id, run};
use crate::core::{
    closed::{self, Closed},
    folder,
    herdr_doc::{Axis, Intent},
    herdr_doc_sync::DocWriter,
    herdr_doc_tabs::Returning,
    herdr_doc_tree, other_machine,
    pane_tree::Node,
    start::Start,
    store::{Saved, Tab, Workspace},
};
use serde_json::{Value, json};
use sheprd_backend::TerminalId;
use sheprd_core_client::{CoreBackend, wire::Run};

/// Why Reopen did nothing.
const NOTHING: &str = "Nothing closed here to reopen";

impl DocTabs {
    fn place(&self) -> (&str, &str) {
        (&self.host, &self.session)
    }

    /// Tab `index` of `workspace` as it is before it closes, or before its
    /// pane `pane` alone does. Asked before the terminals end, while the
    /// core still knows their folders.
    pub(in crate::core) fn closing(
        &self,
        backend: &CoreBackend,
        workspace: &Workspace,
        index: usize,
        pane: Option<&TerminalId>,
    ) -> Option<Closed> {
        let tab = workspace.tabs.get(index)?;
        let space = workspace.doc_view.space.as_deref();
        // A tab of the terminals in no space comes back as the iPad's own.
        let space = space.filter(|space| self.drawing_space() && *space != UNPLACED);
        let space = space.and_then(|space| self.space(space));
        let known = space.and_then(|space| {
            let place = space.tabs.iter().position(|doc| doc.id == tab.id)?;
            Some((place, space.tabs[place].name.clone()))
        });
        let (index, name) = known.unwrap_or_else(|| (index, tab.label.clone()));
        let ending = tab.layout.ids.iter();
        let ending = ending.filter(|id| pane.is_none_or(|pane| pane == *id));
        Some(Closed {
            core: backend.core().hello().core.id.clone(),
            space: space.map(|s| (s.id.clone(), s.name.clone(), s.folder.clone())),
            tab: tab.id.clone(),
            name,
            index,
            layout: tab.layout.clone(),
            panes: ending
                .map(|id| {
                    let info = backend.core().get(id.as_str()).ok();
                    (
                        id.clone(),
                        info.and_then(|info| folder::of(info, &self.seen)),
                    )
                })
                .collect(),
        })
    }

    /// `closed` did close.
    pub(in crate::core) fn keep_closed(&self, closed: Option<Closed>) {
        if let Some(closed) = closed.filter(|closed| !closed.panes.is_empty()) {
            closed::keep(self.place(), closed);
        }
    }

    /// Brings back what was closed last. True when a tab of the iPad's own
    /// changed and is to be attached; a shared one is drawn once the
    /// document has it. Whatever cannot come back now stays kept.
    pub(in crate::core) fn reopen(
        &mut self,
        backend: &CoreBackend,
        writer: Option<&DocWriter>,
        workspace: &mut Workspace,
    ) -> crate::Result<bool> {
        let closed = closed::take(self.place());
        let closed = closed.ok_or_else(|| crate::Error::Ssh(NOTHING.into()))?;
        let result = self.bring_back(backend, writer, workspace, &closed);
        if result.is_err() {
            closed::keep(self.place(), closed);
        }
        result
    }

    fn bring_back(
        &mut self,
        backend: &CoreBackend,
        writer: Option<&DocWriter>,
        workspace: &mut Workspace,
        closed: &Closed,
    ) -> crate::Result<bool> {
        let writer = match &closed.space {
            Some(_) => {
                let writer = writer.filter(|_| self.view().is_some());
                Some(writer.ok_or_else(|| crate::Error::Ssh(NO_DOCUMENT_TO_REOPEN.into()))?)
            }
            None => None,
        };
        let started = self.start_again(backend, closed)?;
        let Some((writer, (space, name, folder))) = writer.zip(closed.space.clone()) else {
            self.return_local(workspace, closed, &started);
            return Ok(true);
        };
        let layout = renamed(&closed.layout, &started);
        let new = |terminal: &str| started.iter().any(|(_, new)| new.as_str() == terminal);
        let tree = layout.layout().and_then(|tree| tree.retain(new));
        let tree = tree.ok_or(crate::Error::CoreState)?;
        let sent = id("p")
            .and_then(|pane| Ok((pane, id("s")?)))
            .and_then(|fresh| {
                writer.send(Intent::PutBack(Box::new(Returning {
                    space: (space.clone(), name, folder),
                    tab_id: closed.tab.clone(),
                    name: closed.name.clone(),
                    index: closed.index,
                    root: tab_root(&closed.tab, &tree),
                    panes: started
                        .iter()
                        .map(|(old, new)| (old.as_str().to_owned(), new.as_str().to_owned()))
                        .collect(),
                    beside: beside(closed),
                    fresh,
                })))
            });
        if let Err(error) = sent {
            end(backend, &started);
            return Err(error);
        }
        workspace
            .doc_view
            .tabs
            .insert(space.clone(), closed.tab.clone());
        self.pending = Some(space);
        Ok(false)
    }

    /// A new shell for each pane that ended, on its machine and in its
    /// folder; all of them or none.
    fn start_again(
        &mut self,
        backend: &CoreBackend,
        closed: &Closed,
    ) -> crate::Result<Vec<(TerminalId, TerminalId)>> {
        let (start, env) = (Start::default(), self.variables());
        let mut started = Vec::new();
        for (old, folder) in &closed.panes {
            let request = Run {
                on: other_machine(old.as_str()).map(|(machine, _)| machine),
                ..start.run(&env, folder.as_deref())
            };
            // The chosen shell is this machine's.
            let request = match request.on {
                Some(_) => Run {
                    argv: &[],
                    ..request
                },
                None => request,
            };
            let ran = match &closed.space {
                Some((space, ..)) => run(backend, (space, &closed.tab), request),
                None => folder::run(backend, &request),
            };
            let new = ran.and_then(|info| Ok(TerminalId::new(info.address)?));
            match new {
                Ok(new) => started.push((old.clone(), new)),
                Err(error) => {
                    end(backend, &started);
                    return Err(error);
                }
            }
        }
        Ok(started)
    }

    /// A tab, or a pane of one, that only the iPad has: back in its place
    /// among the iPad's own tabs, which are drawn.
    fn return_local(
        &mut self,
        workspace: &mut Workspace,
        closed: &Closed,
        started: &[(TerminalId, TerminalId)],
    ) {
        self.select(None, workspace);
        let layout = renamed(&closed.layout, started);
        let found = workspace.tabs.iter().position(|tab| tab.id == closed.tab);
        let Some(index) = found else {
            let gone = |id: &TerminalId| started.iter().any(|(_, new)| new == id);
            let mut layout = layout;
            layout.retain(gone);
            layout.active = layout.active.min(layout.ids.len().saturating_sub(1));
            let index = closed.index.min(workspace.tabs.len());
            let tab = Tab {
                id: closed.tab.clone(),
                label: closed.name.clone(),
                layout,
            };
            workspace.tabs.insert(index, tab);
            workspace.active = index;
            return;
        };
        workspace.active = index;
        let now = &mut workspace.tabs[index].layout;
        let rest = closed.layout.ids.iter();
        let rest = rest.filter(|id| closed.panes.iter().all(|(old, _)| old != *id));
        if rest.eq(now.ids.iter()) {
            *now = layout;
            return;
        }
        // The other panes changed meanwhile: beside the one it was next to.
        let (near, axis) = beside(closed).unwrap_or((String::new(), Axis::Row));
        if let Some(place) = now.ids.iter().position(|id| id.as_str() == near) {
            now.active = place;
        }
        for (_, new) in started {
            now.split(new.clone(), axis);
        }
    }
}

/// `layout` with each new terminal in the old one's place, in use and not
/// zoomed.
fn renamed(layout: &Saved, started: &[(TerminalId, TerminalId)]) -> Saved {
    let mut next = layout.clone();
    let mut tree = layout.layout();
    for (old, new) in started {
        for id in next.ids.iter_mut().filter(|id| *id == old) {
            id.clone_from(new);
        }
        if let Some(tree) = &mut tree {
            name_leaf(tree, old.as_str(), new.as_str());
        }
    }
    let first = started.first().map(|(_, new)| new);
    let place = next.ids.iter().position(|id| Some(id) == first);
    if started.len() < next.ids.len() {
        next.active = place.unwrap_or(next.active);
    }
    next.tree = tree.filter(|_| next.ids.len() > 1);
    next.zoomed = false;
    next
}

fn name_leaf(node: &mut Node, old: &str, new: &str) {
    match node {
        Node::Terminal { terminal, .. } if terminal == old => new.clone_into(terminal),
        Node::Terminal { .. } => {}
        Node::Split { children, .. } => {
            for child in children {
                name_leaf(&mut child.node, old, new);
            }
        }
    }
}

/// The document's tree of tab `tab`: its root has the tab's id.
fn tab_root(tab: &str, tree: &Node) -> Value {
    match tree {
        Node::Split { id, .. } if id == tab => herdr_doc_tree::document_tree(tree),
        _ => json!({"id": tab, "type": "row",
            "children": [herdr_doc_tree::document_tree(tree)]}),
    }
}

/// The pane before a lone closed one (the next for the first), and the
/// direction of the row or column it was in.
fn beside(closed: &Closed) -> Option<(String, Axis)> {
    let [(pane, _)] = closed.panes.as_slice() else {
        return None;
    };
    let ids = &closed.layout.ids;
    let place = ids.iter().position(|id| id == pane)?;
    let near = place.checked_sub(1).unwrap_or(place + 1);
    let axis = closed.layout.layout()?.parent_axis(pane.as_str())?;
    Some((ids.get(near)?.as_str().to_owned(), axis))
}

fn end(backend: &CoreBackend, started: &[(TerminalId, TerminalId)]) {
    for (_, new) in started {
        if let Err(error) = backend.core().kill(new.as_str()) {
            tracing::warn!(%error, "Herdr 2 Reopen left a terminal");
        }
    }
}
