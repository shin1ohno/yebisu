//! Recordings on the disk of their host. The layout is described in
//! docs/night-replay.md, "Storage on the host".
//!
//! - [`root`]: the folder, its keys and the right to write to it;
//! - `disk`: files that are whole after a crash;
//! - `tape`, `live`, `shown`, `meta`: one terminal while it is recorded;
//! - `heard`: until when each was certainly heard;
//! - `aside`: what does not read, out of the way;
//! - `catalog`: what the iPad can fetch;
//! - [`text`]: search index files, made elsewhere and kept here;
//! - `keep`, `belief`: what goes when its time is over, by a clock that can be
//!   believed;
//! - `forget`: what goes because the owner says so;
//! - [`reader`], [`verify`]: reading, by any number of processes.
//!
//! Locks are taken in this order: the list of tapes, one tape, the catalog, the
//! journal; what was heard comes after a tape and before the journal. No thread
//! holds two tapes. The right to add an index file is taken
//! before the catalog and never with a tape.
//!
//! The wall clock dates what is recorded, and it can be set back or be wrong. How
//! long something has waited is measured with the steady clock.

mod aside;
mod belief;
mod catalog;
pub(crate) mod disk;
mod forget;
mod heard;
mod keep;
mod live;
mod meta;
pub mod reader;
pub mod root;
mod shown;
#[cfg(test)]
pub(crate) mod support;
mod tape;
pub mod text;
pub mod verify;

pub use catalog::Listing;
pub use disk::{Disk, Plain};
pub use meta::Meta;
pub use text::{Closed, Cover, Index, TextFile, TextInfo, TextSink, Texts};
pub(crate) use text::{TRIES, is_gone};

use crate::{
    Error, Result,
    capture::{Clock, Known, Sink, Sinks},
    config::{Config, Exclude},
    core::discover,
    journal::{self, Fact, Journal, Line},
    mask::{self, Rules},
};
use belief::Belief;
use catalog::Catalog;
use heard::Heard;
use root::{Lock, Root};
use rustix::time::{ClockId, clock_gettime};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tape::Tape;
use yebisu_recall::{
    model::{Event, Moment, Record, TerminalUid},
    segment::{digest, read_head},
    sync::{Change, FileInfo, FileName},
};

/// How long a terminal that ran before may stay unseen after a start.
pub(crate) const UNSEEN: u64 = 10 * 60 * 1000;
/// Terminals that are given up at one tick. Each takes some milliseconds, and the
/// others wait for the tick.
const GIVEN_UP: usize = 4;
/// Screens that are in memory as emulators at most, but for those that rest
/// between two ticks.
const AWAKE: usize = 64;
/// How long output may wait for the masks to read it and to look at the screen. With the
/// time between two ticks it is less than the time for which output waits in any case:
/// nothing has to wait longer for this, and most is read by then, for its own terminal's
/// sake. The difference to that time is how long before a value its fragment on another
/// terminal may have been shown and is covered all the same: half a second.
const UNREAD: u64 = 900;
/// Events of the last moments may still be on their way to the store.
const ON_THE_WAY: u64 = 2_000;

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere leaves nothing half done that a later save would not
    // find out about.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How far the wall clock is ahead of the steady one: the least of this minute
/// and of the one before.
#[derive(Debug, Clone, Copy)]
struct Ahead {
    now: i64,
    before: i64,
    since: Moment,
}

/// What every terminal's recording needs of its surroundings.
pub(crate) struct Shared {
    pub root: Root,
    pub disk: Arc<dyn Disk>,
    pub clock: Clock,
    pub steady: Clock,
    ahead: Mutex<Ahead>,
    pub rules: Arc<Rules>,
    pub exclude: Exclude,
    pub booted: Option<Moment>,
    /// Until when the masks have read everything that came and looked at it, of every
    /// terminal, by the steady clock. Before that nobody knows all values that were shown.
    read: AtomicU64,
    /// Bytes in memory that wait for the disk.
    pub waiting: AtomicUsize,
    works: AtomicBool,
    /// Damage that is in the journal already.
    noted: Mutex<HashSet<(TerminalUid, Option<u32>)>>,
    closing: Mutex<()>,
    putting: Mutex<()>,
    catalog: Mutex<Catalog>,
    journal: Mutex<Journal>,
    heard: Mutex<Heard>,
}

