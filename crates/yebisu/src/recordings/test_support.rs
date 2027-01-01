//! A host that serves real segments over a real socket, a Keychain in memory,
//! and a disk that can end the process between any two of its operations.
use super::{
    Recordings,
    shared::{PATIENCE, Parts, RELIST, lock},
    store::{
        LIMIT, Store,
        disk::{Disk, System},
        vault::{Refused, Vault},
    },
    sync::link::{Broken, Connector, Link, SLICE},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read as _, Write as _},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::{
    event_code::Cursor,
    extract::{self, Extractor},
    index::{self, IndexFile},
    model::{Entry, Event, HostId, Moment, Origin, PaintReason, Place, Record, TerminalUid},
    screen::Screen,
    sealed::Key,
    segment::{Builder, Segment, digest},
    sync::{
        self, Action, Ask, Called, Change, FileInfo, FileName, Frames, Health, Kind, Refusal, Tell,
    },
};

pub(crate) const HOST: HostId = HostId([7; 16]);
pub(crate) const TARGET: &str = "me@host";

#[track_caller]
pub(crate) fn ok<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error:?}"))
}

#[track_caller]
pub(crate) fn some<T>(value: Option<T>) -> T {
    value.unwrap_or_else(|| panic!("nothing"))
}

pub(crate) fn uid(number: u8) -> TerminalUid {
    TerminalUid([number; 16])
}

/// Closes the app and waits until its last worker has ended.
pub(crate) fn end(recordings: Recordings) {
    let shared = Arc::downgrade(&recordings.shared);
    drop(recordings);
    until("every worker has ended", || shared.upgrade().is_none());
}

/// The store of an app that has opened it.
pub(crate) fn store_of(recordings: &Recordings) -> Arc<Store> {
    some(recordings.shared.store())
}

/// Nothing of a terminal is in the memory of the search.
pub(crate) fn holds_nothing_of(recordings: &Recordings, uid: TerminalUid) -> bool {
    recordings.shared.hunt.library.holds_nothing_of(uid)
}

