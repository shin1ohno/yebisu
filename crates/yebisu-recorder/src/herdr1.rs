//! Panes of Herdr 1, which offers no output to listen to: they are recorded by
//! asking. docs/night-replay.md, "Herdr 1 panes", is the contract.
//!
//! - [`find`]: the servers of this account, never started by us;
//! - [`wire`], [`api`]: the questions, all of which only read;
//! - [`row`], [`width`]: a screen as text and colours, and how wide it is;
//! - [`snapshot`], [`read`]: one moment of a pane, put together from answers;
//! - [`history`], [`ledger`], [`recover`], [`locate`]: what is new since;
//! - [`passing`], [`stretch`], [`pane`]: a `Gap` where that cannot be proven;
//! - [`hidden`]: what was shown while the owner excluded a pane;
//! - [`draw`]: the change in few bytes;
//! - [`agent`]: states and turns;
//! - [`session`], [`roster`], [`lifecycle`], [`held`], [`tape`]: one server, one
//!   thread, one sink.

mod agent;
mod api;
mod draw;
mod error;
mod find;
mod held;
mod hidden;
mod history;
mod ledger;
mod lifecycle;
mod locate;
mod pane;
mod passing;
mod read;
mod recover;
mod roster;
mod row;
mod session;
mod snapshot;
mod stretch;
mod tape;
mod width;
mod wire;

pub use agent::UNSEEN;
pub use error::{Error, Result};
pub use find::config_home;
pub use session::Pace;

use crate::capture::{Clock, Sinks, Wanted};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use session::Session;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tape::Tape;
use yebisu_recall::model::HostId;

/// How often new servers are looked for.
const FIND_EVERY: Duration = Duration::from_secs(2);
/// How often a server that is too old is asked for its version again.
const VERSION_EVERY: Duration = Duration::from_secs(60);
/// How often a rest is interrupted to see whether a pane was made.
const STIR_EVERY: Duration = Duration::from_millis(50);
/// The longest wait before a thread that keeps failing is started again.
const RESTART_MOST: Duration = Duration::from_secs(64);

/// Which servers are recorded, and how gently.
#[derive(Clone)]
pub struct Options {
    pub host: HostId,
    /// The directory that holds `herdr/herdr.sock`; see [`config_home`].
    pub config_home: PathBuf,
    pub wanted: Wanted,
    pub clock: Clock,
    pub pace: Pace,
}

/// What became of one server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    /// The server's version; empty until it answered.
    pub version: String,
    /// Why nothing is recorded, or why the last round failed.
    pub problem: Option<String>,
    pub panes: usize,
    /// Questions asked so far, and the time spent waiting for the answers.
    pub questions: u64,
    pub waited: Duration,
    /// Events the sink kept, and events it refused.
    pub events: u64,
    pub refused: u64,
    /// How often the word of new panes was lost: one that came and went at
    /// that time may be missing without a trace.
    pub unheard: u64,
    /// How often the thread that records this server failed and was started
    /// again; each time is a gap in every recording of it.
    pub restarts: u32,
}

type Healths = Arc<Mutex<BTreeMap<String, Health>>>;

/// The threads that record every Herdr 1 server of this account.
pub struct Watch {
    /// Dropped to stop: every thread waits on the other end.
    stop: Option<Sender<()>>,
    finder: Option<JoinHandle<crate::Result<()>>>,
    health: Healths,
}

impl Watch {
    /// `sinks` makes the sink of a server, by names such as `herdr1:default`.
    pub fn start(options: Options, sinks: Sinks) -> crate::Result<Self> {
        let (stop, stopped) = crossbeam_channel::bounded(0);
        let health = Healths::default();
        let finder = Finder {
            options,
            sinks,
            stopped,
            health: Arc::clone(&health),
        };
        let finder = thread::Builder::new()
            .name("herdr1-find".to_owned())
            .spawn(move || finder.run())
            .map_err(crate::Error::io("Herdr 1 thread"))?;
        Ok(Self {
            stop: Some(stop),
            finder: Some(finder),
            health,
        })
    }

    /// Every server seen since the start, by its name.
    pub fn health(&self) -> BTreeMap<String, Health> {
        let mut health = lock(&self.health).clone();
        if !self.is_running() {
            for health in health.values_mut() {
                health.problem = Some("the thread that looks for servers failed".to_owned());
            }
        }
        health
    }

    /// False once nothing is recorded any more and nobody tries to: the
    /// recorder has to be started again. [`Self::stop`] says why.
    pub fn is_running(&self) -> bool {
        self.finder
            .as_ref()
            .is_some_and(|finder| !finder.is_finished())
    }

    /// Ends the threads once they have written what they read.
    pub fn stop(mut self) -> crate::Result<()> {
        self.end()
    }

