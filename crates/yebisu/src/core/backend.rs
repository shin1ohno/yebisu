//! The connection of one Herdr 2 session as the rest of the app uses it: the
//! pinned client behind a type that leaves no way to queue a frame, or to
//! start a blocking call, without waking the thread that writes it
//! (`stream.rs`). The client itself is never handed out.
use super::{
    history::{CORE_ATTACH_HISTORY_LINES, CORE_SCROLLBACK_LINES},
    signal::Signal,
    stream::{Announced, Calls, Carried, EventStream, IDLE, Listener, Nudge},
};
use crate::et::transport::Carrying;
use serde_json::Value;
use sheprd_backend::{Backend as _, Spawn, TerminalInfo};
use sheprd_core_client::{
    Chunk, Core, CoreBackend, Error, Result, WriteGate,
    event::Notice,
    hello::Hello,
    wire::{Attach, Doc, List, Put, Run, Terminal},
};
use std::{
    io::{Read, Write},
    os::fd::AsFd,
    sync::Arc,
    time::Duration,
};

/// A connection to one herdr-core, shared by the threads that use it. The
/// last one to go ends it; the core and its terminals keep running.
#[derive(Clone)]
pub(crate) struct Backend(Arc<Inner>);

struct Inner {
    client: CoreBackend,
    /// Scrollback rows each attached terminal keeps.
    scrollback: usize,
    /// Rows of server history asked for on each attach.
    history: u32,
    nudge: Arc<dyn Nudge>,
    listener: Listener,
    calls: Arc<Calls>,
    // After `client`, whose drop only sets the flag its thread reads next.
    _closed: NudgeOnDrop,
}

/// Fields drop in order: what is declared before this one has queued its last
/// frame, or told the thread to stop, when it nudges.
struct NudgeOnDrop(Arc<dyn Nudge>);

impl Drop for NudgeOnDrop {
    fn drop(&mut self) {
        self.0.nudge();
    }
}

impl Backend {
    /// The protocol over a socket (or a layer over one), with the history
    /// policy of every connection. Blocks through the handshake.
    pub(crate) fn over<S>(stream: S) -> crate::Result<Self>
    where
        S: Read + Write + AsFd + Send + 'static,
    {
        let (stream, line) = EventStream::new(stream, IDLE)?;
        Self::carried(stream, Arc::new(line))
    }

    /// The protocol over an ET session's stream.
    pub(crate) fn over_et(stream: Carrying) -> crate::Result<Self> {
        let nudge = Arc::new(Carried(stream.link()));
        Self::carried(stream, nudge)
    }

    /// The protocol over a stream that comes with its own way to end a read.
    fn carried(
        stream: impl Read + Write + Send + 'static,
        nudge: Arc<dyn Nudge>,
    ) -> crate::Result<Self> {
        let (listener, calls) = (Listener::default(), Arc::<Calls>::default());
        let stream = Announced::new(stream, Arc::clone(&listener), Arc::clone(&calls));
        Ok(Self::new(
            Core::over(stream)?,
            (nudge, listener, calls),
            (CORE_SCROLLBACK_LINES, CORE_ATTACH_HISTORY_LINES),
        ))
    }

    /// A test's connection: `layer` stands between the client and the socket,
    /// a read of it waits at most `idle`, and `(scrollback, history)` is the
    /// history policy.
    #[cfg(test)]
    pub(crate) fn layered<S, T>(
        socket: S,
        idle: Duration,
        policy: (usize, u32),
        layer: impl FnOnce(Box<dyn crate::et::seam::Duplex>) -> T,
    ) -> crate::Result<Self>
    where
        S: Read + Write + AsFd + Send + 'static,
        T: Read + Write + Send + 'static,
    {
        let (stream, line) = EventStream::new(socket, idle)?;
        let (listener, calls) = (Listener::default(), Arc::<Calls>::default());
        let stream = layer(Box::new(stream));
        let stream = Announced::new(stream, Arc::clone(&listener), Arc::clone(&calls));
        let core = Core::over(stream)?;
        Ok(Self::new(core, (Arc::new(line), listener, calls), policy))
    }

    fn new(
        core: Core,
        (nudge, listener, calls): (Arc<dyn Nudge>, Listener, Arc<Calls>),
        (scrollback, history): (usize, u32),
    ) -> Self {
        Self(Arc::new(Inner {
            client: CoreBackend::new(core, scrollback),
            scrollback,
            history,
            _closed: NudgeOnDrop(Arc::clone(&nudge)),
            nudge,
            listener,
            calls,
        }))
    }

    /// The signal raised from now on when frames of a terminal or an event
    /// stream arrived, and when the connection ended. One listener a
    /// connection: the session's worker.
    pub(super) fn listen(&self, signal: Signal) {
        if self.0.listener.set(signal).is_err() {
            tracing::warn!("a second worker listens to one Herdr 2 connection");
        }
    }

    pub(super) fn scrollback(&self) -> usize {
        self.0.scrollback
    }

    pub(super) fn history(&self) -> u32 {
        self.0.history
    }

    pub(crate) fn hello(&self) -> &Hello {
        self.0.client.core().hello()
    }

