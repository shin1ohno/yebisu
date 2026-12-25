//! Programs' copies (OSC 52) on Herdr 2. herdr-core passes a program's output
//! through as raw bytes, and the pinned emulator drops the escape, so the
//! connection's byte stream is read on its way in (`Tap`), as
//! `history_transport` counts it. Nothing is taken out or changed.
//!
//! The rules are Herdr 1's (its daemon and `osc52`): bounded UTF-8 text for
//! the standard clipboard only, and an empty write does not clear. A `?` read
//! is passed on with its pane; the view answers only when the user allowed it
//! (`terminal_view/clipboard_reads.rs`). Only the panes of the tab in use are attached, so
//! only they can copy; an observer (a preview) never does. An attach paints
//! the core's screen, not old output, so a reattach repeats no copy.
use super::history;
use crate::{live::Live, osc52};
use serde_json::Value;
use sheprd_backend::TerminalId;
use sheprd_core_client::{
    Core, CoreBackend,
    frame::{HEADER, Kind, MAX_PAYLOAD},
};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, Read, Write},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

#[path = "clipboard/scanner.rs"]
mod scanner;
use scanner::Scanner;

/// The largest request or reply on channel 0 read for an attach; a longer one
/// (an image, a document) passes unread.
const MAX_CONTROL: usize = 1 << 20;
/// Attached terminals, and attaches without an answer, followed at once.
const MAX_ROUTES: usize = 64;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One connection's copies on their way to its worker, with the terminal
/// each came from, oldest first; at most `osc52::MAX_PENDING`.
#[derive(Default)]
pub(super) struct Copies(Mutex<VecDeque<(Arc<str>, String)>>, Mutex<Asks>);

/// The terminals that asked for the clipboard, each once.
type Asks = Vec<Arc<str>>;

impl Copies {
    fn push(&self, terminal: &Arc<str>, text: String) {
        let mut waiting = locked(&self.0);
        if waiting.len() == osc52::MAX_PENDING {
            waiting.pop_front();
        }
        waiting.push_back((Arc::clone(terminal), text));
    }

    fn ask(&self, terminal: &Arc<str>) {
        let mut waiting = locked(&self.1);
        if waiting.len() < osc52::MAX_PENDING && !waiting.contains(terminal) {
            waiting.push(Arc::clone(terminal));
        }
    }

    /// Hands what waits to the view when it came from one of `panes`, the
    /// drawn tab's, and drops the rest: nothing waits for a later tab.
    pub(super) fn deliver(&self, panes: &[TerminalId], inbox: &Mutex<Live>) {
        let waiting = std::mem::take(&mut *locked(&self.0));
        let asks = std::mem::take(&mut *locked(&self.1));
        let drawn = |from: &str| panes.iter().any(|pane| pane.as_str() == from);
        let mut texts = waiting
            .into_iter()
            .filter(|(from, _)| drawn(from))
            .map(|(_, text)| text)
            .peekable();
        let mut asks = asks.iter().filter(|from| drawn(from)).peekable();
        if texts.peek().is_none() && asks.peek().is_none() {
            return;
        }
        let mut live = locked(inbox);
        for pane in asks {
            if live.clipboard_asks.len() < osc52::MAX_PENDING
                && !live.clipboard_asks.iter().any(|asked| **asked == **pane)
            {
                live.clipboard_asks.push(pane.to_string());
            }
        }
        for text in texts {
            if live.clipboard.len() == osc52::MAX_PENDING {
                live.clipboard.pop_front();
            }
            live.clipboard.push_back(text);
        }
        live.dirty = true;
    }
}

/// The copies of each open connection, by its core's address: the pinned
/// `CoreBackend` has no place for them. An entry dies with its connection.
static OPEN: Mutex<Vec<(usize, Weak<Copies>)>> = Mutex::new(Vec::new());

fn key(backend: &CoreBackend) -> usize {
    std::ptr::from_ref(backend.core()).addr()
}

/// `Core::over` with the history policy, and the copies read from `stream`.
pub(crate) fn over(stream: impl Read + Write + Send + 'static) -> crate::Result<CoreBackend> {
    let copies = Arc::new(Copies::default());
    let backend = history::backend(Core::over(Tap::new(stream, Arc::clone(&copies)))?);
    let mut open = locked(&OPEN);
    // The address of a core that is gone may be this one's now.
    open.retain(|(at, copies)| *at != key(&backend) && copies.strong_count() > 0);
    open.push((key(&backend), Arc::downgrade(&copies)));
    Ok(backend)
}

/// The copies of `backend`'s connection; an empty queue for one not made
/// by `over`, or already gone.
pub(super) fn of(backend: &CoreBackend) -> Arc<Copies> {
    locked(&OPEN)
        .iter()
        .find(|(at, _)| *at == key(backend))
        .and_then(|(_, copies)| copies.upgrade())
        .unwrap_or_default()
}

/// One direction of the connection cut into frames, without keeping them.
#[derive(Default)]
struct Frames {
    greeted: bool,
    header: [u8; HEADER],
    filled: usize,
    /// The payload still to come, once the header is whole.
    left: usize,
    broken: bool,
}

/// A piece of one frame's payload.
struct Piece<'a> {
    channel: u32,
    kind: Kind,
    bytes: &'a [u8],
    /// The payload's length.
    whole: usize,
    last: bool,
}