/// Waits until `check` holds.
pub(crate) fn until(what: &str, mut check: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < end, "waited in vain until {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// An empty folder that goes with the test.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("yebisu-rec-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        ok(fs::create_dir_all(&path));
        Self(path)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Every file below, with its size.
    pub(crate) fn files(&self) -> BTreeMap<String, u64> {
        fn walk(folder: &Path, root: &Path, found: &mut BTreeMap<String, u64>) {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, found);
                } else if let Ok(name) = path.strip_prefix(root) {
                    let len = entry.metadata().map_or(0, |of| of.len());
                    found.insert(name.to_string_lossy().into_owned(), len);
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(&self.0, &self.0, &mut found);
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
pub(crate) struct Memory {
    pub(crate) key: Mutex<Option<Key>>,
    pub(crate) refuses: Mutex<Option<Refused>>,
}

impl Vault for Memory {
    fn read(&self) -> Result<Option<Key>, Refused> {
        match *lock(&self.refuses) {
            Some(refused) => Err(refused),
            None => Ok(lock(&self.key).clone()),
        }
    }

    fn save(&self, key: &Key) -> Result<(), Refused> {
        *lock(&self.key) = Some(key.clone());
        Ok(())
    }
}

/// The real disk until operation `dies_at`; from there on every operation fails,
/// as if the process had ended. What was written and not synced is then cut in
/// the middle, as a crash of the iPad leaves it.
pub(crate) struct Mortal {
    pub(crate) steps: AtomicUsize,
    dies_at: AtomicUsize,
    loose: Mutex<BTreeSet<PathBuf>>,
}

impl Mortal {
    pub(crate) fn new(dies_at: usize) -> Self {
        Self {
            steps: AtomicUsize::new(0),
            dies_at: AtomicUsize::new(dies_at),
            loose: Mutex::default(),
        }
    }

    /// Lets `steps` more operations succeed.
    pub(crate) fn die_in(&self, steps: usize) {
        let now = self.steps.load(Ordering::Acquire);
        self.dies_at.store(now + steps, Ordering::Release);
    }

    /// The disk was only full, and has room again.
    pub(crate) fn revive(&self) {
        self.dies_at.store(usize::MAX, Ordering::Release);
    }

    pub(crate) fn is_dead(&self) -> bool {
        self.steps.load(Ordering::Acquire) > self.dies_at.load(Ordering::Acquire)
    }

    fn step(&self) -> io::Result<()> {
        let step = self.steps.fetch_add(1, Ordering::AcqRel);
        if step < self.dies_at.load(Ordering::Acquire) {
            return Ok(());
        }
        for path in std::mem::take(&mut *lock(&self.loose)) {
            if let Ok(file) = File::options().write(true).open(&path) {
                let len = file.metadata().map_or(0, |of| of.len());
                file.set_len(len / 2)?;
            }
        }
        Err(io::Error::other("the process is dead"))
    }
}

impl Disk for Mortal {
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        // Even the step that fails may have written a part.
        let _ = System.write(path, &bytes[..bytes.len() / 3]);
        self.step()?;
        lock(&self.loose).insert(path.to_owned());
        System.write(path, bytes)
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        lock(&self.loose).remove(path);
        System.sync(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        let mut loose = lock(&self.loose);
        if loose.remove(from) {
            loose.insert(to.to_owned());
        }
        System.rename(from, to)
    }

    fn sync_folder(&self, folder: &Path) -> io::Result<()> {
        self.step()?;
        System.sync_folder(folder)
    }

    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        self.step()?;
        System.create_folder(folder)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        System.remove_file(path)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        self.step()?;
        // A kill in the middle leaves some of it.
        System.remove_folder(folder)
    }

    fn free(&self, folder: &Path) -> io::Result<u64> {
        System.free(folder)
    }
}

/// A disk with room for so many bytes, which can say that it has more.
pub(crate) struct Small {
    files: Mutex<BTreeMap<PathBuf, usize>>,
    room: usize,
    /// What it says besides.
    pub(crate) lies: AtomicUsize,
}

impl Small {
    pub(crate) fn new(room: usize) -> Self {
        Self {
            files: Mutex::default(),
            room,
            lies: AtomicUsize::new(0),
        }
    }

    pub(crate) fn used(&self) -> usize {
        lock(&self.files).values().sum()
    }
}

impl Disk for Small {
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut files = lock(&self.files);
        files.remove(path);
        if files.values().sum::<usize>() + bytes.len() > self.room {
            return Err(io::ErrorKind::StorageFull.into());
        }
        files.insert(path.to_owned(), bytes.len());
        System.write(path, bytes)
    }

    fn sync(&self, path: &Path) -> io::Result<()> {
        System.sync(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut files = lock(&self.files);
        if let Some(len) = files.remove(from) {
            files.insert(to.to_owned(), len);
        }
        System.rename(from, to)
    }

    fn sync_folder(&self, folder: &Path) -> io::Result<()> {
        System.sync_folder(folder)
    }

    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        System.create_folder(folder)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        lock(&self.files).remove(path);
        System.remove_file(path)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        lock(&self.files).retain(|path, _| !path.starts_with(folder));
        System.remove_folder(folder)
    }

    fn free(&self, _: &Path) -> io::Result<u64> {
        let left = self.room.saturating_sub(self.used());
        Ok((left + self.lies.load(Ordering::Acquire)) as u64)
    }
}

/// Bytes on their way out, changed by a test: `None` ends the line.
type Twist = dyn Fn(&Ask, Vec<u8>) -> Option<Vec<u8>> + Send + Sync;

