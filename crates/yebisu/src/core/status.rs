//! Herdr 2 terminal statuses for the sidebar (plan v2 7.14), read by a
//! poll on a thread of its own.
//!
//! The worker loop that sends input and Resize never lists: `core.list`
//! waits for its answer (herdr-core's call timeout, 10 s), and that wait
//! stays on the `yebisu-core-status` thread. The result goes into a
//! latest-state mailbox the session owns; a change marks the shared `Live`
//! dirty so the UI draws again, and the UI reads the list from the session.
//! The poll stops when its guard drops (the worker returned) or the session
//! is dropped, and the guard joins it within `JOIN_BOUND`.
use super::kin::Facts;
use crate::{live::Live, shell::herdr2_frame::CoreStatus};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How often the statuses are listed.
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
    /// The application lists every second. Test builds start sessions with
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
    /// The listing for `backend`, or `None` when this plan has no poll.
    /// The application's listing also keeps in `mailbox` what the same list
    /// says beside the statuses (`StatusMailbox::note`).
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
    /// The last list described a terminal in a new way (`kin::Facts`), or
    /// calls one by another name, which the next `publish` reports as a change even with the same statuses.
    described: Arc<AtomicBool>,
    /// The agents these lists showed (`resume.rs`): only the poll's thread
    /// takes this lock, which it may hold over a file.
    agents: Arc<Mutex<Option<super::resume::Watch>>>,
    offers: super::resume::Offers,
    /// The titles listed last, and how often they changed.
    titles: Arc<Mutex<(u64, super::seen::Seen)>>,
    spaces: Arc<Mutex<Spaces>>,
}

#[derive(Default)]
struct Spaces {
    /// How many new spaces were asked for.
    asked: u64,
    /// Which one was refused last and why, until the sheet takes it.
    refused: Option<(u64, String)>,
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
    /// The folder of each terminal's foreground program. The folder a
    /// terminal started in is not it: a shell moves on (parity #426).
    folders: BTreeMap<String, String>,
    /// Each live terminal, and what it says it is; empty when it says
    /// nothing (parity #15).
    titles: BTreeMap<String, String>,
    /// The name a person gave a live terminal, for those that have one.
    names: BTreeMap<String, String>,
    /// Counts the lists.
    serial: u64,
    /// The terminals that a Herdr client pinned (`agent_labels`).
    pinned: super::agent_labels::Pinned,
    /// What a tab of each terminal is called (`worker::label`).
    labels: BTreeMap<String, String>,
    /// The live terminals that run Vim (`running::runs_vim`).
    vim: BTreeSet<String>,
    /// The live terminals with an agent in front (`running::runs_agent`).
    at_agent: BTreeSet<String>,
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

/// The name a person gave the terminal, or else its agent's or its own title.
fn title(terminal: &Terminal) -> String {
    let agent = terminal.status.as_ref().map(|status| &status.title);
    [terminal.name.as_ref(), agent, terminal.title.as_ref()]
        .into_iter()
        .flatten()
        .find(|title| !title.trim().is_empty())
        .cloned()
        .unwrap_or_default()
}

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
    /// after `since`; an older one cannot tell.
    pub(crate) fn seen_since(&self, address: &str, since: Instant) -> Option<Seen> {
        let listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        if listing.asked.is_none_or(|asked| asked <= since) {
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

    /// Remembers the agents of the lists to come at `place`. Before the poll
    /// starts, on the connection's own thread: it reads the last record.
    pub(crate) fn watch_agents(&self, place: super::resume::Place) {
        let watch = super::resume::Watch::open(place, self.offers.clone());
        *self.agents.lock().unwrap_or_else(PoisonError::into_inner) = Some(watch);
    }

    /// The agents a host restart ended, by terminal.
    pub(crate) fn resume_offers(&self) -> &super::resume::Offers {
        &self.offers
    }

    /// A New space command was queued.
    pub(crate) fn ask_space(&self) {
        self.spaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .asked += 1;
    }

    /// The number of the New space asked for last.
    pub(crate) fn asked_space(&self) -> u64 {
        self.spaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .asked
    }

    /// The New space of number `ask` was refused: the worker counts them in
    /// the order they were queued.
    pub(super) fn refuse_space(&self, ask: u64, reason: &str) {
        self.spaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .refused = Some((ask, reason.to_owned()));
    }

    /// Why New space `ask` was refused, once; another's reason is not told.
    pub(crate) fn take_space_refusal(&self, ask: u64) -> Option<String> {
        let mut spaces = self.spaces.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, reason) = spaces.refused.take_if(|(refused, _)| *refused == ask)?;
        Some(reason)
    }

    /// Puts the titles listed last into `known` with their count; true when
    /// they changed since that count.
    pub(super) fn titles_since(&self, known: &mut (u64, super::seen::Seen)) -> bool {
        let titles = self.titles.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = titles.0 != known.0;
        if changed {
            known.clone_from(&titles);
        }
        changed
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

    /// Whether `address` had an agent in front in the last list.
    pub(super) fn runs_agent(&self, address: &str) -> bool {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .at_agent
            .contains(address)
    }

    pub(crate) fn runs_vim(&self, address: &str) -> bool {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .vim
            .contains(address)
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

    /// What live terminal `address` says it is; `None` when the last list
    /// has no such live terminal.
    pub(crate) fn title(&self, address: &str) -> Option<String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .titles
            .get(address)
            .cloned()
    }

    /// The name a person gave live terminal `address`.
    pub(crate) fn name(&self, address: &str) -> Option<String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .names
            .get(address)
            .cloned()
    }

    /// The live terminals a person named `name`.
    pub(crate) fn named(&self, name: &str) -> Vec<String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .names
            .iter()
            .filter(|(_, given)| *given == name)
            .map(|(address, _)| address.clone())
            .collect()
    }

