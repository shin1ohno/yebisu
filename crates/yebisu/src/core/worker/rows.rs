//! The session's own row of the catalog: made from the workspace, saved and
//! published. Moved unchanged out of `worker.rs` to keep it under the
//! 1,000-line rule.
use super::session_info;
use crate::core::{
    SessionInfo, SessionList,
    doc_tabs::DocTabs,
    store::{self, Workspace},
};
use std::{
    path::Path,
    sync::{
        PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Saves the layout and refreshes the session's catalog row. False when the
/// connection was retired meanwhile: nothing may be saved for it then.
pub(super) fn save(
    stop: &AtomicBool,
    (root, host, name): (Option<&Path>, &str, &str),
    (workspace, doc): (&Workspace, &DocTabs),
    sessions: &mut [SessionInfo],
) -> crate::Result<bool> {
    let _storage = store::LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if stop.load(Ordering::Acquire) {
        return Ok(false);
    }
    store::save_workspace(root, host, name, &doc.saved(workspace))?;
    refresh(sessions, name, workspace, doc);
    Ok(true)
}

/// The session's own catalog row, with the document's spaces (#144 D2).
pub(super) fn current_info(name: String, workspace: &Workspace, doc: &DocTabs) -> SessionInfo {
    let mut info = session_info(name, workspace, true, Vec::new());
    doc.fill(&mut info, workspace);
    info
}

pub(super) fn refresh(
    sessions: &mut [SessionInfo],
    name: &str,
    workspace: &Workspace,
    doc: &DocTabs,
) {
    if let Some(entry) = sessions.iter_mut().find(|session| session.name == name) {
        *entry = current_info(name.to_owned(), workspace, doc);
    }
}

pub(super) fn publish_sessions(list: &SessionList, epoch: u64, sessions: &[SessionInfo]) {
    list.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .publish(epoch, sessions.to_vec());
}
