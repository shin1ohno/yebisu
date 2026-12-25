//! What a recorder does beside recording, each on a thread of its own that lets
//! everything else on the host go first: old recordings go, closed segments
//! become searchable, and session records are taken in.

use super::complain;
use crate::{
    Error, Result,
    config::Config,
    control::{self, Desk, Progress},
    import::{self, Importer, Pace, Pass, Roots},
    journal::Fact,
    mask::Rules,
    store::{
        Store, Surroundings,
        root::{Root, home},
    },
    text::{Indexer, merge, records::Receiver},
};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Record, TerminalUid};

const TICK: Duration = Duration::from_millis(200);
/// Looking for what is too old.
const KEEP: Duration = Duration::from_secs(600);
/// Looking for segments that are not searchable yet, and for files to merge.
const FEED: Duration = Duration::from_secs(5);
const MERGE: Duration = Duration::from_secs(60);
/// Segments taken into the search index before somebody else can have a turn.
const TEXTS: usize = 4;
/// Looking for new session records, and the first time after a start.
const IMPORT: Duration = Duration::from_secs(300);
const IMPORT_FIRST: Duration = Duration::from_secs(20);
/// What one pass of the import reads, and how long it rests for each second of
/// work: the past of a year may take an evening.
const GENTLE: Pace = Pace {
    bytes: 8 << 20,
    rest: 3.0,
};
/// The same when somebody waits for it.
const ASKED: Pace = Pace {
    bytes: 32 << 20,
    rest: 0.0,
};

/// Says what went wrong. What stays wrong is said once, not every few seconds.
#[derive(Default)]
struct Teller(BTreeMap<&'static str, Option<String>>);

impl Teller {
    fn tell(&mut self, what: &'static str, result: Result<()>) {
        let why = result.err().map(|error| error.to_string());
        if let Some(why) = &why
            && self
                .0
                .get(what)
                .is_none_or(|last| last.as_ref() != Some(why))
        {
            complain(&format!("{what}: {why}"));
        }
        self.0.insert(what, why);
    }
}

/// Finishes what the last run left, and removes what is too old. `is_ready` is
/// set once the recordings were looked through.
pub fn keep_house(store: &Store, config: &Config, is_ready: &AtomicBool, stop: &AtomicBool) {
    let mut teller = Teller::default();
    teller.tell("looking through the recordings", store.compare());
    is_ready.store(true, Ordering::Release);
    let mut next = Instant::now() + Duration::from_secs(60);
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(TICK);
        if next <= Instant::now() {
            next = Instant::now() + KEEP;
            teller.tell("removing old recordings", store.keep(config));
        }
    }
}

/// Makes closed segments searchable, and takes forgotten text out of the index.
pub fn index(store: &Store, is_ready: &AtomicBool, stop: &AtomicBool) {
    import::lower_priority();
    let mut teller = Teller::default();
    let mut feed = Instant::now();
    let mut merge = Instant::now() + MERGE;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(TICK);
        if !is_ready.load(Ordering::Acquire) {
            continue;
        }
        // Somebody may be waiting for this.
        teller.tell("a forgotten recording", store.finish_forgetting());
        if feed <= Instant::now() {
            let fed = store.feed_text(TEXTS);
            // More is waiting: go on at once.
            if !matches!(fed, Ok(TEXTS)) {
                feed = Instant::now() + FEED;
            }
            teller.tell("the search index", fed.map(drop));
        } else if merge <= Instant::now() {
            let merged = merge::merge(store);
            if !matches!(merged, Ok(true)) {
                merge = Instant::now() + MERGE;
            }
            teller.tell("merging the search index", merged.map(drop));
        }
    }
}

/// Takes in session records: all the time if the settings allow it, and once
/// whenever somebody asks.
pub fn take_in(store: &Store, config: &Config, rules: &Rules, desk: &Desk, stop: &AtomicBool) {
    import::lower_priority();
    let mut teller = Teller::default();
    let mut next = Instant::now() + IMPORT_FIRST;
    let mut reading: Option<Reading> = None;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(TICK);
        let asked = desk.is_asked.load(Ordering::Relaxed);
        if !asked && !(config.import && next <= Instant::now()) {
            continue;
        }
        let mut read = || {
            let reading = match &mut reading {
                Some(reading) => reading,
                None => reading.insert(Reading::open(store.root())?),
            };
            reading.pass(store, config, rules, if asked { ASKED } else { GENTLE })
        };
        let read = read();
        let more = matches!(read, Ok(true));
        let mut progress = desk.progress.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reading) = &reading {
            progress.clone_from(&reading.progress);
        }
        progress.is_running = more;
        progress.problem = read.as_ref().err().map(Error::to_string);
        drop(progress);
        if !more {
            desk.is_asked.store(false, Ordering::Relaxed);
            next = Instant::now() + IMPORT;
            if let Some(reading) = &mut reading {
                reading.progress = Progress::default();
            }
            if !config.import {
                // Another process may want to.
                reading = None;
            }
        }
        teller.tell("session records", read.map(drop));
    }
}

