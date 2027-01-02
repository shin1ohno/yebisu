//! The session's files, `Documents/device-check/<start>/`:
//!
//! - `events.jsonl`: every event, one line each;
//! - `state.json`: what a relaunch needs, there only while the session is
//!   unfinished;
//! - `results.json`: the build and every result so far;
//! - `owner/`: a copy of the owner's settings while the session changes them.
//!
//! One worker thread owns all file work behind a bounded queue, so the UI
//! thread never waits for the disk. A queue that stays full, or a disk that
//! refuses, is an error on the card, never a silent gap: an event that found no
//! room is a `lost` at its place in the log.
use crate::{Error, Result, settings::Values};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, SystemTime},
};
use yebisu_check::{
    catalog::Catalog,
    event::{Event, Stamped},
    result::{Build, ClaimResult, items_so_far},
    session::Saved,
};

pub(super) const EVENTS: &str = "events.jsonl";
pub(super) const STATE: &str = "state.json";
pub(super) const RESULTS: &str = "results.json";
pub(super) const OWNER: &str = "owner";

/// Jobs the worker has not taken yet. One poll makes a few dozen at most.
const QUEUE: usize = 1024;
/// Jobs kept here while the queue is full: over a minute of fast typing.
const BACKLOG: usize = 16_384;
/// Lines kept while the disk refuses them.
const UNWRITTEN: usize = 1024 * 1024;
/// Lost events that are written in one piece.
const PIECE: u64 = 1024;

/// Where the process stood when it last wrote, for the next one to tell what
/// its end was. It is in the file of the state: the process can end between two
/// files, and would seem to have crashed then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct At {
    /// The owner's turn in the running gesture had begun.
    pub(super) hands: bool,
    /// The app had left the screen, as it does before the owner closes it. An
    /// end without that is a crash.
    pub(super) left: bool,
    /// The running attempt had failed while the app was on the screen.
    pub(super) failed: bool,
}

/// A session that ended without its summary.
#[derive(Debug)]
pub(super) struct Unfinished {
    pub(super) dir: PathBuf,
    pub(super) saved: Saved,
    /// Events the log holds and the state does not: the process ended before
    /// the state was written again.
    pub(super) tail: Vec<Stamped>,
    /// The log's length up to the last event of `tail`.
    pub(super) length: u64,
    /// The build its results belong to, if that can be read.
    pub(super) build: Option<Build>,
    pub(super) at: At,
    /// Time since its last event.
    pub(super) idle: Duration,
}

/// The owner's settings a session borrowed, and the session's directory.
pub(super) type OwnersCopy = (PathBuf, Values);

#[derive(Debug)]
pub(super) enum Reply {
    /// What the last run left: an unfinished session, and the owner's
    /// settings when a session never gave them back.
    Found(Option<Box<Unfinished>>, Option<Box<OwnersCopy>>),
    /// The owner's settings are safe; the session may change them.
    OwnerKept,
    /// The disk refused; the reason, for the card.
    Failed(String),
    /// It refused for so long that an event of the running attempt is lost.
    Lost,
}

/// Events by their numbers that have no line of their own, and when the first of
/// them was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gap {
    from: u64,
    to: u64,
    ms: u64,
}

impl Gap {
    fn of(event: &Stamped) -> Self {
        Self {
            from: event.seq,
            to: event.seq,
            ms: event.ms,
        }
    }
}

#[derive(Debug)]
enum Job {
    Begin(String),
    Continue(PathBuf, u64),
    Find,
    Owner(Box<Values>),
    OwnerRestored(PathBuf),
    Event(Box<Stamped>),
    Lost(Gap),
    State(Box<Saved>, At),
    Results(Box<Value>),
    /// The last results: the session is no longer unfinished.
    Finish(Box<Value>),
}

pub(super) struct Store {
    sender: SyncSender<Job>,
    replies: Receiver<Reply>,
    backlog: VecDeque<Job>,
    sent: u64,
    done: Arc<AtomicU64>,
    /// Events dropped because the worker stood still; the session reports them.
    lost: u64,
}

