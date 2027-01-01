//! "Not in a space": the live terminals that are in no document block and in
//! no tab of the iPad's own (herdr-app #1976), as a space of one tab each
//! that only exists here. It is never written, not to the document, not as
//! a label and not to the iPad file, and it goes with its last terminal.
use super::{DocTabs, Drawable, SpaceView, Tab, TabView, Taken, Workspace};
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

    /// `terminals` got tabs though the document was not read.
    pub(in crate::core) fn guess(&mut self, terminals: HashSet<String>) {
        self.guessed = terminals;
    }

    fn is_guess(&self, tab: &Tab) -> bool {
        let [only] = tab.layout.ids.as_slice() else {
            return false;
        };
        self.guessed.contains(only.as_str())
    }

    /// `tabs` as the iPad file keeps them: no guess while nothing was read.
    pub(super) fn without_guesses(&self, mut tabs: Vec<Tab>) -> Vec<Tab> {
        if self.taken.is_none() {
            tabs.retain(|tab| !self.is_guess(tab));
        }
        tabs
    }

    /// The document answers now. Where it has spaces, the tabs that were only
    /// guessed go; returns the terminal of the one in use, which stays drawn.
    pub(super) fn drop_guesses(&mut self, workspace: &mut Workspace) -> Option<String> {
        let spaces = self.view()?.spaces.len();
        if self.guessed.is_empty() {
            return None;
        }
        let mut drawn = None;
        if spaces > 0 {
            let used = workspace.tabs.get(workspace.active);
            let used = used.filter(|tab| self.local.is_none() && self.is_guess(tab));
            drawn = used.map(|tab| tab.layout.ids[0].as_str().to_owned());
            let mut local = self.local.take();
            let (tabs, active) = match &mut local {
                Some((tabs, active)) => (tabs, active),
                None => (&mut workspace.tabs, &mut workspace.active),
            };
            let id = tabs.get(*active).map(|tab| tab.id.clone());
            tabs.retain(|tab| !self.is_guess(tab));
            let place = tabs.iter().position(|tab| Some(&tab.id) == id.as_ref());
            *active = place.unwrap_or(0);
            self.local = local;
        }
        self.guessed.clear();
        drawn
    }

    /// The terminal in use in no space, or in the guessed tab that went
    /// (`guessed`), stays on screen: in the space that has it now, else among
    /// those in none.
    pub(super) fn follow_placed(&self, guessed: Option<String>, workspace: &mut Workspace) {
        let used = workspace.tabs.get(workspace.active);
        let used = used.filter(|_| self.drawing_unplaced(workspace));
        let Some(used) = guessed.or_else(|| used.map(|tab| tab.id.clone())) else {
            return;
        };
        let spaces = self.view().into_iter().flat_map(|view| &view.spaces);
        let found = spaces
            .filter(|space| !space.id.is_empty())
            .find_map(|space| {
                let mut tabs = space.tabs.iter();
                let doc = tabs.find(|doc| doc.terminals.contains(&used))?;
                Some((space.id.clone(), doc.id.clone()))
            });
        if let Some((space, tab)) = found {
            workspace.doc_view.tabs.insert(space.clone(), tab);
            workspace.doc_view.space = Some(space);
        } else if self.is_unplaced(&used) {
            workspace.doc_view.tabs.insert(UNPLACED.to_owned(), used);
            workspace.doc_view.space = Some(UNPLACED.to_owned());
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