/// A recorder with files in memory.
pub(crate) struct Host {
    pub(crate) id: HostId,
    inner: Mutex<Inner>,
    pub(crate) asked: Mutex<Vec<Ask>>,
    pub(crate) now: Moment,
    pub(crate) twist: Mutex<Option<Box<Twist>>>,
    pub(crate) lines: AtomicUsize,
    pub(crate) paused: Mutex<BTreeSet<TerminalUid>>,
    pub(crate) report_takes: Mutex<Duration>,
}

#[derive(Default)]
struct Inner {
    files: BTreeMap<FileName, (FileInfo, Vec<u8>)>,
    /// With their numbers. Those of a forgotten terminal leave the list.
    changes: Vec<(u64, Change)>,
    /// The number of the last change, and of the last one before the first.
    last: u64,
    start: u64,
    report: Option<serde_json::Value>,
    /// What it says to everyone who learns of an index file.
    named: Vec<Called>,
}

impl Inner {
    fn change(&mut self, change: Change) {
        self.last += 1;
        self.changes.push((self.last, change));
    }

    fn indexes(&self) -> Vec<(u64, Vec<u8>)> {
        let files = self.files.iter();
        let texts = files.filter_map(|(name, (_, bytes))| match name {
            FileName::Index { id } => Some((*id, bytes.clone())),
            FileName::Segment { .. } => None,
        });
        texts.collect()
    }

    fn add_index(&mut self, bytes: Vec<u8>) -> u64 {
        let (from, to) = some(ok(IndexFile::open(bytes.as_slice())).span());
        // Numbers are never used twice.
        let id = self.last + 1;
        let info = FileInfo {
            name: FileName::Index { id },
            len: bytes.len() as u64,
            sha256: digest(&bytes),
            from,
            to,
        };
        self.change(Change::Added(info.clone()));
        self.files.insert(info.name.clone(), (info, bytes));
        id
    }
}

impl Host {
    pub(crate) fn new(id: HostId, now: Moment) -> Arc<Self> {
        Arc::new(Self {
            id,
            inner: Mutex::default(),
            asked: Mutex::default(),
            now,
            twist: Mutex::default(),
            lines: AtomicUsize::new(0),
            paused: Mutex::default(),
            report_takes: Mutex::default(),
        })
    }

    pub(crate) fn add(&self, name: FileName, bytes: Vec<u8>, from: Moment, to: Moment) {
        let info = FileInfo {
            name: name.clone(),
            len: bytes.len() as u64,
            sha256: digest(&bytes),
            from,
            to,
        };
        let mut inner = lock(&self.inner);
        inner.change(Change::Added(info.clone()));
        inner.files.insert(name, (info, bytes));
    }

    pub(crate) fn add_segments(&self, uid: TerminalUid, segments: &[Made]) {
        for (index, made) in (0..).zip(segments) {
            let name = FileName::Segment { uid, index };
            self.add(name, made.bytes.clone(), made.from, made.to);
        }
    }

    pub(crate) fn gone(&self, name: &FileName) {
        let mut inner = lock(&self.inner);
        inner.files.remove(name);
        inner.change(Change::Gone(name.clone()));
    }

    pub(crate) fn name(&self, called: Called) {
        lock(&self.inner).named.push(called);
    }

    /// Writes the text of closed segments into an index file, as the recorder
    /// does, in place of the files `replaces`. Returns its number.
    pub(crate) fn index(&self, lines: &[(Origin, Vec<extract::Line>)], replaces: &[u64]) -> u64 {
        let mut builder = ok(index::Builder::new());
        for (origin, lines) in lines {
            for line in lines {
                ok(builder.push(*origin, line));
            }
        }
        let bytes = ok(builder.finish());
        let id = lock(&self.inner).add_index(bytes);
        for id in replaces {
            self.gone(&FileName::Index { id: *id });
        }
        id
    }