    /// Whether the core offers `method`; the client requires only some.
    pub(crate) fn offers(&self, method: sheprd_core_client::Method) -> bool {
        let methods = &self.hello().methods;
        methods.iter().any(|name| name == method.as_str())
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.0.client.core().is_lost()
    }

    /// Ends the connection without waiting for what is queued.
    pub(crate) fn disconnect(&self) {
        self.0.client.core().disconnect();
        self.0.nudge.nudge();
    }

    // Each call below waits for the core's answer, at most the client's 10 s:
    // worker threads only.

    fn call<T>(&self, call: impl FnOnce(&CoreBackend) -> Result<T>) -> Result<T> {
        let _calling = self.0.calls.begin(self.0.nudge.as_ref());
        call(&self.0.client)
    }

    pub(crate) fn list(&self, all: bool) -> Result<List> {
        self.call(|client| client.core().list(all))
    }

    pub(super) fn get(&self, terminal: &str) -> Result<Terminal> {
        self.call(|client| client.core().get(terminal))
    }

    pub(super) fn run(&self, run: &Run<'_>) -> Result<Terminal> {
        self.call(|client| client.core().run(run))
    }

    pub(super) fn spawn(&self, spawn: &Spawn) -> Result<TerminalInfo> {
        self.call(|client| client.spawn(spawn))
    }

    pub(super) fn kill(&self, terminal: &str) -> Result<()> {
        self.call(|client| client.core().kill(terminal)).map(drop)
    }

    pub(super) fn put(&self, terminal: &str, name: &str, bytes: &[u8]) -> Result<Put> {
        self.call(|client| client.core().put(terminal, name, bytes))
    }

    pub(super) fn doc_get(&self, name: &str) -> Result<Doc> {
        self.call(|client| client.core().doc_get(name))
    }

    pub(super) fn doc_set(&self, name: &str, value: &Value, version: u64) -> Result<u64> {
        self.call(|client| client.core().doc_set(name, value, version))
    }

    pub(super) fn subscribe(&self) -> Result<Subscription> {
        let inner = self.call(|client| client.core().subscribe())?;
        Ok(Subscription {
            inner,
            closed: NudgeOnDrop(Arc::clone(&self.0.nudge)),
        })
    }

    /// The raw stream of one terminal; `CoreTerminal::attach` draws it.
    pub(super) fn open(&self, attach: &Attach<'_>) -> Result<Attachment> {
        let inner = self.call(|client| client.core().attach(attach))?;
        Ok(Attachment {
            inner: Some(inner),
            closed: NudgeOnDrop(Arc::clone(&self.0.nudge)),
        })
    }
}

/// The client's subscription; its reads give credit back, and its end sends
/// a CLOSE.
pub(super) struct Subscription {
    inner: sheprd_core_client::Subscription,
    closed: NudgeOnDrop,
}

impl Subscription {
    /// Every terminal when the subscription started.
    pub(super) fn terminals(&mut self) -> Vec<Terminal> {
        std::mem::take(&mut self.inner.terminals)
    }

    /// Events up to this one are in `terminals`.
    pub(super) fn seq(&self) -> u64 {
        self.inner.seq
    }

    /// The notices that arrived, waiting at most `timeout`.
    pub(super) fn next(&mut self, timeout: Duration) -> Result<Vec<Notice>> {
        let notices = self.inner.next(timeout);
        // Even a read that made no whole notice may have queued a credit.
        self.closed.0.nudge();
        notices
    }
}

/// The client's attachment: one terminal's bytes, and the viewer's keys, size
/// and focus going back.
pub(super) struct Attachment {
    /// `None` once closed.
    inner: Option<sheprd_core_client::Attachment>,
    closed: NudgeOnDrop,
}

impl Attachment {
    fn inner(&self) -> Result<&sheprd_core_client::Attachment> {
        self.inner.as_ref().ok_or(Error::Lost)
    }

    fn queued<T>(&self, result: Result<T>) -> Result<T> {
        self.closed.0.nudge();
        result
    }

    /// Detaches now; the program goes on.
    pub(super) fn close(&mut self) {
        self.inner = None;
        self.closed.0.nudge();
    }

    /// What arrived, waiting at most `timeout`; its credit goes back.
    pub(super) fn read(&self, timeout: Duration) -> Result<Chunk> {
        let chunk = self.inner()?.read(timeout)?;
        if !chunk.bytes.is_empty() {
            self.closed.0.nudge();
        }
        Ok(chunk)
    }

    pub(super) fn write(&self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.queued(self.inner()?.write(bytes))
    }

    pub(super) fn write_gated(&self, bytes: &[u8]) -> Result<WriteGate> {
        self.queued(self.inner()?.write_gated(bytes))
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.queued(self.inner()?.resize(cols, rows))
    }

    pub(super) fn focus(&self, focused: bool) -> Result<()> {
        self.queued(self.inner()?.focus(focused))
    }
}

/// Whether `error` answers the request: the core read it, whatever it said.
pub(super) fn answered(error: &Error) -> bool {
    matches!(error, Error::Refused { .. })
}

#[cfg(all(test, unix))]
#[path = "backend_tests.rs"]
mod tests;
