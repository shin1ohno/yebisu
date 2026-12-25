//! Herdr 2 terminal statuses for the sidebar (plan v2 7.14), read by a
//! poll on a thread of its own, which follows the core's events (`stream`).
//!
//! The worker loop that sends input and Resize never lists: `core.list`
//! waits for its answer (herdr-core's call timeout, 10 s), and that wait
//! stays on the `yebisu-core-status` thread. The result goes into a
//! latest-state mailbox the session owns; a change marks the shared `Live`
//! dirty so the UI draws again, and the UI reads the list from the session.
//! The poll stops when its guard drops (the worker returned) or the session
//! is dropped, and the guard joins it within `JOIN_BOUND`.
use super::{kin::Facts, running::agents};
use crate::{live::Live, shell::herdr2_frame::CoreStatus};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub(crate) mod resume;
mod stream;

/// How often the statuses are listed while the core sends no events.
pub(crate) const STATUS_POLL: Duration = Duration::from_secs(1);
/// How often a waiting poll checks that it should stop.
const STOP_CHECK: Duration = Duration::from_millis(50);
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
#[cfg(test)]
pub(crate) type List = Box<dyn FnMut() -> Option<Vec<CoreStatus>> + Send>;

/// Where a session's statuses come from.
pub(crate) enum StatusSource {
    /// `core.list` on the session's own connection (the application).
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

/// The poll a session runs: what it lists and how often.
pub(crate) struct PollPlan {
    pub(crate) source: StatusSource,
    pub(crate) period: Duration,
}

impl Default for PollPlan {
    /// The application follows the core. Test builds start sessions with
    /// no poll unless a test asks for one (review e85e B1).
    fn default() -> Self {
        Self {
            #[cfg(not(test))]
            source: StatusSource::Core,
            #[cfg(test)]
            source: StatusSource::Off,
            period: STATUS_POLL,
        }
    }
}

impl PollPlan {
    /// The running poll, or `None` when this plan has none. The application
    /// follows the core's events and lists only to check them (`stream`).
    pub(super) fn start(
        self,
        backend: &sheprd_core_client::CoreBackend,
        mailbox: StatusMailbox,
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
    ) -> std::io::Result<Option<StatusPoll>> {
        match &self.source {
            StatusSource::Core => {
                let (backend, period) = (backend.clone(), self.period);
                StatusPoll::spawn(inbox, session_stop, move |stopped, changed| {
                    stream::follow(&backend, &mailbox, period, stopped, changed);
                })
                .map(Some)
            }
            #[cfg(test)]
            _ => {
                let period = self.period;
                self.listing(backend, &mailbox)
                    .map(|list| StatusPoll::start(list, mailbox, inbox, session_stop, period))
                    .transpose()
            }
        }
    }

