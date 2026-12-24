//! What a session's threads share of its rows: the catalogs the worker
//! published, the host's other spaces as the discovery poll saw them, and the
//! mailboxes the worker reads. Moved unchanged out of `core.rs` to keep it
//! under the 1,000-line rule.
use super::{Listed, SessionInfo, agent_labels, kin, preview, status, vacate};

/// Publications a view may still be drawing. The worker publishes the catalog
/// with the Live of the same epoch, but the view keeps drawing the Live it
/// took last until its next poll (every 33 ms, app.rs), so it can be several
/// publications behind. Each publication is one epoch change (a command or an
/// ended pane), so 64 covers far more than any view lags between two polls.
pub(super) const PUBLICATION_BOUND: usize = 64;

#[derive(Default)]
pub(super) struct SessionLists {
    /// Oldest first; epochs only increase within one session.
    pub(super) published: std::collections::VecDeque<(u64, Vec<SessionInfo>)>,
    pub(super) discovery: Discovery,
    /// The session the worker serves: its layout and row are the worker's own.
    pub(super) current: String,
    /// A failed stop, shown until the space is removed or the user acts: the
    /// worker puts it over every screen it publishes (`worker.rs`).
    pub(super) notice: Option<String>,
    /// The live screens of the pane map and the peek (`preview.rs`).
    pub(super) previews: preview::PreviewMailbox,
    pub(super) statuses: status::StatusMailbox,
}

impl SessionLists {
    pub(super) fn latest(&self) -> Option<&[SessionInfo]> {
        self.published.back().map(|(_, rows)| rows.as_slice())
    }

    /// Rows for a new epoch, or new rows for the epoch already published:
    /// a document read that changes no drawn pane keeps its epoch (#144), so
    /// input aimed at that surface is not dropped as stale.
    pub(super) fn publish(&mut self, epoch: u64, rows: Vec<SessionInfo>) {
        if let Some((latest, current)) = self.published.back_mut()
            && *latest == epoch
        {
            *current = rows;
            return;
        }
        if self.published.len() == PUBLICATION_BOUND {
            self.published.pop_front();
        }
        self.published.push_back((epoch, rows));
    }

    /// The rows published with `viewed_epoch`. A view only takes a newer Live
    /// after drawing this one, so older publications are dropped.
    pub(super) fn viewed(&mut self, viewed_epoch: u64) -> Option<&[SessionInfo]> {
        let index = self
            .published
            .iter()
            .position(|(epoch, _)| *epoch == viewed_epoch)?;
        self.published.drain(..index);
        self.published.front().map(|(_, rows)| rows.as_slice())
    }
}

#[derive(Clone, Default)]
pub(crate) struct Discovery {
    pub(super) rows: Option<Vec<SessionInfo>>,
    pub(super) failed: bool,
    /// Spaces the poll found vacant, to stop once they stay so (`vacate.rs`).
    pub(super) vacancies: vacate::Vacancies,
    /// Spaces stopped here, with the pid of the server stopped: kept off the
    /// rows while their server does not answer (or is that same server), and
    /// back once another client has started it again and it runs a terminal.
    pub(super) removed: std::collections::BTreeMap<String, Option<u64>>,
    /// Spaces the last successful poll found absent (no socket, nothing
    /// listening) though their state remains: two in a row delete the layout.
    pub(super) unanswered: std::collections::BTreeSet<String>,
    /// The answering `space-<ms>` spaces, for Close Space (#249 B).
    pub(super) listed: std::collections::BTreeMap<String, Listed>,
    /// What the last list of each answering space says of its terminals.
    pub(super) facts: kin::SessionFacts,
    /// The answering sessions' terminals that a Herdr client pinned.
    pub(super) pinned: std::collections::BTreeMap<String, agent_labels::Pinned>,
}
