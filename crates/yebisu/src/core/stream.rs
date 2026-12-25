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
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    time::Duration,
};
use wake::Wake;

/// The longest a read waits when nothing comes and nobody nudges it.
pub(super) const IDLE: Duration = Duration::from_secs(2);
/// How long a read waits while a call's frame is on its way to the queue: the
/// client queues it and waits for the answer in one function, so nobody can
/// nudge in between. Two or three such reads a call.
const CALLING: Duration = Duration::from_millis(1);

/// Ends the read a connection's thread waits in, so that it writes what is
/// queued: an SSH channel's [`Line`], or the ET session's own ([`Carried`]).
pub(crate) trait Nudge: Send + Sync {
    /// Frames were queued or the connection was told to stop. Never waits.
    fn nudge(&self);
    /// Holds the thread ready for the frame of a blocking call about to
    /// start; dropped when the call returned.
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
    received: Frames,
    /// Stream frames arrived in the last read. The client hands them over
    /// after that read returned and before it calls the stream again.
    fresh: bool,
}

impl<S> Announced<S> {
    pub(super) fn new(inner: S, listener: Listener) -> Self {
        Self {
            inner,
            listener,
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
        self.inner.write(bytes)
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

/// What the threads that queue frames share with the one that writes them.
#[derive(Clone)]
pub(super) struct Line(Arc<Shared>);

struct Shared {
    wake: Wake,
    calls: Mutex<Calls>,
}

/// Blocking calls, and those of them whose frame is out.
#[derive(Default)]
struct Calls {
    running: u64,
    started: u64,
    written: u64,
}

impl Shared {
    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a call's frame is still to be written.
    fn calling(&self) -> bool {
        let calls = self.calls();
        calls.written < calls.started
    }
}

impl Nudge for Line {
    fn nudge(&self) {
        self.0.wake.wake();
    }

    fn lively(&self) -> Lively {
        let mut calls = self.0.calls();
        calls.running += 1;
        calls.started += 1;
        drop(calls);
        self.0.wake.wake();
        Lively::new(Calling(Arc::clone(&self.0)))
    }
}

struct Calling(Arc<Shared>);

impl Drop for Calling {
    fn drop(&mut self) {
        let mut calls = self.0.calls();
        calls.running = calls.running.saturating_sub(1);
        if calls.running == 0 {
            // A call that failed before it queued a frame has none to wait
            // for.
            calls.written = calls.started;
        }
    }
}

/// A socket whose reads end when it has bytes, when its [`Line`] is nudged,
/// or after `idle`.
pub(super) struct EventStream<S> {
    inner: S,
    line: Arc<Shared>,
    idle: Duration,
    sent: Frames,
    /// Bytes went out since the last read: more frames may wait behind the
    /// client's batch, so the next read does not sleep.
    wrote: bool,
}

impl<S> EventStream<S> {
    pub(super) fn new(inner: S, idle: Duration) -> io::Result<(Self, Line)> {
        let line = Arc::new(Shared {
            wake: Wake::new()?,
            calls: Mutex::default(),
        });
        let stream = Self {
            inner,
            line: Arc::clone(&line),
            idle,
            sent: Frames::default(),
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
        } else if self.line.calling() {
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
        let calls = self.sent.pass(bytes.get(..count).unwrap_or_default()).calls;
        if calls > 0 {
            let mut line = self.line.calls();
            // A frame of a call that timed out in the queue counts for none.
            line.written = line.started.min(line.written + calls);
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(all(test, unix))]
#[path = "stream_tests.rs"]
mod tests;