    /// The listing for `backend`, or `None` when this plan has no poll.
    /// The application's listing also keeps in `mailbox` what the same list
    /// says beside the statuses (`StatusMailbox::note`).
    #[cfg(test)]
    pub(super) fn listing(
        self,
        backend: &sheprd_core_client::CoreBackend,
        mailbox: &StatusMailbox,
    ) -> Option<List> {
        match self.source {
            StatusSource::Core => {
                let backend = backend.clone();
                let mailbox = mailbox.clone();
                let own = own_names(&backend);
                Some(Box::new(move || {
                    let asked = Instant::now();
                    // A failed list only skips this poll; the worker's own
                    // reads end the connection when the link is gone.
                    let list = backend.core().list(false).ok()?;
                    Some(mailbox.note(asked, &list.terminals, (&own.0, &own.1)))
                }))
            }
            #[cfg(test)]
            StatusSource::Off => None,
            #[cfg(test)]
            StatusSource::Custom(list) => Some(list),
            #[cfg(test)]
            StatusSource::Terminals(mut list) => {
                let mailbox = mailbox.clone();
                let own = own_names(backend);
                Some(Box::new(move || {
                    let asked = Instant::now();
                    Some(mailbox.note(asked, &list()?, (&own.0, &own.1)))
                }))
            }
        }
    }
}

/// The id and name of the backend's own core: a parent may name either.
fn own_names(backend: &sheprd_core_client::CoreBackend) -> (String, String) {
    let core = &backend.core().hello().core;
    (core.id.clone(), core.name.clone())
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
    /// The last list described a terminal in a new way (`kin::Facts`), which
    /// the next `publish` reports as a change even with the same statuses.
    described: Arc<AtomicBool>,
    /// Somebody waits for a newer list than the last one (`stream`).
    wanted: Arc<AtomicBool>,
    /// The long commands that ended between two lists (`finished`).
    pub(super) commands: Arc<Mutex<super::finished::Commands>>,
    /// The reports that agents left behind (`agents::Reports`).
    reports: Arc<Mutex<agents::Reports>>,
    /// The agents that ran in the terminals (`resume`).
    memory: Arc<Mutex<resume::Memory>>,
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
    /// The parent, names, folder and size of each terminal (`kin::facts`).
    facts: Arc<Facts>,
    /// Counts the lists.
    serial: u64,
    /// The terminals that a Herdr client pinned (`agent_labels`).
    pinned: super::agent_labels::Pinned,
    /// Those it muted.
    muted: super::agent_labels::Pinned,
    /// The terminals whose shell waits at its prompt, and in which folder.
    prompts: BTreeMap<String, String>,
    /// What a tab of each terminal is called (`worker::label`).
    labels: BTreeMap<String, String>,
    /// The live terminals of the last list.
    live: BTreeSet<String>,
    /// Those of them whose program was lost, and is started again.
    lost: BTreeSet<String>,
    /// When the list was asked for: it says nothing about a later moment.
    asked: Option<Instant>,
    /// Terminals that ended, so closing them loses nothing: listed as ended,
    /// or of this machine, live in an earlier list of this connection and
    /// left out of a later one. Another machine's (`box/t7`) can be left out
    /// only because that machine does not answer.
    ended: BTreeSet<String>,
    /// The process of each terminal and whether it is a command or an agent
    /// (`running::own_command`), as it was when last seen alive.
    commands: BTreeMap<String, (Option<i32>, bool)>,
}

/// What a list says about one terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    /// It runs a program.
    Live,
    /// Kept, between a lost program and the shell that replaces it.
    Restarting,
    /// Finished, or not listed.
    Gone,
}

/// The live terminals of a list, and those that ended before it.
pub(crate) type Lives = (BTreeSet<String>, BTreeSet<String>);

/// The most ended terminals remembered; past it one asks again.
const ENDED_BOUND: usize = 1024;
/// The most terminals whose own process is known, live and ended.
const COMMANDS_BOUND: usize = 4096;

impl Listing {
    /// The lives of `terminals`, one list, after those of this one.
    fn lives(&mut self, terminals: &[Terminal]) {
        let live = terminals
            .iter()
            .filter(|terminal| terminal.state == TerminalState::Live)
            .map(|terminal| terminal.address.clone())
            .collect::<BTreeSet<_>>();
        let listed = terminals
            .iter()
            .map(|terminal| terminal.address.as_str())
            .collect::<BTreeSet<_>>();
        let mut ended = std::mem::take(&mut self.ended);
        ended.extend(
            std::mem::take(&mut self.live)
                .into_iter()
                .filter(|address| super::other_machine(address).is_none()),
        );
        ended.retain(|address| !listed.contains(address.as_str()));
        ended.extend(
            terminals
                .iter()
                .filter(|terminal| super::ended_spaces::closed(terminal))
                .map(|terminal| terminal.address.clone()),
        );
        while ended.len() > ENDED_BOUND {
            ended.pop_first();
        }
        // One that is gone is asked about only when it ran a command.
        self.commands
            .retain(|address, (_, own)| *own || listed.contains(address.as_str()));
        for terminal in terminals {
            // Without a foreground the core says nothing new of a process
            // that is known, as while it ends.
            let known = self.commands.get(&terminal.address);
            let same = known.is_some_and(|(pid, _)| {
                terminal.state == TerminalState::Finished
                    || (terminal.pid.is_some() && *pid == terminal.pid)
            });
            if terminal.foreground.is_none() && same {
                continue;
            }
            let own = super::running::own_command(terminal);
            if own || terminal.foreground.is_some() {
                let now = (terminal.pid, own);
                self.commands.insert(terminal.address.clone(), now);
            } else {
                self.commands.remove(&terminal.address);
            }
        }
        while self.commands.len() > COMMANDS_BOUND {
            self.commands.pop_first();
        }
        (self.live, self.ended) = (live, ended);
    }
}

impl StatusMailbox {
    /// Names each of `tabs` after its first terminal as listed last; true
    /// when a name changed. A terminal not listed keeps its tab's name.
    pub(super) fn label(&self, tabs: &mut [super::store::Tab]) -> bool {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut changed = false;
        for tab in tabs {
            if let Some(id) = tab.layout.ids.first()
                && let Some(label) = listing.labels.get(id.as_str())
                && *label != tab.label
            {
                tab.label.clone_from(label);
                changed = true;
            }
        }
        changed
    }

