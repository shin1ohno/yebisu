//! What a session's lists say about one pane beyond its status: an agent
//! that can go on after a restart, and the names people gave it, the pane's
//! own in the shared document first, then the terminal's in the core. A pane
//! without either is called what a tab of it would be (`seen`).
use super::{DocRows, Session, SessionInfo};
use std::collections::BTreeMap;

impl SessionInfo {
    /// The name given to the pane of terminal `address` in the document.
    pub(crate) fn pane_title(&self, address: &str) -> Option<&str> {
        let DocRows::Readable(spaces) = &self.doc.as_ref()?.state else {
            return None;
        };
        let mut tabs = spaces.iter().flat_map(|space| &space.tabs);
        tabs.find_map(|tab| tab.blocks.titles.get(address))
            .map(String::as_str)
    }
}

impl Session {
    /// The agent a restart of the host ended in terminal `address`.
    pub(crate) fn resume_offer(&self, address: &str) -> Option<super::resume::Offer> {
        self.statuses.offer(address)
    }

    pub(crate) fn forget_resume_offer(&self, address: &str) {
        self.statuses.forget_offer(address);
    }

    /// What each pane is called, by its terminal, as of the drawn epoch.
    pub(crate) fn given_names(&self, viewed_epoch: u64) -> BTreeMap<String, String> {
        let mut names = self.statuses.labels();
        names.extend(self.names());
        let mut lists = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let rows = lists.viewed(viewed_epoch).into_iter().flatten();
        for tab in rows.flat_map(|row| &row.tabs) {
            names.extend(tab.blocks.titles.clone());
        }
        names
    }
}