/// The session records of this host while they are read.
struct Reading {
    importer: Importer,
    /// Forgotten records that the importer knows of.
    told: HashSet<TerminalUid>,
    progress: Progress,
    /// What the journal says could not be taken in.
    said: (u64, u64, u64),
}

impl Reading {
    fn open(root: &Root) -> Result<Self> {
        Ok(Self {
            importer: Importer::open(root.host(), roots(), &root.file("import"))?,
            told: HashSet::new(),
            progress: Progress::default(),
            said: (0, 0, 0),
        })
    }

    /// Reads some of what is new. Returns whether there is more.
    fn pass(&mut self, store: &Store, config: &Config, rules: &Rules, pace: Pace) -> Result<bool> {
        for uid in store.forgotten() {
            if self.told.insert(uid) {
                self.importer.forget(uid)?;
            }
        }
        let mut receiver = Receiver::new(store, &config.exclude)?;
        let pass = self.importer.pass(rules, &mut receiver, pace)?;
        add(&mut self.progress, &pass);
        let missed = (pass.unseen, pass.lost, pass.unreadable);
        if !pass.more && missed != self.said && missed != (0, 0, 0) {
            self.said = missed;
            store.note(Fact::NotImported {
                unseen: pass.unseen,
                lost: pass.lost,
                unreadable: pass.unreadable,
            });
        }
        Ok(pass.more)
    }
}

fn add(progress: &mut Progress, pass: &Pass) {
    // These are of all there is, the others of what this pass did.
    progress.files = pass.files;
    progress.unseen = pass.unseen;
    progress.unreadable = pass.unreadable;
    progress.read += pass.read;
    progress.lines += pass.lines;
    progress.text += pass.text;
    progress.unwanted += pass.unwanted;
    progress.lost += pass.lost;
}

fn roots() -> Roots {
    let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from);
    Roots::of_home(&home(), codex.filter(|path| path.is_absolute()))
}

/// The import without a recorder: this process is the one that writes.
pub fn import_alone(root: Root) -> Result<Progress> {
    let config = Config::load(&root)?;
    let rules = Arc::new(Rules::load(root.mask_key())?);
    let lock = root.lock_soon()?;
    let around = Surroundings::real(Arc::new(control::now));
    let store = Store::open(root, lock, &config, rules.clone(), around)?;
    store.set_text_sink(Box::new(Indexer::default()));
    let mut reading = Reading::open(store.root())?;
    while reading.pass(&store, &config, &rules, ASKED)? {}
    while merge::merge(&store)? {}
    Ok(reading.progress)
}

/// Reads all session records and keeps nothing: what an import would take in.
pub fn count_records(root: &Root) -> Result<Progress> {
    let config = Config::load(root)?;
    let rules = Rules::load(root.mask_key())?;
    let folder = std::env::temp_dir().join(format!("yebisu-recorder-{}", std::process::id()));
    crate::store::disk::new_folder(&folder).map_err(Error::io("a temporary folder"))?;
    let count = || {
        let mut importer = Importer::open(root.host(), roots(), &folder.join("import"))?;
        let mut progress = Progress::default();
        loop {
            let pass = importer.pass(&rules, &mut Nowhere(&config), ASKED)?;
            add(&mut progress, &pass);
            if !pass.more {
                return Ok(progress);
            }
        }
    };
    let counted = count();
    // It holds nothing but digests and masked names.
    let _ = std::fs::remove_dir_all(&folder);
    counted
}

/// Wants what the recorder wants, and keeps nothing.
struct Nowhere<'a>(&'a Config);

impl import::Sink for Nowhere<'_> {
    fn wants(&mut self, record: &Record, directory: Option<&str>) -> bool {
        crate::text::records::is_wanted(&self.0.exclude, record, directory)
    }
    fn begin(&mut self, _: TerminalUid, _: &Record, _: u64) {}
    fn record(&mut self, _: TerminalUid, _: &Record) {}
    fn line(&mut self, _: import::Voice, _: yebisu_recall::extract::Line) {}
    fn fact(&mut self, _: import::Fact) {}
    fn forget(&mut self, _: TerminalUid) {}
    fn keep(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
