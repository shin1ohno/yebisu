//! The order of a space's tabs (herdr-app #1003).
use super::DocTabs;
use crate::core::{herdr_doc::Intent, herdr_doc_sync::DocWriter, store::Workspace};

impl DocTabs {
    /// Tab `id` moves one place among the drawn tabs, round the end. A
    /// shared one moves in the document, next to the tab the user sees
    /// there: tabs with nothing running are not drawn and do not count.
    /// True when the iPad's own tabs moved.
    pub(in crate::core) fn move_tab(
        &self,
        writer: Option<&DocWriter>,
        workspace: &mut Workspace,
        (id, forward): (&str, bool),
    ) -> crate::Result<bool> {
        // The terminals in no space have no order of their own.
        if self.drawing_unplaced(workspace) {
            return Ok(false);
        }
        let tabs = &mut workspace.tabs;
        let count = tabs.len();
        let Some(from) = tabs.iter().position(|tab| tab.id == id) else {
            return Ok(false);
        };
        if count < 2 {
            return Ok(false);
        }
        let to = (from + if forward { 1 } else { count - 1 }) % count;
        if self.drawing_space() {
            writer
                .ok_or(crate::Error::CoreQueue)?
                .send(Intent::ReorderTab {
                    id: id.to_owned(),
                    to: tabs[to].id.clone(),
                    after: from < to,
                })?;
            return Ok(false);
        }
        let used = tabs.get(workspace.active).map(|tab| tab.id.clone());
        let tab = tabs.remove(from);
        tabs.insert(to, tab);
        let used = tabs.iter().position(|tab| Some(&tab.id) == used.as_ref());
        workspace.active = used.unwrap_or(0);
        Ok(true)
    }
}