impl Shared {
    pub fn now(&self) -> Moment {
        (self.clock)()
    }

    /// A clock that only runs forward, from a moment that means nothing.
    pub fn steady(&self) -> Moment {
        (self.steady)()
    }

    /// What the steady clock showed at a moment of a little while ago, for an
    /// event that waited on its way here. Where the wall clock was set since, or
    /// stands still because it was set back, that is a later moment, but never
    /// one that has not come yet.
    pub fn steady_at(&self, at: Moment) -> Moment {
        const MINUTE: u64 = 60_000;
        let signed = |at: Moment| i64::try_from(at.0).unwrap_or(i64::MAX);
        let steady = self.steady();
        let ahead_now = signed(self.now()) - signed(steady);
        let mut ahead = lock(&self.ahead);
        if steady.since(ahead.since) >= MINUTE {
            *ahead = Ahead {
                now: ahead_now,
                before: ahead.now,
                since: steady,
            };
        }
        ahead.now = ahead_now.min(ahead.now);
        let then = signed(at) - ahead.now.min(ahead.before);
        Moment(u64::try_from(then).unwrap_or(0).min(steady.0))
    }

    pub fn catalog(&self) -> MutexGuard<'_, Catalog> {
        lock(&self.catalog)
    }

    pub fn closing(&self) -> MutexGuard<'_, ()> {
        lock(&self.closing)
    }

    pub fn putting(&self) -> MutexGuard<'_, ()> {
        lock(&self.putting)
    }

    /// The last moment whose output may be released at `now`, both by the steady
    /// clock: a value that was shown before it, on whatever terminal, is known.
    pub fn may_release(&self, now: Moment) -> Moment {
        let read = Moment(self.read.load(Ordering::Relaxed));
        now.min(read.plus(mask::SETTLE_MS))
    }

    /// Writes a line into the journal. False while the disk refuses it.
    pub fn note(&self, fact: Fact) -> bool {
        let at = self.now();
        lock(&self.journal).add(at, fact)
    }

    /// Says once that something does not read or is not there.
    pub fn damaged(&self, uid: TerminalUid, index: Option<u32>) {
        if lock(&self.noted).insert((uid, index)) {
            self.note(Fact::Damaged { uid, index });
        }
    }

    pub fn storage_works(&self, works: bool) {
        if self.works.swap(works, Ordering::Relaxed) != works {
            self.note(Fact::Storage { works });
        }
    }
}

/// What a test replaces.
pub struct Surroundings {
    pub disk: Arc<dyn Disk>,
    pub clock: Clock,
    /// Milliseconds that nobody sets, the sleep of the host included.
    pub steady: Clock,
    /// When the host started, where the system says.
    pub booted: Option<Moment>,
}

impl Surroundings {
    pub fn real(clock: Clock) -> Self {
        Self {
            disk: Arc::new(Plain),
            clock,
            steady: Arc::new(steady),
            booted: discover::booted(),
        }
    }
}