impl Frames {
    fn feed(&mut self, mut bytes: &[u8], mut take: impl FnMut(Piece<'_>)) {
        // One JSON line each way comes before the frames.
        if !self.greeted {
            let Some(end) = memchr::memchr(b'\n', bytes) else {
                return;
            };
            self.greeted = true;
            bytes = &bytes[end + 1..];
        }
        // An empty payload is due as soon as its header is whole.
        while !self.broken && (!bytes.is_empty() || (self.filled == HEADER && self.left == 0)) {
            if self.filled < HEADER {
                let count = (HEADER - self.filled).min(bytes.len());
                self.header[self.filled..self.filled + count].copy_from_slice(&bytes[..count]);
                self.filled += count;
                bytes = &bytes[count..];
                if self.filled < HEADER {
                    return;
                }
                self.left = self.whole();
            }
            // The client ends the connection on such a frame; read no further.
            let Ok(kind) = Kind::try_from(self.header[4]) else {
                self.broken = true;
                return;
            };
            if self.left > MAX_PAYLOAD {
                self.broken = true;
                return;
            }
            let (now, rest) = bytes.split_at(self.left.min(bytes.len()));
            self.left -= now.len();
            bytes = rest;
            let last = self.left == 0;
            let [a, b, c, d, ..] = self.header;
            take(Piece {
                channel: u32::from_le_bytes([a, b, c, d]),
                kind,
                bytes: now,
                whole: self.whole(),
                last,
            });
            if last {
                self.filled = 0;
            }
        }
    }

    fn whole(&self) -> usize {
        let [.., a, b, c, d] = self.header;
        u32::from_le_bytes([a, b, c, d]) as usize
    }
}

/// Which channel carries which terminal's output, read from the attach
/// requests and their answers.
struct Reader {
    inbound: Frames,
    outbound: Frames,
    request: Vec<u8>,
    reply: Vec<u8>,
    asked: BTreeMap<u64, Arc<str>>,
    routes: BTreeMap<u32, (Arc<str>, Scanner)>,
    copies: Arc<Copies>,
}

/// Adds a piece of a channel 0 message to `buffer`; the message once whole.
/// One over `MAX_CONTROL` is never kept.
fn message(buffer: &mut Vec<u8>, piece: &Piece<'_>) -> Option<Vec<u8>> {
    if piece.whole > MAX_CONTROL {
        return None;
    }
    buffer.extend_from_slice(piece.bytes);
    piece.last.then(|| std::mem::take(buffer))
}

impl Reader {
    fn sent(&mut self, bytes: &[u8]) {
        let Self {
            outbound,
            request,
            asked,
            routes,
            ..
        } = self;
        outbound.feed(bytes, |piece| match (piece.channel, piece.kind) {
            (0, Kind::Data) => {
                if let Some(whole) = message(request, &piece)
                    && let Some((id, terminal)) = attach(&whole)
                    && asked.len() < MAX_ROUTES
                {
                    asked.insert(id, terminal);
                }
            }
            (channel, Kind::Close) => {
                routes.remove(&channel);
            }
            _ => {}
        });
    }

    fn received(&mut self, bytes: &[u8]) {
        let Self {
            inbound,
            reply,
            asked,
            routes,
            copies,
            ..
        } = self;
        inbound.feed(bytes, |piece| match (piece.channel, piece.kind) {
            // Replies are read only while an attach waits for its own.
            (0, Kind::Data) if !asked.is_empty() || !reply.is_empty() => {
                if let Some(whole) = message(reply, &piece)
                    && let Ok(answer) = serde_json::from_slice::<Value>(&whole)
                    && let Some(terminal) = answer["id"].as_u64().and_then(|id| asked.remove(&id))
                    && let Some(channel) = answer["result"]["channel"].as_u64()
                    && let Ok(channel) = u32::try_from(channel)
                    && routes.len() < MAX_ROUTES
                {
                    routes.insert(channel, (terminal, Scanner::default()));
                }
            }
            (0, _) => {}
            (channel, Kind::Data) => {
                if let Some((terminal, scanner)) = routes.get_mut(&channel) {
                    scanner.feed(piece.bytes, |text| copies.push(terminal, text));
                    if scanner.take_asked() {
                        copies.ask(terminal);
                    }
                }
            }
            (channel, Kind::Close) => {
                routes.remove(&channel);
            }
            _ => {}
        });
    }
}

/// The id and terminal of a request that attaches to type, not to observe.
fn attach(request: &[u8]) -> Option<(u64, Arc<str>)> {
    memchr::memmem::find(request, b"terminal.attach")?;
    let request: Value = serde_json::from_slice(request).ok()?;
    let params = &request["params"];
    if request["method"] != "terminal.attach" || params["observe"] == true {
        return None;
    }
    Some((request["id"].as_u64()?, params["terminal"].as_str()?.into()))
}

/// The connection's stream, read by its one worker thread, so no lock is
/// taken except to hand over a copy.
struct Tap<S> {
    stream: S,
    reader: Reader,
}

impl<S> Tap<S> {
    fn new(stream: S, copies: Arc<Copies>) -> Self {
        Self {
            stream,
            reader: Reader {
                inbound: Frames::default(),
                outbound: Frames::default(),
                request: Vec::new(),
                reply: Vec::new(),
                asked: BTreeMap::new(),
                routes: BTreeMap::new(),
                copies,
            },
        }
    }
}

impl<S: Read> Read for Tap<S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = self.stream.read(bytes)?;
        self.reader.received(bytes.get(..count).unwrap_or_default());
        Ok(count)
    }
}

impl<S: Write> Write for Tap<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.stream.write(bytes)?;
        self.reader.sent(bytes.get(..count).unwrap_or_default());
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
#[path = "clipboard/issue_tests.rs"]
mod issue_tests;
#[cfg(test)]
#[path = "clipboard/tap_tests.rs"]
mod tap_tests;
#[cfg(test)]
#[path = "clipboard/window_tests.rs"]
mod window_tests;
