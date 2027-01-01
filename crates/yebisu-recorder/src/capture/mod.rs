//! Every terminal of this host as a complete sequence of events, or with a
//! declared gap where it is not.
//!
//! One thread per core reads its socket ([`crate::core`]), one works through
//! what came ([`worker`]) and hands it to a [`Sink`]; one looks for new cores.
//! Bytes a program printed while nothing listened come back from the core's
//! history, and [`overlap`] joins them to what was recorded. Every interruption
//! is a [`yebisu_recall::model::Gap`]; only of a terminal nobody wrote to in the
//! meantime does it say that nothing is missing ([`settle`]).
//!
//! No terminal changes its size because of the recorder. Where a viewer would
//! change it, by coming or by going, there is none ([`aside`]).

mod aside;
mod ending;
mod facts;
mod heard;
mod order;
mod overlap;
pub(crate) mod pace;
mod screen;
mod second;
mod settle;
mod terminal;
mod worker;

use crate::{
    Error, Result,
    core::{
        connection::Reader,
        discover::{self, Session},
        link::Core,
        queue::Queue,
        tty,
    },
};
use pace::Pace;
use std::{
    cell::Cell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use worker::Worker;
use yebisu_recall::{
    event_code::Cursor,
    model::{Event, HostId, Moment, Record, TerminalUid},
};

/// How often new cores are looked for.
const LOOK: Duration = Duration::from_secs(2);
/// Bytes that may wait for the worker of one core.
const QUEUE: usize = 256 << 20;
/// How long a reader gets to end once its connection is shut. One that hangs is
/// left behind: what the others have received still has to be recorded.
const LAST: Duration = Duration::from_secs(3);
/// How often a screen that changes is compared with the core's. One look costs
/// the core about what one frame of a full-screen program does.
const COMPARE: Duration = Duration::from_secs(60);
/// A worker that reads a drawing so many milliseconds after it came is behind.
const LATE: u64 = 1_000;

/// Where the events of one core's terminals go, in order. Each core has a sink
/// of its own, used by one thread.
///
/// An error from [`Sink::append`] means that the event was not kept. The
/// terminal is then left alone for a while and taken up again with a declared
/// gap, so a sink may refuse at any time but must not lose silently.
pub trait Sink: Send {
    /// What is already recorded of a terminal; `None` when nothing is.
    fn known(&mut self, uid: TerminalUid) -> Result<Option<Known>>;
    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> Result<()>;
    /// What the terminal showed before `until` is in the events given so far, or
    /// they say that it may be missing. Said about once in a second.
    fn heard(&mut self, _uid: TerminalUid, _until: Moment) {}
    /// No event will follow: the terminal has ended for good.
    fn ended(&mut self, uid: TerminalUid) -> Result<()>;
}

/// The end of a recording made by an earlier run of the recorder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    pub last: Cursor,
    /// The latest moment of [`Sink::heard`] that the recording still holds to;
    /// from there on something may be missing. Without one it is a second before
    /// the last event.
    pub at: Moment,
    /// The last lines as recorded, masked, oldest first, and then the screen.
    pub tail: Vec<String>,
    pub cols: u16,
    pub rows: u16,
    /// [`Sink::ended`] was called for it: there is nothing left to record.
    pub ended: bool,
}

/// The wall clock, replaceable in tests.
pub type Clock = Arc<dyn Fn() -> Moment + Send + Sync>;
/// Whether a terminal may be recorded at all.
pub type Wanted = Arc<dyn Fn(&Record) -> bool + Send + Sync>;
/// Makes the sink of a session, by its name.
pub type Sinks = Box<dyn FnMut(&str) -> Result<Box<dyn Sink>> + Send>;

#[derive(Clone)]
pub struct Options {
    pub host: HostId,
    /// `$XDG_STATE_HOME`: `herdr-core/<session>/core.lock` are the sessions.
    pub state_home: PathBuf,
    /// herdr-core's own `config.toml`.
    pub core_config: PathBuf,
    /// Bytes that may wait for the worker of one core.
    pub queue_bytes: usize,
    /// How long a screen that changed may go without being compared with the
    /// core's own.
    pub compare_every: Duration,
    pub wanted: Wanted,
    pub clock: Clock,
}

