//! A named space that ran out of tabs: its server is stopped when no terminal
//! runs there, then its rows and its saved layout go. Moved unchanged out of
//! `worker.rs` to keep it under the 1,000-line rule.
use super::publish_sessions;
use crate::{
    core::{
        SessionInfo, SessionList, merged_sessions, store,
        vacate::{self, Removal},
    },
    live::Live,
};
use sheprd_core_client::CoreBackend;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};

pub(super) enum Vacated {
    /// A terminal still runs in the space: it stays.
    Busy,
    /// The server could not be stopped: the space stays, with this error.
    Failed(String),
    /// The server is stopped.
    Removed,
}

/// Stops the space's server when, in a list taken just now, no terminal has a
/// state other than finished. Only a lost connection is an error here.
pub(super) fn vacate_space(
    backend: &CoreBackend,
    stopper: &vacate::Stopper,
    name: &str,
    connected_at: Instant,
) -> crate::Result<Vacated> {
    let list = backend.core().list(false)?;
    if !vacate::vacant(0, &list.terminals) {
        return Ok(Vacated::Busy);
    }
    // The stop asks the server again, in the connection it stops through, for
    // its id, its age (a server that restarted since this connection was made
    // is younger) and its live terminals.
    let age = u64::try_from(connected_at.elapsed().as_millis())
        .unwrap_or(u64::MAX)
        .saturating_sub(1000);
    let expect = vacate::Expect {
        core_id: backend.core().hello().core.id.clone(),
        pid: None,
        min_uptime_ms: Some(age),
        end: Vec::new(),
    };
    Ok(match stopper(name, &expect) {
        Ok(vacate::Stopped::Done) => Vacated::Removed,
        Ok(vacate::Stopped::Busy) => Vacated::Busy,
        Err(error) => {
            tracing::warn!(%error, %name, "Herdr 2 space did not stop");
            Vacated::Failed(format!("Could not remove Herdr 2 space {name}: {error}"))
        }
    })
}

pub(super) fn notice(lists: &SessionList) -> Option<String> {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice
        .clone()
}

pub(super) fn set_notice(lists: &SessionList, message: &str) {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice = Some(message.to_owned());
}

pub(super) fn clear_notice(lists: &SessionList) {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .notice = None;
}

/// The space's server is stopped: its saved layout and rows go, the view is
/// told (`Session::removal`), and the worker ends.
pub(super) fn forget_space(
    (root, host, name): (Option<&Path>, &str, &str),
    (inbox, session_list, removal): (&Arc<Mutex<Live>>, &SessionList, &Mutex<Option<Removal>>),
    sessions: &mut Vec<SessionInfo>,
    epoch: u64,
) {
    crate::diagnostics::record("herdr2_space_removed");
    {
        let _storage = store::LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(error) = store::remove_workspace(root, host, name) {
            tracing::warn!(%error, %name, "Forget a removed Herdr 2 space");
        }
    }
    let next = {
        let mut lists = session_list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let next = vacate::next_space(&merged_sessions(&lists, name, sessions), name);
        lists.discovery.vacancies.done(name);
        lists.discovery.removed.insert(name.to_owned(), None);
        lists.notice = None;
        if let Some(rows) = &mut lists.discovery.rows {
            rows.retain(|row| row.name != name);
        }
        next
    };
    sessions.retain(|row| row.name != name);
    *removal
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Removal {
        name: name.to_owned(),
        next,
    });
    let mut live = Live::default();
    live.status = format!("Herdr 2 · space {name} removed");
    live.input_epoch = epoch;
    live.dirty = true;
    if let Ok(mut inbox) = inbox.lock() {
        publish_sessions(session_list, epoch, sessions);
        *inbox = live;
    }
}
