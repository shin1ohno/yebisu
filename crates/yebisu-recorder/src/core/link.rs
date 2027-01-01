//! The writing half of a connection, and what a viewer may ask for without
//! leaving a trace: attach, read, status, subscribe, credit, close.

use super::{
    discover::{Session, Settings},
    frame, tty,
    wire::{self, Version},
};
use crate::{Error, Result, limits};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Write,
    net::Shutdown,
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use yebisu_recall::model::Moment;

/// Calls waiting for an answer; far more than there are terminals.
const MAX_ASKED: usize = 1 << 16;
/// Every row the core still has. 0.1.13 cuts larger numbers to 32 bits.
pub(crate) const ALL_HISTORY: u32 = 1_000_000;
/// Asking for more than the core gives (1000) makes `complete` mean what it
/// says; with 1000 a cut history is called complete.
const LEFTOVER: u32 = 1_000_000;
/// Seconds after which [`Core::listen`] is answered without any output.
const PATIENCE: u32 = 900;
/// The last version whose rule for sizes I know to be the old one: any viewer
/// that comes or goes applies it.
const OBSERVERS_RESIZE: Version = Version(0, 1, 13);
/// The first one that lets only a typing viewer claim the size.
const TYPING_CLAIMS: Version = Version(0, 1, 23);

/// Whether a core of this version sends in the way that [`super::hearing`] rests
/// on. I have read these; of any other nothing is concluded, and a gap starts at
/// the last output that was read.
fn sends_as_known(version: Version) -> bool {
    matches!(version, Version(0, 1, 10..=13 | 23))
}

/// A stream on one of the connections made so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Channel {
    pub generation: u32,
    pub number: u32,
}

/// Why a terminal is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opening {
    /// It was seen for the first time on this connection.
    First,
    /// Its stream was interrupted.
    Again,
    /// The recorder's screen seems to differ from the core's.
    Check,
}

/// Why a terminal's text is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reading {
    /// It ended before it could be attached, or while nothing was attached.
    Leftover,
    /// To compare the last screen of one that ended.
    Last,
    /// It runs, and a viewer would resize it: the screen is all there is.
    Glance,
}

#[derive(Debug, Clone)]
pub(crate) enum Ask {
    Status,
    Subscribe,
    Attach {
        address: String,
        opening: Opening,
        /// No later than when it was asked for.
        asked: Moment,
    },
    Read {
        address: String,
        reading: Reading,
    },
    /// To hear when the program prints something.
    Stir {
        address: String,
    },
    /// Nothing: that it is answered is what counts, see [`super::hearing`].
    Word,
}

/// A core this recorder is connected to.
#[derive(Debug)]
pub(crate) struct Core {
    pub id: String,
    pub session: Session,
    pub pid: u32,
    /// When it started, by its own uptime.
    pub started: Moment,
    pub version: Option<Version>,
    pub features: Vec<String>,
    pub link: Link,
    config: PathBuf,
}

impl Core {
    pub fn new(
        hello: wire::Hello,
        session: Session,
        link: Link,
        config: PathBuf,
        status: wire::ServerStatus,
        now: Moment,
    ) -> Self {
        // It may read another file than this recorder's environment names.
        let config = tty::core_config(status.pid).unwrap_or(config);
        Self {
            id: hello.core.id,
            session,
            pid: status.pid,
            started: Moment(now.0.saturating_sub(status.uptime_ms)),
            version: Version::parse(&hello.version),
            features: hello.features,
            link,
            config,
        }
    }

    pub fn offers(&self, feature: &str) -> bool {
        self.features.iter().any(|offered| offered == feature)
    }

    /// Whether it can be told until when a stream was heard.
    pub fn is_heard(&self) -> bool {
        self.version.is_some_and(sends_as_known)
    }

    /// Whether an observer may join the terminal of this size and leave it, in
    /// whatever way, without a change of its size. `applied`: a moment at which
    /// this core gave the terminal the size of its typing viewer, or the
    /// headless one for want of any.
    pub fn may_watch(&self, size: (u16, u16), applied: Option<Moment>) -> bool {
        let settings = Settings::load(&self.config);
        self.version.is_some_and(|v| v >= TYPING_CLAIMS)
            || self.offers("size_control")
            || size == settings.headless
            // Another size than the headless one has a typing viewer behind it
            // then. When that one goes the core changes the size itself.
            || applied.is_some_and(|at| settings.changed.is_some_and(|changed| changed < at))
    }

