//! What a new terminal of the drawn tab and the tabs' names come from: the
//! terminals each document tab holds.
use super::{
    CoreBackend, DocTabs, StatusMailbox, Tab, TabView, Taken, TerminalId, Workspace, folder, rows,
};
use std::collections::HashSet;

impl DocTabs {
    /// The folder a terminal opened from the drawn tab starts in: where its
    /// focused pane is, else another terminal of the tab (a panel may hide
    /// it), else the space's first, else the space's own folder.
    pub(in crate::core) fn folder(
        &self,
        backend: &CoreBackend,
        workspace: &Workspace,
    ) -> Option<String> {
        let tab = workspace.tabs.get(workspace.active);
        let mut terminals = Vec::new();
        if let Some(Tab { layout, .. }) = tab {
            terminals.extend(layout.ids.get(layout.active));
            terminals.extend(&layout.ids);
        }
        let mut terminals: Vec<&str> = terminals.into_iter().map(TerminalId::as_str).collect();
        let space = workspace.doc_view.space.as_deref();
        let space = space
            .filter(|_| self.local.is_some())
            .and_then(|id| self.space(id));
        if let (Some(space), Some(Taken::Readable { live, .. })) = (space, &self.taken) {
            let drawn = space
                .tabs
                .iter()
                .find(|doc| Some(&doc.id) == tab.map(|t| &t.id));
            let mut every = space.tabs.iter().flat_map(|doc| &doc.terminals);
            let first = every.find(|address| live.contains(*address));
            let own = drawn.into_iter().flat_map(|doc| &doc.terminals);
            let own = own.filter(|address| live.contains(*address));
            terminals.extend(own.chain(first).map(String::as_str));
        }
        let folder = space.map(|space| space.folder.as_str());
        folder::in_use(backend, &terminals, &self.seen, folder)
    }

    /// Names the tabs as `statuses` last listed their terminals: the
    /// iPad-only ones, and the document's without a name of their own. True
    /// when a name changed.
    pub(in crate::core) fn label(
        &mut self,
        statuses: &StatusMailbox,
        workspace: &mut Workspace,
    ) -> bool {
        let mut changed = match &mut self.local {
            Some((tabs, _)) => statuses.label(tabs),
            None => statuses.label(&mut workspace.tabs),
        };
        if statuses.titles_since(&mut self.polled) {
            changed |= self.seen.take_titles(&self.polled.1) && self.view().is_some();
        }
        let space = workspace.doc_view.space.as_deref();
        let Some(space) = space.filter(|_| self.local.is_some()) else {
            return changed;
        };
        let Some(space) = self.space(space) else {
            return changed;
        };
        for tab in &mut workspace.tabs {
            let docs = space.tabs.iter().enumerate();
            let Some((index, doc)) = docs.into_iter().find(|(_, doc)| doc.id == tab.id) else {
                continue;
            };
            let focused = tab.layout.ids.get(tab.layout.active);
            let lead = self.named_after(doc, focused.map(TerminalId::as_str));
            let (label, _) = rows::tab_name(doc, index, lead, &self.seen);
            if label != tab.label {
                tab.label = label;
                changed = true;
            }
        }
        changed
    }

    /// The terminal an unnamed tab is called after: the focused one while
    /// the tab is drawn, else its first live one.
    pub(super) fn lead(&self, doc: &TabView, workspace: &Workspace) -> Option<String> {
        let drawn = workspace.tabs.iter().find(|tab| tab.id == doc.id);
        let drawn = drawn.filter(|_| self.local.is_some());
        let focused = drawn.and_then(|tab| tab.layout.ids.get(tab.layout.active));
        let lead = self.named_after(doc, focused.map(TerminalId::as_str));
        lead.map(str::to_owned)
    }

    /// The pane in use, `focused`, speaks for its tab, else the first of the
    /// tab that has something to say (herdr-app #1031).
    pub(super) fn named_after<'a>(
        &'a self,
        doc: &'a TabView,
        focused: Option<&'a str>,
    ) -> Option<&'a str> {
        let shown = || self.shown_terminals(doc).map(String::as_str);
        let lead = focused.or_else(|| shown().next());
        let says = |address: &&str| rows::title(doc, address, &self.seen).is_some();
        lead.filter(says).or_else(|| shown().find(says)).or(lead)
    }

    /// The live terminals a document tab draws: those it does not hide, or
    /// the hidden ones when nothing else of it can be drawn here.
    pub(super) fn shown_terminals<'a>(
        &'a self,
        doc: &'a TabView,
    ) -> impl Iterator<Item = &'a String> {
        let live = move |address: &&String| match &self.taken {
            Some(Taken::Readable { live, .. }) => {
                live.contains(*address) && !self.closed_here.contains(*address)
            }
            _ => false,
        };
        let hidden = |address: &&String| doc.hidden.contains(*address);
        let all_hidden = !doc.terminals.iter().filter(live).any(|t| !hidden(&t));
        let terminals = doc.terminals.iter().filter(live);
        terminals.filter(move |address| all_hidden || !hidden(address))
    }

    /// The live terminals of the document tab `tab` that it does not draw.
    pub(in crate::core) fn undrawn(&self, tab: &Tab) -> Vec<String> {
        let (Some(view), Some(Taken::Readable { live, .. })) = (self.view(), &self.taken) else {
            return Vec::new();
        };
        let mut docs = view.spaces.iter().flat_map(|space| &space.tabs);
        let doc = docs.find(|doc| self.drawing_space() && doc.id == tab.id);
        let drawn = |address: &String| {
            let mut ids = tab.layout.ids.iter();
            ids.any(|id| id.as_str() == address)
        };
        let terminals = doc.into_iter().flat_map(|doc| &doc.terminals);
        terminals
            .filter(|address| live.contains(*address) && !drawn(address))
            .filter(|address| !self.closed_here.contains(*address))
            .cloned()
            .collect()
    }

    /// The busy terminals of the last read.
    pub(super) fn busy(&self) -> HashSet<String> {
        match &self.taken {
            Some(Taken::Readable { busy, .. }) => busy.clone(),
            _ => HashSet::new(),
        }
    }
}
