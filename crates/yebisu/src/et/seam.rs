//! The seam between the app and the ET client (`yebisu-et`, contract C-ET
//! in docs/et-transport.md): what the app hands an ET start, and what a
//! started session gives back. The app keeps the SSH dial with host-key
//! pinning and the device key: the start receives the bootstrap channel
//! already opened on a pinned host, never a way to open one itself.
//!
//! The client is units E1b and E1c (crates/yebisu-et) behind `client.rs`;
//! host tests drive the seam with a fake (`test_support.rs`).
use std::{
    io::{Read, Write},
    net::SocketAddrV4,
    sync::Arc,
    time::Duration,
};

/// The disconnect timeout of an ET session (owner decision D5, proposed
/// 1 h): how long etserver keeps a session without a connection.
pub(crate) const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// A byte stream the Herdr 2 core reads and writes (`Core::over`).
pub(crate) trait Duplex: Read + Write + Send {}
impl<T: Read + Write + Send> Duplex for T {}

/// Opens the SSH exec channel that runs the ET bootstrap `command` on the
/// pinned host (C-ET start-up), through the same dial, pins and device key
/// as every Herdr 2 link (`core/dial.rs`).
pub(crate) type Bootstrap = Box<dyn FnOnce(&str) -> crate::Result<Box<dyn Duplex>> + Send>;

/// What the app hands an ET start.
pub(crate) struct Plan {
    /// The address the destination, or under no limit without one the
    /// host's own address, resolved to and the host's limit allowed, on
    /// etserver's port (`destination::pick`): inside the tailnet unless the
    /// owner set the host to no limit. The client dials it and nothing else.
    pub(crate) address: SocketAddrV4,
    /// The command etterminal runs: `hc connect` for the session.
    pub(crate) command: String,
    /// The session's disconnect timeout.
    pub(crate) disconnect_timeout: Duration,
    pub(crate) bootstrap: Bootstrap,
    /// The app's view of the running session, asked by the client.
    pub(crate) watch: Arc<dyn Watch>,
}

/// What the client asks the app while a session runs.
pub(crate) trait Watch: Send + Sync {
    /// The server side cut a live path. `false` when the client must stop
    /// reconnecting: the host is now pinned to SSH (`pinning.rs`).
    fn cut(&self) -> bool;
    /// Asked before every reconnection. `false` when the session was
    /// revoked: the client sends KILL_SESSION and drops its passkey.
    fn may_reconnect(&self) -> bool;
}

/// Keeps a session's reads short until it is dropped ([`Link::lively`]).
#[must_use = "the session is lively only while this lives"]
pub(crate) struct Lively {
    _guard: Option<Box<dyn Send + Sync>>,
}

impl Lively {
    /// `guard` ends what it holds when it is dropped.
    pub(crate) fn new(guard: impl Send + Sync + 'static) -> Self {
        Self {
            _guard: Some(Box::new(guard)),
        }
    }
}

/// The control of a running session.
pub(crate) trait Link: Send + Sync {
    /// Returns the core's current read of the stream, or its next one, at
    /// once, so that the core's thread writes what was just queued for it.
    /// Never waits, so the UI thread may call it. Queue first, then nudge,
    /// after everything the core's thread is to act on:
    ///
    /// - input, a resize, a focus change and a detach of an `Attachment`;
    /// - a read of an `Attachment` or a `Subscription` that took bytes, since
    ///   it queues their credit, without which output stops at 256 KiB;
    /// - `Core::disconnect` and the drop of a `Core`, which only set a flag.
    ///
    /// Until the first nudge the core's reads return every 10 ms; from then
    /// on whatever is not nudged waits up to 1 s (`Timing::idle`). The
    /// default does nothing: a fake has no read to return.
    #[allow(dead_code, reason = "core/ calls it once its own waits are gone")]
    fn nudge(&self) {}
    /// Until the guard is dropped, the core's reads return every 10 ms: for
    /// a call that queues its request and waits for the answer inside
    /// `Core` (`Core::call`), so that its caller cannot nudge in between.
    #[allow(dead_code, reason = "core/ calls it once its own waits are gone")]
    fn lively(&self) -> Lively {
        Lively { _guard: None }
    }
    /// Sends one KEEP_ALIVE and reports whether an authenticated answer came
    /// within 3 s (C-ET liveness). Blocks: called on a worker only.
    fn check_now(&self) -> bool;
    /// Ends the session with KILL_SESSION and drops its passkey. Never
    /// waits for an answer.
    fn kill(&self);
    /// The session will not reconnect: its watch refused (a pinned or
    /// revoked host). yebisu-et keeps such a session waiting, so the app's
    /// stream ends it (`transport.rs`, `Carrying`).
    fn refused(&self) -> bool {
        false
    }
    /// The session ended on its own error, not the app's kill or the
    /// command's exit: the host's next dial is SSH (T5).
    fn failed(&self) -> bool {
        false
    }
    /// `kill`, then closes `stream`, the session's own: a session whose
    /// stream closes first may never send KILL_SESSION. Never waits either.
    fn end(&self, stream: Box<dyn Duplex>) {
        self.kill();
        drop(stream);
    }
}

/// A started session: the stream for `Core::over` and its control.
pub(crate) struct Started {
    pub(crate) stream: Box<dyn Duplex>,
    pub(crate) link: Arc<dyn Link>,
}

/// An ET client.
pub(crate) trait Start: Send + Sync {
    /// Runs the bootstrap over `plan.bootstrap` and starts the session,
    /// whose worker dials `plan.address`: it may return before the first
    /// connection, so a host out of reach fails later, in `Core::over`
    /// (`transport.rs`, `core_over`). An error is a failed start: the caller
    /// dials SSH instead.
    fn start(&self, plan: Plan) -> crate::Result<Started>;
}

/// The ET client linked into this build.
pub(crate) fn client() -> Option<&'static dyn Start> {
    Some(&super::client::CLIENT)
}

/// The Edit host sheet offers ET when a client is linked; host tests offer
/// it only on a thread that asks (`offer_on_this_thread`), so the other
/// tests' sheets stay as they were.
pub(crate) fn offered() -> bool {
    if cfg!(all(test, not(target_os = "ios"))) {
        offered_in_tests()
    } else {
        client().is_some()
    }
}

#[cfg(all(test, not(target_os = "ios")))]
thread_local! {
    static OFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, not(target_os = "ios")))]
fn offered_in_tests() -> bool {
    OFFERED.with(std::cell::Cell::get)
}

#[cfg(not(all(test, not(target_os = "ios"))))]
const fn offered_in_tests() -> bool {
    false
}

/// Offers ET on this thread, as a build with a client would; each host
/// test runs on a thread of its own.
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) fn offer_on_this_thread() {
    OFFERED.with(|offered| offered.set(true));
}
