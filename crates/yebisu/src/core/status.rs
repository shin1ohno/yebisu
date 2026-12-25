//! Herdr 2 terminal statuses for the sidebar (plan v2 7.14), followed on a
//! thread of its own.
//!
//! The worker loop that sends input and Resize never waits for the core's
//! answer here: the `yebisu-core-status` thread subscribes to the core's
//! events and sleeps until one comes (`records.rs`), at most `STATUS_GAP`
//! behind it. The result goes into a latest-state mailbox the session owns; a
//! change marks the shared `Live` dirty so the UI draws again, and the UI
//! reads the list from the session. The thread stops when its guard drops
//! (the worker returned) or the session is dropped, and the guard joins it
//! within `JOIN_BOUND`.
use super::{records::Follow, signal::Signal};
use crate::{live::Live, shell::herdr2_frame::CoreStatus};
use sheprd_core_client::wire::Terminal;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The least time between two readings of the statuses: events that come in
/// a burst (an agent's title may change ten times a second) are taken
/// together, and a stream that ended is opened again no sooner.
pub(crate) const STATUS_GAP: Duration = Duration::from_millis(250);
/// How long dropping the guard waits for the poll thread to end. A list in
/// flight when the session ends returns once the worker's disconnect fails
/// it; one that does not within this bound is left to end on its own
/// (bounded by herdr-core's call timeout) so the session's thread finishes.
pub(crate) const JOIN_BOUND: Duration = Duration::from_millis(500);
/// Failed lists in a row after which the last statuses are dropped rather
/// than shown as current (review 0df6 SF3). Each failure can take the call
/// timeout (10 s), so one failure alone is not taken as the end of a list.
pub(crate) const STALE_AFTER: u32 = 2;

/// One listing: every terminal's raw status, or `None` when it failed.
pub(crate) type List = Box<dyn FnMut() -> Option<Vec<CoreStatus>> + Send>;

/// Where a session's statuses come from.
pub(crate) enum StatusSource {
    /// The core's events on the session's own connection (the application).
    Core,
    /// No poll: transport-gated tests keep their wire traffic as written.
    #[cfg(test)]
    Off,
    /// A test's own listing.
    #[cfg(test)]
    Custom(List),
    /// A test's own terminals, kept as the application keeps `core.list`'s.
    #[cfg(test)]
    Terminals(Box<dyn FnMut() -> Option<Vec<Terminal>> + Send>),
}

/// The poll a session runs: what it lists and how often at most.
pub(crate) struct PollPlan {
    pub(crate) source: StatusSource,
    pub(crate) period: Duration,
}

impl Default for PollPlan {
    /// The application follows the core. Test builds start sessions with no
    /// poll unless a test asks for one (review e85e B1).
    fn default() -> Self {
        Self {
            #[cfg(not(test))]
            source: StatusSource::Core,
            #[cfg(test)]
            source: StatusSource::Off,
            period: STATUS_GAP,
        }
    }
}

impl PollPlan {
    /// The listing for `backend`, or `None` when this plan has no poll.
    /// The application's listing also keeps in `mailbox` what the same list
    /// says beside the statuses (`StatusMailbox::note`).
    pub(super) fn listing(self, backend: &super::Backend, mailbox: &StatusMailbox) -> Option<List> {
        match self.source {
            StatusSource::Core => {
                let backend = backend.clone();
                let mailbox = mailbox.clone();
                let mut follow: Option<Follow> = None;
                Some(Box::new(move || {
                    // The first call, and the first after the stream ended,
                    // read the snapshot; the others wait for an event. An
                    // error only skips this poll; the worker's own reads end
                    // the session when the link is gone.
                    let next = match follow.take() {
                        Some(mut follow) => follow.wait().map(|()| follow),
                        None => Follow::start(&backend),
                    };
                    let next = follow.insert(next.ok()?);
                    Some(mailbox.note(next.terminals()))
                }))
            }
            #[cfg(test)]
            StatusSource::Off => None,
            #[cfg(test)]
            StatusSource::Custom(list) => Some(list),
            #[cfg(test)]
            StatusSource::Terminals(mut list) => {
                let mailbox = mailbox.clone();
                Some(Box::new(move || Some(mailbox.note(&list()?))))
            }
        }
    }
}

/// The latest statuses a session listed. `None` until the first list
/// answers: the sidebar draws no Herdr 2 list without one.
#[derive(Clone, Default)]
pub(crate) struct StatusMailbox {
    statuses: Arc<Mutex<Option<Vec<CoreStatus>>>>,
    /// The live terminals of the same list that run a program or an agent
    /// (`running::busy`); `None` until a list answered.
    busy: Arc<Mutex<Option<Vec<String>>>>,
    /// The processes and views of the same list, kept and cleared together.
    listing: Arc<Mutex<Listing>>,
    /// The processes or views changed since the last `publish`: the sidebar
    /// leaves out a terminal that only shows another by them.
    moved: Arc<AtomicBool>,
    /// Raised when a terminal's program changed (`program`).
    watcher: Arc<OnceLock<Signal>>,
}

/// What one list says about its terminals beside their statuses.
#[derive(Default)]
struct Listing {
    /// The process of each terminal. One terminal has the same one in its
    /// own core's list and in the list of a core that added its machine.
    pids: BTreeMap<String, i32>,
    /// Each terminal that only shows another (`hc attach`), and the address
    /// of the one it shows (`attach::views`).
    views: BTreeMap<String, String>,
    /// The program in the foreground of each terminal that reports one.
    programs: BTreeMap<String, String>,
}

