//! The `herdr-app` document of a `default` connection (issue #144), read on
//! a thread of its own like the status poll (`core/status.rs`).
//!
//! A core call can wait for herdr-core's call timeout (10 s), so neither the
//! UI thread nor the worker loop reads the document. This thread reads it
//! once at the start and again on every `doc` event for `herdr-app` newer
//! than the version it holds and on every `missed`. While the event stream
//! is open that is enough: the document can be 1 MiB, so an unchanged one is
//! fetched again only every `SAFETY_POLLS` periods (60 s), in case the core
//! lost an event without saying so (`herdr_doc_pace`). Without a stream, or
//! while something is unsettled (a failed read, an ended pane that needs its
//! second read), it is read every `DOC_POLL`; a stream that ended is opened
//! again at the next poll. With each read it lists the live terminals (a
//! document block whose terminal is gone is not drawn), and every `DOC_POLL`
//! without the document. A list that changed though no event said so means a
//! stream that lost events: the document is read and a new stream opened.
//! The result goes into a latest-state mailbox the session owns; a change
//! marks the shared `Live` dirty, and the worker, the only publisher of the
//! session's rows, takes it.
//!
//! The same thread writes (#144 D4): the worker queues intents, and this
//! thread applies each to the latest document, checks it (D-4) and sends it
//! over the version it read, one at a time (D-6). A stale version is read
//! again and the intent applied to the newer document, at most `MAX_SENDS`
//! times (owner decision 5); the previous value is never sent again under a
//! newer version. Every write is read back and checked (R1).
//!
//! The same thread takes ended terminals' panes out, with the tabs and
//! spaces that leaves empty (`ended_spaces`), from its own complete reads
//! only, through the same intent path and checks.
use super::{
    ended_spaces::{self, Listing, Tracker},
    herdr_doc::{self, Applied, Intent, SpaceView, View, WriteCheck},
    herdr_doc_pace::{Look, Pace, lists_again},
    seen::Seen,
    stranded::Stranded,
};
use crate::live::Live;
use serde_json::Value;
use sheprd_core_client::{
    CoreBackend, Error as CoreError,
    event::Notice,
    wire::{Doc, TerminalState},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// The longest the document goes unread without an event stream (Design
/// B-2, AC3); with one, `herdr_doc_pace::SAFETY_POLLS` times this.
pub(crate) const DOC_POLL: Duration = Duration::from_secs(5);
/// How long one wait for events lasts before the stop flag is checked.
const EVENT_WAIT: Duration = Duration::from_millis(250);
/// How long a new connection waits for its first read: herdr-core's own
/// call timeout.
const FIRST_READ: Duration = Duration::from_secs(10);
/// How often a thread without a stream checks that it should stop.
const STOP_CHECK: Duration = Duration::from_millis(50);
/// Intents waiting for the reader; the worker never waits for a write.
const WRITE_QUEUE: usize = 16;
/// At most this many `doc.set`s per intent (owner decision 5).
pub(crate) const MAX_SENDS: usize = 3;
/// The notices of an intent that was not saved.
pub(crate) const CHANGED_ELSEWHERE: &str = "Changed elsewhere; the iPad change was not saved";
const REFUSED: &str = "The herdr-app layout change failed a check and was not sent";
const UNKNOWN: &str = "Connection lost; the iPad change is sent again once it is back";
const NOT_READABLE: &str = "Can't read the herdr-app layout; the iPad change was not sent";

/// Every reader so far: one per connection, so one per herdr-core boot.
static READERS: AtomicU64 = AtomicU64::new(0);

/// What the last read found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Readable(View),
    /// Not the official app's shape: shown as such, never written (B-4).
    Unreadable,
    /// The read failed; the text is the client's error.
    Unavailable(String),
}

/// When the terminals of a read were asked for. It is not part of what the
/// read says: two reads that say the same are equal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Listed(pub(crate) Instant);

