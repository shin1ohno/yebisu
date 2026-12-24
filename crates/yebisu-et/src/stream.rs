//! `EtStream`, the byte stream Herdr 2's `Core::over` reads and writes
//! (F:sheprd-core-client/src/connection.rs:136-147), and `EtHandle`, its
//! liveness, nudge and kill controls. One worker thread owns the socket: it
//! dials, moves bytes between the socket and the [`Session`], and dials again
//! after a loss, so neither the reader nor the UI thread ever blocks on the
//! network (R:AGENTS.md:9).
//!
//! Neither side looks for work on a clock. The worker sleeps until its socket
//! has something, the session's next deadline or redial is due, or a caller
//! gave it work (`wake`); the reader sleeps until there is output or a nudge
//! (`bell`).
//!
//! - A read without output returns `TimedOut` at once after a nudge, a write
//!   or a dial that failed, and otherwise after `Timing::poll`, or
//!   `Timing::idle` once its caller has nudged, also while disconnected; Core
//!   treats that kind as waiting
//!   (F:sheprd-core-client/src/connection.rs:378-383). It returns EOF only
//!   once the session has ended and its output is drained.
//! - A write goes into the session's bounded input. When it is full, the
//!   write waits at most `Timing::write_wait` and then returns `TimedOut`.
//! - Standard error never enters the stream; [`EtHandle::stderr_tail`] keeps
//!   its last 64 KiB for a loss's detail.
//!
//! Dropping the stream stops the worker and closes the socket; etserver keeps
//! the session until its disconnect timeout. Call [`EtHandle::kill`] first to
//! end it.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Instant;

use crate::bell::{Bell, Rung};
use crate::session::{Session, Status, Timing};
use crate::wake::Wake;
use crate::{Error, Result};

/// Bytes read from the socket at a time.
const READ_CHUNK: usize = 64 * 1024;

/// Opens a TCP connection to etserver, for the first connection and for every
/// reconnection. It runs on the worker thread.
pub type Dial = Box<dyn FnMut() -> io::Result<TcpStream> + Send>;

struct State {
    session: Session,
    closing: bool,
}

struct Shared {
    state: Mutex<State>,
    /// The session changed: for a write that waits for room, and for
    /// `check_now()` and `kill()`.
    changed: Condvar,
    /// What the reader waits on.
    bell: Bell,
    /// What the worker waits on.
    wake: Wake,
}

impl Shared {
    /// Tells every waiter what the worker did to `session`; the reader only
    /// when there is something to read, so an idle link does not wake it.
    fn announce(&self, session: &Session) {
        if session.output_len() > 0 || session.status() == Status::Ended {
            self.bell.ready();
        }
        self.changed.notify_all();
    }
}

/// The session's byte stream. No Debug: its session holds the passkey.
pub struct EtStream {
    shared: Arc<Shared>,
    timing: Timing,
}

/// Liveness, nudge, kill and diagnostics of a running stream.
#[derive(Clone)]
pub struct EtHandle {
    shared: Arc<Shared>,
    timing: Timing,
}

/// Keeps a stream's reads short until it is dropped ([`EtHandle::lively`]).
#[must_use = "the stream is lively only while this lives"]
pub struct Lively {
    shared: Arc<Shared>,
}

/// Starts the worker for `session`, which dials with `dial` at once.
pub fn spawn(session: Session, dial: Dial, timing: Timing) -> Result<(EtStream, EtHandle)> {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            session,
            closing: false,
        }),
        changed: Condvar::new(),
        bell: Bell::new(timing.poll, timing.idle),
        wake: Wake::new()?,
    });
    let worker = Arc::clone(&shared);
    thread::Builder::new()
        .name("yebisu-et".to_owned())
        .spawn(move || run(&worker, dial, timing))?;
    Ok((
        EtStream {
            shared: Arc::clone(&shared),
            timing,
        },
        EtHandle { shared, timing },
    ))
}

impl Read for EtStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let since = Instant::now();
        loop {
            self.shared.bell.looking();
            let mut state = lock(&self.shared)?;
            let count = state.session.read_output(buf);
            let drained = state.session.drained();
            let ended = state.session.status() == Status::Ended;
            drop(state);
            if drained {
                // The worker left the socket alone while the output was full.
                self.shared.wake.ring();
            }
            if count > 0 {
                self.shared.bell.answered();
                return Ok(count);
            }
            if ended {
                return Ok(0);
            }
            if self.shared.bell.wait(since) == Rung::Quiet {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
        }
    }
}

impl Write for EtStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + self.timing.write_wait;
        let mut state = lock(&self.shared)?;
        loop {
            if state.session.status() == Status::Ended {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            let count = state.session.write_input(buf);
            if count > 0 {
                drop(state);
                self.shared.wake.ring();
                // Core reads after at most 64 queued frames
                // (F:sheprd-core-client/src/connection.rs:47-48), with one
                // nudge for them all: the next read returns, so that the rest
                // is not left for the one after.
                self.shared.bell.return_once();
                return Ok(count);
            }
            state = wait_until(&self.shared, state, deadline)?.ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "ET resend buffer stayed full")
            })?;
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for EtStream {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.closing = true;
        }
        self.shared.wake.ring();
    }
}