    /// When this core gave a new terminal its first size, if it is the one that
    /// made it and has the size rule I know.
    pub fn made(&self, created: Moment) -> Option<Moment> {
        let since = self.started.0.saturating_add(2000);
        let known = self.version.is_some_and(|v| v <= OBSERVERS_RESIZE);
        (known && created.0 > since).then_some(created)
    }

    /// Whether the reader attaches a terminal as soon as it hears of it.
    pub fn welcomes(&self, terminal: &wire::Terminal) -> bool {
        self.may_watch(
            (terminal.cols, terminal.rows),
            self.made(terminal.created()),
        )
    }

    /// Asks for a terminal's stream, with up to `history` rows before its screen.
    /// `asked`: a moment that is not after now.
    pub fn attach(
        &self,
        address: &str,
        history: u32,
        opening: Opening,
        asked: Moment,
    ) -> Result<()> {
        let mut params = json!({
            "terminal": address, "observe": true, "cols": 0, "rows": 0, "history": history,
        });
        if self.offers("size_control") {
            params["size_control"] = Value::Bool(true);
        }
        let ask = Ask::Attach {
            address: address.to_owned(),
            opening,
            asked,
        };
        self.link.call("terminal.attach", &params, ask)
    }

    /// Reads a terminal's text. With lines of history only once it has ended:
    /// a live full-screen program would be scrolled for them.
    pub fn read(&self, address: &str, reading: Reading) -> Result<()> {
        let lines = match reading {
            Reading::Leftover => LEFTOVER,
            Reading::Last | Reading::Glance => 0,
        };
        let params = json!({"terminal": address, "lines": lines});
        let address = address.to_owned();
        self.link
            .call("terminal.read", &params, Ask::Read { address, reading })
    }
}

impl Core {
    /// Asks to be told when the program next prints anything. The core keeps the
    /// question beside the terminal and says so at once; nobody else notices, for
    /// it names no caller. It is no proof of silence: while somebody has the
    /// program scrolled for its history, what it prints is withheld here as well.
    pub fn listen(&self, address: &str) -> Result<()> {
        if self
            .version
            .is_none_or(|version| version > OBSERVERS_RESIZE)
        {
            return Ok(());
        }
        let params = json!({"terminal": address, "output": "", "timeout": PATIENCE});
        let address = address.to_owned();
        self.link
            .call("terminal.wait", &params, Ask::Stir { address })
    }
}

/// Sends whole frames; the reading half belongs to the reader.
#[derive(Debug)]
pub(crate) struct Link {
    pub generation: u32,
    stream: UnixStream,
    writing: Mutex<()>,
    next: AtomicU64,
    asked: Mutex<HashMap<u64, Ask>>,
}

impl Link {
    pub fn new(generation: u32, stream: UnixStream) -> Result<Self> {
        // A core that does not read for so long is not going to.
        limits::write(&stream, Duration::from_secs(10)).map_err(Error::io("herdr-core socket"))?;
        Ok(Self {
            generation,
            stream,
            writing: Mutex::default(),
            next: AtomicU64::new(1),
            asked: Mutex::default(),
        })
    }

    pub fn call(&self, method: &str, params: &Value, ask: Ask) -> Result<()> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        {
            let mut asked = lock(&self.asked);
            if asked.len() >= MAX_ASKED {
                return Err(Error::Overloaded);
            }
            asked.insert(id, ask);
        }
        self.send(&frame::encode(
            0,
            frame::DATA,
            &wire::call(id, method, params),
        )?)
    }

    /// What the call `id` was for, once.
    pub fn answered(&self, id: u64) -> Option<Ask> {
        lock(&self.asked).remove(&id)
    }

    /// Leaves a stream. The core answers with an empty CLOSE.
    pub fn leave(&self, channel: Channel) -> Result<()> {
        if channel.generation != self.generation {
            return Ok(());
        }
        self.send(&frame::encode(channel.number, frame::CLOSE, b"")?)
    }

    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        let _whole = lock(&self.writing);
        (&self.stream).write_all(bytes).map_err(|_| {
            // Half a frame may be out: nothing after it would be understood.
            self.shut();
            Error::Disconnected
        })
    }

    /// Ends the connection; the reader sees the end of it.
    pub fn shut(&self) {
        // An error means that it has ended already.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