impl PartialEq for Listed {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Listed {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DocSnapshot {
    pub(crate) version: u64,
    pub(crate) read: Read,
    pub(crate) listed: Listed,
    /// The live terminals listed with the read.
    pub(crate) live: Vec<String>,
    /// The live terminals that run a program or an agent (`running`): a
    /// Close Space of theirs asks first (#231).
    pub(crate) busy: Vec<String>,
    /// Automatic space names by folder (owner decision 9).
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) stats: WriteStats,
    /// Titles and folders of the live terminals.
    pub(crate) seen: Seen,
    /// The live terminals a tab lost, those of one tab together.
    pub(crate) stranded: Vec<Vec<String>>,
    /// The live terminals of this core that no app gave a space, and what
    /// each is called (`doc_tabs/unplaced.rs`).
    pub(crate) unlabelled: Vec<(String, String)>,
}

impl DocSnapshot {
    /// Whether the read says what the document holds.
    pub(super) fn answered(&self) -> bool {
        matches!(&self.read, Read::Readable(_))
    }

    /// Whether the official app keeps its spaces here: a terminal in none of
    /// them is then out of sight on purpose.
    pub(super) fn has_spaces(&self) -> bool {
        matches!(&self.read, Read::Readable(view) if !view.spaces.is_empty())
    }
}

/// What became of the intents so far (`qa.state.herdr_doc`, the status).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WriteStats {
    /// `doc.set`s herdr-core accepted.
    pub(crate) writes: u64,
    /// `doc.set`s refused as stale.
    pub(crate) conflicts: u64,
    /// The last intent: `saved`, `unchanged`, `conflict-lost`,
    /// `check-failed:<gate>`, `not-readable` or `unknown`.
    pub(crate) last: Option<String>,
    /// What the user is told about the last intent, when it was not saved.
    pub(crate) notice: Option<String>,
    /// The last new space that was not saved, and why. It stays when later
    /// intents finish, so the session takes it whatever came in between.
    pub(crate) refused_space: Option<(String, String)>,
    /// Intents finished, so a notice shows again for the next one.
    pub(crate) finished: u64,
    /// Spaces whose ended panes (and tabs, or the whole space) were taken
    /// out of the document.
    pub(crate) ended: u64,
}

/// The worker's end of the write queue.
#[derive(Clone)]
pub(crate) struct DocWriter(mpsc::SyncSender<Intent>);

impl DocWriter {
    /// Queues `intent`; `Err` when the queue is full or the reader ended.
    pub(crate) fn send(&self, intent: Intent) -> crate::Result<()> {
        self.0.try_send(intent).map_err(|_| crate::Error::CoreQueue)
    }
}

/// Intents whose send the connection lost, by host and core id (D-7). The
/// next reader of that core applies each once more after its first read: an
/// intent that did land is then `Unchanged`, so nothing is sent twice. The
/// document of another core behind the same name is not theirs.
type Unsent = BTreeMap<(String, String), Intent>;
static UNSENT: Mutex<Unsent> = Mutex::new(BTreeMap::new());

fn unsent() -> std::sync::MutexGuard<'static, Unsent> {
    UNSENT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// For the core that the mocks are.
#[cfg(test)]
pub(super) fn seed_unsent(host: &str, intent: Intent) {
    unsent().insert((host.to_owned(), crate::core_mock::CORE_ID.into()), intent);
}

#[cfg(test)]
pub(super) fn has_unsent(host: &str) -> bool {
    unsent().keys().any(|(name, _)| name == host)
}

#[cfg(test)]
pub(super) fn clear_unsent(host: &str) {
    unsent().retain(|(name, _), _| name != host);
}

/// How one intent ended.
enum Outcome {
    Unchanged,
    Saved,
    Lost,
    Refused(WriteCheck),
    NotReadable,
    Unknown,
}

/// The session's latest document read. The count grows with each change,
/// so the worker takes each one once.
#[derive(Clone, Default)]
pub(crate) struct DocMailbox(Arc<Mutex<Slot>>);