impl Drop for Lively {
    fn drop(&mut self) {
        self.shared.bell.release();
    }
}

impl EtHandle {
    /// Returns the stream's current read, or its next one, with `TimedOut`
    /// at once, so that its thread writes what the caller has just queued for
    /// it. Queue first, then nudge. Nudges before the read returns count
    /// once.
    ///
    /// The first nudge also tells the stream that its caller nudges: from
    /// then on a read without output waits `Timing::idle`, no longer
    /// `Timing::poll`, and whatever is queued without a nudge waits as long.
    /// Never waits for the session or the network, so any thread may call it.
    pub fn nudge(&self) {
        self.shared.bell.nudge();
    }

    /// While the guard lives, a read without output waits at most
    /// `Timing::poll`: for a call that queues and then blocks on the answer,
    /// all inside one function, so that its caller cannot nudge in between.
    /// Guards count: the stream is lively until the last one is dropped.
    pub fn lively(&self) -> Lively {
        self.shared.bell.hold();
        Lively {
            shared: Arc::clone(&self.shared),
        }
    }

    /// Where the session stands; `Ended` if its lock was poisoned.
    pub fn status(&self) -> Status {
        self.shared
            .state
            .lock()
            .map_or(Status::Ended, |state| state.session.status())
    }

    /// Sends one KEEP_ALIVE and reports whether an authenticated packet
    /// arrives within `Timing::check`. False at once while not connected,
    /// and false while the output waits for its reader, which holds the
    /// probe back. Blocks the caller, so it belongs on a worker, never the UI
    /// thread.
    pub fn check_now(&self) -> bool {
        let Ok(mut state) = self.shared.state.lock() else {
            return false;
        };
        if state.session.status() != Status::Connected {
            return false;
        }
        let mark = state.session.confirmed();
        state.session.probe();
        self.shared.wake.ring();
        let deadline = Instant::now() + self.timing.check;
        loop {
            if state.session.confirmed() > mark {
                return true;
            }
            if state.session.status() == Status::Ended {
                return false;
            }
            match wait_until(&self.shared, state, deadline) {
                Ok(Some(next)) => state = next,
                Ok(None) | Err(_) => return false,
            }
        }
    }

    /// Sends KILL_SESSION and reports whether etserver acknowledged it within
    /// `Timing::check`. Blocks the caller up to that long, so it belongs on a
    /// worker, never the UI thread (review 7d32a9f0, item 5).
    pub fn kill(&self) -> bool {
        let Ok(mut state) = self.shared.state.lock() else {
            return false;
        };
        state.session.kill();
        self.shared.wake.ring();
        let deadline = Instant::now() + self.timing.check;
        loop {
            if state.session.killed() {
                return true;
            }
            if state.session.status() == Status::Ended {
                return false;
            }
            match wait_until(&self.shared, state, deadline) {
                Ok(Some(next)) => state = next,
                Ok(None) | Err(_) => return false,
            }
        }
    }

    /// The last 64 KiB of the command's standard error.
    pub fn stderr_tail(&self) -> Vec<u8> {
        self.shared
            .state
            .lock()
            .map(|state| state.session.stderr_tail())
            .unwrap_or_default()
    }

    /// Bytes of output waiting for the reader.
    pub fn output_len(&self) -> usize {
        self.shared
            .state
            .lock()
            .map_or(0, |state| state.session.output_len())
    }

    /// Connections lost so far.
    pub fn losses(&self) -> u64 {
        self.shared
            .state
            .lock()
            .map_or(0, |state| state.session.losses())
    }

    /// Why the last connection was lost, or why the session ended.
    pub fn reason(&self) -> Option<String> {
        let state = self.shared.state.lock().ok()?;
        match state.session.end_reason() {
            Some(error) => Some(error.to_string()),
            None => state.session.last_loss().map(ToString::to_string),
        }
    }

    /// The command's exit status, once etserver sent it.
    pub fn exit_status(&self) -> Option<i32> {
        self.shared
            .state
            .lock()
            .ok()
            .and_then(|state| state.session.exit_status())
    }
}

fn lock(shared: &Shared) -> io::Result<MutexGuard<'_, State>> {
    shared.state.lock().map_err(|_| poisoned())
}

fn poisoned() -> io::Error {
    io::Error::other("yebisu-et session lock poisoned")
}

/// Waits for a change until `deadline`; `None` once it has passed.
fn wait_until<'a>(
    shared: &'a Shared,
    state: MutexGuard<'a, State>,
    deadline: Instant,
) -> io::Result<Option<MutexGuard<'a, State>>> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Ok(None);
    }
    let (state, _) = shared
        .changed
        .wait_timeout(state, left)
        .map_err(|_| poisoned())?;
    Ok(Some(state))
}

