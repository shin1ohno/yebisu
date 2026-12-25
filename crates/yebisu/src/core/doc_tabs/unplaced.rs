//! "Not in a space": the live terminals that are in no document block and in
//! no tab of the iPad's own (herdr-app #1976), as a space of one tab each
//! that only exists here. It is never written, not to the document, not as
//! a label and not to the iPad file, and it goes with its last terminal.
use super::{DocTabs, Drawable, SpaceView, TabView, Taken, Workspace};
use std::collections::HashSet;

/// The id of that space. A document space of this id would be drawn instead.
pub(crate) const UNPLACED: &str = "yebisu:not-in-a-space";
const NAME: &str = "Not in a space";

impl DocTabs {
    /// Takes the terminals of a read, once the iPad-only tabs are settled.
    pub(super) fn set_unplaced(&mut self, listed: Vec<(String, String)>, workspace: &Workspace) {
        let blocks = self.blocks();
        // While this space is drawn, its tabs are not the iPad's own.
        let local = self.local(workspace).iter();
        let local = local.flat_map(|tab| tab.layout.ids.iter().map(|id| id.as_str()));
        let local = local.collect::<HashSet<_>>();
        let tabs = listed
            .into_iter()
            .filter(|(address, _)| !blocks.contains(address) && !local.contains(&**address))
            .map(|(address, name)| TabView {
                id: address.clone(),
                name,
                terminals: vec![address],
                drawable: Drawable::One,
                ..TabView::default()
            })
            .collect::<Vec<_>>();
        let known = matches!(self.taken, Some(Taken::Readable { .. })) && !tabs.is_empty();
        self.unplaced = known.then(|| SpaceView {
            id: UNPLACED.to_owned(),
            name: NAME.to_owned(),
            folder: String::new(),
            tabs,
        });
    }

    pub(in crate::core) fn is_unplaced(&self, address: &str) -> bool {
        let mut tabs = self.unplaced.iter().flat_map(|space| &space.tabs);
        tabs.any(|tab| tab.id == address)
    }

    /// Whether the terminals in no space are drawn.
    pub(in crate::core) fn drawing_unplaced(&self, workspace: &Workspace) -> bool {
        self.local.is_some() && workspace.doc_view.space.as_deref() == Some(UNPLACED)
    }

    /// The terminal in use there got a space: stays on screen, in it.
    pub(super) fn follow_placed(&self, workspace: &mut Workspace) {
        if !self.drawing_unplaced(workspace) {
            return;
        }
        let Some(tab) = workspace.tabs.get(workspace.active) else {
            return;
        };
        let spaces = self.view().into_iter().flat_map(|view| &view.spaces);
        let found = spaces
            .filter(|space| !space.id.is_empty())
            .find_map(|space| {
                let mut tabs = space.tabs.iter();
                let doc = tabs.find(|doc| doc.terminals.contains(&tab.id))?;
                Some((space.id.clone(), doc.id.clone()))
            });
        if let Some((space, tab)) = found {
            workspace.doc_view.tabs.insert(space.clone(), tab);
            workspace.doc_view.space = Some(space);
        }
    }

    /// The iPad file's own view: what was chosen in a document space only.
    pub(super) fn saved_view(workspace: &Workspace) -> super::DocView {
        let mut view = workspace.doc_view.clone();
        view.space = view.space.filter(|space| space != UNPLACED);
        view.tabs.remove(UNPLACED);
        view
    }
}