impl Store {
    /// Starts the worker on `root`; its first reply is [`Reply::Found`].
    pub(super) fn start(root: PathBuf) -> Result<Self> {
        let (sender, jobs) = sync_channel::<Job>(QUEUE);
        let (reply, replies) = sync_channel(QUEUE);
        let done = Arc::new(AtomicU64::new(0));
        let count = done.clone();
        std::thread::Builder::new()
            .name("yebisu-device-check".into())
            .spawn(move || {
                super::prepared::load(&root);
                let mut disk = Disk::new(root);
                let mut first = Some(Job::Find);
                while let Some(job) = first.take().or_else(|| jobs.recv().ok()) {
                    let finding = matches!(job, Job::Find);
                    let answer = match disk.run(job) {
                        Ok(answer) => answer,
                        Err(error) => Some(Reply::Failed(error.to_string())),
                    };
                    count.fetch_add(1, Ordering::AcqRel);
                    // The session waits for this one, whatever became of it.
                    let answer = match answer {
                        Some(Reply::Failed(why)) if finding => {
                            let _ = reply.try_send(Reply::Failed(why));
                            Some(Reply::Found(None, None))
                        }
                        answer => answer,
                    };
                    if let Some(answer) = answer {
                        // A full reply queue holds older failures already.
                        let _ = reply.try_send(answer);
                    }
                }
            })?;
        Ok(Self {
            sender,
            replies,
            backlog: VecDeque::new(),
            // The worker's own first look counts as a job.
            sent: 1,
            done,
            lost: 0,
        })
    }

    pub(super) fn replies(&self) -> Vec<Reply> {
        self.replies.try_iter().collect()
    }

    pub(super) fn begin(&mut self, name: String) {
        self.send(Job::Begin(name));
    }
    /// Goes on in the directory of an unfinished session, whose log is cut to
    /// `length` first.
    pub(super) fn go_on(&mut self, dir: PathBuf, length: u64) {
        self.send(Job::Continue(dir, length));
    }
    /// Asks for [`Reply::Found`] again, once everything before is written.
    pub(super) fn find(&mut self) {
        self.send(Job::Find);
    }
    pub(super) fn keep_owner(&mut self, values: Values) {
        self.send(Job::Owner(Box::new(values)));
    }
    pub(super) fn owner_restored(&mut self, dir: PathBuf) {
        self.send(Job::OwnerRestored(dir));
    }
    pub(super) fn event(&mut self, event: Stamped) {
        if self.backlog.len() < BACKLOG {
            self.send(Job::Event(Box::new(event)));
            return;
        }
        self.lost += 1;
        match self.backlog.back_mut() {
            Some(Job::Lost(gap)) => gap.to = event.seq,
            _ => self.send(Job::Lost(Gap::of(&event))),
        }
    }
    pub(super) fn state(&mut self, saved: Saved, at: At) {
        self.outdate(|job| matches!(job, Job::State(..)));
        self.send(Job::State(Box::new(saved), at));
    }
    pub(super) fn results(&mut self, results: Value) {
        self.outdate(|job| matches!(job, Job::Results(_)));
        self.send(Job::Results(Box::new(results)));
    }
    pub(super) fn finish(&mut self, results: Value) {
        self.send(Job::Finish(Box::new(results)));
    }

    /// While the worker stands still, a newer state or newer results take the
    /// place of those of the same session that still wait: only events are counted
    /// and may be lost.
    fn outdate(&mut self, old: fn(&Job) -> bool) {
        if self.backlog.len() < BACKLOG {
            return;
        }
        let waiting = self.backlog.iter().enumerate().rev();
        let mut mine = waiting.take_while(|(_, job)| {
            matches!(
                job,
                Job::Event(_) | Job::Lost(_) | Job::State(..) | Job::Results(_)
            )
        });
        if let Some((index, _)) = mine.find(|(_, job)| old(job)) {
            self.backlog.remove(index);
            self.sent -= 1;
        }
    }

    fn send(&mut self, job: Job) {
        self.backlog.push_back(job);
        self.sent += 1;
        self.flush();
    }

    /// Hands the backlog to the worker as far as its queue takes it.
    pub(super) fn flush(&mut self) {
        while let Some(job) = self.backlog.pop_front() {
            match self.sender.try_send(job) {
                Ok(()) => {}
                Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => {
                    self.backlog.push_front(job);
                    return;
                }
            }
        }
    }

    /// Whether every job so far is on the disk (or was refused by it).
    pub(super) fn idle(&self) -> bool {
        self.backlog.is_empty() && self.done.load(Ordering::Acquire) >= self.sent
    }

    /// Events dropped since the last call.
    pub(super) fn take_lost(&mut self) -> u64 {
        std::mem::take(&mut self.lost)
    }
}

/// The start that names the session's directory, where the iPad is; empty for a
/// directory of another name.
fn started(session: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(session, super::runner::STARTED)
        .map(|start| start.and_utc().with_timezone(&chrono::Local))
        .map(|start| start.format("%Y-%m-%dT%H:%M:%S%:z").to_string())
        .unwrap_or_default()
}

/// `results.json`. `scripts/device_check` reads it.
pub(super) fn results(
    build: &Build,
    dir: &Path,
    catalog: &Catalog,
    finished: bool,
    claims: &[ClaimResult],
) -> Value {
    let session = dir.file_name().unwrap_or_default().to_string_lossy();
    json!({
        "build": build,
        "session": session,
        "started": started(&session),
        "catalog": catalog.id,
        "finished": finished,
        "claims": claims,
        "items": items_so_far(catalog, claims),
    })
}

