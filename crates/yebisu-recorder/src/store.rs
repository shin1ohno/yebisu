//! Recordings on the disk of their host. The layout is described in
//! docs/night-replay.md, "Storage on the host".
//!
//! - [`root`]: the folder, its keys and the right to write to it;
//! - `disk`: files that are whole after a crash;
//! - `tape`, `live`, `shown`, `meta`: one terminal while it is recorded;
//! - `catalog`: what the iPad can fetch;
//! - [`text`]: search index files, made elsewhere and kept here;
//! - `keep`: what goes when its time is over, or when the owner says so;
//! - [`reader`], [`verify`]: reading, by any number of processes.
//!
//! Locks are taken in this order: the list of tapes, one tape, the catalog, the
//! journal. No thread holds two tapes.

mod catalog;
pub(crate) mod disk;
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
pub use text::{Cover, TextInfo, TextSink, Texts};

use crate::{
    Error, Result,
    capture::{Clock, Known, Sink, Sinks},
    config::{Config, Exclude},
    core::discover,
    journal::{self, Fact, Journal, Line},
    mask::Rules,
};
use catalog::Catalog;
use root::{Lock, Root};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tape::Tape;
use yebisu_recall::{
    model::{Event, Moment, Record, TerminalUid},
    segment::{digest, read_head},
    sync::{Change, FileInfo, FileName},
};

/// How long a terminal that ran before may stay unseen after a start.
pub(crate) const UNSEEN: u64 = 10 * 60 * 1000;
/// Events of the last moments may still be on their way to the store.
const ON_THE_WAY: u64 = 2_000;

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere leaves nothing half done that a later save would not
    // find out about.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What every terminal's recording needs of its surroundings.
pub(crate) struct Shared {
    pub root: Root,
    pub disk: Arc<dyn Disk>,
    pub clock: Clock,
    pub rules: Arc<Rules>,
    pub exclude: Exclude,
    pub booted: Option<Moment>,
    /// Bytes in memory that wait for the disk.
    pub waiting: AtomicUsize,
    works: AtomicBool,
    closing: Mutex<()>,
    catalog: Mutex<Catalog>,
    journal: Mutex<Journal>,
}

impl Shared {
    pub fn now(&self) -> Moment {
        (self.clock)()
    }

    pub fn catalog(&self) -> MutexGuard<'_, Catalog> {
        lock(&self.catalog)
    }

    pub fn closing(&self) -> MutexGuard<'_, ()> {
        lock(&self.closing)
    }

    /// Writes a line into the journal. False while the disk refuses it.
    pub fn note(&self, fact: Fact) -> bool {
        let at = self.now();
        lock(&self.journal).add(at, fact)
    }

    pub fn damaged(&self, uid: TerminalUid, index: Option<u32>) {
        self.note(Fact::Damaged { uid, index });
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
    /// When the host started, where the system says.
    pub booted: Option<Moment>,
}

