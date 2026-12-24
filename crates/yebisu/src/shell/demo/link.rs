//! One connection to the demo herd: a socket pair in this process with the
//! app's Herdr 2 client on one end and the herd's session on the other. The
//! thread sleeps until the client writes or the herd changes by itself.
use std::{
    io::{self, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use yebisu_parity::demo::{DemoHerd, wire::Session};

/// The longest sleep without anything to do; a closed socket ends it at once.
const IDLE: Duration = Duration::from_secs(5);
/// How long one read or write waits while output is on its way.
const BUSY: Duration = Duration::from_millis(5);
/// The timeouts of the client's end, as for the SSH stream.
const CLIENT_READ: Duration = Duration::from_millis(10);
const CLIENT_WRITE: Duration = Duration::from_secs(5);
/// The most bytes read, or taken from the session, at once.
const PIECE: usize = 64 << 10;

/// The herd and its clock. Only connection threads take the lock.
#[derive(Clone, Debug)]
pub(super) struct Herd {
    pub(super) demo: Arc<Mutex<DemoHerd>>,
    started: Instant,
}

impl Herd {
    pub(super) fn start() -> Self {
        Self {
            demo: Arc::new(Mutex::new(DemoHerd::new(0))),
            started: Instant::now(),
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Connects to the herd. Waits for its hello, so call it from a worker.
    pub(super) fn connect(&self) -> crate::Result<sheprd_core_client::CoreBackend> {
        let client = self.open()?;
        Ok(crate::core::history::backend(
            sheprd_core_client::Core::over(client)?,
        ))
    }

    /// The client's end of a new connection, with its thread running.
    fn open(&self) -> io::Result<UnixStream> {
        let (client, server) = UnixStream::pair()?;
        client.set_read_timeout(Some(CLIENT_READ))?;
        client.set_write_timeout(Some(CLIENT_WRITE))?;
        server.set_write_timeout(Some(BUSY))?;
        let herd = self.clone();
        std::thread::Builder::new()
            .name("yebisu-demo".into())
            .spawn(move || {
                if let Err(error) = herd.serve(server) {
                    tracing::warn!(%error, "demo connection ended");
                }
            })?;
        Ok(client)
    }

    /// Serves one client until it closes its end. A write never waits long,
    /// so a client that is writing too is still read.
    fn serve(&self, mut stream: UnixStream) -> io::Result<()> {
        let mut session = Session::new();
        let mut buffer = vec![0; PIECE];
        let mut output = Vec::new();
        loop {
            let wait = {
                let mut demo = self.demo.lock().unwrap_or_else(PoisonError::into_inner);
                demo.advance(self.now_ms());
                session.pump(&demo);
                let due = demo.next_due().map_or(IDLE, |due| {
                    Duration::from_millis(due.saturating_sub(demo.now_ms()))
                });
                due.clamp(Duration::from_millis(1), IDLE)
            };
            if output.is_empty() {
                output = session.take(PIECE);
            }
            if !output.is_empty() {
                match stream.write(&output) {
                    Ok(0) => return Ok(()),
                    Ok(sent) => drop(output.drain(..sent)),
                    Err(error) if waits(&error) => {}
                    Err(error) => return closed(error),
                }
            }
            let more = !output.is_empty();
            if !more {
                output = session.take(PIECE);
            }
            let busy = more || !output.is_empty();
            if let Err(error) = stream.set_read_timeout(Some(if busy { BUSY } else { wait })) {
                // Darwin refuses the option once the other end is closed.
                return closed(error);
            }
            let read = match stream.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(error) if waits(&error) => continue,
                Err(error) => return closed(error),
            };
            let mut demo = self.demo.lock().unwrap_or_else(PoisonError::into_inner);
            demo.advance(self.now_ms());
            session
                .feed(&mut demo, &buffer[..read])
                .map_err(io::Error::other)?;
        }
    }
}

fn waits(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// The client went away: the normal end of a connection.
fn closed(error: io::Error) -> io::Result<()> {
    match error.kind() {
        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::InvalidInput => Ok(()),
        _ => Err(error),
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "link_tests.rs"]
mod tests;