    /// The folder of the program in terminal `address`, if the last list
    /// said one.
    pub(crate) fn folder(&self, address: &str) -> Option<String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .folders
            .get(address)
            .cloned()
    }

    /// What each terminal of the last list is called (`seen`).
    pub(super) fn labels(&self) -> BTreeMap<String, String> {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .labels
            .clone()
    }

    pub(crate) fn pinned(&self) -> super::agent_labels::Pinned {
        self.listing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pinned
            .clone()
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
        let mut agents = self.agents.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(watch) = agents.as_mut() {
            watch.observe(terminals);
        }
        drop(agents);
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(super::running::busy(terminals));
        let facts = Arc::new(super::kin::facts(terminals, own));
        let labels = {
            let mut titles = self.titles.lock().unwrap_or_else(PoisonError::into_inner);
            let mut seen = titles.1.clone();
            seen.note(terminals);
            let labels = terminals
                .iter()
                .map(|terminal| (terminal.address.clone(), seen.label(terminal)))
                .collect();
            if seen != titles.1 {
                *titles = (titles.0 + 1, seen);
            }
            labels
        };
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        listing.pids = terminals
            .iter()
            .filter_map(|terminal| Some((terminal.address.clone(), terminal.pid?)))
            .collect();
        listing.vim = terminals
            .iter()
            .filter(|terminal| super::running::runs_vim(terminal))
            .map(|terminal| terminal.address.clone())
            .collect();
        listing.at_agent = terminals
            .iter()
            .filter(|terminal| super::running::runs_agent(terminal))
            .map(|terminal| terminal.address.clone())
            .collect();
        listing.views = super::attach::views(terminals);
        listing.pinned = super::agent_labels::pinned(terminals);
        let relabelled = listing.labels != labels;
        listing.labels = labels;
        listing.folders = terminals
            .iter()
            .filter_map(|terminal| {
                let folder = &terminal.foreground.as_ref()?.cwd;
                (!folder.is_empty()).then(|| (terminal.address.clone(), folder.clone()))
            })
            .collect();
        listing.titles = terminals
            .iter()
            .filter(|terminal| terminal.state == TerminalState::Live)
            .map(|terminal| (terminal.address.clone(), title(terminal)))
            .collect();
        listing.names = terminals
            .iter()
            .filter(|terminal| terminal.state == TerminalState::Live)
            .filter_map(|terminal| Some((terminal.address.clone(), terminal.name.clone()?)))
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
        if relabelled || listing.facts != facts {
            self.described.store(true, Ordering::Release);
        }
        listing.facts = facts;
        drop(listing);
        terminals.iter().map(CoreStatus::from).collect()
    }

    /// Publishes one list as the poll does.
    #[cfg(test)]
    pub(crate) fn publish_list(&self, terminals: &[Terminal]) {
        let statuses = self.note(Instant::now(), terminals, ("", ""));
        self.publish(statuses);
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
        let mut listing = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        *listing = Listing {
            serial: listing.serial,
            ..Listing::default()
        };
        drop(listing);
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
    pub(crate) fn start(
        mut list: List,
        mailbox: StatusMailbox,
        inbox: Arc<Mutex<Live>>,
        session_stop: Arc<AtomicBool>,
        period: Duration,
    ) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let (ended_tx, ended) = mpsc::channel::<()>();
        let stopped = move || own.load(Ordering::Acquire) || session_stop.load(Ordering::Acquire);
        let thread = std::thread::Builder::new()
            .name("yebisu-core-status".into())
            .spawn(move || {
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
                    }
                    let mut waited = Duration::ZERO;
                    while waited < period && !stopped() {
                        let step = STOP_CHECK.min(period - waited);
                        std::thread::sleep(step);
                        waited += step;
                    }
                }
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
