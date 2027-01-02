//! Codex's questions, as its app server sends them to every client that has
//! joined a thread. Codex's own terminal program is such a client since 0.158;
//! this is a second one beside it.
//!
//! ```text
//! frames ──▶ wire ──▶ connection ──▶ SourceEvent
//!                      │  threads: which wait, joined only as long as they do
//!                      │  question: one request, from study to outcome
//!                      └  seats, turns, kept, shown: who shows it
//!                         told: what the devices have heard of before
//!                         session_file, outcome: what came of it
//! ```
//!
//! A request stays open at the terminal while a device may answer it. The
//! server takes the first answer and drops every later one. This program is a
//! guest there:
//!
//! - it never starts the server, changes a thread or refuses a request. What it
//!   does not understand it leaves without a word;
//! - it joins a thread only while that waits for somebody;
//! - it takes no answer unless a terminal surely shows the question: the server
//!   would run the command without one ([`Seat`]);
//! - it says `applied` only after the server has said that the request was
//!   answered and what followed agrees with the answer.
//!
//! Codex with `--no-daemon`, and versions before 0.158, have no such server.
//! Its own pop-ups ("Implement this plan?") and requests that this program does
//! not know are not told here either. The Herdr source shows those.

mod connection;
mod error;
mod frames;
mod kept;
mod outcome;
mod panes;
mod question;
mod seats;
mod session_file;
mod shown;
mod threads;
mod told;
mod turns;
mod wire;

pub use error::{Error, Result};
pub use seats::{Look, Seat, of_this_host};

use super::{Episode, SourceEvent, herdr::Claims};
use crate::{clock::SharedClock, herdr::directory::Directory, paths::StateDir};
use connection::Connection;
use kept::Kept;
use std::{
    ffi::OsString,
    fs::Metadata,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{sync::mpsc, time::sleep};
use told::Told;
use turns::{Birth, Turns};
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
    /// Remembers who was there when open questions were asked.
    pub state: Option<StateDir>,
    pub lifetime_ms: u64,
    kept: Kept,
    told: Told,
    episodes: Arc<AtomicU64>,
}

/// The parts of a [`Context`] that the program has anyway.
pub struct Parts {
    pub events: mpsc::Sender<SourceEvent>,
    pub clock: SharedClock,
    pub policy: Policy,
    pub directory: Directory,
    pub claims: Claims,
    pub state: Option<StateDir>,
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
            state: parts.state,
            lifetime_ms: parts.lifetime_ms,
            kept: Kept::default(),
            told: Told::default(),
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
pub async fn run(mut context: Context) {
    if let Some(state) = context.state.take() {
        let kept = tokio::task::spawn_blocking(|| Kept::open(state)).await;
        context.kept = kept.unwrap_or_default();
    }
    let socket = context.home.join(SOCKET);
    let mut birth = Birth::default();
    while !context.events.is_closed() {
        if let Ok(file) = tokio::fs::metadata(&socket).await {
            birth.watch(&file, &context.seats).await;
            if is_settled(&file)
                && let Ok((reader, writer)) = frames::connect(&socket).await
            {
                let messages = wire::read(reader);
                let (look, kept) = (context.seats.clone(), context.kept.clone());
                let turns = Turns::new(birth.before(), look, kept);
                let connection = Connection::new(context.clone(), writer, turns);
                // Why it ended does not matter: whatever still waits is sent
                // again after the next connect.
                let _ = connection.run(messages).await;
            }
        }
        sleep(RETRY).await;
    }
}

/// Whether the socket is there not only since a moment ago.
fn is_settled(socket: &Metadata) -> bool {
    let made = socket.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    // A clock that was set back must not keep this program out.
    made.elapsed().map_or(true, |age| age >= SETTLED)
}
