//! The latest state of every running server, each written by the one task that
//! follows it. Readers see whole states only. A state skipped between two looks
//! is still noticed, because [`Seen::turn`] counts.

use super::{Error, boot::Boot};
use crate::source::AgentKey;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tokio::sync::watch;
use yebisu_bell_core::fleet::AgentState;

/// Agents taken from one server at most.
pub const MAX_AGENTS: usize = 256;

/// What a server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Herdr,
    /// herdr-core, by its permanent identifier.
    Core(String),
}

/// One agent as its server lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub key: AgentKey,
    pub name: String,
    pub place: String,
    pub state: AgentState,
    /// Differs after every change of state, also one that came back.
    pub turn: u64,
    /// Goes up when the agent reports a state again, which may be a new question.
    pub reports: u64,
    /// What the agent itself said about its state, when it did.
    pub told: Option<Told>,
    pub folder: Option<PathBuf>,
    /// The agent's own session identifier, where Herdr's integration for that
    /// agent is installed.
    pub session: Option<String>,
}

/// An agent's own words about its state (OSC 7501). Untrusted and uncleaned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// `permission`, `question` or `auth`.
    pub kind: Option<String>,
    pub title: String,
    pub message: String,
}

/// One running server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub kind: Kind,
    pub session: String,
    pub boot: Boot,
    pub socket: PathBuf,
    pub agents: Vec<Seen>,
}

impl Server {
    /// The key of one of this server's terminals.
    pub fn key(&self, terminal: &str) -> AgentKey {
        key(&self.kind, &self.session, &self.boot, terminal)
    }

    pub fn agent(&self, key: &AgentKey) -> Option<&Seen> {
        self.agents.iter().find(|seen| seen.key == *key)
    }
}

pub(super) fn key(kind: &Kind, session: &str, boot: &Boot, terminal: &str) -> AgentKey {
    match kind {
        Kind::Herdr => AgentKey::Herdr {
            session: session.to_owned(),
            boot: boot.name.clone(),
            pane: terminal.to_owned(),
        },
        Kind::Core(core) => AgentKey::Core {
            session: session.to_owned(),
            core: core.clone(),
            server: boot.name.clone(),
            address: terminal.to_owned(),
        },
    }
}

/// Every running server by its socket.
pub type Servers = BTreeMap<PathBuf, Arc<Server>>;

/// A server that answers and cannot be understood, as after an update that
/// changed its interface. Its agents are not seen, which must not look like a
/// quiet host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub session: String,
    pub since: Instant,
    /// What went wrong at first. Nothing of a terminal is in it.
    pub why: String,
    /// Its agents were seen before, so changes of theirs may have been missed.
    pub was_followed: bool,
}

/// All of them by their sockets.
pub type AllUnreadable = BTreeMap<PathBuf, Unreadable>;

/// The shared, latest [`Servers`], and those that cannot be read.
#[derive(Clone, Debug)]
pub struct Directory(
    Arc<watch::Sender<Servers>>,
    Arc<watch::Sender<AllUnreadable>>,
);

impl Default for Directory {
    fn default() -> Self {
        Self(
            Arc::new(watch::Sender::new(Servers::new())),
            Arc::new(watch::Sender::new(AllUnreadable::new())),
        )
    }
}

impl Directory {
    /// Replaces what is known about the server at `server.socket`.
    pub fn publish(&self, server: Server) {
        self.is_readable(&server.socket);
        self.0.send_if_modified(|servers| {
            if servers
                .get(&server.socket)
                .is_some_and(|known| **known == server)
            {
                return false;
            }
            servers.insert(server.socket.clone(), Arc::new(server));
            true
        });
    }

    pub fn remove(&self, socket: &Path) {
        self.0
            .send_if_modified(|servers| servers.remove(socket).is_some());
    }

    /// Notes that the server at `socket` answers, but not in a way that this
    /// program understands.
    pub(super) fn cannot_read(&self, socket: &Path, session: &str, why: &Error, followed: bool) {
        self.1.send_if_modified(|all| {
            if let Some(known) = all.get_mut(socket) {
                let news = followed && !known.was_followed;
                known.was_followed |= followed;
                return news;
            }
            let unreadable = Unreadable {
                session: session.to_owned(),
                since: Instant::now(),
                why: why.to_string(),
                was_followed: followed,
            };
            all.insert(socket.to_owned(), unreadable);
            true
        });
    }

    /// The server at `socket` can be read, or there is none.
    pub(super) fn is_readable(&self, socket: &Path) {
        self.1.send_if_modified(|all| all.remove(socket).is_some());
    }

    /// Forgets servers whose sockets are gone.
    pub(super) fn keep_unreadable(&self, exists: impl Fn(&Path) -> bool) {
        self.1.send_if_modified(|all| {
            let before = all.len();
            all.retain(|socket, _| exists(socket));
            all.len() != before
        });
    }

    pub fn unreadable(&self) -> watch::Receiver<AllUnreadable> {
        self.1.subscribe()
    }

    pub fn subscribe(&self) -> watch::Receiver<Servers> {
        self.0.subscribe()
    }

    /// The server a terminal lives on, when this very run of it still answers.
    pub fn server_of(&self, key: &AgentKey) -> Option<Arc<Server>> {
        let servers = self.0.borrow();
        let found = servers.values().find(|server| match (key, &server.kind) {
            (AgentKey::Herdr { session, boot, .. }, Kind::Herdr) => {
                *session == server.session && *boot == server.boot.name
            }
            (
                AgentKey::Core {
                    session,
                    core,
                    server: run,
                    ..
                },
                Kind::Core(id),
            ) => *session == server.session && core == id && *run == server.boot.name,
            _ => false,
        });
        found.map(Arc::clone)
    }

    /// What the server says about one agent now.
    pub fn agent(&self, key: &AgentKey) -> Option<Seen> {
        self.server_of(key)?.agent(key).cloned()
    }

    pub(super) fn at(&self, socket: &Path) -> Option<Arc<Server>> {
        self.0.borrow().get(socket).map(Arc::clone)
    }
}