/// The time since the host started, in milliseconds.
fn steady() -> Moment {
    // The clock that counts sleep has another name on every system.
    #[cfg(target_os = "linux")]
    let clock = ClockId::Boottime;
    #[cfg(not(target_os = "linux"))]
    let clock = ClockId::Monotonic;
    let since = Duration::try_from(clock_gettime(clock)).unwrap_or_default();
    Moment(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

type Shelf = HashMap<TerminalUid, Arc<Mutex<Tape>>>;

/// Everything recorded on this host, for the one process that may write it.
pub struct Store {
    cx: Shared,
    tapes: Mutex<Shelf>,
    /// Held by whoever puts a tape on the shelf or takes one off that may still
    /// be wanted: two tapes of one terminal would write over each other.
    shelving: Mutex<()>,
    forgotten: Mutex<HashSet<TerminalUid>>,
    /// Those of which something is left.
    unfinished: Mutex<HashSet<TerminalUid>>,
    belief: Mutex<Belief>,
    /// Terminals that were being recorded before this run and that the capture
    /// has not asked for yet, and when this run started, by the steady clock.
    unseen: Mutex<(Moment, Vec<TerminalUid>)>,
    /// The latest moment promised in the journal.
    whole: Mutex<Moment>,
    text: Mutex<text::Feed>,
    _lock: Lock,
}

impl Store {
    /// Opens the recordings to write to them. The lock makes sure that nobody
    /// else does.
    pub fn open(
        root: Root,
        lock: Lock,
        config: &Config,
        rules: Arc<Rules>,
        around: Surroundings,
    ) -> Result<Self> {
        for folder in [root.terminals(), root.texts()] {
            disk::own_folder(&folder)?;
        }
        disk::own_files(root.path());
        let (journal, lines) = Journal::open(root.file("journal"), around.disk.clone())?;
        let catalog = Catalog::open(
            root.file("changes"),
            around.disk.clone(),
            around.clock.clone(),
        )?;
        let whole_before = journal::whole_until(&lines);
        let heard = {
            let (now, steady) = ((around.clock)(), (around.steady)());
            Heard::open(root.file(heard::NAME), now, steady)
        };
        let newest = catalog.listing().files().map(|file| file.to).max();
        let store = Self {
            cx: Shared {
                root,
                disk: around.disk,
                clock: around.clock,
                steady: around.steady,
                ahead: Mutex::new(Ahead {
                    now: i64::MAX,
                    before: i64::MAX,
                    since: Moment(0),
                }),
                rules,
                exclude: config.exclude.clone(),
                booted: around.booted,
                read: AtomicU64::new(0),
                waiting: AtomicUsize::new(0),
                works: AtomicBool::new(true),
                noted: Mutex::default(),
                closing: Mutex::default(),
                putting: Mutex::default(),
                catalog: Mutex::new(catalog),
                journal: Mutex::new(journal),
                heard: Mutex::new(heard),
            },
            tapes: Mutex::default(),
            shelving: Mutex::default(),
            forgotten: Mutex::new(journal::forgotten(&lines)),
            unfinished: Mutex::default(),
            belief: Mutex::new(Belief::recall(&lines, newest)),
            unseen: Mutex::default(),
            whole: Mutex::new(whole_before),
            text: Mutex::default(),
            _lock: lock,
        };
        store.tidy()?;
        Ok(store)
    }

    /// Finishes what a crash interrupted: files half written, terminals half
    /// forgotten. Nothing that is wrong with one of them keeps the recorder from
    /// its work.
    fn tidy(&self) -> Result<()> {
        const WHAT: &str = "the recorder's folder";
        for folder in [
            self.cx.root.path().to_owned(),
            self.cx.root.terminals(),
            self.cx.root.texts(),
        ] {
            for entry in fs::read_dir(&folder).map_err(Error::io(WHAT))? {
                let path = entry.map_err(Error::io(WHAT))?.path();
                if path.extension().is_some_and(|kind| kind == disk::NEW) {
                    // It means nothing, so one that stays is no harm.
                    let _ = if path.is_dir() {
                        fs::remove_dir_all(&path)
                    } else {
                        disk::remove(&path)
                    };
                }
            }
        }
        for uid in self.folders()? {
            let known = lock(&self.forgotten).contains(&uid);
            // Only forgetting removes the key and leaves the folder.
            if known || !meta::has_key(&self.cx.root.terminal(uid)) {
                lock(&self.forgotten).insert(uid);
                lock(&self.unfinished).insert(uid);
                // What fails here, on a full disk, is tried again and again, and is
                // no reason to record nothing.
                let _ = self.destroy(uid);
            }
        }
        self.tidy_texts()
    }

    /// Every terminal that has a folder.
    fn folders(&self) -> Result<Vec<TerminalUid>> {
        reader::folders(&self.cx.root)
    }

    /// Starts recording. [`Self::compare`] does what can wait, for every second
    /// before the first event is a gap.
    pub fn begin(&self, version: &str) -> Result<()> {
        self.cx.note(Fact::Started {
            version: version.to_owned(),
        });
        // What the gaps of this start rest on: the file will be written anew.
        let claims = lock(&self.cx.heard).claims().clone();
        let mut until: Vec<_> = claims
            .iter()
            .map(|(uid, claim)| (*uid, claim.until))
            .collect();
        until.sort_unstable();
        for some in until.chunks(journal::MOST_HEARD) {
            let until = some.iter().copied().collect();
            self.cx.note(Fact::Heard { until });
        }
        let doubts = lock(&self.belief).start(self.cx.now(), self.cx.steady());
        if let Some(fact) = doubts {
            self.cx.note(fact);
        }
        lock(&self.unseen).0 = self.cx.steady();
        Ok(())
    }

    /// Takes up unfinished segments, compares the list of files with what is
    /// there, finishes what was half forgotten, and finds the terminals that
    /// somebody has to see again. What does not work with one of them keeps
    /// nobody from the others; the first error is returned.
    pub fn compare(&self) -> Result<()> {
        let mut trouble = Trouble::default();
        trouble.note(self.find_unfinished());
        trouble.note(self.finish_forgetting());
        for uid in self.folders()? {
            // The capture may have asked for it already.
            if live::path(&self.cx.root.terminal(uid)).exists() {
                trouble.note(self.tape(uid));
            }
        }
        let mut listed: HashSet<FileName> = HashSet::new();
        listed.extend(
            self.cx
                .catalog()
                .listing()
                .files()
                .map(|file| file.name.clone()),
        );
        let mut unseen = Vec::new();
        let mut kept_from = HashMap::new();
        for uid in self.folders()? {
            let folder = self.cx.root.terminal(uid);
            disk::own_files(&folder);
            let segments = match meta::segments(&folder) {
                Ok(segments) => segments,
                // It went in the meantime.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    trouble.note::<()>(Err(Error::io("a terminal's folder")(error)));
                    continue;
                }
            };
            let meta = self.load_meta(uid);
            let over = |meta: &Meta| meta.ended || meta.lost;
            if meta.as_ref().is_some_and(|meta| !over(meta)) {
                unseen.push(uid);
            }
            kept_from.insert(uid, meta.as_ref().map_or(0, |meta| meta.kept_from));
            let empty = |meta: &Meta| over(meta) && meta.next > 0 && meta.kept_from >= meta.next;
            if segments.is_empty() && meta.as_ref().is_some_and(empty) {
                // Everything in it expired, and the folder was to follow.
                trouble.note(disk::remove_folder(&folder).map_err(Error::io("an empty folder")));
            }
            for index in segments {
                if !listed.remove(&FileName::Segment { uid, index }) {
                    self.list_segment(uid, index);
                }
            }
        }
        // These went on purpose.
        let expired = |name: &FileName| match name {
            FileName::Segment { uid, index } => kept_from.get(uid).is_some_and(|from| index < from),
            FileName::Index { .. } => false,
        };
        let (gone, listed) = listed.into_iter().partition::<Vec<_>, _>(expired);
        self.cx.catalog().change(gone.into_iter().map(Change::Gone));
        disk::own_files(&self.cx.root.texts());
        self.miss(listed);
        lock(&self.unseen).1 = unseen;
        trouble.over(())
    }

    /// Files that are listed and that nobody removed: they are lost.
    fn miss(&self, mut listed: Vec<FileName>) {
        listed.sort_unstable();
        for name in listed {
            let there = match name {
                FileName::Index { id } => self.texts().has(id),
                FileName::Segment { uid, index } => {
                    let folder = self.cx.root.terminal(uid);
                    folder.join(meta::segment_name(index)).exists()
                }
            };
            // The list is asked again, for the owner can forget at any time.
            if there || !self.cx.catalog().listing().has(&name) {
                continue;
            }
            match name {
                FileName::Index { id } => drop(self.cx.note(Fact::DamagedText { id })),
                FileName::Segment { uid, index } => self.cx.damaged(uid, Some(index)),
            }
            self.cx.catalog().change([Change::Gone(name)]);
        }
    }

    /// Adds a segment that a crash kept out of the list.
    fn list_segment(&self, uid: TerminalUid, index: u32) {
        let folder = self.cx.root.terminal(uid);
        let info = meta::load_key(&folder, self.cx.root.key(), uid)
            .and_then(|key| key.ok_or(Error::NotKept))
            .and_then(|key| meta::read_segment(&folder, &key, uid, index))
            .and_then(|plain| {
                let (head, _) = read_head(&plain)?;
                Ok(FileInfo {
                    name: FileName::Segment { uid, index },
                    len: plain.len() as u64,
                    sha256: digest(&plain),
                    from: head.keys.first().map_or(head.first.at, |key| key.at),
                    to: head.last.at,
                })
            });
        match info {
            Ok(info) => self.cx.catalog().added(info),
            // Forgotten or removed in the meantime.
            Err(_) if !folder.join(meta::segment_name(index)).exists() => {}
            Err(_) => self.cx.damaged(uid, Some(index)),
        }
    }

    fn load_meta(&self, uid: TerminalUid) -> Option<Meta> {
        let folder = self.cx.root.terminal(uid);
        let key = meta::load_key(&folder, self.cx.root.key(), uid).ok()??;
        Meta::load(&folder, &key, uid).ok()
    }

    /// Reads a terminal from the disk. A folder whose key does not open is put
    /// aside, or its terminal would never be recorded again.
    fn load(&self, uid: TerminalUid) -> Result<Option<Tape>> {
        match Tape::load(&self.cx, uid) {
            Err(Error::Recall(_)) => aside::put_folder(&self.cx, uid).map(|()| None),
            loaded => loaded,
        }
    }

    fn shelve(&self, tape: Tape) -> Arc<Mutex<Tape>> {
        let uid = tape.uid;
        let tape = Arc::new(Mutex::new(tape));
        lock(&self.tapes).insert(uid, tape.clone());
        // After it is on the shelf: whoever forgets it looks there last.
        if lock(&self.forgotten).contains(&uid) {
            lock(&tape).forget(&self.cx);
        }
        tape
    }

    fn shelved(&self) -> Vec<Arc<Mutex<Tape>>> {
        lock(&self.tapes).values().cloned().collect()
    }

    /// The tape of a terminal, from memory or from the disk.
    fn tape(&self, uid: TerminalUid) -> Result<Option<Arc<Mutex<Tape>>>> {
        let _shelving = lock(&self.shelving);
        self.tape_while_shelving(uid)
    }

    fn tape_while_shelving(&self, uid: TerminalUid) -> Result<Option<Arc<Mutex<Tape>>>> {
        let shelved = lock(&self.tapes).get(&uid).cloned();
        if shelved.is_some() {
            return Ok(shelved);
        }
        Ok(self.load(uid)?.map(|tape| self.shelve(tape)))
    }

    /// The tape the capture writes on, new if nothing was recorded yet.
    fn tape_to_write(&self, uid: TerminalUid) -> Result<Arc<Mutex<Tape>>> {
        let _shelving = lock(&self.shelving);
        if let Some(tape) = self.tape_while_shelving(uid)? {
            return Ok(tape);
        }
        let mut tape = Tape::new(&self.cx, uid)?;
        tape.seen = true;
        Ok(self.shelve(tape))
    }

    /// What is known of a terminal that the capture has just found.
    fn known(&self, uid: TerminalUid) -> Result<Option<(Known, Arc<Mutex<Tape>>)>> {
        let _shelving = lock(&self.shelving);
        let Some(shelved) = self.tape_while_shelving(uid)? else {
            return Ok(None);
        };
        let known = lock(&shelved).known(&self.cx);
        if known.ended {
            lock(&self.tapes).remove(&uid);
        }
        Ok(Some((known, shelved)))
    }

    /// Sinks for the capture, which write here.
    pub fn sinks(self: &Arc<Self>) -> Sinks {
        let store = self.clone();
        Box::new(move |_| {
            Ok(Box::new(Recording {
                store: store.clone(),
                open: Shelf::new(),
            }))
        })
    }

    pub fn is_forgotten(&self, uid: TerminalUid) -> bool {
        lock(&self.forgotten).contains(&uid)
    }

    /// Everything that was forgotten, as far as the journal goes.
    pub fn forgotten(&self) -> HashSet<TerminalUid> {
        lock(&self.forgotten).clone()
    }

    pub fn texts(&self) -> Texts<'_> {
        Texts::new(&self.cx)
    }

    /// Something of every file that is in the list.
    pub fn listed<T, C: FromIterator<T>>(&self, take: impl FnMut(&FileInfo) -> Option<T>) -> C {
        self.cx
            .catalog()
            .listing()
            .files()
            .filter_map(take)
            .collect()
    }

    // What time brings about.

    /// Lets events through to the disk, and closes segments. To be called every
    /// quarter of a second.
    pub fn tick(&self) {
        let now = self.cx.now();
        self.read_up(UNREAD);
        let mut files = Vec::new();
        let mut over = Vec::new();
        for shelved in self.shelved() {
            let mut tape = lock(&shelved);
            if let Some(file) = tape.tick(&self.cx, now) {
                files.push((shelved.clone(), file));
            }
            if tape.over {
                over.push(tape.uid);
            }
        }
        self.rest();
        self.sync(files);
        self.keep_heard(false);
        if !over.is_empty() {
            lock(&self.tapes).retain(|uid, _| !over.contains(uid));
        }
        self.look_for_unseen(now);
    }

    /// Lets the masks read what came more than `age` ago, so that a value shown on one
    /// terminal is known before its fragment on another one is stored.
    fn read_up(&self, age: u64) {
        let now = self.cx.steady();
        let until = Moment(now.0.saturating_sub(age));
        let mut read = now;
        for shelved in self.shelved() {
            let waits = lock(&shelved).read_up(until);
            read = waits.map_or(read, |since| read.min(Moment(since.0.saturating_sub(1))));
        }
        self.cx.read.store(read.0, Ordering::Relaxed);
    }

    /// Gives back the memory of screens on which nothing is drawn, and of those
    /// that were quiet for longest when there are too many.
    fn rest(&self) {
        let now = self.cx.steady();
        let mut awake = Vec::new();
        for shelved in self.shelved() {
            let mut tape = lock(&shelved);
            match tape.quiet_since() {
                Some(since) if now.since(since) >= tape::QUIET => tape.rest(),
                Some(since) => awake.push((since, shelved.clone())),
                None => {}
            }
        }
        if awake.len() > AWAKE {
            awake.sort_by_key(|(since, _)| *since);
            for (_, tape) in &awake[..awake.len() - AWAKE] {
                lock(tape).rest();
            }
        }
    }

    /// Syncs files while nobody waits for their tapes. False when one failed.
    fn sync(&self, files: Vec<(Arc<Mutex<Tape>>, Arc<File>)>) -> bool {
        let mut fine = true;
        for (tape, file) in files {
            if self.cx.disk.sync(&file).is_err() {
                lock(&tape).doubt();
                self.cx.storage_works(false);
                fine = false;
            }
        }
        fine
    }

    /// Terminals that nobody has seen since the start get a gap: their programs
    /// may have gone on, and nothing says how they ended.
    fn look_for_unseen(&self, now: Moment) {
        let unseen = {
            let mut unseen = lock(&self.unseen);
            if unseen.1.is_empty() || self.cx.steady().since(unseen.0) < UNSEEN {
                return;
            }
            let left = unseen.1.len().saturating_sub(GIVEN_UP);
            unseen.1.split_off(left)
        };
        for uid in unseen {
            let _shelving = lock(&self.shelving);
            // What does not work now is tried again by the next start.
            let Ok(Some(shelved)) = self.tape_while_shelving(uid) else {
                continue;
            };
            let mut tape = lock(&shelved);
            if tape.seen {
                continue;
            }
            if !tape.over && !tape.meta.lost {
                let _ = tape.lost_sight(&self.cx, now);
            }
            drop(tape);
            // From here on the recording itself says it.
            let _ = self.cx.claims_nothing(uid);
            lock(&self.tapes).remove(&uid);
        }
    }

    /// A sign of life: brings everything to the disk, and writes into the
    /// journal until when nothing is missing.
    pub fn beat(&self) {
        // Before anything else is dated by it.
        self.look_at_clock();
        let now = self.cx.now();
        let whole = self.settle(now, false);
        self.rest();
        self.cx.note(Fact::Alive { whole });
        self.cx.catalog().change([]);
    }

    /// Whether the wall clock can be believed; the journal hears when that changes.
    fn look_at_clock(&self) -> bool {
        let mut belief = lock(&self.belief);
        let news = belief.look(self.cx.now(), self.cx.steady());
        if let Some(fact) = news {
            self.cx.note(fact);
        }
        belief.is_firm()
    }

    /// Everything to the disk, and until when it is all there.
    fn settle(&self, now: Moment, all: bool) -> Moment {
        self.read_up(0);
        let mut whole = Moment(now.0.saturating_sub(ON_THE_WAY));
        let mut files = Vec::new();
        for shelved in self.shelved() {
            let mut tape = lock(&shelved);
            if let Some(file) = tape.settle(&self.cx, now, all) {
                files.push((shelved.clone(), file));
            }
            whole = tape.unsafe_from().map_or(whole, |at| at.min(whole));
        }
        let mut last = lock(&self.whole);
        if self.sync(files) {
            // What was promised once stays true.
            *last = whole.max(*last);
        }
        *last
    }

    /// Brings everything to the disk after a command without a recorder.
    pub fn settle_all(&self) {
        self.settle(self.cx.now(), true);
    }

    /// The host slept from `from` to `to`, by its own clocks.
    pub fn slept(&self, from: Moment, to: Moment) {
        self.cx.note(Fact::Slept { from, to });
        for shelved in self.shelved() {
            lock(&shelved).slept(&self.cx, from, to);
        }
    }

    /// The recorder did nothing from `from` to `to`, and the host went on.
    pub fn stood(&self, from: Moment, to: Moment) {
        self.cx.note(Fact::Stood { from, to });
    }

    /// The last word, once the capture has given everything. `from`: since when
    /// it has not listened any more.
    pub fn stop(&self, from: Moment) {
        self.look_at_clock();
        let whole = self.settle(from.plus(ON_THE_WAY), true);
        self.keep_heard(true);
        self.cx.note(Fact::Stopped { whole });
    }

    // Commands of the owner.

    pub fn pause(&self, uid: TerminalUid) -> Result<()> {
        self.command(uid, Tape::pause)?;
        self.cx.note(Fact::Paused { uid });
        Ok(())
    }

    pub fn resume(&self, uid: TerminalUid) -> Result<()> {
        self.command(uid, Tape::resume)?;
        self.cx.note(Fact::Resumed { uid });
        Ok(())
    }

    fn command(
        &self,
        uid: TerminalUid,
        act: fn(&mut Tape, &Shared, Moment) -> Result<()>,
    ) -> Result<()> {
        let shelved = self.tape(uid)?.ok_or(Error::NoSuchTerminal)?;
        let mut tape = lock(&shelved);
        if tape.over || tape.meta.ended {
            return Err(Error::refused(
                "this terminal has ended; there is nothing to pause",
            ));
        }
        act(&mut tape, &self.cx, self.cx.now())
    }

    /// Closes the unfinished segment of a terminal before its time, for somebody
    /// who waits for its file.
    pub fn close_early(&self, uid: TerminalUid) -> Result<()> {
        let tape = lock(&self.tapes).get(&uid).cloned();
        tape.map_or(Ok(()), |tape| lock(&tape).close_early(&self.cx))
    }

    /// Terminals in memory, for the status: identity, record, and whether it is
    /// paused or excluded.
    pub fn open_terminals(&self) -> Vec<Open> {
        let tapes = self.shelved();
        let mut open: Vec<Open> = tapes
            .iter()
            .map(|shelved| {
                let tape = lock(shelved);
                Open {
                    uid: tape.uid,
                    record: tape.meta.record.clone(),
                    from: tape.meta.first,
                    to: tape.stored(),
                    heard: tape.heard_until(),
                    seen: tape.seen,
                    paused: tape.is_paused(),
                    excluded: tape.is_excluded(),
                    forgotten: tape.forgotten,
                }
            })
            .collect();
        open.retain(|terminal| !terminal.forgotten);
        open.sort_by_key(|terminal| terminal.from);
        open
    }

    /// Bytes on the disk: listed files, segments that are not finished, and what
    /// was put aside.
    pub fn stored_bytes(&self) -> u64 {
        let listed: u64 = self.cx.catalog().listing().files().map(keep::size).sum();
        let open: Vec<TerminalUid> = lock(&self.tapes).keys().copied().collect();
        let live = open.into_iter().filter_map(|uid| {
            let path = live::path(&self.cx.root.terminal(uid));
            fs::metadata(path).ok().map(|found| found.len())
        });
        let asides = aside::all(&self.cx.root).unwrap_or_default();
        let aside: u64 = asides.iter().map(aside::Aside::size).sum();
        listed + live.sum::<u64>() + aside
    }

    /// Writes a line into the journal.
    pub fn note(&self, fact: Fact) {
        self.cx.note(fact);
    }

    pub fn is_storage_working(&self) -> bool {
        self.cx.works.load(Ordering::Relaxed)
    }

    pub fn root(&self) -> &Root {
        &self.cx.root
    }

    /// What the journal says since `since`; read from the file, so it does not
    /// stay in memory.
    pub fn journal(&self) -> Result<Vec<Line>> {
        journal::read(&self.cx.root.file("journal"))
    }
}

