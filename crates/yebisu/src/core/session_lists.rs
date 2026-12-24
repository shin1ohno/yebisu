//! The spaces of a host as each publication showed them, and their order.
use super::{Discovery, SessionInfo, preview, status};
use std::sync::{Arc, Mutex};

pub(super) type SessionList = Arc<Mutex<SessionLists>>;

/// Publications a view may still be drawing. The worker publishes the catalog
/// with the Live of the same epoch, but the view keeps drawing the Live it
/// took last until its next poll (every 33 ms, app.rs), so it can be several
/// publications behind. Each publication is one epoch change (a command or an
/// ended pane), so 64 covers far more than any view lags between two polls.
const PUBLICATION_BOUND: usize = 64;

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
    /// What the status poll listed last: the worker names tabs from it.
    pub(super) statuses: status::StatusMailbox,
    /// The drawn terminals whose bell rang since the last look (`facts.rs`).
    pub(super) rung: std::collections::BTreeSet<String>,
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

pub(super) fn merged_sessions(
    lists: &SessionLists,
    own: &str,
    rows: &[SessionInfo],
) -> Vec<SessionInfo> {
    let Some(external) = &lists.discovery.rows else {
        return rows.to_vec();
    };
    let mut merged = rows
        .iter()
        .filter(|row| row.name == own)
        .chain(external.iter().filter(|row| row.name != own))
        .cloned()
        .collect::<Vec<_>>();
    sort_sessions(&mut merged);
    merged
}

pub(super) fn sort_sessions(rows: &mut [SessionInfo]) {
    rows.sort_by(|left, right| {
        (left.created == 0, left.created, &left.name).cmp(&(
            right.created == 0,
            right.created,
            &right.name,
        ))
    });
}
