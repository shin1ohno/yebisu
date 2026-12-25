//! Terminals the document does not place: one opened from the iPad goes
//! beside the terminal that started it, stranded ones come back as iPad-only
//! tabs, and one whose new tab could not be asked for ends.
use super::{DocTabs, Intent, Saved, Tab, TerminalId, Workspace, id};
use crate::core::{herdr_doc_sync::DocWriter, other_machine};
use sheprd_core_client::{CoreBackend, wire::Terminal};

impl DocTabs {
    /// Asks for a tab for `address`, which is in none, in the space of the
    /// terminal that started it (or that one's own parent), and draws that
    /// space. False when no space holds one: it joins the iPad-only tabs.
    pub(in crate::core) fn adopt(
        &mut self,
        writer: Option<&DocWriter>,
        address: &str,
        listed: &[Terminal],
        workspace: &mut Workspace,
    ) -> bool {
        let Some(writer) = writer else { return false };
        let Some((space, beside)) = self.parent_tab(address, listed, workspace) else {
            return false;
        };
        let (Ok(tab), Ok(pane)) = (id("tb"), id("p")) else {
            return false;
        };
        // Asked twice before the document has it: one tab, the first.
        let tab = match &self.adopted {
            Some((known, tab)) if known == address => tab.clone(),
            _ => tab,
        };
        let intent = Intent::NewTab {
            space: space.clone(),
            tab_id: tab.clone(),
            pane_id: pane,
            terminal: address.to_owned(),
        };
        if let Err(error) = writer.send(intent) {
            tracing::warn!(%error, "Herdr 2 tab beside its parent");
            return false;
        }
        self.adopted = Some((address.to_owned(), tab.clone()));
        self.openers.note(&tab, Some(&beside));
        let chosen = &mut workspace.doc_view.tabs;
        chosen.insert(space.clone(), beside);
        self.select(Some(space.clone()), workspace);
        workspace.doc_view.tabs.insert(space, tab);
        true
    }

    /// The space and tab of the nearest ancestor of `address` that is in one.
    fn parent_tab(
        &self,
        address: &str,
        listed: &[Terminal],
        workspace: &Workspace,
    ) -> Option<(String, String)> {
        let mut child = address.to_owned();
        // Each step names another terminal, so a longer chain is a circle.
        for _ in 0..listed.len() {
            let info = listed.iter().find(|info| info.address == child)?;
            let parent = info.parent.as_deref().filter(|p| !p.is_empty())?;
            // Another machine's record names its parent as that machine does.
            let parent = match other_machine(&child) {
                Some((machine, _)) if other_machine(parent).is_none() => {
                    format!("{machine}/{parent}")
                }
                _ => parent.to_owned(),
            };
            let holds = |ids: &[TerminalId]| ids.iter().any(|id| id.as_str() == parent);
            if self
                .local(workspace)
                .iter()
                .any(|tab| holds(&tab.layout.ids))
                && !self.blocks().contains(&parent)
            {
                return None;
            }
            for space in &self.view()?.spaces {
                let holds = |t: &&crate::core::herdr_doc::TabView| t.terminals.contains(&parent);
                if let Some(tab) = space.tabs.iter().find(holds)
                    && !space.id.is_empty()
                {
                    return Some((space.id.clone(), tab.id.clone()));
                }
            }
            child = parent;
        }
        None
    }

    /// Gives each group of stranded terminals (`stranded`) an iPad-only tab,
    /// once. The document is not written: whoever lost them may restore it,
    /// and `prune` then takes them out here.
    pub(super) fn recover(&mut self, groups: &[Vec<String>], workspace: &mut Workspace) {
        let blocks = self.blocks();
        let seen = &self.seen;
        let tabs = match &mut self.local {
            Some((tabs, _)) => tabs,
            None => &mut workspace.tabs,
        };
        for group in groups {
            let known = |tabs: &[Tab], address: &str| {
                let mut ids = tabs.iter().flat_map(|tab| &tab.layout.ids);
                blocks.contains(address) || ids.any(|id| id.as_str() == address)
            };
            let ids = group
                .iter()
                .filter(|address| !known(tabs, address))
                .filter_map(|address| TerminalId::new(address.clone()).ok())
                .collect::<Vec<_>>();
            let Some(first) = ids.first().map(|id| id.as_str().to_owned()) else {
                continue;
            };
            let mut tab = Tab {
                label: seen.title(&first).unwrap_or("Shell").to_owned(),
                id: first,
                layout: Saved {
                    ids,
                    ..Saved::default()
                },
            };
            while tabs.iter().any(|known| known.id == tab.id) {
                tab.id.push('+');
            }
            tabs.push(tab);
        }
    }
}

/// Sends the intent that places `terminal`, just started for it; one that
/// cannot even be asked for ends again instead of running unseen.
pub(super) fn place(
    backend: &CoreBackend,
    writer: &DocWriter,
    terminal: &str,
    intent: Intent,
) -> crate::Result<()> {
    writer.send(intent).inspect_err(|_| {
        if let Err(error) = backend.core().kill(terminal) {
            tracing::warn!(%error, "End a terminal without a tab");
        }
    })
}