    /// Every index file is written anew without the terminal, then its segments
    /// go and the list says so.
    pub(crate) fn forget(&self, uid: TerminalUid) {
        let mut inner = lock(&self.inner);
        for (old, bytes) in inner.indexes() {
            // Some tests have files here that nobody reads.
            let Ok(file) = IndexFile::open(bytes) else {
                continue;
            };
            if file.streams().iter().all(|stream| stream.uid != uid) {
                continue;
            }
            if let Some(rest) = ok(index::rewrite(&[file], |stream| stream.uid != uid)) {
                inner.add_index(rest);
            }
            let old = FileName::Index { id: old };
            inner.files.remove(&old);
            inner.change(Change::Gone(old));
        }
        let of =
            |name: &FileName| matches!(name, FileName::Segment { uid: one, .. } if *one == uid);
        inner.files.retain(|name, _| !of(name));
        inner
            .changes
            .retain(|(_, change)| !matches!(change, Change::Added(info) if of(&info.name)));
        inner.change(Change::Forgotten(uid));
    }

    /// The recorder was set up anew: no cursor is known any more.
    pub(crate) fn begin_anew(&self) {
        let mut inner = lock(&self.inner);
        inner.last += 1_000_000;
        inner.start = inner.last;
        inner.changes.clear();
        let files: Vec<_> = inner.files.values().map(|(info, _)| info.clone()).collect();
        files
            .into_iter()
            .for_each(|info| inner.change(Change::Added(info)));
    }

    pub(crate) fn set_report(&self, report: serde_json::Value) {
        lock(&self.inner).report = Some(report);
    }

    pub(crate) fn set_no_report(&self) {
        lock(&self.inner).report = None;
    }

    pub(crate) fn names(&self) -> Vec<FileName> {
        lock(&self.inner).files.keys().cloned().collect()
    }

    pub(crate) fn count(&self, of: impl Fn(&Ask) -> bool) -> usize {
        lock(&self.asked).iter().filter(|ask| of(ask)).count()
    }

    fn tell(&self, ask: &Ask) -> Vec<u8> {
        let refused = |why| Tell::Refused { why };
        let paused: Vec<TerminalUid> = lock(&self.paused).iter().copied().collect();
        let answer = match ask {
            Ask::Hello { .. } => Tell::Hello {
                version: sync::VERSION,
                host: self.id,
                name: "fake".into(),
                recorder: "0".into(),
                now: self.now,
                health: Health {
                    recording: true,
                    paused: paused.len() as u32,
                    paused_terminals: paused,
                    ..Health::default()
                },
            },
            Ask::Report { .. } => match &lock(&self.inner).report {
                Some(report) => Tell::Report(report.clone()),
                None => refused(Refusal::Unavailable),
            },
            Ask::List { after } => {
                let inner = lock(&self.inner);
                let known = after.is_none_or(|after| (inner.start..=inner.last).contains(&after));
                let after = after.filter(|_| known).unwrap_or(inner.start);
                let mut new = inner.changes.iter().filter(|(number, _)| *number > after);
                // Small pages, so that a list has several.
                let page: Vec<_> = new.by_ref().take(5).cloned().collect();
                let more = new.next().is_some();
                let next = page
                    .last()
                    .filter(|_| more)
                    .map_or(inner.last, |(number, _)| *number);
                let changes = page.into_iter().map(|(_, change)| change);
                let changes: Vec<_> = changes.collect();
                let is_text = |change: &Change| match change {
                    Change::Added(info) => matches!(info.name, FileName::Index { .. }),
                    _ => false,
                };
                Tell::Changes {
                    named: match changes.iter().any(is_text) {
                        true => inner.named.clone(),
                        false => Vec::new(),
                    },
                    changes,
                    next,
                    more,
                    reset: !known,
                }
            }
            Ask::Get { name, offset, len } => {
                let inner = lock(&self.inner);
                let part = inner.files.get(name).and_then(|(_, bytes)| {
                    bytes.get(*offset as usize..(offset + u64::from(*len)) as usize)
                });
                match part {
                    Some(part) => return ok(sync::frame(Kind::Data, part)),
                    None => refused(Refusal::NotFound),
                }
            }
            Ask::Control { action, uid } => {
                let known = lock(&self.inner)
                    .files
                    .keys()
                    .any(|name| matches!(name, FileName::Segment { uid: one, .. } if one == uid));
                match action {
                    Action::Forget if known => self.forget(*uid),
                    Action::Pause if known => drop(lock(&self.paused).insert(*uid)),
                    _ => drop(lock(&self.paused).remove(uid)),
                }
                if known {
                    Tell::Controlled {
                        uid: *uid,
                        action: *action,
                    }
                } else {
                    refused(Refusal::NotFound)
                }
            }
        };
        ok(sync::tell(&answer))
    }

