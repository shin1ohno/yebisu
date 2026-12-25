//! Claude Code's questions, as its hooks report them to `bell.sock`.
//!
//! A permission request arrives with a process that waits (see [`crate::hook`]).
//! That process is the channel for exactly one answer. Claude Code draws its
//! terminal dialog at the same time, takes whichever answer comes first and
//! drops the other one.
//!
//! What ends a question without a device, first signal wins:
//! - the waiting process leaves: Claude Code stops it when the question is
//!   refused or interrupted at the terminal and when the session ends;
//! - the [`transcript`] says that the call started, or who decided it;
//! - the session's own [`status`] file says that it no longer waits;
//! - `PostToolUse` or `PostToolUseFailure` of the same call, `Stop`,
//!   `SubagentStop`, `SessionEnd`, and `Interrupt` where it is installed;
//! - the process that asked is gone, which nothing else reports.
//!
//! After "Yes" at the terminal the waiting process is *not* stopped, and the
//! hook events report the call only when it has finished. The two files close
//! that gap within a poll. Neither is documented, so they are read once more
//! right before an answer is handed over, but nothing depends on their being
//! there.
//!
//! `UserPromptSubmit` ends nothing by itself: a message sent from the prompt
//! box while a dialog is open reports it too (measured with 2.1.358). It only
//! makes the files worth another look.
//!
//! `Stop` can also open a question: the last message of a turn may ask the
//! person something. Such a question is only shown. Claude Code has ways to put
//! text into a session that waits, but none is bound to the turn that asked:
//! text from a hook that wakes the session arrives in a later turn as well, and
//! after `/clear` in a new session. And with all of them Claude Code tells the
//! model that the text is not from the person and must not count as an answer
//! (measured with 2.1.358, see docs/bell-contract.md).
//!
//! That the waiting process printed an answer does not prove that the agent
//! took it, and that the call runs does not show who allowed it. `Applied`
//! needs the agent's own word: the transcript says that a hook decided so, or
//! `PostToolUse` follows although no dialog was drawn. It names somebody else,
//! or the opposite: `Lost`. The agent writes this down when the call has
//! ended. Of a longer one only the start is on record; then the answer is
//! `Started`, `Resumed` follows, and `Proved` when the call has ended. A
//! subagent's call leaves no record of its start, so its answer is `Unknown`.

mod answer;
mod asker;
mod book;
mod connection;
mod keep;
pub(super) mod presence;
mod status;
pub mod transcript;
mod turn_end;
pub mod watch;

use crate::{
    Error, Result,
    clock::SharedClock,
    descriptors::is_short,
    hook::link::{self, SOCKET},
    source::{AgentKey, Episode, SourceEvent, SourceName},
};
use book::Book;
use std::{
    any::Any,
    collections::BTreeMap,
    io,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{Semaphore, mpsc, watch::Receiver},
    task::JoinSet,
};
use yebisu_bell_core::{ask::Ask, desk::Commit};

/// Connected clients. One more waits in the socket's queue until one leaves.
pub const CLIENTS: usize = 128;
/// Clients that wait for an answer. Below [`CLIENTS`], so that reports always
/// get through and can end the questions that take the places.
pub const HELD: usize = 96;
/// Questions watched without a client: terminal-only and just answered ones.
const WATCHED: usize = 256;
/// Between two tries while the system has no file descriptor left.
const SHORT: Duration = Duration::from_millis(100);
/// Seconds the installed hook may run, in `settings.json`: a day more than the
/// longest `lifetime_minutes`, so that the owner's setting ends a question and
/// not Claude Code, which would do it without a word.
pub const HOOK_TIMEOUT_S: u64 = 8 * 86_400;

/// Turns the decision a device made into the line the agent reads. `None` when
/// the answer cannot be expressed.
pub type Answering = Box<dyn FnOnce(&Commit) -> Option<String> + Send>;

/// One `PermissionRequest`, understood.
pub struct Question {
    pub ask: Ask,
    /// `None` when it can be answered only at the terminal.
    pub answer: Option<Answering>,
}

/// What this source needs to know about the agent's payloads. It may read
/// files, so it is called off the asynchronous threads.
pub trait Adapter: Send + Sync + 'static {
    /// `None` when the payload is not a question that can be shown.
    fn understand(&self, payload: &[u8]) -> Option<Question>;

    /// What a session asks with the last message of its turn; `None` when that
    /// asks nothing, or the owner does not want to hear of it.
    fn turn_ended(&self, _payload: &[u8]) -> Option<Ask> {
        None
    }
}