/// The worker's side.
struct Disk {
    root: PathBuf,
    dir: Option<PathBuf>,
    log: Option<File>,
    /// Length of the log's complete lines.
    length: u64,
    /// Lines the disk refused so far, tried again with the next one.
    unwritten: Vec<u8>,
    /// What had no room there any more, and comes behind it.
    lost: Option<Gap>,
}

impl Disk {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            dir: None,
            log: None,
            length: 0,
            unwritten: Vec::new(),
            lost: None,
        }
    }

    /// Only the newest session can go on: an older one was given up when the
    /// newer one began.
    fn find(&self) -> Result<(Option<Unfinished>, Option<OwnersCopy>)> {
        let mut sessions: Vec<PathBuf> = match fs::read_dir(&self.root) {
            Ok(entries) => entries
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|path| path.is_dir())
                .collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        sessions.sort();
        let Some(dir) = sessions.pop() else {
            return Ok((None, None));
        };
        let kept = dir.join(OWNER);
        // Half a copy means that the session had changed nothing yet.
        let owner = if crate::settings::has_copy(&kept) {
            Some((dir.clone(), crate::settings::load_copy(&kept)?))
        } else {
            None
        };
        // A state that cannot be read ends that session; its results stay.
        let unfinished = unfinished(dir).unwrap_or_else(|error| {
            tracing::warn!(%error, "device session state unreadable");
            None
        });
        Ok((unfinished, owner))
    }

    fn run(&mut self, job: Job) -> Result<Option<Reply>> {
        match job {
            Job::Find => {
                let (unfinished, owner) = self.find()?;
                return Ok(Some(Reply::Found(
                    unfinished.map(Box::new),
                    owner.map(Box::new),
                )));
            }
            Job::Begin(name) => self.begin(&name)?,
            Job::Continue(dir, length) => {
                self.close();
                let log = OpenOptions::new().write(true).open(dir.join(EVENTS))?;
                log.set_len(length)?;
                self.open(dir, log, length);
            }
            Job::Owner(values) => {
                crate::settings::save_copy(&self.dir()?.join(OWNER), &values)?;
                return Ok(Some(Reply::OwnerKept));
            }
            Job::OwnerRestored(dir) => match fs::remove_dir_all(dir.join(OWNER)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            },
            Job::Event(event) => return self.append(&event),
            Job::Lost(gap) => {
                self.lose(gap);
                self.write()?;
            }
            Job::State(saved, at) => {
                self.sync()?;
                let mut state = serde_json::to_value(&saved).map_err(yebisu_check::Error::from)?;
                state["hands"] = at.hands.into();
                state["left"] = at.left.into();
                state["failed"] = at.failed.into();
                self.replace(STATE, state.to_string().as_bytes())?;
            }
            Job::Results(results) => self.replace(RESULTS, results.to_string().as_bytes())?,
            Job::Finish(results) => {
                self.sync()?;
                self.replace(RESULTS, results.to_string().as_bytes())?;
                match fs::remove_file(self.dir()?.join(STATE)) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    /// Ends the session before. When the next one cannot be opened, nothing of
    /// it may be written over the files of this one.
    fn close(&mut self) {
        self.dir = None;
        self.log = None;
        self.length = 0;
        self.unwritten.clear();
        self.lost = None;
    }

    fn begin(&mut self, name: &str) -> Result<()> {
        self.close();
        fs::create_dir_all(&self.root)?;
        let dir = self.root.join(name);
        fs::create_dir(&dir)?;
        let log = File::create_new(dir.join(EVENTS))?;
        self.open(dir, log, 0);
        Ok(())
    }

    fn open(&mut self, dir: PathBuf, log: File, length: u64) {
        self.dir = Some(dir);
        self.log = Some(log);
        self.length = length;
    }

    fn dir(&self) -> Result<&Path> {
        self.dir
            .as_deref()
            .ok_or_else(|| Error::Storage(std::io::Error::other("no session directory")))
    }

    /// Adds the event to the log. While the disk refuses, its line waits for the
    /// next one, and when too many wait, only its number does.
    fn append(&mut self, event: &Stamped) -> Result<Option<Reply>> {
        if self.log.is_none() {
            return Err(std::io::Error::other("no event log").into());
        }
        let line = line(event)?;
        // The disk may have room again.
        let full = self.lost.is_some() || self.unwritten.len() + line.len() > UNWRITTEN;
        if full && self.write().is_err() {
            // Once for each attempt that it falls into.
            let first = self.lost.is_none() || matches!(event.event, Event::Gesture { .. });
            self.lose(Gap::of(event));
            return if first {
                Ok(Some(Reply::Lost))
            } else {
                Err(std::io::Error::other("the event log is behind").into())
            };
        }
        self.unwritten.extend_from_slice(&line);
        self.write()?;
        Ok(None)
    }

    fn lose(&mut self, gap: Gap) {
        match &mut self.lost {
            Some(lost) => lost.to = gap.to,
            None => self.lost = Some(gap),
        }
    }

    /// Writes what waits, whole lines only: what a failed write left behind is
    /// written over by the next one.
    fn write(&mut self) -> Result<()> {
        let Some(log) = &mut self.log else {
            return Err(std::io::Error::other("no event log").into());
        };
        loop {
            log.seek(SeekFrom::Start(self.length))?;
            log.write_all(&self.unwritten)?;
            self.length += self.unwritten.len() as u64;
            self.unwritten.clear();
            let Some(Gap { from, to, ms }) = self.lost else {
                return Ok(());
            };
            let end = to.min(from + PIECE - 1);
            for seq in from..=end {
                let event = Event::Lost { count: 1 };
                let lost = line(&Stamped { ms, seq, event })?;
                self.unwritten.extend_from_slice(&lost);
            }
            self.lost = (end < to).then_some(Gap {
                from: end + 1,
                to,
                ms,
            });
        }
    }

    fn sync(&mut self) -> Result<()> {
        if let Some(log) = &self.log {
            log.sync_all()?;
        }
        Ok(())
    }

    /// Replaces a file so that a crash leaves the old one or the new one.
    fn replace(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let dir = self.dir()?;
        let pending = dir.join(format!("{name}.pending"));
        let mut file = File::create(&pending)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&pending, dir.join(name))?;
        File::open(dir)?.sync_all()?;
        Ok(())
    }
}

fn line(event: &Stamped) -> Result<Vec<u8>> {
    let mut line = serde_json::to_vec(event).map_err(yebisu_check::Error::from)?;
    line.push(b'\n');
    Ok(line)
}

fn unfinished(dir: PathBuf) -> Result<Option<Unfinished>> {
    let bytes = match fs::read(dir.join(STATE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut results: Value = fs::read(dir.join(RESULTS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if results["finished"] == true {
        // The process ended before the state was gone. Everything is in there.
        return Ok(None);
    }
    let state: Value = serde_json::from_slice(&bytes).map_err(yebisu_check::Error::from)?;
    let at = At {
        hands: state["hands"] == true,
        left: state["left"] == true,
        failed: state["failed"] == true,
    };
    let saved: Saved = serde_json::from_value(state).map_err(yebisu_check::Error::from)?;
    let log = dir.join(EVENTS);
    let (tail, length) = tail(&log, saved.next_seq)?;
    let idle = fs::metadata(&log)?
        .modified()
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .unwrap_or_default();
    let build = serde_json::from_value(results["build"].take()).ok();
    Ok(Some(Unfinished {
        dir,
        saved,
        tail,
        length,
        build,
        at,
        idle,
    }))
}

/// The events from `next` on, read from the end of the log because an hour's
/// log is long and the state is rarely behind, and the length up to the last
/// one. The next gesture's beginning ends them: the state still names the
/// gesture before it, which is then judged again.
fn tail(log: &Path, next: u64) -> Result<(Vec<Stamped>, u64)> {
    let mut file = File::open(log)?;
    let length = file.metadata()?.len();
    let mut size = length.min(64 * 1024);
    loop {
        let from = length - size;
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        (&mut file).take(size).read_to_end(&mut bytes)?;
        // The first line of a part is cut, except at the very start.
        let start = if from == 0 {
            0
        } else {
            bytes
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |at| at + 1)
        };
        if let Some((events, used)) = lines(&bytes[start..], next, from == 0) {
            return Ok((events, from + (start + used) as u64));
        }
        size = (size * 4).min(length);
    }
}

/// `None` when the part begins after `next`, so an earlier one is needed.
fn lines(bytes: &[u8], next: u64, whole: bool) -> Option<(Vec<Stamped>, usize)> {
    let mut events: Vec<Stamped> = Vec::new();
    let mut used = 0;
    let mut last = None;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let Ok(event) = serde_json::from_slice::<Stamped>(line) else {
            break;
        };
        if !line.ends_with(b"\n") {
            break;
        }
        match last {
            None if !whole && event.seq > next => return None,
            Some(before) if event.seq != before + 1 => break,
            _ => {}
        }
        if event.seq >= next && matches!(event.event, Event::Gesture { .. }) {
            break;
        }
        last = Some(event.seq);
        used += line.len();
        if event.seq >= next {
            events.push(event);
        }
    }
    (last.is_some() || whole).then_some((events, used))
}

#[cfg(test)]
#[path = "store_tests.rs"]
pub(super) mod tests;
