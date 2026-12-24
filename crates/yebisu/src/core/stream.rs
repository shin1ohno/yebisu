//! The byte stream under a Herdr 2 connection, event-driven around the
//! pinned client, which has no wake of its own: its thread writes what is
//! queued only between two reads (`Worker::serve`, at most 64 frames each
//! time) and expects a read to time out every 10 ms for that.
//!
//! - [`EventStream`] sleeps in its reads until the socket has bytes or
//!   someone queued a frame and nudged it (`backend.rs` nudges after every
//!   enqueue).
//! - [`Announced`] tells the session's worker when frames of its terminals
//!   were handed over, which the client does after a read returned.
//!
//! Neither changes a byte. Every wait has a long fallback ([`IDLE`]) that
//! nothing relies on; tests run with a minute.
mod frames;
mod wake;

use super::signal::Signal;
use crate::et::seam::{Link, Lively};
use frames::Frames;
use std::{
    io::{self, Read, Write},
    os::fd::AsFd,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use wake::Wake;

/// The longest a read waits when nothing comes and nobody nudges it.
pub(crate) const IDLE: Duration = Duration::from_secs(2);
/// How long a read of a socket waits while a call's frame is on its way to
/// the queue: the client queues it and waits for the answer in one function,
/// so nobody can nudge in between. Two or three such reads a call.
const CALLING: Duration = Duration::from_millis(1);

/// Ends the read a connection's thread waits in, so that it writes what is
/// queued: an SSH channel's [`Line`], or the ET session's own ([`Carried`]).
pub(crate) trait Nudge: Send + Sync {
    /// Frames were queued or the connection was told to stop. Never waits.
    fn nudge(&self);
    /// Keeps the reads short, the one that waits too, until the guard is
    /// dropped: for the frame of a blocking call about to start ([`Calls`]).
    fn lively(&self) -> Lively;
}

/// An ET session, whose stream ends its reads itself (docs/et-transport.md,
/// "When a read returns"). Weak: the stream owns the session, and neither
/// has a read to end once the client let the stream go.
pub(super) struct Carried(pub(super) Weak<dyn Link>);

impl Nudge for Carried {
    fn nudge(&self) {
        if let Some(link) = self.0.upgrade() {
            link.nudge();
        }
    }

    fn lively(&self) -> Lively {
        match self.0.upgrade() {
            Some(link) => link.lively(),
            None => Lively::new(()),
        }
    }
}

/// Where a stream announces frames; set once the worker runs.
pub(super) type Listener = Arc<OnceLock<Signal>>;

/// The outermost layer of every connection's stream, whatever carries it.
pub(super) struct Announced<S> {
    inner: S,
    listener: Listener,
    calls: Arc<Calls>,
    sent: Frames,
    received: Frames,
    /// Stream frames arrived in the last read. The client hands them over
    /// after that read returned and before it calls the stream again.
    fresh: bool,
}

impl<S> Announced<S> {
    pub(super) fn new(inner: S, listener: Listener, calls: Arc<Calls>) -> Self {
        Self {
            inner,
            listener,
            calls,
            sent: Frames::default(),
            received: Frames::default(),
            fresh: false,
        }
    }

    fn announce(&mut self) {
        if std::mem::take(&mut self.fresh) {
            self.raise();
        }
    }

    fn raise(&self) {
        if let Some(signal) = self.listener.get() {
            signal.raise();
        }
    }
}

impl<S: Read> Read for Announced<S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.announce();
        let count = self.inner.read(bytes)?;
        self.fresh = self
            .received
            .pass(bytes.get(..count).unwrap_or_default())
            .streams
            > 0;
        Ok(count)
    }
}