    fn serve(self: Arc<Self>, mut stream: UnixStream) {
        let mut frames = Frames::default();
        let mut buffer = vec![0; 64 << 10];
        loop {
            while let Ok(Some((_, payload))) = frames.next_frame() {
                let ask = ok(sync::read_ask(&payload));
                lock(&self.asked).push(ask.clone());
                if matches!(ask, Ask::Report { .. }) {
                    let takes = *lock(&self.report_takes);
                    thread::sleep(takes);
                }
                let mut answer = Some(self.tell(&ask));
                if let Some(twist) = &*lock(&self.twist) {
                    answer = answer.and_then(|answer| twist(&ask, answer));
                }
                let Some(answer) = answer else { return };
                if stream.write_all(&answer).is_err() {
                    return;
                }
            }
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(count) => frames.push(&buffer[..count]),
            }
        }
    }
}

pub(crate) struct Line {
    pub(crate) stream: UnixStream,
    pub(crate) broken: Broken,
}

impl Link for Line {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buffer)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes)
    }

    fn broken(&mut self) -> Broken {
        self.broken
    }

    fn stop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    fn end(self: Box<Self>) {}
}

#[derive(Default)]
pub(crate) struct Net {
    pub(crate) hosts: Mutex<BTreeMap<String, Result<Arc<Host>, Broken>>>,
    pub(crate) saved: Mutex<Option<Vec<String>>>,
    pub(crate) revision: AtomicU64,
    pub(crate) dials: Mutex<Vec<String>>,
}

impl Connector for Net {
    fn revisions(&self) -> Option<(u64, u64)> {
        Some((self.revision.load(Ordering::Acquire), 0))
    }

    fn saved(&self) -> Option<Vec<String>> {
        lock(&self.saved).clone()
    }

    fn connect(&self, target: &str) -> Result<Box<dyn Link>, Broken> {
        lock(&self.dials).push(target.to_owned());
        let host = lock(&self.hosts).get(target).cloned();
        let host = host.unwrap_or(Err(Broken::Unreachable))?;
        let (ours, theirs) = ok(UnixStream::pair());
        ok(ours.set_read_timeout(Some(SLICE)));
        ok(ours.set_write_timeout(Some(Duration::from_secs(5))));
        host.lines.fetch_add(1, Ordering::AcqRel);
        thread::spawn(move || {
            Arc::clone(&host).serve(theirs);
            host.lines.fetch_sub(1, Ordering::AcqRel);
        });
        Ok(Box::new(Line {
            stream: ours,
            broken: Broken::Unreachable,
        }))
    }
}

/// An iPad with a folder, a Keychain and a network.
pub(crate) struct Pad {
    pub(crate) folder: Folder,
    pub(crate) vault: Arc<Memory>,
    pub(crate) net: Arc<Net>,
    pub(crate) limit: u64,
    pub(crate) reserve: u64,
    pub(crate) patience: [Duration; 3],
    pub(crate) relist: Duration,
}

