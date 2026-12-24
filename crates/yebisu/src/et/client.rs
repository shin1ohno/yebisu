//! The ET client behind the seam (`seam.rs`): units E1b and E1c
//! (crates/yebisu-et) started as C-ET says (docs/et-transport.md,
//! "Start-up"). The start runs etterminal over the bootstrap channel the app
//! opened on a pinned host, reads its `IDPASSKEY:` line with yebisu-et's
//! strict reader, and hands the id and passkey straight to a session: the
//! passkey stays inside yebisu-et and is never stored, logged or returned.
//! The session dials only the plan's address, and every reconnection
//! first asks the plan's watch: a connection the server closed counts as a
//! cut (pinning), and a revoked or pinned host is not reconnected. yebisu-et
//! keeps a session whose dials fail waiting for the next, so the link reports
//! the refusal (`Link::refused`) and the app's stream ends there
//! (`transport.rs`, `Carrying`): the core ends and the redial takes SSH.
//!
//! KILL_SESSION waits for etserver's answer, so `kill` and `end` run it on
//! a thread of their own: the caller may be the UI thread.
use super::seam::{Duplex, Link, Lively, Plan, Start, Started, Watch};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, SocketAddrV4, TcpStream},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use yebisu_et::{
    bootstrap::{self, IdPasskeyReader},
    proto::InitialPayload,
    secret::{ClientId, Passkey},
    session::{Session, Status, Timing},
    stream::{self, Dial, EtHandle},
};

/// How long etterminal may take to print its `IDPASSKEY:` line.
const BOOTSTRAP_DEADLINE: Duration = Duration::from_secs(10);
/// How long one TCP dial of etserver may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a read waits that nobody ends. Nothing relies on it: whoever
/// queues a frame nudges (`core/backend.rs`). As long as over SSH.
const IDLE: Duration = crate::core::STREAM_IDLE;
/// The bootstrap channel's output is read this much at a time.
const READ_CHUNK: usize = 4096;

/// The client linked into this build.
pub(crate) struct Client;

pub(crate) static CLIENT: Client = Client;

impl Start for Client {
    fn start(&self, plan: Plan) -> crate::Result<Started> {
        let Plan {
            address,
            command,
            disconnect_timeout,
            bootstrap: open,
            watch,
        } = plan;
        let channel = open(bootstrap::COMMAND)?;
        let (client_id, passkey) = read_id_passkey(channel, Instant::now() + BOOTSTRAP_DEADLINE)?;
        let seconds = i32::try_from(disconnect_timeout.as_secs()).unwrap_or(i32::MAX);
        let timing = Timing {
            idle: IDLE,
            ..Timing::default()
        };
        let session = Session::new(
            client_id,
            passkey,
            InitialPayload::pipe(command, seconds),
            timing,
        )?;
        let handle = Arc::new(OnceLock::new());
        let dial = Dialer::new(address, watch, Arc::clone(&handle));
        let refused = dial.refusal();
        let (stream, started) = stream::spawn(session, dial.boxed(), timing)?;
        let _ = handle.set(started.clone());
        Ok(Started {
            stream: Box::new(stream),
            link: Arc::new(EtLink {
                handle: started,
                refused,
                killed: AtomicBool::new(false),
            }),
        })
    }
}

/// Writes etterminal's stdin line and reads its output until the
/// `IDPASSKEY:` line, the end of the output, or `deadline`. The channel is
/// closed on return; etterminal goes on as the session's terminal.
pub(crate) fn read_id_passkey(
    mut channel: Box<dyn Duplex>,
    deadline: Instant,
) -> crate::Result<(ClientId, Passkey)> {
    channel.write_all(bootstrap::STDIN_LINE)?;
    channel.flush()?;
    let mut reader = IdPasskeyReader::default();
    let mut chunk = vec![0_u8; READ_CHUNK];
    let answer = loop {
        if Instant::now() >= deadline {
            break Err(crate::Error::Ssh(
                "etterminal did not answer in time".into(),
            ));
        }
        match channel.read(&mut chunk) {
            Ok(0) => break reader.finish().map_err(crate::Error::from),
            Ok(count) => match reader.push(chunk.get(..count).unwrap_or_default()) {
                Ok(Some(pair)) => break Ok(pair),
                Ok(None) => {}
                Err(error) => break Err(error.into()),
            },
            Err(error) if waiting(&error) => {}
            Err(error) => break Err(error.into()),
        }
    };
    // Best effort, as yebisu-et's own wipe: the chunk held the passkey.
    chunk.fill(0);
    std::hint::black_box(&chunk);
    answer
}

