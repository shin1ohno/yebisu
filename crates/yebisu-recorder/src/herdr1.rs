//! Panes of Herdr 1, which offers no output to listen to: they are recorded by
//! asking. docs/night-replay.md, "Herdr 1 panes", is the contract.
//!
//! - [`find`]: the servers of this account, never started by us;
//! - [`wire`], [`api`]: the questions, all of which only read;
//! - [`row`], [`width`]: a screen as text and colours, and how wide it is;
//! - [`snapshot`], [`read`]: one moment of a pane, put together from answers;
//! - [`history`], [`recover`], [`pane`]: what is new since, or a `Gap`;
//! - [`draw`]: the change in few bytes;
//! - [`agent`]: states and turns;
//! - [`session`], [`roster`], [`held`], [`tape`]: one server, one thread, one sink.

mod agent;
mod api;
mod draw;
mod error;
mod find;
mod held;
mod history;
mod pane;
mod read;
mod recover;
mod roster;
mod row;
mod session;
mod snapshot;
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
    time::Duration,
};
use tape::Tape;
use yebisu_recall::model::HostId;

/// How often new servers are looked for.
const FIND_EVERY: Duration = Duration::from_secs(2);
/// How often a server that is too old is asked for its version again.
const VERSION_EVERY: Duration = Duration::from_secs(60);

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
}

type Healths = Arc<Mutex<BTreeMap<String, Health>>>;

/// The threads that record every Herdr 1 server of this account.
pub struct Watch {
    /// Dropped to stop: every thread waits on the other end.
    stop: Option<Sender<()>>,
    finder: Option<JoinHandle<()>>,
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
        lock(&self.health).clone()
    }

    /// Ends the threads once they have written what they read.
    pub fn stop(mut self) -> crate::Result<()> {
        self.end()
    }

    fn end(&mut self) -> crate::Result<()> {
        self.stop = None;
        let ended = self.finder.take().map(JoinHandle::join).transpose();
        ended.map_err(|_| crate::Error::Thread("Herdr 1"))?;
        Ok(())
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

impl Finder {
    fn run(mut self) {
        let mut watched = BTreeMap::new();
        loop {
            for found in find::servers(&self.options.config_home) {
                if !watched.contains_key(&found.name())
                    && let Some(thread) = self.watch(&found)
                {
                    watched.insert(found.name(), thread);
                }
            }
            if !rest(&self.stopped, FIND_EVERY) {
                break;
            }
        }
        for thread in watched.into_values() {
            let _ = JoinHandle::join(thread);
        }
    }

    /// A thread for one server, for as long as the recorder runs: a server
    /// that is away may come back with the same programs. `None` when there is
    /// no sink or no thread for it yet; it is tried again.
    fn watch(&mut self, found: &find::Found) -> Option<JoinHandle<()>> {
        let name = found.name();
        let sink = match (self.sinks)(&name) {
            Ok(sink) => sink,
            Err(error) => {
                let problem = Some(error.to_string());
                lock(&self.health).insert(
                    name,
                    Health {
                        problem,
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
            .spawn(move || watch(session, &name, &stopped, &health))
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

fn watch(mut session: Session, name: &str, stopped: &Receiver<()>, health: &Healths) {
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
        let now = Health {
            version: version.clone(),
            problem,
            panes: session.panes(),
            questions,
            waited,
            events,
            refused,
        };
        lock(health).insert(name.to_owned(), now);
        if !rest(stopped, pause) {
            break;
        }
    }
    session.stop();
}

#[cfg(test)]
mod fake_tests;
#[cfg(test)]
#[path = "herdr1/herdr1_tests.rs"]
mod tests;