impl Pad {
    pub(crate) fn new(hosts: &[(&str, &Arc<Host>)]) -> Self {
        let net = Net::default();
        for (target, host) in hosts {
            lock(&net.hosts).insert((*target).to_owned(), Ok(Arc::clone(host)));
        }
        let saved = hosts.iter().map(|(target, _)| (*target).to_owned());
        *lock(&net.saved) = Some(saved.collect());
        Self {
            folder: Folder::new(),
            vault: Arc::default(),
            net: Arc::new(net),
            limit: LIMIT,
            // The disk of whoever runs the tests may be nearly full.
            reserve: 0,
            patience: PATIENCE,
            relist: RELIST,
        }
    }

    pub(crate) fn start(&self) -> Recordings {
        self.start_on(Arc::new(System))
    }

    pub(crate) fn start_on(&self, disk: Arc<dyn Disk>) -> Recordings {
        Recordings::with(Parts {
            root: self.folder.path().join("recordings"),
            vault: Arc::clone(&self.vault) as Arc<dyn Vault>,
            disk,
            connector: Arc::clone(&self.net) as Arc<dyn Connector>,
            limit: self.limit,
            reserve: self.reserve,
            patience: self.patience,
            relist: self.relist,
        })
    }
}

/// A segment as the host serves it.
pub(crate) struct Made {
    pub(crate) bytes: Vec<u8>,
    pub(crate) from: Moment,
    pub(crate) to: Moment,
}

/// Records a terminal of 80 by 24 whose program prints `lines`, one each
/// `step` milliseconds from `from` on, `per` lines in one segment.
pub(crate) fn record(
    host: HostId,
    uid: TerminalUid,
    from: Moment,
    step: u64,
    per: usize,
    lines: &[String],
) -> Vec<Made> {
    record_as(Origin::Core, host, uid, (from, step, per), lines)
}

pub(crate) fn record_as(
    origin: Origin,
    host: HostId,
    uid: TerminalUid,
    (from, step, per): (Moment, u64, usize),
    lines: &[String],
) -> Vec<Made> {
    let output = |line: &String| (step, Event::Output(format!("{line}\r\n").into_bytes()));
    let segments: Vec<Vec<_>> = lines
        .chunks(per)
        .map(|some| some.iter().map(output).collect())
        .collect();
    record_events(origin, host, uid, from, &segments)
}

/// Records what happens in a terminal of 80 by 24, each event so many
/// milliseconds after the one before it.
pub(crate) fn record_events(
    origin: Origin,
    host: HostId,
    uid: TerminalUid,
    from: Moment,
    segments: &[Vec<(u64, Event)>],
) -> Vec<Made> {
    let mut cursor = Cursor { at: from, seq: 0 };
    let mut screen = Screen::new(80, 24);
    let mut previous = None;
    let mut made = Vec::new();
    let mut at = from;
    for (index, events) in (0..).zip(segments) {
        let begins = cursor.at;
        let mut builder = Builder::new(uid, host, index, cursor, previous, "test");
        let record = Record {
            origin,
            address: format!("t{}", uid.0[0]),
            name: Some(format!("terminal {}", uid.0[0])),
            argv: vec!["/usr/bin/agent".into()],
            created: from,
            cols: 80,
            rows: 24,
            ..Record::default()
        };
        ok(builder.push(at, &Event::Record(Box::new(record))));
        ok(builder.push(at, &Event::Size { cols: 80, rows: 24 }));
        let paint = Event::Paint {
            reason: PaintReason::Keyframe,
            bytes: screen.keyframe(),
        };
        ok(builder.push(at, &paint));
        for (later, event) in events {
            at = at.plus(*later);
            screen.apply(event);
            ok(builder.push(at, event));
        }
        cursor = builder.cursor();
        let bytes = ok(builder.finish(3));
        previous = Some(digest(&bytes));
        made.push(Made {
            bytes,
            from: begins,
            to: cursor.at,
        });
    }
    made
}

