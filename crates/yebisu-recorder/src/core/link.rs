//! The writing half of a connection, and what a viewer may ask for without
//! leaving a trace: attach, read, status, subscribe, credit, close.

use super::{
    discover::{Session, Settings},
    frame,
    wire::{self, Version},
};
use crate::{Error, Result};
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
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// Calls waiting for an answer; far more than there are terminals.
const MAX_ASKED: usize = 1 << 16;
/// Every row the core still has. 0.1.13 cuts larger numbers to 32 bits.
pub(crate) const ALL_HISTORY: u32 = 1_000_000;
/// Asking for more than the core gives (1000) makes `complete` mean what it
/// says; with 1000 a cut history is called complete.
const LEFTOVER: u32 = 1_000_000;
/// The last version whose attach I know to resize for an observer.
const OBSERVERS_RESIZE: Version = Version(0, 1, 13);
/// The first one that lets only a typing viewer claim the size.
const TYPING_CLAIMS: Version = Version(0, 1, 23);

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
    /// An observer takes the place of a guest.
    Replace,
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
}

/// How to sit down without moving anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seat {
    Observer,
    /// A viewer that could type but never does, for terminals that an observer
    /// would resize.
    Guest {
        cols: u16,
        rows: u16,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum Ask {
    Status,
    Subscribe,
    Attach {
        address: String,
        opening: Opening,
        guest: bool,
    },
    Read {
        address: String,
        reading: Reading,
    },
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
    settings: Mutex<Option<(Instant, Settings)>>,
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
        Self {
            id: hello.core.id,
            session,
            pid: status.pid,
            started: Moment(now.0.saturating_sub(status.uptime_ms)),
            version: Version::parse(&hello.version),
            features: hello.features,
            link,
            config,
            settings: Mutex::default(),
        }
    }

    pub fn offers(&self, feature: &str) -> bool {
        self.features.iter().any(|offered| offered == feature)
    }

    /// Its settings, read again at most once a second.
    pub fn settings(&self) -> Settings {
        let mut kept = lock(&self.settings);
        match &*kept {
            Some((read, settings)) if read.elapsed() < Duration::from_secs(1) => *settings,
            _ => {
                let settings = Settings::load(&self.config);
                *kept = Some((Instant::now(), settings));
                settings
            }
        }
    }

    pub fn seat(&self, cols: u16, rows: u16, created: Moment) -> Seat {
        seat(
            self.version,
            self.offers("size_control"),
            self.started,
            &self.settings(),
            (cols, rows),
            created,
        )
    }

    /// Asks for a terminal's stream, with up to `history` rows before its screen.
    pub fn attach(&self, address: &str, seat: Seat, history: u32, opening: Opening) -> Result<()> {
        let (observe, cols, rows) = match seat {
            Seat::Observer => (true, 0, 0),
            Seat::Guest { cols, rows } => (false, cols, rows),
        };
        let mut params = json!({
            "terminal": address, "observe": observe, "resumed": !observe,
            "cols": cols, "rows": rows, "history": history,
        });
        if self.offers("size_control") {
            params["size_control"] = Value::Bool(true);
        }
        let ask = Ask::Attach {
            address: address.to_owned(),
            opening,
            guest: !observe,
        };
        self.link.call("terminal.attach", &params, ask)
    }

    /// Reads a terminal's text. With lines of history only once it has ended:
    /// a live full-screen program would be scrolled for them.
    pub fn read(&self, address: &str, reading: Reading) -> Result<()> {
        let lines = match reading {
            Reading::Leftover => LEFTOVER,
            Reading::Last => 0,
        };
        let params = json!({"terminal": address, "lines": lines});
        let address = address.to_owned();
        self.link
            .call("terminal.read", &params, Ask::Read { address, reading })
    }
}

/// How to attach so that nothing is resized (docs/night-replay.md).
fn seat(
    version: Option<Version>,
    size_control: bool,
    started: Moment,
    settings: &Settings,
    size: (u16, u16),
    created: Moment,
) -> Seat {
    if size_control || version.is_some_and(|v| v >= TYPING_CLAIMS) || size == settings.headless {
        return Seat::Observer;
    }
    let known = version.is_some_and(|v| v <= OBSERVERS_RESIZE);
    // There every terminal starts at the headless size and returns to it when
    // the last viewer leaves. Another size on a core that has run since the
    // terminal was made therefore has a viewer behind it, who keeps it.
    let led = created.0 > started.0.saturating_add(2000)
        && settings.changed.is_none_or(|changed| changed < created);
    if known && led {
        Seat::Observer
    } else if known {
        // It ignores a viewer without a size, even one that is alone.
        Seat::Guest { cols: 0, rows: 0 }
    } else {
        let (cols, rows) = size;
        Seat::Guest { cols, rows }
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
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(Error::io("herdr-core socket"))?;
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
