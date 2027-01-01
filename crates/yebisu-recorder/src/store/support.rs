//! What the tests of the store share: a host of their own, with a clock and a
//! disk that do as they are told.

use super::{
    Closed, Cover, Disk, Store, Surroundings, TextFile, TextSink, Texts,
    reader::Reader,
    root::Root,
    verify::{Checked, verify},
};
use crate::{
    capture::{Clock, Known, Sink},
    config::Config,
    mask::Rules,
};
use std::{
    cell::Cell,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
};
use tempfile::TempDir;
use yebisu_recall::{
    model::{Entry, Event, Gap, GapCause, Moment, PaintReason, Record, TerminalUid},
    segment::Segment,
};

pub fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

pub fn some<T>(value: Option<T>) -> T {
    value.unwrap_or_else(|| panic!("nothing there"))
}

thread_local! {
    /// Changes of files that this thread may still make before it is killed.
    static STEPS: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Panics when the steps are used up. Nothing is written after that, for whatever
/// cleans up after an error does not see a panic.
pub fn step() {
    if let Some(left) = STEPS.get() {
        assert!(left > 0, "killed");
        STEPS.set(Some(left - 1));
    }
}

/// Runs `act` and kills it before a change of a file. True when it got to its end.
pub fn kill_after(steps: u32, act: impl FnOnce()) -> bool {
    STEPS.set(Some(steps));
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(act)).is_ok();
    STEPS.set(None);
    done
}

/// A disk with room for so many more bytes. What does not fit is written in part,
/// as real disks do.
pub struct Faulty {
    room: AtomicI64,
}

impl Faulty {
    pub fn fill(&self, room: i64) {
        self.room.store(room, Ordering::Relaxed);
    }

    pub fn free(&self) {
        self.fill(i64::MAX);
    }
}

impl Disk for Faulty {
    fn write(&self, mut file: &File, bytes: &[u8]) -> io::Result<()> {
        step();
        if STEPS.get() == Some(0) {
            // The kill comes in the middle.
            file.write_all(&bytes[..bytes.len() / 2])?;
        }
        step();
        let len = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        let room = self.room.load(Ordering::Relaxed);
        self.room.store((room - len).max(0), Ordering::Relaxed);
        if room >= len {
            return file.write_all(bytes);
        }
        file.write_all(&bytes[..usize::try_from(room).unwrap_or(0)])?;
        Err(ErrorKind::StorageFull.into())
    }
}

pub struct Bench {
    folder: TempDir,
    clock: Arc<AtomicU64>,
    steady: Arc<AtomicU64>,
    pub disk: Arc<Faulty>,
    pub config: Config,
    pub booted: Option<Moment>,
}

pub const START: u64 = 1_800_000_000_000;

impl Bench {
    pub fn new() -> Self {
        let folder = ok(TempDir::new());
        ok(Root::create(&folder.path().join("root")));
        Self {
            folder,
            clock: Arc::new(AtomicU64::new(START)),
            steady: Arc::new(AtomicU64::new(1_000)),
            disk: Arc::new(Faulty {
                room: AtomicI64::new(i64::MAX),
            }),
            config: Config::default(),
            booted: None,
        }
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().join("root")
    }