    /// What the last list says about `address`, when that list was asked for
    /// after `since`; an older one cannot tell, and a new one is asked for.
    pub(crate) fn seen_since(&self, address: &str, since: Instant) -> Option<Seen> {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        if listing.asked.is_none_or(|asked| asked <= since) {
            self.want_list();
            return None;
        }
        Some(if !listing.live.contains(address) {
            Seen::Gone
        } else if listing.lost.contains(address) {
            Seen::Restarting
        } else {
            Seen::Live
        })
    }

    /// Whether a command or an agent of its own ran in `address`, not a shell
    /// alone, when it was last seen alive.
    pub(super) fn ran_command(&self, address: &str) -> bool {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        listing.commands.get(address).is_some_and(|(_, own)| *own)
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

    /// The live terminals of the last list, and those that ended since an
    /// earlier list of this connection.
    pub(crate) fn lives(&self) -> Lives {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        (listing.live.clone(), listing.ended.clone())
    }

    /// The terminal each viewer of the last list shows.
    pub(crate) fn views(&self) -> BTreeMap<String, String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .views
            .clone()
    }

    pub(crate) fn pinned(&self) -> super::agent_labels::Pinned {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pinned
            .clone()
    }

    pub(crate) fn muted(&self) -> super::agent_labels::Pinned {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .muted
            .clone()
    }

    /// The agent that ended with its host in the terminal `address`, while
    /// that waits at its prompt in the folder that the agent ran in: an agent
    /// finds its sessions by their folder. The UI asks while it draws.
    pub(crate) fn lost_agent(&self, address: &str) -> Option<resume::Agent> {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = listing.prompts.get(address)?.clone();
        drop(listing);
        self.memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .lost(address)
            .filter(|agent| agent.folder == folder)
    }

    /// Remembers the agents of `host` in the store at `root`; called on the
    /// worker's thread before the poll starts. Nothing is saved after `stop`.
    pub(crate) fn remember(
        &self,
        root: Option<PathBuf>,
        host: &str,
        core: &str,
        stop: Arc<AtomicBool>,
    ) {
        let (host, core) = (host.to_owned(), core.to_owned());
        let since = super::store::deletions(root.as_deref(), &host);
        let place = resume::Place {
            since,
            root,
            host,
            core,
            stop,
        };
        *self.memory.lock().unwrap_or_else(PoisonError::into_inner) = resume::Memory::load(place);
    }