/// The text of a terminal's segments, of each on its own but read one after the
/// other, as the recorder does.
pub(crate) fn texts_of(segments: &[Made]) -> Vec<(Origin, Vec<extract::Line>)> {
    let mut extractor: Option<Extractor> = None;
    let mut origin = Origin::Core;
    let read = |made: &Made| {
        let segment = ok(Segment::decode(&made.bytes));
        let uid = segment.head().uid;
        let extractor = extractor.get_or_insert_with(|| Extractor::new(uid));
        let mut lines = Vec::new();
        for entry in segment.entries().map(ok) {
            let (at, seq) = (entry.at, entry.seq);
            if let Some(event) = entry.event {
                if let Event::Record(record) = &event {
                    origin = record.origin;
                }
                extractor.feed(&Entry { at, seq, event }, &mut |line| lines.push(line));
            }
        }
        extractor.flush(segment.head().last.at, &mut |line| lines.push(line));
        (origin, lines)
    };
    segments.iter().map(read).collect()
}

/// The same as one text.
pub(crate) fn text_of(segments: &[Made]) -> (Origin, Vec<extract::Line>) {
    let texts = texts_of(segments);
    let origin = texts.first().map_or(Origin::Core, |(origin, _)| *origin);
    let lines = texts.into_iter().flat_map(|(_, lines)| lines).collect();
    (origin, lines)
}

/// The lines of a session record, one each `step` milliseconds from `from` on.
pub(crate) fn imported(
    uid: TerminalUid,
    from: Moment,
    step: u64,
    lines: &[String],
) -> (Origin, Vec<extract::Line>) {
    let line = |(seq, text): (u64, &String)| {
        let at = from.plus(seq * step);
        extract::Line {
            place: Place { uid, at, seq },
            until: at,
            text: text.clone(),
            joins_next: false,
        }
    };
    (Origin::ClaudeRecord, (0..).zip(lines).map(line).collect())
}

/// `count` different lines about `what`.
pub(crate) fn lines(what: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{what} line {n}")).collect()
}

/// An index file of at least so many bytes and a little more, with lines that say
/// nothing, from one moment to another.
pub(crate) fn text_file(seed: u64, len: usize, from: Moment, to: Moment) -> Vec<u8> {
    type Made = BTreeMap<(u64, usize, Moment, Moment), Vec<u8>>;
    static MADE: Mutex<Made> = Mutex::new(BTreeMap::new());
    let key = (seed, len, from, to);
    if let Some(bytes) = lock(&MADE).get(&key) {
        return bytes.clone();
    }
    let build = |count: usize| {
        let mut state = seed | 1;
        let mut any = |most: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 32) % most) as u32
        };
        let mut builder = ok(index::Builder::new());
        for n in 0..count {
            let at = if n == 0 { from } else { to };
            // Signs that cannot be packed much, and parts of frames: those make
            // a file longer and count for nothing, so it needs no lists.
            let signs = (0..180).map(|n| match n % 2 {
                0 => char::from_u32(0x21 + any(94)),
                _ => char::from_u32(0x2500 + any(128)),
            });
            let line = extract::Line {
                place: Place {
                    uid: TerminalUid([seed as u8; 16]),
                    at,
                    seq: n as u64,
                },
                until: at,
                text: signs.flatten().collect(),
                joins_next: false,
            };
            ok(builder.push(Origin::ClaudeRecord, &line));
        }
        ok(builder.finish())
    };
    let most = len + len / 2 + 4000;
    let mut count = 1 + len / 150;
    let mut bytes = build(count);
    for _ in 0..12 {
        if (len..=most).contains(&bytes.len()) {
            break;
        }
        count = 1 + count * (len + len / 8) / bytes.len();
        bytes = build(count);
    }
    let got = bytes.len();
    assert!((len..=most).contains(&got), "{got} for {len}");
    lock(&MADE).insert(key, bytes.clone());
    bytes
}