fn waiting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// Opens each TCP connection of a session, to the plan's address only.
pub(crate) struct Dialer {
    address: SocketAddrV4,
    watch: Arc<dyn Watch>,
    /// The session's handle, once `stream::spawn` returned it.
    handle: Arc<OnceLock<EtHandle>>,
    /// Losses already counted.
    losses: u64,
    /// The watch refused a reconnection: every later dial fails at once,
    /// and the link reports it (`EtLink::refused`).
    refused: Arc<AtomicBool>,
}

impl Dialer {
    pub(crate) fn new(
        address: SocketAddrV4,
        watch: Arc<dyn Watch>,
        handle: Arc<OnceLock<EtHandle>>,
    ) -> Self {
        Self {
            address,
            watch,
            handle,
            losses: 0,
            refused: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Set once the watch refused a reconnection.
    pub(crate) fn refusal(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.refused)
    }

    fn boxed(mut self) -> Dial {
        Box::new(move || self.dial())
    }

    /// Whether the next connection may be opened. A loss the server caused
    /// (it closed the connection) is a cut; a reconnection asks the watch.
    pub(crate) fn may_dial(&mut self, losses: u64, server_closed: bool) -> bool {
        if self.refused.load(Ordering::Acquire) {
            return false;
        }
        if losses > self.losses {
            self.losses = losses;
            if server_closed && !self.watch.cut() {
                self.refused.store(true, Ordering::Release);
                return false;
            }
        }
        if losses > 0 && !self.watch.may_reconnect() {
            self.refused.store(true, Ordering::Release);
            return false;
        }
        true
    }

    fn dial(&mut self) -> io::Result<TcpStream> {
        let (losses, server_closed) = match self.handle.get() {
            Some(handle) => (handle.losses(), server_closed(handle)),
            None => (0, false),
        };
        if !self.may_dial(losses, server_closed) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "ET reconnection refused",
            ));
        }
        TcpStream::connect_timeout(&SocketAddr::V4(self.address), CONNECT_TIMEOUT)
    }
}

/// The last connection ended because etserver closed it.
fn server_closed(handle: &EtHandle) -> bool {
    handle.reason().as_deref() == Some(yebisu_et::Error::Closed.to_string().as_str())
}

/// A started session's controls.
struct EtLink {
    handle: EtHandle,
    /// The dialer's refusal (`Dialer::refusal`).
    refused: Arc<AtomicBool>,
    /// The app ended the session itself.
    killed: AtomicBool,
}

impl Link for EtLink {
    fn nudge(&self) {
        self.handle.nudge();
    }

    fn lively(&self) -> Lively {
        Lively::new(self.handle.lively())
    }

    fn check_now(&self) -> bool {
        self.handle.check_now()
    }

    fn refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }

    /// Ended without the app's kill and without the command's exit status:
    /// a reset, a refused recovery or a lost handshake.
    fn failed(&self) -> bool {
        !self.killed.load(Ordering::Acquire)
            && self.handle.status() == Status::Ended
            && self.handle.exit_status().is_none()
    }

    fn kill(&self) {
        self.killed.store(true, Ordering::Release);
        let handle = self.handle.clone();
        spawn_kill(move || {
            handle.kill();
        });
    }

    fn end(&self, stream: Box<dyn Duplex>) {
        self.killed.store(true, Ordering::Release);
        let handle = self.handle.clone();
        // The stream lives until KILL_SESSION went out: dropping it stops
        // the session's worker.
        spawn_kill(move || {
            handle.kill();
            drop(stream);
        });
    }
}

fn spawn_kill(kill: impl FnOnce() + Send + 'static) {
    if let Err(error) = std::thread::Builder::new()
        .name("yebisu-et-kill".into())
        .spawn(kill)
    {
        tracing::warn!(%error, "ET session not killed; etserver ends it at its timeout");
    }
}
