//! Commands to a running recorder, over a socket in its folder: one line of JSON
//! each way. Without a running recorder the caller does the work itself, with
//! the recorder's lock in hand.

use crate::{
    Error, Result,
    capture::{Clock, Stats},
    config::Config,
    herdr1::Health as Health1,
    journal::{self, Line},
    limits,
    mask::Rules,
    store::{
        Store, Surroundings,
        reader::Reader,
        root::{Lock, Root},
    },
    text::{Indexer, records},
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use yebisu_recall::{
    model::{Gap, GapCause, Moment, TerminalUid},
    sync::{Action, Health},
};

const SOCKET: &str = "control.sock";
/// A line of a request and of an answer.
const MAX_REQUEST: u64 = 64 << 10;
const MAX_REPLY: u64 = 64 << 20;
/// How long the other side may take for one line.
const PATIENCE: Duration = Duration::from_secs(20);
/// The same for an answer that somebody can do without who waits for more than it.
const LITTLE: Duration = Duration::from_secs(5);
const LOOK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 250_000_000,
};
const DAY: u64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Status,
    Act {
        action: Action,
        uid: TerminalUid,
    },
    /// Close the unfinished segments of these terminals: somebody waits for their
    /// files.
    Close {
        uids: Vec<TerminalUid>,
    },
    /// Take in the session records now, whatever the settings say.
    Import,
    /// The recorder ends, as if the service manager had said so.
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Status(Box<Status>),
    /// `changed`: it was not so before.
    Done {
        changed: bool,
    },
    /// Nobody recorded the terminal.
    NoSuchTerminal,
    Refused(String),
}

/// What a person should know about the recorder. It never says what a terminal
/// showed: neither titles nor directories nor commands.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    #[serde(flatten)]
    pub health: Health,
    pub host: String,
    pub version: String,
    /// The process that records.
    pub pid: Option<u32>,
    /// When this recorder started.
    pub since: Moment,
    /// False while the disk takes nothing.
    pub storage_works: bool,
    pub capture: Capture,
    /// Servers of Herdr 1, and why one is not recorded.
    pub herdr1: BTreeMap<String, Option<String>>,
    pub herdr1_losses: BTreeMap<String, Herdr1>,
    pub import: Progress,
    pub open: Vec<TerminalStatus>,
    /// Losses of the last 24 hours, by their cause.
    pub losses: BTreeMap<String, u32>,
}

/// [`Stats`], and how many cores were ever connected.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub connections: u64,
    pub bytes: u64,
    pub events: u64,
    pub gaps: u64,
    pub covered: u64,
    pub dropped: u64,
    pub compared: u64,
    pub differed: u64,
    pub unaudited: u64,
    /// Terminals of which only the screen is read now and then.
    pub aside: u64,
    pub refused: u64,
    pub confused: u64,
}

impl From<Stats> for Capture {
    fn from(stats: Stats) -> Self {
        Self {
            connections: stats.connections,
            bytes: stats.bytes,
            events: stats.events,
            gaps: stats.gaps,
            covered: stats.covered,
            dropped: stats.dropped,
            compared: stats.compared,
            differed: stats.differed,
            unaudited: stats.unaudited,
            aside: stats.aside,
            refused: stats.refused,
            confused: stats.confused,
        }
    }
}

/// What may be missing from a server of Herdr 1 without a gap that says so, and
/// what cost a gap in all its panes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Herdr1 {
    pub panes: usize,
    /// Events that were not kept.
    pub refused: u64,
    /// Times when a pane may have come and gone unseen.
    pub unheard: u64,
    pub restarts: u32,
}

