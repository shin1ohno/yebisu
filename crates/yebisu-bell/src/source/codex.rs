//! Codex's questions, as its app server sends them to every client that has
//! joined a thread. Codex's own terminal program is such a client since 0.158;
//! this is a second one beside it.
//!
//! ```text
//! frames ──▶ wire ──▶ connection ──▶ SourceEvent
//!                      │  threads: which wait, joined only as long as they do
//!                      │  question: one request, from study to outcome
//!                      └  seats, session_file, outcome: who shows it, what came of it
//! ```
//!
//! A request stays open at the terminal while a device may answer it. The
//! server takes the first answer and drops every later one. This program is a
//! guest there:
//!
//! - it never starts the server, changes a thread or refuses a request. What it
//!   does not understand it leaves without a word;
//! - it joins a thread only while that waits for somebody;
//! - it takes no answer once no terminal shows the question any more: the
//!   server would still run the command ([`Seat`]);
//! - it says `applied` only after the server has said that the request was
//!   answered and what followed agrees with the answer.
//!
//! Codex with `--no-daemon`, and versions before 0.158, have no such server.
//! Its own pop-ups ("Implement this plan?") and requests that this program does
//! not know are not told here either. The Herdr source shows those.

mod connection;
mod error;
mod frames;
mod outcome;
mod question;
mod seats;
mod session_file;
mod threads;
mod wire;

pub use error::{Error, Result};
pub use seats::{Look, Seat, of_this_host};

use super::{Episode, SourceEvent, herdr::Claims};
use crate::{clock::SharedClock, herdr::directory::Directory};
use connection::Connection;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{sync::mpsc, time::sleep};
use yebisu_bell_core::policy::Policy;

/// The server's socket below Codex's folder.
const SOCKET: &str = "app-server-control/app-server-control.sock";
/// Between two looks for the server.
const RETRY: Duration = Duration::from_secs(1);
/// The first client gives the server its name towards the model's provider. So
/// this one leaves a new server to the terminal that started it.
const SETTLED: Duration = Duration::from_secs(3);

/// What this source works with.
#[derive(Clone)]
pub struct Context {
    /// Codex's folder: `$CODEX_HOME`, or else `~/.codex`.
    pub home: PathBuf,
    /// Where the events go, in order. A full queue makes this source wait.
    pub events: mpsc::Sender<SourceEvent>,
    pub clock: SharedClock,
    pub policy: Policy,
    /// The agents in Herdr's terminals, to name the one that asks.
    pub directory: Directory,
    pub claims: Claims,
    pub seats: Look,
    pub lifetime_ms: u64,
    episodes: Arc<AtomicU64>,
}

/// The parts of a [`Context`] that the program has anyway.
pub struct Parts {
    pub events: mpsc::Sender<SourceEvent>,
    pub clock: SharedClock,
    pub policy: Policy,
    pub directory: Directory,
    pub claims: Claims,
    pub lifetime_ms: u64,
}

impl Context {
    pub fn new(home: PathBuf, seats: Look, parts: Parts) -> Self {
        Self {
            home,
            events: parts.events,
            clock: parts.clock,
            policy: parts.policy,
            directory: parts.directory,
            claims: parts.claims,
            seats,
            lifetime_ms: parts.lifetime_ms,
            episodes: Arc::new(AtomicU64::new(1)),
        }
    }

    fn episode(&self) -> Episode {
        Episode(self.episodes.fetch_add(1, Ordering::Relaxed))
    }
}

/// Codex's folder for a program with these variables.
pub fn home_of(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| {
        let path = PathBuf::from(var(name)?);
        path.is_absolute().then_some(path)
    };
    set("CODEX_HOME").or_else(|| Some(set("HOME")?.join(".codex")))
}

/// Follows the server for as long as somebody takes the events, through all its
/// restarts. Dropping the future ends every question silently.
pub async fn run(context: Context) {
    let socket = context.home.join(SOCKET);
    while !context.events.is_closed() {
        if is_settled(&socket).await
            && let Ok((reader, writer)) = frames::connect(&socket).await
        {
            let messages = wire::read(reader);
            let connection = Connection::new(context.clone(), writer);
            // Why it ended does not matter: whatever still waits is sent again
            // after the next connect.
            let _ = connection.run(messages).await;
        }
        sleep(RETRY).await;
    }
}

/// Whether there is a socket, and not only since a moment ago.
async fn is_settled(socket: &Path) -> bool {
    let Ok(file) = tokio::fs::metadata(socket).await else {
        return false;
    };
    let made = file.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    // A clock that was set back must not keep this program out.
    made.elapsed().map_or(true, |age| age >= SETTLED)
}