impl<S: Write> Write for Announced<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // The write that follows a read may take long; the frames are there.
        self.announce();
        let count = self.inner.write(bytes)?;
        let calls = self.sent.pass(bytes.get(..count).unwrap_or_default()).calls;
        if calls > 0 {
            self.calls.sent(calls);
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<S> Drop for Announced<S> {
    /// The client dropped the stream: it had already marked the connection
    /// lost. Before `inner`, whose own end (an SSH tunnel) may take long.
    fn drop(&mut self) {
        self.raise();
    }
}

/// The blocking calls of a connection. Each holds its thread ready until the
/// call's frame is out, not until the answer: on a slow network the thread
/// sleeps in between.
#[derive(Default)]
pub(super) struct Calls(Mutex<Book>);

#[derive(Default)]
struct Book {
    running: u64,
    started: u64,
    /// Of those started, the ones whose frame is out.
    written: u64,
    held: Option<Lively>,
}

impl Calls {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Call it before the call, and drop what it returns after.
    pub(super) fn begin(self: &Arc<Self>, nudge: &dyn Nudge) -> Calling {
        let mut book = self.book();
        book.running += 1;
        book.started += 1;
        // Each call anew: a guard taken before may have ended a read already.
        let earlier = book.held.replace(nudge.lively());
        drop(book);
        drop(earlier);
        Calling(Arc::clone(self))
    }

    /// The frames of `calls` calls went out.
    fn sent(&self, calls: u64) {
        let mut book = self.book();
        // A frame of a call that timed out in the queue counts for none.
        book.written = book.started.min(book.written + calls);
        if book.written == book.started {
            book.held = None;
        }
    }
}

/// A call that runs ([`Calls::begin`]).
pub(super) struct Calling(Arc<Calls>);

impl Drop for Calling {
    fn drop(&mut self) {
        let mut book = self.0.book();
        book.running = book.running.saturating_sub(1);
        if book.running == 0 {
            // A call that failed before it queued a frame has none to wait
            // for.
            book.written = book.started;
            book.held = None;
        }
    }
}

/// What the threads that queue frames share with the one that writes them.
#[derive(Clone)]
pub(super) struct Line(Arc<Shared>);

struct Shared {
    wake: Wake,
    /// Guards of [`Nudge::lively`] that live.
    lively: AtomicUsize,
}

impl Nudge for Line {
    fn nudge(&self) {
        self.0.wake.wake();
    }

    fn lively(&self) -> Lively {
        self.0.lively.fetch_add(1, Ordering::AcqRel);
        self.0.wake.wake();
        Lively::new(Held(Arc::clone(&self.0)))
    }
}

struct Held(Arc<Shared>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.lively.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A socket whose reads end when it has bytes, when its [`Line`] is nudged,
/// or after `idle`.
pub(super) struct EventStream<S> {
    inner: S,
    line: Arc<Shared>,
    idle: Duration,
    /// Bytes went out since the last read: more frames may wait behind the
    /// client's batch, so the next read does not sleep.
    wrote: bool,
}

impl<S> EventStream<S> {
    pub(super) fn new(inner: S, idle: Duration) -> io::Result<(Self, Line)> {
        let line = Arc::new(Shared {
            wake: Wake::new()?,
            lively: AtomicUsize::new(0),
        });
        let stream = Self {
            inner,
            line: Arc::clone(&line),
            idle,
            wrote: false,
        };
        Ok((stream, Line(line)))
    }
}

impl<S: Read + AsFd> Read for EventStream<S> {
    /// `WouldBlock` without bytes, which the client takes for a timeout.
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let timeout = if std::mem::take(&mut self.wrote) {
            Duration::ZERO
        } else if self.line.lively.load(Ordering::Acquire) > 0 {
            CALLING
        } else {
            self.idle
        };
        let ready = self.line.wake.wait(self.inner.as_fd(), timeout)?;
        if ready.socket {
            return self.inner.read(bytes);
        }
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl<S: Write> Write for EventStream<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.inner.write(bytes)?;
        self.wrote = true;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(all(test, unix))]
#[path = "stream_tests.rs"]
mod tests;
