//! Terminals that report `blocked` and have no card: folder trust, sign-in,
//! an agent without the helper. The deck says which terminal waits and opens
//! it; nothing is ever typed into one from here.
//!
//! Only the program's own report counts (docs/p6-board.md): its `kind`,
//! `msg` and `title` are one status line, never the question in full.
use super::text;
use sheprd_core_client::{
    CoreStatus,
    wire::{Status, StatusState, Terminal},
};
use std::collections::BTreeMap;

/// Notices one session can raise.
const MAX_BLOCKED: usize = 256;
const LINE_CHARS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Permission,
    Question,
    Auth,
    Other,
}

/// One terminal that waits, as it reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blocked {
    pub(crate) session: String,
    pub(crate) terminal: String,
    /// The terminal's process: the same one in the list of another host that
    /// added this machine.
    pub(crate) pid: Option<i32>,
    pub(crate) app: String,
    pub(crate) kind: Kind,
    pub(crate) message: String,
    pub(crate) title: String,
}

fn blocked(session: &str, address: &str, pid: Option<i32>, status: &Status) -> Option<Blocked> {
    (status.state == StatusState::Blocked).then(|| Blocked {
        session: session.to_owned(),
        terminal: address.to_owned(),
        pid,
        app: text::line(&status.app, LINE_CHARS).text,
        kind: match status.kind.as_deref() {
            Some("permission") => Kind::Permission,
            Some("question") => Kind::Question,
            Some("auth") => Kind::Auth,
            _ => Kind::Other,
        },
        message: text::line(&status.msg, LINE_CHARS).text,
        title: text::line(&status.title, LINE_CHARS).text,
    })
}

/// The waiting terminals of a session's status poll. A viewer (`hc attach`)
/// copies the status of the terminal it shows, so it raises none.
pub(crate) fn from_statuses(
    session: &str,
    statuses: &[CoreStatus],
    pids: &BTreeMap<String, i32>,
    views: &BTreeMap<String, String>,
) -> Vec<Blocked> {
    statuses
        .iter()
        .filter(|status| !views.contains_key(&status.address))
        .filter_map(|status| {
            blocked(
                session,
                &status.address,
                pids.get(&status.address).copied(),
                status.status.as_ref()?,
            )
        })
        .take(MAX_BLOCKED)
        .collect()
}

/// The waiting terminals of one list.
pub(crate) fn from_terminals(session: &str, terminals: &[Terminal]) -> Vec<Blocked> {
    let statuses = terminals.iter().map(CoreStatus::from).collect::<Vec<_>>();
    let pids = terminals
        .iter()
        .filter_map(|terminal| Some((terminal.address.clone(), terminal.pid?)))
        .collect();
    from_statuses(
        session,
        &statuses,
        &pids,
        &crate::core::attach_views(terminals),
    )
}

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;