impl StatusMailbox {
    /// `watcher` hears of every change of a terminal's program from now on.
    pub(super) fn watch(&self, watcher: Signal) {
        let _ = self.watcher.set(watcher);
    }

    /// The program in the foreground of the terminal `address`, by the name
    /// the official app compares (`running::base`). It comes up to 500 ms
    /// after the program and misses short ones: a hint, never a proof.
    pub(super) fn program(&self, address: &str) -> Option<String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .programs
            .get(address)
            .cloned()
    }

    pub(crate) fn latest(&self) -> Option<Vec<CoreStatus>> {
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The busy terminals of the last list, or `None` when none is known.
    pub(crate) fn busy(&self) -> Option<Vec<String>> {
        self.busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn pids(&self) -> BTreeMap<String, i32> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pids
            .clone()
    }

    /// The terminal each viewer of the last list shows.
    pub(crate) fn views(&self) -> BTreeMap<String, String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .views
            .clone()
    }

    /// Keeps what `terminals`, one list, says beside the statuses: which
    /// live terminals run a program or an agent (Close Space, #249), the
    /// process of each and the terminal each viewer shows. Returns their
    /// statuses.
    fn note(&self, terminals: &[Terminal]) -> Vec<CoreStatus> {
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(super::running::busy(terminals));
        self.keep(Listing {
            pids: terminals
                .iter()
                .filter_map(|terminal| Some((terminal.address.clone(), terminal.pid?)))
                .collect(),
            views: super::attach::views(terminals),
            programs: terminals
                .iter()
                .filter_map(|terminal| {
                    let program = super::running::program(terminal)?;
                    Some((terminal.address.clone(), program.to_owned()))
                })
                .collect(),
        });
        terminals.iter().map(CoreStatus::from).collect()
    }

    fn keep(&self, next: Listing) {
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = listing.programs != next.programs;
        if listing.views != next.views || listing.pids != next.pids {
            self.moved.store(true, Ordering::Release);
        }
        *listing = next;
        drop(listing);
        if changed && let Some(watcher) = self.watcher.get() {
            watcher.raise();
        }
    }

    #[cfg(test)]
    pub(crate) fn publish_pids(&self, pids: &[(&str, i32)]) {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pids = pids
            .iter()
            .map(|(address, pid)| ((*address).to_owned(), *pid))
            .collect();
    }

    #[cfg(test)]
    pub(crate) fn publish_views(&self, views: &[(&str, &str)]) {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .views = views
            .iter()
            .map(|(viewer, shown)| ((*viewer).to_owned(), (*shown).to_owned()))
            .collect();
    }

    #[cfg(test)]
    pub(crate) fn publish_busy(&self, busy: Vec<String>) {
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) = Some(busy);
    }

    /// Forgets the statuses (the list keeps failing); true when there were some.
    pub(crate) fn clear(&self) -> bool {
        self.busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.keep(Listing::default());
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// Stores `next`; true when it, or what `note` kept beside it, differs
    /// from what was there.
    pub(crate) fn publish(&self, next: Vec<CoreStatus>) -> bool {
        let moved = self.moved.swap(false, Ordering::AcqRel);
        let mut slot = self.statuses.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref() == Some(&next) {
            return moved;
        }
        *slot = Some(next);
        true
    }
}

/// The running poll. Dropping it stops the thread and joins it within
/// `JOIN_BOUND`.
pub(crate) struct StatusPoll {
    stop: Arc<AtomicBool>,
    /// Ends the wait between two lists.
    woken: Signal,
    ended: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl StatusPoll {
    /// Lists every `period` until the guard drops or `session_stop` is set.
    /// A change goes into `mailbox` and marks `inbox` dirty; `STALE_AFTER`
    /// failed lists in a row empty the mailbox, so the sidebar stops showing
    /// statuses nobody can confirm.
    pub(crate) fn start(
        mut list: List,
        mailbox: StatusMailbox,
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
        period: Duration,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let woken = Signal::default();
        let pause = woken.clone();
        let (ended_tx, ended) = mpsc::channel::<()>();
        let stopped = move || own.load(Ordering::Acquire) || session_stop.load(Ordering::Acquire);
        let thread = std::thread::Builder::new()
            .name("yebisu-core-status".into())
            .spawn(crate::wake::inherit(move || {
                // Dropped when this thread ends: the guard's bounded wait.
                let _ended = ended_tx;
                let mut failures = 0;
                while !stopped() {
                    let changed = match list() {
                        Some(next) => {
                            failures = 0;
                            !stopped() && mailbox.publish(next)
                        }
                        None => {
                            failures += 1;
                            failures >= STALE_AFTER && !stopped() && mailbox.clear()
                        }
                    };
                    if changed && let Ok(mut live) = inbox.lock() {
                        live.dirty = true;
                        drop(live);
                        crate::wake::raise();
                    }
                    pause.wait_until(Instant::now() + period);
                }
            }))?;
        Ok(Self {
            stop,
            woken,
            ended,
            thread: Some(thread),
        })
    }
}

impl Drop for StatusPoll {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.woken.raise();
        match self.ended.recv_timeout(JOIN_BOUND) {
            // Nothing is ever sent: the thread ended and dropped its sender.
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(()) => {
                if let Some(thread) = self.thread.take()
                    && thread.join().is_err()
                {
                    tracing::warn!("Herdr 2 status poll panicked");
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tracing::warn!("Herdr 2 status poll still listing; left to end on its own");
            }
        }
    }
}

#[cfg(test)]
#[path = "status_stale_tests.rs"]
mod stale_tests;
#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