    /// Every file as it is now, to come back to.
    pub fn picture(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(folder: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
            for path in ok(fs::read_dir(folder)).map(|entry| ok(entry).path()) {
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    let bytes = ok(fs::read(&path));
                    found.push((path, bytes));
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.path(), &mut found);
        found
    }

    pub fn restore(&self, picture: &[(PathBuf, Vec<u8>)]) {
        ok(fs::remove_dir_all(self.path()));
        for (path, bytes) in picture {
            ok(fs::create_dir_all(some(path.parent())));
            ok(fs::write(path, bytes));
        }
    }

    pub fn root(&self) -> Root {
        ok(Root::open(&self.path()))
    }

    pub fn now(&self) -> Moment {
        Moment(self.clock.load(Ordering::Relaxed))
    }

    /// Sets the wall clock, as its owner or the network does. No time passes.
    pub fn set_clock(&self, at: u64) {
        self.clock.store(at, Ordering::Relaxed);
    }

    pub fn pass(&self, ms: u64) -> Moment {
        self.steady.fetch_add(ms, Ordering::Relaxed);
        Moment(self.clock.fetch_add(ms, Ordering::Relaxed) + ms)
    }

    /// The store of a recorder that starts now.
    pub fn store(&self) -> Arc<Store> {
        self.start(None)
    }

    /// The same with somebody who makes index files.
    pub fn store_with(&self, sink: Words) -> Arc<Store> {
        self.start(Some(Box::new(sink)))
    }

    /// The same with the real index.
    pub fn indexed(&self) -> Arc<Store> {
        self.start(Some(Box::<crate::text::Indexer>::default()))
    }

    fn start(&self, sink: Option<Box<dyn TextSink>>) -> Arc<Store> {
        let store = self.stopped();
        if let Some(sink) = sink {
            store.set_text_sink(sink);
        }
        ok(store.begin("test"));
        ok(store.compare());
        Arc::new(store)
    }

    /// The store of a command while no recorder runs.
    pub fn stopped(&self) -> Store {
        self.stopped_on(self.disk.clone())
    }

    pub fn stopped_on(&self, disk: Arc<dyn Disk>) -> Store {
        let clock = |of: &Arc<AtomicU64>| -> Clock {
            let of = of.clone();
            Arc::new(move || Moment(of.load(Ordering::Relaxed)))
        };
        let root = self.root();
        let lock = ok(root.lock_soon());
        let around = Surroundings {
            disk,
            clock: clock(&self.clock),
            steady: clock(&self.steady),
            booted: self.booted,
        };
        ok(Store::open(root, lock, &self.config, rules(), around))
    }

    pub fn reader(&self) -> Reader {
        Reader::new(self.root())
    }

    pub fn check(&self) -> Vec<Checked> {
        let mut found = Vec::new();
        ok(verify(&mut self.reader(), &mut |checked| {
            found.push(checked.clone())
        }));
        found
    }

    /// Every problem that `verify` finds.
    pub fn problems(&self) -> Vec<String> {
        self.check()
            .into_iter()
            .flat_map(|checked| checked.problems)
            .collect()
    }

    /// Everything recorded of a terminal, segment by segment.
    pub fn segments(&self, uid: TerminalUid) -> Vec<Segment> {
        let terminal = some(ok(self.reader().terminal(uid)));
        let closed = terminal
            .segments
            .iter()
            .map(|index| ok(terminal.segment(*index)));
        let mut plain: Vec<Vec<u8>> = closed.collect();
        plain.extend(ok(terminal.unfinished()).map(|(_, plain)| plain));
        plain
            .iter()
            .map(|plain| ok(Segment::decode(plain)))
            .collect()
    }

    pub fn entries(&self, uid: TerminalUid) -> Vec<Entry> {
        let segments = self.segments(uid);
        let entries = segments
            .iter()
            .flat_map(|segment| segment.entries().collect::<Vec<_>>());
        entries.map(|entry| some(ok(entry).known())).collect()
    }

    pub fn gaps(&self, uid: TerminalUid) -> Vec<Gap> {
        let entries = self.entries(uid).into_iter();
        let gaps = entries.filter_map(|entry| match entry.event {
            Event::Gap(gap) => Some(gap),
            _ => None,
        });
        gaps.collect()
    }

    /// What the program printed, as recorded.
    pub fn output(&self, uid: TerminalUid) -> String {
        let entries = self.entries(uid).into_iter();
        let bytes: Vec<u8> = entries
            .filter_map(|entry| match entry.event {
                Event::Output(bytes) => Some(bytes),
                _ => None,
            })
            .flatten()
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Whether `text` can be read anywhere in the files, as it is.
    pub fn is_readable(&self, text: &[u8]) -> bool {
        let files = self.picture();
        let mut windows = files
            .iter()
            .flat_map(|(_, bytes)| bytes.windows(text.len()));
        windows.any(|window| window == text)
    }
}

fn rules() -> Arc<Rules> {
    static RULES: OnceLock<Arc<Rules>> = OnceLock::new();
    RULES
        .get_or_init(|| Arc::new(ok(Rules::load(b"a key for tests"))))
        .clone()
}

/// Keeps text by terminal: nine times the first byte of its identity for every
/// segment. It can refuse one of them.
#[derive(Default)]
pub struct Words {
    pub refuses: Option<(TerminalUid, u32)>,
}

impl TextSink for Words {
    fn closed(&mut self, closed: &Closed<'_>, texts: &Texts<'_>) -> crate::Result<()> {
        let head = closed.segment.head();
        if self.refuses == Some((head.uid, head.index)) {
            return Err(crate::Error::NotKept);
        }
        let cover = Cover {
            segments: Some((head.index, head.index)),
            ..Cover::new(head.uid)
        };
        let content = [head.uid.0[0]; 9];
        let span = (head.first.at, head.last.at);
        texts.put(span, vec![cover], &content, Vec::new()).map(drop)
    }

    fn without(&mut self, uids: &[TerminalUid], file: TextFile) -> crate::Result<Option<Vec<u8>>> {
        let mut rest = file.read_all()?;
        rest.retain(|byte| uids.iter().all(|uid| *byte != uid.0[0]));
        Ok((!rest.is_empty()).then_some(rest))
    }
}

/// Puts the text of all index files into one, as an index does.
pub fn merge(store: &Store) -> u64 {
    let texts = ok(store.texts().list());
    let covers = texts.iter().flat_map(|info| info.covers.clone()).collect();
    let content = texts
        .iter()
        .flat_map(|info| ok(store.texts().read(info.id)));
    let content: Vec<u8> = content.collect();
    let ids = texts.iter().map(|info| info.id).collect();
    ok(store
        .texts()
        .put((Moment(1), Moment(2)), covers, &content, ids))
}

pub fn uid(number: u8) -> TerminalUid {
    TerminalUid([number; 16])
}

pub fn record(address: &str) -> Record {
    Record {
        session: "default".to_owned(),
        core: "core".to_owned(),
        address: address.to_owned(),
        created: Moment(START),
        cwd: "/home/somebody/project".to_owned(),
        cols: 40,
        rows: 5,
        ..Record::default()
    }
}

/// A capture that follows one terminal.
pub struct Hand<'a> {
    pub bench: &'a Bench,
    pub sink: Box<dyn Sink>,
    pub uid: TerminalUid,
    /// How far its moments are ahead of the clock, which was set back.
    pub ahead: u64,
}

impl<'a> Hand<'a> {
    pub fn new(bench: &'a Bench, store: &Arc<Store>, uid: TerminalUid) -> Self {
        let mut sinks = store.sinks();
        Self {
            bench,
            sink: ok(sinks("default")),
            uid,
            ahead: 0,
        }
    }