impl From<&Health1> for Herdr1 {
    fn from(health: &Health1) -> Self {
        Self {
            panes: health.panes,
            refused: health.refused,
            unheard: health.unheard,
            restarts: health.restarts,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalStatus {
    pub uid: TerminalUid,
    pub session: String,
    pub address: String,
    /// The name its owner gave it.
    pub name: Option<String>,
    /// `recording`, `paused`, `excluded` or `unseen`.
    pub state: String,
    pub from: Moment,
    /// Until when its recording can be read. What came later is still in memory.
    pub to: Moment,
}

/// What a running recorder adds to what the store knows.
#[derive(Debug, Clone, Default)]
pub struct Running {
    pub since: Moment,
    pub capture: Capture,
    pub herdr1: BTreeMap<String, Health1>,
    pub import: Progress,
}

/// How far the import of session records is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub is_running: bool,
    /// Record files there are, and how many of them something was read from.
    pub files: u64,
    pub read: u64,
    pub lines: u64,
    /// Bytes of these lines.
    pub text: u64,
    pub unwanted: u64,
    pub unreadable: u64,
    pub unseen: u64,
    pub lost: u64,
    pub problem: Option<String>,
}

/// Where the import hears that somebody wants it now, and says how far it is.
#[derive(Debug, Default)]
pub struct Desk {
    pub is_asked: AtomicBool,
    pub progress: Mutex<Progress>,
}

/// Paused terminals that are named, not only counted.
const MANY: usize = 1_000;

/// The status of a running recorder.
pub fn status(store: &Store, config: &Config, running: Running, now: Moment) -> Result<Status> {
    let journal = store.journal()?;
    let open: Vec<TerminalStatus> = store
        .open_terminals()
        .into_iter()
        .map(|terminal| TerminalStatus {
            uid: terminal.uid,
            session: terminal.record.session,
            address: terminal.record.address,
            name: terminal.record.name,
            state: match (terminal.paused, terminal.excluded, terminal.seen) {
                (true, _, _) => "paused",
                (_, true, _) => "excluded",
                (_, _, false) => "unseen",
                _ => "recording",
            }
            .to_owned(),
            from: terminal.from,
            to: terminal.to,
        })
        .collect();
    let losses = losses(&journal, now);
    let paused = open.iter().filter(|terminal| terminal.state == "paused");
    let paused_terminals = paused.map(|terminal| terminal.uid).take(MANY).collect();
    Ok(Status {
        health: Health {
            paused_terminals,
            recording: true,
            alive_at: Some(now),
            terminals: count(&open, |_| true),
            paused: count(&open, |state| state == "paused"),
            gaps_today: losses.values().sum(),
            stored_bytes: store.stored_bytes(),
            limit_bytes: config.max_bytes(),
        },
        host: store.root().host().to_string(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        pid: Some(std::process::id()),
        since: running.since,
        storage_works: store.is_storage_working(),
        capture: running.capture,
        import: running.import,
        herdr1_losses: running
            .herdr1
            .iter()
            .map(|(name, health)| (name.clone(), health.into()))
            .collect(),
        herdr1: running
            .herdr1
            .into_iter()
            .map(|(name, health)| (name, health.problem))
            .collect(),
        open,
        losses,
    })
}

fn count(terminals: &[TerminalStatus], which: impl Fn(&str) -> bool) -> u32 {
    let those = terminals.iter().filter(|terminal| which(&terminal.state));
    u32::try_from(those.count()).unwrap_or(u32::MAX)
}

/// How often each cause took something in the last day. What goes on is one loss,
/// however many segments it is noted for.
pub(crate) fn losses(journal: &[Line], now: Moment) -> BTreeMap<String, u32> {
    let mut gaps: HashMap<TerminalUid, Vec<Gap>> = HashMap::new();
    for (_, uid, gap) in journal::losses(journal, Moment(now.0.saturating_sub(DAY))) {
        gaps.entry(uid).or_default().push(gap);
    }
    let mut found = BTreeMap::new();
    for gap in gaps.into_values().flat_map(Gap::joined) {
        *found.entry(cause_name(gap.cause)).or_default() += 1;
    }
    found
}

/// The cause as it is written in JSON.
fn cause_name(cause: GapCause) -> String {
    let name = serde_json::to_value(cause).ok();
    let name = name.and_then(|name| name.as_str().map(str::to_owned));
    name.unwrap_or_default()
}

/// The status when no recorder answers, from its files.
fn status_of_files(reader: &mut Reader, now: Moment) -> Result<Status> {
    let journal = reader.journal()?;
    let limit = Config::load(reader.root()).map_or(0, |config| config.max_bytes());
    let (terminals, _) = reader.terminals()?;
    let paused: Vec<TerminalUid> = terminals
        .iter()
        .filter(|terminal| !terminal.meta.ended && !terminal.meta.lost)
        .filter(|terminal| terminal.meta.paused.is_some())
        .map(|terminal| terminal.uid)
        .collect();
    let losses = losses(&journal, now);
    Ok(Status {
        health: Health {
            recording: false,
            alive_at: journal.last().map(|line| line.at),
            terminals: 0,
            paused: u32::try_from(paused.len()).unwrap_or(u32::MAX),
            paused_terminals: paused.into_iter().take(MANY).collect(),
            gaps_today: losses.values().sum(),
            stored_bytes: terminals
                .iter()
                .map(|terminal| terminal.stored())
                .sum::<u64>()
                + reader.aside_bytes(),
            limit_bytes: limit,
        },
        host: reader.root().host().to_string(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        losses,
        ..Status::default()
    })
}

fn act(store: &Store, action: Action, uid: TerminalUid) -> Result<bool> {
    match action {
        Action::Pause => store.pause(uid).map(|()| true),
        Action::Resume => store.resume(uid).map(|()| true),
        Action::Forget => records::forget(store, uid, Store::forget),
    }
}

/// [`act`] in a recorder that goes on: whoever asks does not wait for the text of
/// a year to be written anew.
fn act_soon(store: &Store, action: Action, uid: TerminalUid) -> Result<bool> {
    if action != Action::Forget {
        return act(store, action, uid);
    }
    let changed = records::forget(store, uid, Store::forget_soon)?;
    let start = Instant::now();
    while changed && store.is_unfinished(uid) && start.elapsed() < PATIENCE / 2 {
        thread::sleep(Duration::from_millis(50));
    }
    Ok(changed)
}

/// Ends the recorder.
pub type Stop = Arc<AtomicBool>;

/// The socket of a running recorder.
pub struct Listener {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    path: PathBuf,
}

impl Listener {
    /// `status` is asked for every time. `end` is set when somebody wants the
    /// recorder to stop, and `desk` hears when somebody wants an import.
    pub fn start(
        store: Arc<Store>,
        end: Stop,
        desk: Arc<Desk>,
        status: impl Fn() -> Result<Status> + Send + 'static,
    ) -> Result<Self> {
        const WHAT: &str = "the control socket";
        let path = store.root().path().join(SOCKET);
        // The lock is ours, so whatever has this name is left from another run.
        crate::store::disk::remove(&path).map_err(Error::io(WHAT))?;
        let listener = UnixListener::bind(&path).map_err(Error::io(WHAT))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(Error::io(WHAT))?;
        listener.set_nonblocking(true).map_err(Error::io(WHAT))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let serve = move || {
            while !stopped.load(Ordering::Relaxed) {
                let mut wait = [PollFd::new(&listener, PollFlags::IN)];
                // An error means no connection, like the end of the time.
                let _ = poll(&mut wait, Some(&LOOK));
                // One after the other: they are short, and the owner's.
                while let Ok((stream, _)) = listener.accept() {
                    // Whoever hung up does not hear about it.
                    let _ = answer(&store, &end, &desk, &status, stream);
                }
            }
        };
        let thread = thread::Builder::new()
            .name("control".to_owned())
            .spawn(serve)
            .map_err(Error::io(WHAT))?;
        Ok(Self { stop, thread, path })
    }

    pub fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        // A panic there was already printed.
        let _ = self.thread.join();
        let _ = fs::remove_file(self.path);
    }
}

fn answer(
    store: &Store,
    end: &AtomicBool,
    desk: &Desk,
    status: &impl Fn() -> Result<Status>,
    mut stream: UnixStream,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    let reply = match hear::<Request>(&stream, MAX_REQUEST, PATIENCE) {
        Ok(Request::Status) => status().map(|status| Reply::Status(Box::new(status))),
        Ok(Request::Act { action, uid }) => {
            act_soon(store, action, uid).map(|changed| Reply::Done { changed })
        }
        Ok(Request::Import) => {
            let mut progress = desk.progress.lock().unwrap_or_else(PoisonError::into_inner);
            // Said at once, so that nobody takes the last import for this one.
            progress.is_running = true;
            desk.is_asked.store(true, Ordering::Relaxed);
            Ok(Reply::Done { changed: true })
        }
        Ok(Request::Close { uids }) => {
            // What does not work comes with the next segment.
            let closed = uids.into_iter().map(|uid| store.close_early(uid));
            Ok(Reply::Done {
                changed: closed.fold(true, |all, one| all & one.is_ok()),
            })
        }
        Ok(Request::Stop) => {
            end.store(true, Ordering::Relaxed);
            Ok(Reply::Done { changed: true })
        }
        Err(error) => Err(error),
    };
    let reply = reply.unwrap_or_else(|error| match error {
        Error::NoSuchTerminal => Reply::NoSuchTerminal,
        error => Reply::Refused(error.to_string()),
    });
    say(&mut stream, &reply, PATIENCE)
}

fn say(
    stream: &mut UnixStream,
    message: &impl Serialize,
    patience: Duration,
) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    limits::write(stream, patience)?;
    stream.write_all(&line)
}

fn hear<T: for<'de> Deserialize<'de>>(
    stream: &UnixStream,
    limit: u64,
    patience: Duration,
) -> Result<T> {
    const WHAT: &str = "the recorder's control socket";
    limits::read(stream, patience).map_err(Error::io(WHAT))?;
    let mut line = Vec::new();
    BufReader::new(stream.take(limit))
        .read_until(b'\n', &mut line)
        .map_err(Error::io(WHAT))?;
    serde_json::from_slice(&line)
        .map_err(|_| Error::refused("a command the recorder does not know"))
}

/// Asks the running recorder; `None` when there is none.
fn ask(root: &Path, request: &Request) -> Result<Option<Reply>> {
    ask_for(root, request, PATIENCE)
}

fn ask_for(root: &Path, request: &Request, patience: Duration) -> Result<Option<Reply>> {
    const WHAT: &str = "the recorder's control socket";
    let mut stream = match UnixStream::connect(root.join(SOCKET)) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(Error::io(WHAT)(error)),
    };
    let reply = say(&mut stream, request, patience).map_err(Error::io(WHAT));
    match reply.and_then(|()| hear(&stream, MAX_REPLY, patience)) {
        Err(Error::Io { source, .. })
            if matches!(source.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Err(Error::refused(format!(
                "the recorder runs, but has not answered for {} seconds",
                patience.as_secs()
            )))
        }
        reply => reply.map(Some),
    }
}

/// Pauses, resumes or forgets a terminal. Returns whether that changed anything.
pub fn command(root: Root, action: Action, uid: TerminalUid) -> Result<bool> {
    match ask(root.path(), &Request::Act { action, uid })? {
        Some(Reply::Done { changed }) => Ok(changed),
        Some(Reply::NoSuchTerminal) => Err(Error::NoSuchTerminal),
        Some(Reply::Refused(why)) => Err(Error::refused(why)),
        Some(Reply::Status(_)) => Err(Error::Protocol("control answer")),
        None => {
            // It may be starting or stopping; the lock says when it is gone.
            let lock = root.lock_soon()?;
            let store = open(root, lock, action, Arc::new(now))?;
            let changed = act(&store, action, uid)?;
            store.settle_all();
            Ok(changed)
        }
    }
}

/// The store for one command without a recorder.
fn open(root: Root, lock: Lock, action: Action, clock: Clock) -> Result<Store> {
    let (config, rules) = if action == Action::Forget {
        // Nothing is masked or recorded, so neither settings that do not read nor
        // a lost key may keep the owner from it.
        (Config::default(), Rules::load(b"nothing is masked")?)
    } else {
        (Config::load(&root)?, Rules::load(root.mask_key())?)
    };
    let around = Surroundings::real(clock);
    let store = Store::open(root, lock, &config, Arc::new(rules), around)?;
    // Without it whole files would go, with the text of others in them.
    store.set_text_sink(Box::new(Indexer::default()));
    Ok(store)
}

/// Asks the running recorder to take in the session records. False when none
/// answers.
pub fn ask_to_import(root: &Path) -> Result<bool> {
    match ask(root, &Request::Import)? {
        Some(Reply::Refused(why)) => Err(Error::refused(why)),
        reply => Ok(matches!(reply, Some(Reply::Done { .. }))),
    }
}

/// Whether text of a forgotten terminal is still in a file.
pub fn is_going(reader: &Reader, uid: TerminalUid) -> Result<bool> {
    let texts = reader.texts()?;
    let mut covers = texts.iter().flat_map(|info| &info.covers);
    Ok(covers.any(|cover| cover.uid == uid))
}

/// Asks the running recorder to close the unfinished segments of these terminals.
/// False when none answers, or one could not be closed.
pub fn ask_to_close(root: &Path, uids: Vec<TerminalUid>) -> Result<bool> {
    let reply = ask_for(root, &Request::Close { uids }, LITTLE)?;
    Ok(matches!(reply, Some(Reply::Done { changed: true })))
}

/// Asks the recorder of the folder at `root` to end. False when none answers.
pub fn ask_to_stop(root: &Path) -> Result<bool> {
    match ask(root, &Request::Stop)? {
        Some(Reply::Done { .. }) => Ok(true),
        Some(Reply::Refused(why)) => Err(Error::refused(why)),
        Some(_) => Err(Error::Protocol("control answer")),
        None => Ok(false),
    }
}

/// The status from the running recorder, or from its files.
pub fn ask_status(reader: &mut Reader) -> Result<Status> {
    ask_status_for(reader, PATIENCE)
}

/// The same for somebody who waits for more than this.
pub fn ask_status_soon(reader: &mut Reader) -> Result<Status> {
    ask_status_for(reader, LITTLE)
}

fn ask_status_for(reader: &mut Reader, patience: Duration) -> Result<Status> {
    match ask_for(reader.root().path(), &Request::Status, patience)? {
        Some(Reply::Status(status)) => Ok(*status),
        Some(Reply::Refused(why)) => Err(Error::refused(why)),
        Some(_) => Err(Error::Protocol("control answer")),
        None => status_of_files(reader, now()),
    }
}

/// The wall clock.
pub fn now() -> Moment {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    Moment(since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    }))
}

#[cfg(test)]
#[path = "control_tests.rs"]
mod tests;