    fn end(&mut self) -> crate::Result<()> {
        self.stop = None;
        match self.finder.take().map(JoinHandle::join) {
            Some(Ok(ended)) => ended,
            Some(Err(_)) => Err(crate::Error::Thread("Herdr 1")),
            None => Ok(()),
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // A panic in a thread was already printed by it.
        let _ = self.end();
    }
}

fn lock(health: &Healths) -> MutexGuard<'_, BTreeMap<String, Health>> {
    health.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Rests, and says whether to go on.
fn rest(stopped: &Receiver<()>, pause: Duration) -> bool {
    matches!(stopped.recv_timeout(pause), Err(RecvTimeoutError::Timeout))
}

struct Finder {
    options: Options,
    sinks: Sinks,
    stopped: Receiver<()>,
    health: Healths,
}

/// A server and the thread that records it.
struct Watched {
    found: find::Found,
    /// `None` while there is no sink or no thread for it.
    thread: Option<JoinHandle<()>>,
    /// How often it failed, and when it may be started again.
    failed: u32,
    again: Instant,
}

impl Finder {
    fn run(mut self) -> crate::Result<()> {
        let mut watched: BTreeMap<String, Watched> = BTreeMap::new();
        loop {
            for found in find::servers(&self.options.config_home) {
                watched.entry(found.name()).or_insert_with(|| Watched {
                    found,
                    thread: None,
                    failed: 0,
                    again: Instant::now(),
                });
            }
            for server in watched.values_mut() {
                self.attend(server);
            }
            if !rest(&self.stopped, FIND_EVERY) {
                break;
            }
        }
        let mut ended = Ok(());
        for thread in watched.into_values().filter_map(|server| server.thread) {
            if thread.join().is_err() {
                ended = Err(crate::Error::Thread("Herdr 1"));
            }
        }
        ended
    }

    /// Sees to it that a server is recorded. Its thread ends by itself only in
    /// a panic, which was printed already.
    fn attend(&mut self, server: &mut Watched) {
        if server.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            // What it returned says no more than that it is over.
            let _ = server.thread.take().map(JoinHandle::join);
            server.failed = server.failed.saturating_add(1);
            let wait = FIND_EVERY * (1 << (server.failed - 1).min(8));
            server.again = Instant::now() + wait.min(RESTART_MOST);
            let mut health = lock(&self.health);
            let health = health.entry(server.found.name()).or_default();
            health.problem = Some("recording failed; it is started again".to_owned());
            health.restarts = server.failed;
            return;
        }
        if server.thread.is_none() && Instant::now() >= server.again {
            server.thread = self.watch(&server.found, server.failed);
        }
    }

    /// A thread for one server, for as long as the recorder runs: a server
    /// that is away may come back with the same programs. `None` when there is
    /// no sink or no thread for it yet; it is tried again.
    fn watch(&mut self, found: &find::Found, restarts: u32) -> Option<JoinHandle<()>> {
        let name = found.name();
        let sink = match (self.sinks)(&name) {
            Ok(sink) => sink,
            Err(error) => {
                let problem = Some(error.to_string());
                lock(&self.health).insert(
                    name,
                    Health {
                        problem,
                        restarts,
                        ..Health::default()
                    },
                );
                return None;
            }
        };
        let options = &self.options;
        let tape = Tape::new(sink, options.clock.clone());
        let session = Session::new(
            options.host,
            found,
            options.pace,
            options.wanted.clone(),
            tape,
        );
        let (stopped, health) = (self.stopped.clone(), Arc::clone(&self.health));
        thread::Builder::new()
            .name("herdr1-session".to_owned())
            .spawn(move || watch(session, &name, restarts, &stopped, &health))
            .ok()
    }
}

/// Whether this version answers the questions the recorder asks.
fn speaks(version: &str) -> bool {
    let mut parts = version.split(['.', '-']).map(str::parse::<u32>);
    match (parts.next(), parts.next()) {
        (Some(Ok(major)), Some(Ok(minor))) => (major, minor) >= (0, 9),
        _ => false,
    }
}

fn watch(
    mut session: Session,
    name: &str,
    restarts: u32,
    stopped: &Receiver<()>,
    health: &Healths,
) {
    let mut version = String::new();
    loop {
        let (pause, problem) = if version.is_empty() {
            match session.api().version() {
                Ok(got) if speaks(&got) => {
                    version = got;
                    (Duration::ZERO, None)
                }
                Ok(_) => (
                    VERSION_EVERY,
                    Some("this Herdr is too old to be read; 0.9 or later is needed".to_owned()),
                ),
                Err(error) => (FIND_EVERY, Some(error.to_string())),
            }
        } else {
            let (pause, result) = session.round();
            (pause, result.err().map(|error| error.to_string()))
        };
        let (questions, waited) = session.api().cost();
        let (events, refused) = session.tape().counts();
        let (follows, unheard) = session.follows();
        let deaf = !version.is_empty() && pause > Duration::ZERO && !follows;
        let problem = problem.or(deaf.then(|| {
            "the server does not say when it makes a pane; one that lives for less than half \
             a second is missing"
                .to_owned()
        }));
        let now = Health {
            version: version.clone(),
            problem,
            panes: session.panes(),
            questions,
            waited,
            events,
            refused,
            unheard,
            restarts,
        };
        lock(health).insert(name.to_owned(), now);
        if !rest_a_while(&mut session, stopped, pause) {
            break;
        }
    }
    session.stop();
}

/// Rests until something is due or a pane was made, and says whether to go on.
fn rest_a_while(session: &mut Session, stopped: &Receiver<()>, pause: Duration) -> bool {
    let end = Instant::now() + pause;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if !rest(stopped, left.min(STIR_EVERY)) {
            return false;
        }
        if left <= STIR_EVERY || session.is_stirred() {
            return true;
        }
    }
}

#[cfg(test)]
mod fake_tests;
#[cfg(test)]
#[path = "herdr1/herdr1_tests.rs"]
mod tests;