    fn now(&self) -> Moment {
        self.bench.now().plus(self.ahead)
    }

    pub fn give(&mut self, event: Event) -> crate::Result<()> {
        self.sink.append(self.uid, self.now(), event)
    }

    /// As the capture does with a terminal it has not followed yet. Returns what
    /// was known of it.
    pub fn begin(&mut self) -> Option<Known> {
        let known = ok(self.sink.known(self.uid));
        let record = record(&format!("t{}", self.uid.0[0]));
        let (cols, rows) = (record.cols, record.rows);
        ok(self.give(Event::Record(Box::new(record))));
        ok(self.give(Event::Size { cols, rows }));
        let now = self.now();
        let (reason, gap) = match &known {
            None => (PaintReason::Attached, None),
            Some(known) => {
                let gap = Gap {
                    cause: GapCause::RecorderDown,
                    from: known.at.min(now),
                    to: now,
                    lines: None,
                };
                (PaintReason::AttachedAgain, Some(gap))
            }
        };
        if let Some(gap) = gap {
            ok(self.give(Event::Gap(gap)));
        }
        ok(self.give(Event::Paint {
            reason,
            bytes: b"$ ".to_vec(),
        }));
        known
    }

    pub fn print(&mut self, text: &str) {
        ok(self.try_print(text));
    }

    pub fn try_print(&mut self, text: &str) -> crate::Result<()> {
        self.bench.pass(10);
        self.give(Event::Output(text.as_bytes().to_vec()))
    }

    pub fn end(&mut self) {
        ok(self.give(Event::Ended {
            code: Some(0),
            signal: None,
            reason: "exited".to_owned(),
        }));
        ok(self.sink.ended(self.uid));
    }
}