/// Goes on after an error, and remembers the first one.
#[derive(Default)]
struct Trouble(Option<Error>);

impl Trouble {
    fn note<T>(&mut self, result: Result<T>) -> Option<T> {
        result.map_err(|error| self.0.get_or_insert(error)).ok()
    }

    fn over<T>(self, value: T) -> Result<T> {
        self.0.map_or(Ok(value), Err)
    }
}

/// A terminal that is being recorded.
#[derive(Debug, Clone)]
pub struct Open {
    pub uid: TerminalUid,
    pub record: Record,
    pub from: Moment,
    /// Until when its recording can be read.
    pub to: Moment,
    /// Until when it was certainly heard: a crash now would cost nothing before.
    pub heard: Moment,
    /// The capture follows it now.
    pub seen: bool,
    pub paused: bool,
    pub excluded: bool,
    forgotten: bool,
}

/// The sink of one core's terminals.
struct Recording {
    store: Arc<Store>,
    open: Shelf,
}

impl Recording {
    fn tape(&mut self, uid: TerminalUid) -> Result<Arc<Mutex<Tape>>> {
        if let Some(tape) = self.open.get(&uid) {
            return Ok(tape.clone());
        }
        let tape = self.store.tape_to_write(uid)?;
        self.open.insert(uid, tape.clone());
        Ok(tape)
    }
}

impl Sink for Recording {
    fn known(&mut self, uid: TerminalUid) -> Result<Option<Known>> {
        if lock(&self.store.forgotten).contains(&uid) {
            // Nothing more is wanted of it.
            return Ok(Some(Known {
                ended: true,
                ..Known::default()
            }));
        }
        let found = self.store.known(uid)?;
        Ok(found.map(|(known, tape)| {
            if !known.ended {
                self.open.insert(uid, tape);
            }
            known
        }))
    }

    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> Result<()> {
        let tape = self.tape(uid)?;
        let mut tape = lock(&tape);
        if tape.over {
            return Err(Error::NotKept);
        }
        tape.append(&self.store.cx, at, event)
    }

    fn heard(&mut self, uid: TerminalUid, until: Moment) {
        if let Some(tape) = self.open.get(&uid) {
            lock(tape).heard(until);
        }
    }

    fn ended(&mut self, uid: TerminalUid) -> Result<()> {
        if let Some(tape) = self.open.remove(&uid) {
            self.store.read_up(0);
            // The rest happens at a tick if the disk does not take it now.
            lock(&tape).end(&self.store.cx);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "store/store_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "store/damage_tests.rs"]
mod damage_tests;