impl Options {
    /// The owner's own cores, found as herdr-core itself finds its files.
    pub fn new(host: HostId) -> Self {
        let folder = |variable: &str, fallback: &str| {
            let home = || std::env::var_os("HOME").unwrap_or_default();
            std::env::var_os(variable)
                .filter(|value| !value.is_empty())
                .map_or_else(|| PathBuf::from(home()).join(fallback), PathBuf::from)
        };
        Self {
            host,
            state_home: folder("XDG_STATE_HOME", ".local/state"),
            core_config: folder("XDG_CONFIG_HOME", ".config").join("herdr-core/config.toml"),
            queue_bytes: QUEUE,
            compare_every: COMPARE,
            wanted: Arc::new(|_| true),
            clock: Arc::new(now),
        }
    }
}

fn now() -> Moment {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let ms = since.map_or(0, |since| since.as_millis());
    Moment(u64::try_from(ms).unwrap_or(u64::MAX))
}

/// What has happened since the recorder started, for its status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Connections made to cores.
    pub connections: u64,
    /// Bytes of output received.
    pub bytes: u64,
    /// Events the sinks kept.
    pub events: u64,
    /// Gaps that say something may be missing, and those that say nothing is.
    pub gaps: u64,
    pub covered: u64,
    /// Bytes that did not fit into the queue.
    pub dropped: u64,
    /// Screens compared with the core's, and how many differed.
    pub compared: u64,
    pub differed: u64,
    /// Times it was said that a screen which changes could not be compared for
    /// a long while.
    pub unaudited: u64,
    /// Terminals of which only the screen is read from time to time, now: a
    /// viewer would change their size. Everything else of them is a gap.
    pub aside: u64,
    /// Events a sink refused.
    pub refused: u64,
    /// Messages from a core that made no sense; each cost a new connection.
    pub confused: u64,
}

macro_rules! counters {
    ($($name:ident),*) => {
        #[derive(Debug, Default)]
        pub(crate) struct Counters {
            $(pub $name: AtomicU64,)*
        }
        impl Counters {
            fn read(&self) -> Stats {
                Stats { $($name: self.$name.load(Ordering::Relaxed),)* }
            }
        }
    };
}
counters!(
    connections,
    bytes,
    events,
    gaps,
    covered,
    dropped,
    compared,
    differed,
    unaudited,
    aside,
    refused,
    confused
);

/// What every thread of the recorder shares.
pub(crate) struct Shared {
    pub host: HostId,
    pub wanted: Wanted,
    pub counters: Counters,
    /// When the host started, where the system says.
    pub booted: Option<Moment>,
    pub compare_every: Duration,
    /// Whether nothing was written to a program's terminal since a moment.
    pub still: fn(u32, Moment, Moment) -> bool,
    /// When a program's terminal was made.
    pub made: fn(u32) -> Option<Moment>,
    /// Whether a program has not written anything at all.
    pub silent: fn(u32) -> bool,
    /// How old a drawing of the core may be for history to be asked for.
    pub late: u64,
    clock: Clock,
    pace: Mutex<Pace>,
    stop: Mutex<bool>,
    stopped: Condvar,
}

impl Shared {
    fn new(options: &Options) -> Self {
        Self {
            host: options.host,
            wanted: options.wanted.clone(),
            counters: Counters::default(),
            booted: discover::booted(),
            compare_every: options.compare_every,
            still: tty::is_still,
            made: tty::made,
            silent: tty::is_silent,
            late: LATE,
            clock: options.clock.clone(),
            pace: Mutex::default(),
            stop: Mutex::new(false),
            stopped: Condvar::new(),
        }
    }

    /// The wall clock, as it is.
    pub fn wall(&self) -> Moment {
        (self.clock)()
    }

    /// Now, but never before a moment already given out.
    pub fn now(&self) -> Moment {
        let wall = self.wall();
        self.pace().at(wall, Instant::now())
    }

