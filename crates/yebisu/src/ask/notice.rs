//! Terminals that report `blocked` and have no card: folder trust, sign-in,
//! an agent without the helper. The deck says which terminal waits and opens
//! it; nothing is ever typed into one from here.
//!
//! Only the program's own report counts (docs/p6-board.md): its `kind`,
//! `msg` and `title` are one status line, never the question in full. A
//! Claude Code session also notes in a file of its own that it waits, which
//! is all there is to see of one in tmux or in the background.
use super::{model::Card, text};
use crate::core::agents::WaitingAgent;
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

/// Where an agent waits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Place {
    /// A Herdr 2 terminal, by its session and address.
    Terminal { session: String, terminal: String },
    /// A Herdr 1 pane of this boot.
    Pane { boot: String, pane: String },
    /// A Claude Code session that no terminal of the host shows.
    Session(String),
}

impl Place {
    pub(crate) fn terminal(session: &str, terminal: &str) -> Self {
        Self::Terminal {
            session: session.to_owned(),
            terminal: terminal.to_owned(),
        }
    }

    /// The address of a Herdr 2 terminal.
    pub(crate) fn address(&self) -> Option<&str> {
        match self {
            Self::Terminal { terminal, .. } => Some(terminal),
            _ => None,
        }
    }
}

/// One agent that waits, as it reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Blocked {
    pub(crate) place: Place,
    /// The command that reaches a background session, or empty.
    pub(crate) attach: String,
    /// Where it was started, as a card's folders are drawn; may be empty.
    pub(crate) folder: String,
    /// The terminal's process: the same one in the list of another host that
    /// added this machine.
    pub(crate) pid: Option<i32>,
    pub(crate) app: String,
    pub(crate) kind: Kind,
    pub(crate) message: String,
    pub(crate) title: String,
}

fn blocked(
    session: &str,
    address: &str,
    pid: Option<i32>,
    folder: &str,
    status: &Status,
) -> Option<Blocked> {
    (status.state == StatusState::Blocked).then(|| Blocked {
        place: Place::terminal(session, address),
        attach: String::new(),
        folder: text::clean(folder, text::Kind::Code).text,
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
    folders: &BTreeMap<String, String>,
) -> Vec<Blocked> {
    statuses
        .iter()
        .filter(|status| !views.contains_key(&status.address))
        .filter_map(|status| {
            blocked(
                session,
                &status.address,
                pids.get(&status.address).copied(),
                folders.get(&status.address).map_or("", String::as_str),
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
        &terminals
            .iter()
            .map(|terminal| (terminal.address.clone(), terminal.cwd.clone()))
            .collect(),
    )
}

impl Blocked {
    /// Whether this is the terminal of a Codex card. Codex's daemon names no
    /// terminal, so its title and folder have to do.
    pub(crate) fn is_codex(&self, card: &Card) -> bool {
        const NAME: usize = 24;
        let name = card.session_name.trim();
        let begin = name.chars().take(NAME).collect::<String>();
        let title = self.title.trim();
        let named = title.chars().count() > 2
            && !begin.is_empty()
            && (title.contains(&begin) || name.contains(title));
        self.app == "codex"
            && card.agent == "codex"
            && !self.folder.is_empty()
            && (self.folder == card.session_cwd || self.folder == card.cwd)
            && named
    }
}

/// A Claude Code session that says it waits.
pub(crate) fn from_record(record: &WaitingAgent) -> Blocked {
    let place = if record.terminal.is_empty() {
        Place::Session(record.id.clone())
    } else {
        Place::terminal(&record.session, &record.terminal)
    };
    Blocked {
        place,
        attach: text::line(&record.attach, LINE_CHARS).text,
        folder: String::new(),
        pid: None,
        app: "claude".into(),
        kind: Kind::Other,
        message: text::line(&record.cwd, LINE_CHARS).text,
        title: text::line(&record.name, LINE_CHARS).text,
    }
}

/// A Herdr 1 agent whose status is Blocked.
pub(crate) fn from_pane(boot: &str, pane: &str, label: &str) -> Blocked {
    Blocked {
        place: Place::Pane {
            boot: boot.to_owned(),
            pane: pane.to_owned(),
        },
        attach: String::new(),
        folder: String::new(),
        pid: None,
        app: String::new(),
        kind: Kind::Other,
        message: String::new(),
        title: text::line(label.trim(), LINE_CHARS).text,
    }
}

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;