/// The terminal that a question belongs to.
pub struct Place {
    pub key: AgentKey,
    /// Kept until the question is over. A source that only sees the terminal
    /// uses it to stay silent about what this one asks better.
    pub claim: Box<dyn Any + Send + Sync>,
    /// The terminal's present name, when that can change while the agent runs.
    pub moves: Option<Receiver<AgentKey>>,
}

/// Finds the terminal that a hook's `HERDR_*` and `HC_*` variables name. The
/// hook knows its pane, but not the server's boot, so whoever talks to the
/// terminal servers provides this.
///
/// Variables are inherited, so two of them can name two terminals. The number of
/// the process that asks decides then.
pub type Locate = Arc<dyn Fn(BTreeMap<String, String>, Option<u32>) -> Located + Send + Sync>;
pub type Located = Pin<Box<dyn Future<Output = Option<Place>> + Send>>;

/// When a subagent's hook may wait although that hides its dialog; the values
/// of `policy.subagents`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Subagents {
    /// While nobody is at the terminal.
    #[default]
    Away,
    Always,
    Never,
}

/// What the listener works with.
#[derive(Clone)]
pub struct Context {
    /// Where the events go, in order. A full queue makes clients wait.
    pub events: mpsc::Sender<SourceEvent>,
    pub clock: SharedClock,
    pub adapter: Arc<dyn Adapter>,
    pub locate: Locate,
    pub subagents: Subagents,
    /// How long a question stays open; never longer than the hook may run.
    pub lifetime_ms: u64,
}

struct Shared {
    context: Context,
    book: Arc<Book>,
    next: AtomicU64,
    held: Arc<Semaphore>,
    watched: Arc<Semaphore>,
}

impl Shared {
    fn episode(&self) -> Episode {
        Episode(self.next.fetch_add(1, Ordering::Relaxed))
    }
}

/// The bound socket.
#[derive(Debug)]
pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
}

impl Listener {
    /// Binds `bell.sock` in the private state directory. A socket that a dead
    /// process left behind is replaced; a living one is an error.
    pub async fn bind(state: &Path) -> Result<Self> {
        let path = state.join(SOCKET);
        let failed = |action, source| Error::File {
            action,
            path: path.clone(),
            source,
        };
        if !link::is_private(state) {
            let refused = io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the state directory must exist, be yours and have mode 0700",
            );
            return Err(failed("cannot listen on", refused));
        }
        match UnixStream::connect(&path).await {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            // Nobody listens. Any other error can come from a busy listener.
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                tokio::fs::remove_file(&path)
                    .await
                    .map_err(|error| failed("cannot remove", error))?;
            }
            Ok(_) => return Err(failed("already in use:", io::ErrorKind::AddrInUse.into())),
            Err(error) => return Err(failed("cannot use", error)),
        }
        let socket =
            UnixListener::bind(&path).map_err(|error| failed("cannot listen on", error))?;
        // The directory is private, so nobody saw it with a wider mode.
        tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|error| failed("cannot protect", error))?;
        Ok(Self { socket, path })
    }

    /// Serves clients until nobody takes the events any more. Dropping the
    /// future ends every client at once; each of them exits silently and
    /// leaves its dialog to the terminal.
    pub async fn serve(self, context: Context) -> Result<()> {
        let events = context.events.clone();
        let shared = Arc::new(Shared {
            context,
            book: Arc::new(Book::default()),
            next: AtomicU64::new(1),
            held: Arc::new(Semaphore::new(HELD)),
            watched: Arc::new(Semaphore::new(WATCHED)),
        });
        let clients = Arc::new(Semaphore::new(CLIENTS));
        let mut tasks = JoinSet::new();
        let mut failures = 0_u32;
        loop {
            while tasks.try_join_next().is_some() {}
            let next = async {
                // One place first: whoever does not get one waits in the queue.
                let place = clients.clone().acquire_owned().await;
                (place, self.socket.accept().await)
            };
            let (place, accepted) = tokio::select! {
                next = next => next,
                () = events.closed() => return Ok(()),
            };
            let place = place.map_err(|_| Error::Stopped("the hook listener"))?;
            match accepted {
                Ok((stream, _)) => {
                    failures = 0;
                    tasks.spawn(connection::serve(shared.clone(), stream, place));
                }
                // Those that wait in the queue are taken once there is one again.
                Err(error) if is_short(&error) => tokio::time::sleep(SHORT).await,
                Err(error) => {
                    failures += 1;
                    if failures >= 50 {
                        let source = SourceName::ClaudeHook;
                        let _ = events.send(SourceEvent::Gap { source }).await;
                        return Err(Error::File {
                            action: "cannot accept on",
                            path: self.path,
                            source: error,
                        });
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
}
