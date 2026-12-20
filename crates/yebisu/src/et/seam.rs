//! The seam between the app and the ET client (`yebisu-et`, contract C-ET
//! in docs/et-transport.md): what the app hands an ET start, and what a
//! started session gives back. The app keeps the SSH dial with host-key
//! pinning and the device key: the start receives the bootstrap channel
//! already opened on a pinned host, never a way to open one itself.
//!
//! Until the client's session layer (units E1b and E1c) is linked into the
//! app, [`client`] has none, every dial is SSH, and the Hosts sheet does not
//! offer ET.
// The client that reads the plan, calls the watch and builds `Started` is
// linked with units E1b and E1c; until then only host tests' fake does.
#![allow(dead_code, reason = "the ET client's side of the seam")]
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
    /// The tailnet address the destination resolved to, on etserver's port
    /// (`destination::pick`). The client dials it and nothing else.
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

/// The control of a running session.
pub(crate) trait Link: Send + Sync {
    /// Sends one KEEP_ALIVE and reports whether an authenticated answer came
    /// within 3 s (C-ET liveness). Blocks: called on a worker only.
    fn check_now(&self) -> bool;
    /// Ends the session with KILL_SESSION and drops its passkey. Never
    /// waits for an answer.
    fn kill(&self);
}

/// A started session: the stream for `Core::over` and its control.
pub(crate) struct Started {
    pub(crate) stream: Box<dyn Duplex>,
    pub(crate) link: Arc<dyn Link>,
}

/// An ET client.
pub(crate) trait Start: Send + Sync {
    /// Runs the bootstrap over `plan.bootstrap`, dials `plan.address` and
    /// completes the handshake. An error is a failed start: the caller dials
    /// SSH instead.
    fn start(&self, plan: Plan) -> crate::Result<Started>;
}

/// The ET client linked into this build: none until the client's session
/// layer lands (see the module's comment).
pub(crate) fn client() -> Option<&'static dyn Start> {
    None
}

/// The Edit host sheet offers ET only when a client is linked; host tests
/// offer it on their own thread to exercise the setting (E2b).
pub(crate) fn offered() -> bool {
    client().is_some() || offered_in_tests()
}

#[cfg(test)]
thread_local! {
    static OFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn offered_in_tests() -> bool {
    OFFERED.with(std::cell::Cell::get)
}

#[cfg(not(test))]
const fn offered_in_tests() -> bool {
    false
}

/// Offers ET on this thread, as a build with a client would; each host
/// test runs on a thread of its own.
#[cfg(test)]
pub(crate) fn offer_on_this_thread() {
    OFFERED.with(|offered| offered.set(true));
}
