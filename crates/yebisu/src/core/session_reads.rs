//! What the screen reads from a session: its mailboxes, without a wait.
use super::{Listed, Session, resume, status, vacate};

impl Session {
    /// The statuses the poll listed last; `None` before the first list.
    pub(crate) fn statuses(&self) -> Option<Vec<crate::shell::herdr2_frame::CoreStatus>> {
        self.statuses.latest()
    }
    /// The listed `space-<ms>` space `name` as the discovery poll last saw
    /// it, when its server answered (#249 B).
    pub(crate) fn listed(&self, name: &str) -> Option<Listed> {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .discovery
            .listed
            .get(name)
            .cloned()
    }
    /// The live terminals the poll found running a program or an agent;
    /// `None` before the first list (Close Space asks from it, #249).
    pub(crate) fn busy(&self) -> Option<Vec<String>> {
        self.statuses.busy()
    }
    /// Whether `address` ran Vim in the last list.
    pub(crate) fn runs_vim(&self, address: &str) -> bool {
        self.statuses.runs_vim(address)
    }
    /// The live terminals of the last list, and the ended ones.
    pub(crate) fn lives(&self) -> status::Lives {
        self.statuses.lives()
    }
    pub(crate) fn resume_offers(&self) -> &resume::Offers {
        self.statuses.resume_offers()
    }
    /// The process of each terminal the poll listed last.
    pub(crate) fn pids(&self) -> std::collections::BTreeMap<String, i32> {
        self.statuses.pids()
    }
    /// The terminal each viewer (`hc attach`) of the same list shows.
    pub(crate) fn views(&self) -> std::collections::BTreeMap<String, String> {
        self.statuses.views()
    }
    /// The terminals of the poll's last list, by address and by name.
    pub(crate) fn terminals(&self) -> &status::StatusMailbox {
        &self.statuses
    }
    /// The name each terminal of the same list was given.
    pub(crate) fn names(&self) -> std::collections::BTreeMap<String, String> {
        self.statuses.names()
    }
    #[cfg(test)]
    pub(crate) fn statuses_mailbox(&self) -> status::StatusMailbox {
        self.statuses.clone()
    }
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    /// The removal of this session's own space, once the worker did it: its
    /// last tab closed, no terminal ran in it, and its server was stopped.
    pub(crate) fn removal(&self) -> Option<vacate::Removal> {
        self.removal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}