    /// What the last list says of each terminal beside its status.
    pub(crate) fn facts(&self) -> Arc<Facts> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .facts
            .clone()
    }

    /// The name each terminal of the last list was given; none for the others.
    pub(crate) fn names(&self) -> BTreeMap<String, String> {
        self.facts()
            .iter()
            .filter(|(_, fact)| !fact.name.is_empty())
            .map(|(address, fact)| (address.clone(), fact.name.clone()))
            .collect()
    }

    /// The number of the last list, and what it says (`keep.rs`).
    pub(super) fn sizes(&self) -> (u64, Arc<Facts>) {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        (listing.serial, listing.facts.clone())
    }

    /// Asks for a newer list than the last one, though no event says that
    /// something changed.
    pub(super) fn want_list(&self) {
        self.wanted.store(true, Ordering::Release);
    }

    /// Keeps what `terminals`, one list of the core whose id and name are
    /// `own`, says beside the statuses: which live terminals run a program
    /// or an agent (Close Space, #249), the process of each, the terminal
    /// each viewer shows and what each one is (`kin.rs`). `asked` is when the
    /// list was asked for. Returns their statuses.
    pub(crate) fn note(
        &self,
        asked: Instant,
        terminals: &[Terminal],
        own: (&str, &str),
    ) -> Vec<CoreStatus> {
        let mut terminals = terminals.to_vec();
        self.reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clean(&mut terminals);
        let terminals = terminals.as_slice();
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(super::running::busy(terminals));
        let mut facts = super::kin::facts(terminals, own);
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        super::kin::adopt(&listing.facts, &mut facts);
        let facts = Arc::new(facts);
        listing.pids = terminals
            .iter()
            .filter_map(|terminal| Some((terminal.address.clone(), terminal.pid?)))
            .collect();
        listing.views = super::attach::views(terminals);
        listing.pinned = super::agent_labels::pinned(terminals);
        listing.muted = super::agent_labels::muted(terminals);
        listing.labels = terminals
            .iter()
            .map(|terminal| (terminal.address.clone(), super::worker::label(terminal)))
            .collect();
        listing.prompts = terminals
            .iter()
            .filter(|terminal| super::running::at_prompt(terminal))
            .map(|terminal| {
                let folder = resume::folder(terminal).to_owned();
                (terminal.address.clone(), folder)
            })
            .collect();
        listing.lives(terminals);
        listing.lost = terminals
            .iter()
            .filter(|terminal| terminal.state == TerminalState::Live)
            .filter(|terminal| terminal.pid.is_none() && terminal.reason.is_some())
            .map(|terminal| terminal.address.clone())
            .collect();
        listing.asked = Some(asked);
        listing.serial += 1;
        if listing.facts != facts {
            self.described.store(true, Ordering::Release);
        }
        listing.facts = facts;
        drop(listing);
        self.note_commands(terminals);
        let mut memory = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        let save = memory.note(terminals);
        // The UI reads the memory: it never waits for the disk.
        drop(memory);
        if let Some(save) = save {
            save.write();
        }
        terminals.iter().map(agents::seen).collect()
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

    /// Notes `terminals` as a list this machine's core just sent.
    #[cfg(test)]
    pub(crate) fn note_now(&self, terminals: &[Terminal]) -> Vec<CoreStatus> {
        self.note(Instant::now(), terminals, ("", ""))
    }

    #[cfg(test)]
    pub(crate) fn publish_facts(&self, facts: Facts) {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .facts = Arc::new(facts);
    }

    #[cfg(test)]
    pub(crate) fn publish_names(&self, names: &[(&str, &str)]) {
        let named = |(address, name): &(&str, &str)| {
            let fact = super::kin::Fact {
                name: (*name).to_owned(),
                ..super::kin::Fact::default()
            };
            ((*address).to_owned(), fact)
        };
        self.publish_facts(names.iter().map(named).collect());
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
        *self.listing.lock().unwrap_or_else(PoisonError::into_inner) = Listing::default();
        self.forget_commands();
        self.statuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some()
    }

    /// Stores `next`; true when it, or what its list says of a terminal,
    /// differs from what was there.
    pub(crate) fn publish(&self, next: Vec<CoreStatus>) -> bool {
        let described = self.described.swap(false, Ordering::AcqRel);
        let mut slot = self.statuses.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref() == Some(&next) {
            return described;
        }
        *slot = Some(next);
        true
    }
}

/// The running poll. Dropping it stops the thread and joins it within
/// `JOIN_BOUND`.
pub(crate) struct StatusPoll {
    stop: Arc<AtomicBool>,
    ended: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl StatusPoll {
    /// Lists every `period` until the guard drops or `session_stop` is set.
    /// A change goes into `mailbox` and marks `inbox` dirty; `STALE_AFTER`
    /// failed lists in a row empty the mailbox, so the sidebar stops showing
    /// statuses nobody can confirm.
    #[cfg(test)]
    pub(crate) fn start(
        mut list: List,
        mailbox: StatusMailbox,
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
        period: Duration,
    ) -> std::io::Result<Self> {
        Self::spawn(inbox, session_stop, move |stopped, changed| {
            let mut failures = 0;
            while !stopped() {
                let update = match list() {
                    Some(next) => {
                        failures = 0;
                        !stopped() && mailbox.publish(next)
                    }
                    None => {
                        failures += 1;
                        failures >= STALE_AFTER && !stopped() && mailbox.clear()
                    }
                };
                if update {
                    changed();
                }
                let mut waited = Duration::ZERO;
                while waited < period && !stopped() {
                    let step = STOP_CHECK.min(period - waited);
                    std::thread::sleep(step);
                    waited += step;
                }
            }
        })
    }

    /// Runs `body` on the poll's thread. It returns once its first argument
    /// says so, and calls the second after each change.
    fn spawn(
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
        body: impl FnOnce(&dyn Fn() -> bool, &dyn Fn()) + Send + 'static,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let (ended_tx, ended) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("yebisu-core-status".into())
            .spawn(move || {
                // Dropped when this thread ends: the guard's bounded wait.
                let _ended = ended_tx;
                let stopped =
                    || own.load(Ordering::Acquire) || session_stop.load(Ordering::Acquire);
                let changed = || {
                    if let Ok(mut live) = inbox.lock() {
                        live.dirty = true;
                    }
                };
                body(&stopped, &changed);
            })?;
        Ok(Self {
            stop,
            ended,
            thread: Some(thread),
        })
    }
}

impl Drop for StatusPoll {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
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