/// What the worker does next.
enum Step {
    Dial,
    /// Wait for the next dial.
    Rest,
    Exchange(Turn),
    Stop,
}

/// One turn of the worker at its socket.
struct Turn {
    outgoing: Vec<u8>,
    /// Whether the session takes more bytes now.
    read: bool,
    /// When the session's clocks need the next turn.
    until: Option<Instant>,
}

fn run(shared: &Shared, mut dial: Dial, timing: Timing) {
    let mut socket: Option<TcpStream> = None;
    let mut next_dial = Instant::now();
    let mut chunk = vec![0_u8; READ_CHUNK];
    loop {
        match plan(shared, &mut socket, &mut next_dial, &timing) {
            Step::Stop => break,
            Step::Rest => {
                if shared.wake.wait(None, Some(next_dial)).is_err() {
                    thread::sleep(timing.poll);
                }
            }
            Step::Dial => {
                let dialed = dial().and_then(|stream| configure(stream, &timing));
                let Ok(mut state) = shared.state.lock() else {
                    break;
                };
                match dialed {
                    Ok(stream) => {
                        if state.session.connect(Instant::now()).is_ok() {
                            socket = Some(stream);
                        }
                    }
                    Err(error) => {
                        state.session.fail(Error::Io(error));
                        next_dial = Instant::now() + timing.retry;
                        // The dial may have refused for good: its reader asks
                        // between reads (Y:et/transport.rs, `Carrying`).
                        shared.bell.return_once();
                    }
                }
                shared.announce(&state.session);
            }
            Step::Exchange(turn) => {
                let Some(stream) = socket.as_mut() else {
                    continue;
                };
                if let Err(error) = exchange(shared, stream, &turn, &mut chunk) {
                    socket = None;
                    next_dial = Instant::now() + timing.retry;
                    let Ok(mut state) = shared.state.lock() else {
                        break;
                    };
                    state.session.fail(error);
                    shared.announce(&state.session);
                }
            }
        }
    }
    drop(socket);
    if let Ok(mut state) = shared.state.lock() {
        // The worker is gone: the session cannot go on.
        state.session.fail(Error::Ended);
    }
    // Also with a poisoned lock, which the waiters then report.
    shared.bell.ready();
    shared.changed.notify_all();
}

/// Runs the session's clocks and decides the worker's next step.
fn plan(
    shared: &Shared,
    socket: &mut Option<TcpStream>,
    next_dial: &mut Instant,
    timing: &Timing,
) -> Step {
    let Ok(mut state) = shared.state.lock() else {
        return Step::Stop;
    };
    let now = Instant::now();
    state.session.poll(now);
    shared.announce(&state.session);
    let status = state.session.status();
    if state.closing || status == Status::Ended {
        return Step::Stop;
    }
    if status == Status::Disconnected && socket.is_some() {
        // The session lost this connection on its own: a timeout, a missed
        // keep-alive, or a packet that did not authenticate.
        *socket = None;
        *next_dial = now + timing.retry;
    }
    if socket.is_some() {
        Step::Exchange(Turn {
            outgoing: state.session.take_transmit(),
            read: state.session.wants_bytes(),
            until: state.session.next_deadline(),
        })
    } else if now >= *next_dial {
        Step::Dial
    } else {
        Step::Rest
    }
}

/// Writes the session's bytes, then waits for the socket, a ring or the
/// session's deadline, and reads once if the socket has something.
fn exchange(shared: &Shared, stream: &mut TcpStream, turn: &Turn, chunk: &mut [u8]) -> Result<()> {
    if !turn.outgoing.is_empty() {
        stream.write_all(&turn.outgoing)?;
    }
    // While the output waits for its reader, the socket is left to TCP's
    // window and out of the wait: poll(2) reports a closed peer whatever it
    // is asked for, so with the socket in it the wait would never last.
    let waited = turn.read.then_some(&*stream);
    if !shared.wake.wait(waited, turn.until)? {
        return Ok(());
    }
    let count = match stream.read(chunk) {
        Ok(0) => return Err(Error::Closed),
        Ok(count) => count,
        Err(error) if waiting(&error) => return Ok(()),
        Err(error) => return Err(Error::Io(error)),
    };
    let Ok(mut state) = shared.state.lock() else {
        return Err(Error::Ended);
    };
    state
        .session
        .receive(Instant::now(), chunk.get(..count).unwrap_or_default());
    shared.announce(&state.session);
    Ok(())
}

fn waiting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// The socket stays blocking: the worker reads it only once it has something,
/// and the read timeout bounds a read whose bytes were gone by then.
fn configure(stream: TcpStream, timing: &Timing) -> io::Result<TcpStream> {
    stream.set_read_timeout(Some(timing.poll))?;
    stream.set_write_timeout(Some(timing.write_wait))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}