    /// An earlier run recorded as far as `last`, perhaps by a clock that was ahead.
    pub fn go_on_from(&self, last: Moment) {
        let wall = self.wall();
        self.pace().go_on_from(last, wall, Instant::now());
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the clock was set back at `from` or later: then the times of
    /// files cannot be held against it.
    pub fn was_set_back_after(&self, from: Moment) -> bool {
        self.pace().held() >= from
    }

    pub fn stopping(&self) -> bool {
        *self.stop.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits, but not longer than the recorder runs.
    pub fn sleep(&self, time: Duration) {
        let stop = self.stop.lock().unwrap_or_else(PoisonError::into_inner);
        // The result says why it woke, which the caller looks up itself.
        let _ = self.stopped.wait_timeout_while(stop, time, |stop| !*stop);
    }

    fn halt(&self) {
        *self.stop.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.stopped.notify_all();
    }
}

/// A running recorder.
pub struct Capture {
    shared: Arc<Shared>,
    watcher: JoinHandle<Result<()>>,
}

impl Capture {
    pub fn start(options: Options, sinks: Sinks) -> Result<Self> {
        let shared = Arc::new(Shared::new(&options));
        let watcher = Watcher {
            shared: shared.clone(),
            options,
            sinks,
            sessions: HashMap::new(),
        };
        Ok(Self {
            shared,
            watcher: spawn("cores", move || watcher.run())?,
        })
    }

    pub fn stats(&self) -> Stats {
        self.shared.counters.read()
    }

    /// False once a thread has failed: nothing is recorded any more, and the
    /// recorder has to be started again. [`Self::stop`] says why.
    pub fn is_running(&self) -> bool {
        !self.watcher.is_finished()
    }

    /// Ends the recorder once everything received has reached the sinks.
    pub fn stop(self) -> Result<()> {
        self.shared.halt();
        self.watcher.join().map_err(|_| Error::Thread("cores"))?
    }
}

fn spawn<T: Send + 'static>(
    name: &'static str,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(run)
        .map_err(Error::io("recorder thread"))
}

/// Looks for cores and gives each a reader and a worker.
struct Watcher {
    shared: Arc<Shared>,
    options: Options,
    sinks: Sinks,
    /// By state directory, as long as the recorder runs: a worker remembers the
    /// last screens of a core that is away.
    sessions: HashMap<PathBuf, Watched>,
}

struct Watched {
    queue: Arc<Queue>,
    worker: JoinHandle<()>,
    reader: Option<JoinHandle<u32>>,
    current: Arc<Mutex<Option<Arc<Core>>>>,
    /// Connections made so far.
    generation: u32,
}

impl Watcher {
    fn run(mut self) -> Result<()> {
        let looked = self.look();
        // After an error the readers still run, and nobody would watch them.
        self.shared.halt();
        let ended = self.end();
        looked.and(ended)
    }

    fn look(&mut self) -> Result<()> {
        while !self.shared.stopping() {
            for session in discover::sessions(&self.options.state_home) {
                self.watch(session)?;
            }
            if self.sessions.values().any(|s| s.worker.is_finished()) {
                // Its queue would fill up unseen.
                return Err(Error::Thread("worker"));
            }
            self.shared.sleep(LOOK);
        }
        Ok(())
    }

    fn watch(&mut self, session: Session) -> Result<()> {
        if let Some(watched) = self.sessions.get_mut(&session.state) {
            if watched.reader.as_ref().is_some_and(|r| !r.is_finished()) {
                return Ok(());
            }
            if let Some(reader) = watched.reader.take() {
                watched.generation = reader.join().map_err(|_| Error::Thread("reader"))?;
            }
        }
        let Some(stream) = discover::connect(&session) else {
            return Ok(());
        };
        if !self.sessions.contains_key(&session.state) {
            let queue = Arc::new(Queue::new(self.options.queue_bytes));
            let sink = (self.sinks)(&session.name)?;
            let worker = Worker::new(self.shared.clone(), queue.clone(), sink);
            let watched = Watched {
                queue,
                worker: spawn("worker", move || worker.run())?,
                reader: None,
                current: Arc::default(),
                generation: 0,
            };
            self.sessions.insert(session.state.clone(), watched);
        }
        if let Some(watched) = self.sessions.get_mut(&session.state) {
            let reader = Reader {
                config: self.options.core_config.clone(),
                shared: self.shared.clone(),
                queue: watched.queue.clone(),
                generation: watched.generation,
                wall: Cell::new(self.shared.now()),
                current: watched.current.clone(),
                session,
            };
            watched.reader = Some(spawn("reader", move || reader.run(stream))?);
        }
        Ok(())
    }

    fn end(self) -> Result<()> {
        let mut ended = Ok(());
        let since = Instant::now();
        let mut open: Vec<Watched> = self.sessions.into_values().collect();
        let mut workers = Vec::new();
        while !open.is_empty() {
            let late = since.elapsed() > LAST;
            let is_over = |watched: &mut Watched| {
                let reads = |reader: &JoinHandle<u32>| !reader.is_finished();
                if !late && watched.reader.as_ref().is_some_and(reads) {
                    // The reader may be between two connections.
                    let core = watched.current.lock();
                    if let Some(core) = &*core.unwrap_or_else(PoisonError::into_inner) {
                        core.link.shut();
                    }
                    return false;
                }
                true
            };
            for watched in open.extract_if(.., is_over) {
                watched.queue.close();
                workers.push(watched.worker);
            }
            thread::sleep(Duration::from_millis(1));
        }
        for worker in workers {
            if worker.join().is_err() {
                ended = Err(Error::Thread("worker"));
            }
        }
        ended
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