#[derive(Default)]
struct Slot(u64, Option<DocSnapshot>, bool);

impl DocMailbox {
    /// Stores `next`; true when it differs from what was there.
    pub(crate) fn publish(&self, next: DocSnapshot) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !std::mem::take(&mut slot.2) && slot.1.as_ref() == Some(&next) {
            return false;
        }
        slot.0 += 1;
        slot.1 = Some(next);
        true
    }

    /// The next read counts as a change even when it says the same: what was
    /// taken of the last one was not all it says (`doc_tabs/left.rs`).
    pub(crate) fn again(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).2 = true;
    }

    /// The first read, so a new connection draws the right space at once;
    /// `None` when the session stopped or the read took longer than
    /// `FIRST_READ` (the session then draws its iPad-only tabs and takes
    /// the read when it comes).
    pub(crate) fn first(&self, seen: &mut u64, stop: &AtomicBool) -> Option<DocSnapshot> {
        let deadline = Instant::now() + FIRST_READ;
        while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
            if let Some(snapshot) = self.since(seen) {
                return Some(snapshot);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// The snapshot published after `seen`, which moves past it.
    pub(crate) fn since(&self, seen: &mut u64) -> Option<DocSnapshot> {
        let slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.0 == *seen {
            return None;
        }
        *seen = slot.0;
        slot.1.clone()
    }
}

/// Where a session's document comes from.
pub(crate) enum DocSource {
    /// `doc.get` and `events.subscribe` on the session's connection.
    Core,
    /// No reads: transcript-exact tests keep their wire traffic as written.
    #[cfg(test)]
    Off,
}

/// The reads a `default` session runs: from where and how often at least.
pub(crate) struct DocPlan {
    pub(crate) source: DocSource,
    pub(crate) period: Duration,
}

impl Default for DocPlan {
    /// The application reads. Test builds start sessions without reads
    /// unless a test asks (like `status::PollPlan`).
    fn default() -> Self {
        Self {
            #[cfg(not(test))]
            source: DocSource::Core,
            #[cfg(test)]
            source: DocSource::Off,
            period: DOC_POLL,
        }
    }
}

pub(crate) struct DocControl {
    stop: Arc<AtomicBool>,
    writes_ready: Arc<AtomicBool>,
}

impl From<Arc<AtomicBool>> for DocControl {
    fn from(stop: Arc<AtomicBool>) -> Self {
        Self {
            stop,
            writes_ready: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl From<(Arc<AtomicBool>, Arc<AtomicBool>)> for DocControl {
    fn from((stop, writes_ready): (Arc<AtomicBool>, Arc<AtomicBool>)) -> Self {
        Self { stop, writes_ready }
    }
}

/// The running reader. Dropping it stops the thread and joins it within
/// `status::JOIN_BOUND`.
pub(crate) struct DocSync {
    stop: Arc<AtomicBool>,
    ended: mpsc::Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl DocSync {
    /// The reader (and writer) for `host`'s `default` core, or `None` for
    /// a plan without reads.
    pub(crate) fn start(
        plan: DocPlan,
        (backend, host): (&CoreBackend, &str),
        mailbox: DocMailbox,
        inbox: Arc<Mutex<Live>>,
        control: impl Into<DocControl>,
    ) -> std::io::Result<Option<(Self, DocWriter)>> {
        let namer = names::host_namer();
        Self::start_naming(plan, (backend, host), mailbox, inbox, control, namer)
    }

    /// `start` with the way unnamed spaces' folders get their names.
    fn start_naming(
        plan: DocPlan,
        (backend, host): (&CoreBackend, &str),
        mailbox: DocMailbox,
        inbox: Arc<Mutex<Live>>,
        control: impl Into<DocControl>,
        namer: Option<names::Namer>,
    ) -> std::io::Result<Option<(Self, DocWriter)>> {
        let DocControl {
            stop: session_stop,
            writes_ready,
        } = control.into();
        match plan.source {
            DocSource::Core => {}
            #[cfg(test)]
            DocSource::Off => return Ok(None),
        }
        let (writer, writes) = mpsc::sync_channel(WRITE_QUEUE);
        let boot = format!(
            "{}#{}",
            backend.core().hello().core.id,
            READERS.fetch_add(1, Ordering::Relaxed)
        );
        let mut reader = Reader {
            backend: backend.clone(),
            host: host.to_owned(),
            mailbox,
            inbox,
            held: None,
            doc: None,
            listed: Listed(Instant::now()),
            live: Vec::new(),
            busy: Vec::new(),
            names: BTreeMap::new(),
            asked: names::Asked::default(),
            namer,
            period: plan.period,
            stats: WriteStats::default(),
            reported: None,
            boot,
            tracker: Tracker::new(plan.period),
            due: Vec::new(),
            adopter: Default::default(),
            adopting: Vec::new(),
            settled: false,
            seen: Seen::default(),
            unplaced: Stranded::default(),
            stranded: Vec::new(),
            unlabelled: Vec::new(),
        };
        let mut unsent_taken = writes_ready.load(Ordering::Acquire);
        let mut unsent = if unsent_taken {
            unsent().remove(&reader.core())
        } else {
            None
        };
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let (ended_tx, ended) = mpsc::channel::<()>();
        let stopped = move || own.load(Ordering::Acquire) || session_stop.load(Ordering::Acquire);
        let thread = std::thread::Builder::new()
            .name("yebisu-core-doc".into())
            .spawn(move || {
                // Dropped when this thread ends: the guard's bounded wait.
                let _ended = ended_tx;
                let mut events = None;
                let mut pace = Pace::new(reader.period);
                while !stopped() {
                    let followed = events.is_some() && reader.settled;
                    let mut look = pace.look(Instant::now(), followed);
                    if look.is_some() && events.is_none() {
                        events = reader.backend.core().subscribe().ok();
                    }
                    match events.as_mut() {
                        Some(subscription) => match subscription.next(EVENT_WAIT) {
                            Ok(notices) => {
                                if notices.iter().any(|n| reader.news(n)) {
                                    look = Some(Look::Document);
                                }
                                if notices.iter().any(lists_again) {
                                    pace.terminals_changed();
                                }
                            }
                            // Polled from now on; opened again at the next poll.
                            Err(_) => events = None,
                        },
                        None => wait(EVENT_WAIT, &stopped),
                    }
                    let look = look.filter(|_| !stopped());
                    if let Some(look) = look {
                        let told = look == Look::Document || pace.told();
                        let listed = (reader.live.clone(), reader.busy.clone());
                        reader.look(look, &stopped);
                        pace.looked(Instant::now(), look);
                        if !told && listed != (reader.live.clone(), reader.busy.clone()) {
                            events = None;
                            pace.distrust();
                        }
                    }
                    #[cfg(test)]
                    crate::core_mock::doc::startup_probe::pause(&reader.host, "doc-before-write");
                    if writes_ready.load(Ordering::Acquire) && !stopped() {
                        if look.is_some() {
                            reader.remove_ended(&stopped);
                            reader.adopt(&stopped);
                        }
                        if pace.has_read() {
                            if !unsent_taken {
                                unsent = self::unsent().remove(&reader.core());
                                unsent_taken = true;
                            }
                            if let Some(intent) = unsent.take().or_else(|| writes.try_recv().ok()) {
                                reader.write(intent, &stopped);
                            }
                        }
                    }
                    #[cfg(test)]
                    crate::core_mock::doc::startup_probe::pause(&reader.host, "doc-after-write");
                }
            })?;
        Ok(Some((
            Self {
                stop,
                ended,
                thread: Some(thread),
            },
            DocWriter(writer),
        )))
    }
}

impl Drop for DocSync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        match self.ended.recv_timeout(super::status::JOIN_BOUND) {
            // Nothing is ever sent: the thread ended and dropped its sender.
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(()) => {
                if let Some(thread) = self.thread.take()
                    && thread.join().is_err()
                {
                    tracing::warn!("Herdr 2 document reader panicked");
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tracing::warn!("Herdr 2 document read still waiting; left to end on its own");
            }
        }
    }
}

struct Reader {
    backend: CoreBackend,
    host: String,
    mailbox: DocMailbox,
    inbox: Arc<Mutex<Live>>,
    /// The version of the last read.
    held: Option<u64>,
    /// The last read's value and version while it was readable; `None`
    /// refuses every write (D-5).
    doc: Option<(Value, u64)>,
    listed: Listed,
    live: Vec<String>,
    busy: Vec<String>,
    names: BTreeMap<String, String>,
    asked: names::Asked,
    /// `None` where there is no host to ask.
    namer: Option<names::Namer>,
    period: Duration,
    stats: WriteStats,
    /// The diagnostics code of the last read's result, recorded on change.
    reported: Option<&'static str>,
    /// This connection's herdr-core boot: the core id and the reader.
    boot: String,
    /// Spaces seen with every terminal ended (`ended_spaces`).
    tracker: Tracker,
    /// The removals the last read made due.
    due: Vec<Intent>,
    /// Labelled terminals in no tab, and the places the last read gave them.
    adopter: super::adopt::Adopter,
    adopting: Vec<Intent>,
    /// The last look was complete and left nothing to look at again: only
    /// an event can change what it found.
    settled: bool,
    seen: Seen,
    unplaced: Stranded,
    stranded: Vec<Vec<String>>,
    unlabelled: Vec<(String, String)>,
}

impl Reader {
    /// The host and the core whose document this is.
    fn core(&self) -> (String, String) {
        let id = self.backend.core().hello().core.id.clone();
        (self.host.clone(), id)
    }

    /// Whether `notice` means the document may have changed.
    fn news(&self, notice: &Notice) -> bool {
        match notice {
            Notice::Doc {
                name,
                machine: None,
                version,
                ..
            } => name == herdr_doc::NAME && self.held.is_none_or(|held| *version > held),
            Notice::Missed { .. } => true,
            _ => false,
        }
    }

    fn read(&mut self, stopped: &impl Fn() -> bool) {
        self.look(Look::Document, stopped);
    }

    /// One look: the document (or, for `Look::Terminals`, the one held),
    /// then the full terminal list.
    fn look(&mut self, look: Look, stopped: &impl Fn() -> bool) {
        let core = self.backend.core();
        // What the last look found may be out of date, even if the list fails.
        self.adopting.clear();
        let held = self.doc.take().filter(|_| look == Look::Terminals);
        let answer = match held {
            Some((value, version)) => Ok(Doc { value, version }),
            None => core.doc_get(herdr_doc::NAME),
        };
        let read = match answer {
            Ok(doc) => {
                self.held = Some(doc.version);
                match herdr_doc::parse_view(&doc.value) {
                    Ok(view) => {
                        self.doc = Some((doc.value, doc.version));
                        Read::Readable(view)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Herdr 2 document");
                        Read::Unreadable
                    }
                }
            }
            Err(error) => Read::Unavailable(error.to_string()),
        };
        let code = match &read {
            Read::Readable(_) => "herdr2_doc_readable",
            Read::Unreadable => "herdr2_doc_unreadable",
            Read::Unavailable(_) => "herdr2_doc_unavailable",
        };
        if self.reported != Some(code) {
            crate::diagnostics::record(code);
            self.reported = Some(code);
        }
        // The full list, after the document: every terminal it names was
        // made before it was read. A failed list keeps the last one: a pane
        // is not dropped for it, and no space is removed.
        let mut asked = true;
        let asked_at = Listed(Instant::now());
        let listing = core.list(true).ok().map(|list| {
            self.listed = asked_at;
            let listing = Listing::new(&list.terminals);
            if let Read::Readable(view) = &read {
                self.adopting =
                    self.adopter
                        .observe(view, &list.terminals, Instant::now(), self.period);
            }
            self.busy = list
                .terminals
                .iter()
                .filter(|terminal| super::running::runs_program(terminal))
                .map(|terminal| terminal.address.clone())
                .collect();
            self.seen.note(&list.terminals);
            self.unlabelled = super::stranded::unlabelled(&list.terminals, &self.seen);
            self.stranded = match &read {
                Read::Readable(view) => {
                    let time = (Instant::now(), self.period);
                    self.unplaced
                        .observe(time, view, &list.terminals, |terminal| {
                            self.adopter.takes(view, terminal)
                        })
                }
                _ => Vec::new(),
            };
            self.live = list
                .terminals
                .into_iter()
                .filter(|terminal| terminal.state == TerminalState::Live)
                .map(|terminal| terminal.address)
                .collect();
            listing
        });
        #[cfg(test)]
        crate::core_mock::doc::startup_probe::pause(&self.host, "doc-listed");
        let complete = listing.is_some() && !matches!(read, Read::Unavailable(_));
        self.due = match (&self.doc, &read, listing) {
            (Some((value, _)), Read::Readable(view), Some(mut listing)) => {
                let unlisted = ended_spaces::unlisted(value, view, &listing);
                asked = confirm_unlisted(core, &mut listing, unlisted, stopped);
                let found = ended_spaces::ended(value, view, &listing);
                self.tracker.observe(&self.boot, Instant::now(), found)
            }
            _ => {
                self.tracker.forget();
                Vec::new()
            }
        };
        let mut named = true;
        if let Read::Readable(view) = &read {
            named = self.name_spaces(view, stopped);
        }
        self.settled = complete && asked && named && !self.tracker.waiting();
        let snapshot = DocSnapshot {
            version: self.held.unwrap_or_default(),
            read,
            listed: self.listed,
            live: self.live.clone(),
            busy: self.busy.clone(),
            names: self.names.clone(),
            stats: self.stats.clone(),
            seen: self.seen.clone(),
            stranded: self.stranded.clone(),
            unlabelled: self.unlabelled.clone(),
        };
        if self.mailbox.publish(snapshot)
            && let Ok(mut live) = self.inbox.lock()
        {
            live.dirty = true;
        }
    }

    /// The spaces of `view`, each in the folder it is called after.
    fn placed(&self, view: &View) -> View {
        let spaces = view.spaces.iter().map(|space| SpaceView {
            name: space.name.clone(),
            folder: self.seen.space_folder(space).0,
            ..SpaceView::default()
        });
        View {
            spaces: spaces.collect(),
        }
    }

    /// Asks the host for the automatic names when `Asked::next` says so. One
    /// request at a time: it runs on this reader's thread. False when changed
    /// folders still wait for the period to pass.
    fn name_spaces(&mut self, view: &View, stopped: &impl Fn() -> bool) -> bool {
        let Some(namer) = &self.namer else {
            return true;
        };
        let placed = self.placed(view);
        let Some(folders) = self.asked.next(&placed, Instant::now(), self.period) else {
            return self.asked.settled(&placed);
        };
        if let Some(names) = namer(&self.host, &folders, stopped) {
            self.names = names;
        }
        true
    }
}

impl Reader {
    /// Gives labelled terminals in no tab their place (`adopt`), each applied
    /// to the latest document: one another app placed first is unchanged.
    fn adopt(&mut self, stopped: &impl Fn() -> bool) {
        for _ in 0..super::adopt::MAX_AT_ONCE {
            let Some(intent) = self.adopting.pop().filter(|_| !stopped()) else {
                break;
            };
            if let Outcome::Saved = self.send(&intent, stopped) {
                // The next one may go beside it, so its place is found again.
                self.read(stopped);
            }
        }
    }

    /// Takes out what the last read made due (`ended_spaces`), one space
    /// at a time, each applied to the latest document and read back before
    /// the next; a space changed since it was judged stays. The user is
    /// told nothing: no change of theirs was refused.
    fn remove_ended(&mut self, stopped: &impl Fn() -> bool) {
        for intent in std::mem::take(&mut self.due) {
            if stopped() {
                break;
            }
            let outcome = match self.send(&intent, stopped) {
                Outcome::Saved => {
                    self.stats.ended += 1;
                    crate::diagnostics::record("herdr2_doc_space_ended");
                    self.read(stopped);
                    "saved".to_owned()
                }
                Outcome::Unchanged => "unchanged".to_owned(),
                Outcome::Lost => "conflict-lost".to_owned(),
                Outcome::Refused(gate) => format!("check-failed:{gate}"),
                Outcome::NotReadable => "not-readable".to_owned(),
                Outcome::Unknown => "unknown".to_owned(),
            };
            tracing::info!(%outcome, "Herdr 2 ended panes removal");
        }
        // Reads in between judged again; what is still due comes back at
        // the next read.
        self.due.clear();
    }

    /// One intent, start to end; nothing else is sent meanwhile (D-6).
    fn write(&mut self, intent: Intent, stopped: &impl Fn() -> bool) {
        let outcome = self.send(&intent, stopped);
        let (last, notice) = match &outcome {
            Outcome::Unchanged => ("unchanged".to_owned(), None),
            Outcome::Saved => ("saved".to_owned(), None),
            Outcome::Lost => ("conflict-lost".to_owned(), Some(CHANGED_ELSEWHERE)),
            Outcome::Refused(gate) => (format!("check-failed:{gate}"), Some(REFUSED)),
            Outcome::NotReadable => ("not-readable".to_owned(), Some(NOT_READABLE)),
            Outcome::Unknown => ("unknown".to_owned(), Some(UNKNOWN)),
        };
        // An unknown one is sent again: its terminal waits for that.
        let started = match outcome {
            Outcome::Lost | Outcome::Refused(_) | Outcome::NotReadable => started(&intent),
            _ => Vec::new(),
        };
        if let (false, Some(notice), Intent::NewSpace { space_id, .. }) =
            (started.is_empty(), notice, &intent)
        {
            self.stats.refused_space = Some((space_id.clone(), notice.to_owned()));
        }
        if let Outcome::Unknown = outcome {
            unsent().insert(self.core(), intent);
        }
        tracing::info!(last = %last, "Herdr 2 document write");
        self.stats.last = Some(last);
        self.stats.notice = notice.map(str::to_owned);
        self.stats.finished += 1;
        self.read(stopped);
        for (terminal, tab) in started {
            self.end_unplaced(&terminal, &tab);
        }
    }

    /// Ends `terminal`, started for the new tab `tab` that was not saved, so
    /// it does not run on unseen. One that another app took into the
    /// document meanwhile stays, and so does one that ran before its tab was
    /// asked for: it has another tab's label, or none. The document is read
    /// once more for it; while it cannot be read, nobody can say that the
    /// terminal is in no tab, and `stranded` brings it back later.
    fn end_unplaced(&self, terminal: &str, tab: &str) {
        let core = self.backend.core();
        let own = |known: &sheprd_core_client::wire::Terminal| {
            known.labels.get("herdr.tab").map(String::as_str) == Some(tab)
        };
        if !core.get(terminal).is_ok_and(|known| own(&known)) {
            return;
        }
        let doc = core.doc_get(herdr_doc::NAME).ok();
        let view = doc.and_then(|doc| herdr_doc::parse_view(&doc.value).ok());
        let Some(view) = view else { return };
        let mut tabs = view.spaces.iter().flat_map(|space| &space.tabs);
        if tabs.any(|tab| tab.terminals.iter().any(|known| known == terminal)) {
            return;
        }
        if let Err(error) = core.kill(terminal) {
            tracing::warn!(%error, "End the terminal of a tab that was not saved");
        }
    }

    fn send(&mut self, intent: &Intent, stopped: &impl Fn() -> bool) -> Outcome {
        let mut sent: Option<Value> = None;
        for _ in 0..MAX_SENDS {
            let Some((value, version)) = self.doc.clone() else {
                return Outcome::NotReadable;
            };
            let candidate = match herdr_doc::apply(&value, intent) {
                Ok(Applied::Unchanged) => return Outcome::Unchanged,
                Ok(Applied::Changed(candidate)) => candidate,
                Err(error) => {
                    tracing::warn!(%error, "Herdr 2 document intent");
                    return Outcome::NotReadable;
                }
            };
            if let Err(gate) = herdr_doc::check_write(&value, &candidate, intent) {
                return Outcome::Refused(gate);
            }
            // Never the same value again under a newer version (D-3).
            if sent.as_ref() == Some(&candidate) {
                return Outcome::Lost;
            }
            match self
                .backend
                .core()
                .doc_set(herdr_doc::NAME, &candidate, version)
            {
                Ok(_) => {
                    self.stats.writes += 1;
                    return Outcome::Saved;
                }
                Err(CoreError::Refused {
                    kind: Some(kind), ..
                }) if kind == "conflict" => {
                    self.stats.conflicts += 1;
                    sent = Some(candidate);
                    self.read(stopped);
                }
                Err(error) => {
                    tracing::warn!(%error, "Herdr 2 document write");
                    return Outcome::Unknown;
                }
            }
        }
        Outcome::Lost
    }
}

/// The terminals an intent places, each with its tab. A split's is on screen
/// already: it comes back as a tab (`stranded`).
fn started(intent: &Intent) -> Vec<(String, String)> {
    match intent {
        Intent::NewTab {
            terminal, tab_id, ..
        }
        | Intent::NewSpace {
            terminal, tab_id, ..
        } => vec![(terminal.clone(), tab_id.clone())],
        Intent::PutBack(closed) => {
            let new = closed.panes.iter().map(|(_, new)| new.clone());
            new.map(|new| (new, closed.tab_id.clone())).collect()
        }
        _ => Vec::new(),
    }
}

/// Asks herdr-core, on the connection the list came from, about each
/// terminal the full list left out, as the official app does before it
/// removes a pane (`check_closed`): only a `not_found` refusal ends one.
/// Any other answer keeps it; an error or a timeout keeps it and every
/// terminal not asked about yet, until a later read (issue 222). False
/// when that later read has to ask again.
fn confirm_unlisted(
    core: &sheprd_core_client::Core,
    listing: &mut Listing,
    unlisted: Vec<String>,
    stopped: &impl Fn() -> bool,
) -> bool {
    for address in unlisted {
        if stopped() {
            return false;
        }
        match core.get(&address) {
            Err(CoreError::Refused {
                kind: Some(kind), ..
            }) if kind == "not_found" => listing.not_found(&address),
            Ok(_) => {}
            Err(error) => {
                tracing::info!(%error, "Herdr 2 terminal check; panes kept");
                return false;
            }
        }
    }
    true
}

fn wait(period: Duration, stopped: &impl Fn() -> bool) {
    let mut waited = Duration::ZERO;
    while waited < period && !stopped() {
        let step = STOP_CHECK.min(period - waited);
        std::thread::sleep(step);
        waited += step;
    }
}

#[path = "herdr_doc_names.rs"]
mod names;

#[cfg(all(test, unix))]
#[path = "herdr_doc_ended_live_tests.rs"]
mod ended_live_tests;
#[cfg(test)]
#[path = "herdr_doc_ended_tests.rs"]
mod ended_tests;
#[cfg(all(test, unix))]
#[path = "herdr_doc_live_tests.rs"]
mod live_tests;
#[cfg(test)]
#[path = "herdr_doc_migrate_tests.rs"]
mod migrate_tests;
#[cfg(test)]
#[path = "herdr_doc_sync_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "herdr_doc_write_tests.rs"]
mod write_tests;