impl Surroundings {
    pub fn real(clock: Clock) -> Self {
        Self {
            disk: Arc::new(Plain),
            clock,
            booted: discover::booted(),
        }
    }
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
    /// Terminals that were being recorded before this run and that the capture
    /// has not asked for yet, and when this run started.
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
        let (journal, lines) = Journal::open(root.file("journal"), around.disk.clone())?;
        let catalog = Catalog::open(
            root.file("changes"),
            around.disk.clone(),
            around.clock.clone(),
        )?;
        let whole_before = journal::whole_until(&lines);
        let store = Self {
            cx: Shared {
                root,
                disk: around.disk,
                clock: around.clock,
                rules,
                exclude: config.exclude.clone(),
                booted: around.booted,
                waiting: AtomicUsize::new(0),
                works: AtomicBool::new(true),
                closing: Mutex::default(),
                catalog: Mutex::new(catalog),
                journal: Mutex::new(journal),
            },
            tapes: Mutex::default(),
            shelving: Mutex::default(),
            forgotten: Mutex::new(journal::forgotten(&lines)),
            unseen: Mutex::default(),
            whole: Mutex::new(whole_before),
            text: Mutex::default(),
            _lock: lock,
        };
        store.tidy()?;
        Ok(store)
    }

    /// Finishes what a crash interrupted: files half written, terminals half
    /// forgotten.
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
                    let gone = if path.is_dir() {
                        fs::remove_dir_all(&path)
                    } else {
                        disk::remove(&path)
                    };
                    gone.map_err(Error::io(WHAT))?;
                }
            }
        }
        for uid in self.folders()? {
            let known = lock(&self.forgotten).contains(&uid);
            let folder = self.cx.root.terminal(uid);
            if known || !meta::has_key(&folder) {
                self.forget(uid)?;
            }
        }
        self.tidy_texts()
    }

    /// Every terminal that has a folder.
    fn folders(&self) -> Result<Vec<TerminalUid>> {
        reader::folders(&self.cx.root)
    }

    /// Starts recording: takes up unfinished segments. [`Self::compare`] does what
    /// can wait, for every second before the first event is a gap.
    pub fn begin(&self, version: &str) -> Result<()> {
        self.cx.note(Fact::Started {
            version: version.to_owned(),
        });
        lock(&self.unseen).0 = self.cx.now();
        for uid in self.folders()? {
            if live::path(&self.cx.root.terminal(uid)).exists() {
                self.tape(uid)?;
            }
        }
        Ok(())
    }

    /// Compares the list of files with what is there, and finds the terminals
    /// that somebody has to see again.
    pub fn compare(&self) -> Result<()> {
        let mut listed: HashSet<FileName> = HashSet::new();
        listed.extend(
            self.cx
                .catalog()
                .listing()
                .files()
                .map(|file| file.name.clone()),
        );
        let mut unseen = Vec::new();
        for uid in self.folders()? {
            let folder = self.cx.root.terminal(uid);
            if self
                .load_meta(uid)
                .is_some_and(|meta| !meta.ended && !meta.lost)
            {
                unseen.push(uid);
            }
            for index in meta::segments(&folder).map_err(Error::io("a terminal's folder"))? {
                if !listed.remove(&FileName::Segment { uid, index }) {
                    self.list_segment(uid, index);
                }
            }
        }
        listed.retain(|name| match name {
            FileName::Index { id } => !self.texts().has(*id),
            FileName::Segment { .. } => true,
        });
        self.cx
            .catalog()
            .change(listed.into_iter().map(Change::Gone));
        lock(&self.unseen).1 = unseen;
        Ok(())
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
            Err(Error::Recall(_)) => {
                self.cx.damaged(uid, None);
                let folder = self.cx.root.terminal(uid);
                let aside = folder.with_extension(format!("{}.damaged", self.cx.now().0));
                fs::rename(&folder, aside).map_err(Error::io("a damaged recording"))?;
                Ok(None)
            }
            loaded => loaded,
        }
    }

    fn shelve(&self, tape: Tape) -> Arc<Mutex<Tape>> {
        let uid = tape.uid;
        let tape = Arc::new(Mutex::new(tape));
        lock(&self.tapes).insert(uid, tape.clone());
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
        let shelved = self.shelve(tape);
        // After it is on the shelf: whoever forgets it looks there last.
        if lock(&self.forgotten).contains(&uid) {
            lock(&shelved).forget(&self.cx);
        }
        Ok(shelved)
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

    pub fn texts(&self) -> Texts<'_> {
        Texts::new(&self.cx)
    }

    // What time brings about.

    /// Lets events through to the disk, and closes segments. To be called every
    /// quarter of a second.
    pub fn tick(&self) {
        let now = self.cx.now();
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
        self.sync(files);
        if !over.is_empty() {
            lock(&self.tapes).retain(|uid, _| !over.contains(uid));
        }
        self.look_for_unseen(now);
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
            if unseen.1.is_empty() || now.since(unseen.0) < UNSEEN {
                return;
            }
            std::mem::take(&mut unseen.1)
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
            lock(&self.tapes).remove(&uid);
        }
    }

    /// A sign of life: brings everything to the disk, and writes into the
    /// journal until when nothing is missing.
    pub fn beat(&self) {
        let now = self.cx.now();
        let whole = self.settle(now, false);
        self.cx.note(Fact::Alive { whole });
        self.cx.catalog().change([]);
    }

    /// Everything to the disk, and until when it is all there.
    fn settle(&self, now: Moment, all: bool) -> Moment {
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

    /// The last word, once the capture has given everything. `from`: since when
    /// it has not listened any more.
    pub fn stop(&self, from: Moment) {
        let whole = self.settle(from.plus(ON_THE_WAY), true);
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
        let shelved = self.tape(uid)?.ok_or_else(no_such_terminal)?;
        let mut tape = lock(&shelved);
        if tape.over || tape.meta.ended {
            return Err(Error::refused(
                "this terminal has ended; there is nothing to pause",
            ));
        }
        act(&mut tape, &self.cx, self.cx.now())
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
                    to: tape.cursor().at,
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

    /// Bytes on the disk: listed files, and segments that are not finished.
    pub fn stored_bytes(&self) -> u64 {
        let listed: u64 = self.cx.catalog().listing().files().map(keep::size).sum();
        let open: Vec<TerminalUid> = lock(&self.tapes).keys().copied().collect();
        let live = open.into_iter().filter_map(|uid| {
            let path = live::path(&self.cx.root.terminal(uid));
            fs::metadata(path).ok().map(|found| found.len())
        });
        listed + live.sum::<u64>()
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

pub(crate) fn no_such_terminal() -> Error {
    Error::refused("no such terminal is recorded here")
}

/// A terminal that is being recorded.
#[derive(Debug, Clone)]
pub struct Open {
    pub uid: TerminalUid,
    pub record: Record,
    pub from: Moment,
    pub to: Moment,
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

    fn ended(&mut self, uid: TerminalUid) -> Result<()> {
        if let Some(tape) = self.open.remove(&uid) {
            // The rest happens at a tick if the disk does not take it now.
            lock(&tape).end(&self.store.cx);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "store/store_tests.rs"]
mod tests;
