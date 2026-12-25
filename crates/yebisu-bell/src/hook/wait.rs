//! Everything the client waits for besides the daemon: signals, the end of the
//! agent, and the agent closing the output.

use super::wire::Left;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fd::BorrowedFd,
    io::Errno,
};
use std::{
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

/// How often the agent's existence is checked. It costs one system call, and
/// works the same on every system.
const TICK: Duration = Duration::from_millis(500);
const DYING: Duration = Duration::from_millis(30);
const CLOSED: PollFlags = PollFlags::ERR.union(PollFlags::HUP).union(PollFlags::NVAL);

#[derive(Debug)]
pub struct Wait {
    /// Readable once a signal asked this process to stop.
    signals: UnixStream,
    parent: Option<u32>,
}

/// Why waiting ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    Ready,
    Late,
    Left(Left),
}

fn parent() -> Option<u32> {
    rustix::process::getppid()
        .and_then(|pid| u32::try_from(pid.as_raw_nonzero().get()).ok())
        .filter(|pid| *pid > 1)
}

fn push<'a>(fds: &mut Vec<PollFd<'a>>, (fd, flags): (BorrowedFd<'a>, PollFlags)) -> usize {
    fds.push(PollFd::from_borrowed_fd(fd, flags));
    fds.len() - 1
}

impl Wait {
    /// From here on the usual signals no longer end the process by themselves,
    /// so it always exits with 0.
    pub fn new() -> Option<Self> {
        use signal_hook::{consts::signal, low_level::pipe};
        let (signals, write) = UnixStream::pair().ok()?;
        for number in [
            signal::SIGTERM,
            signal::SIGINT,
            signal::SIGHUP,
            signal::SIGQUIT,
        ] {
            pipe::register(number, write.try_clone().ok()?).ok()?;
        }
        Some(Self {
            signals,
            parent: parent(),
        })
    }

    /// The agent, or whatever else started this process.
    pub fn parent(&self) -> u32 {
        self.parent.unwrap_or_default()
    }

    /// Whether waiting has become pointless.
    pub fn gone(&self) -> Option<Left> {
        match self.until(None, Some(Instant::now()), true) {
            Wake::Left(why) => Some(why),
            Wake::Ready | Wake::Late => None,
        }
    }

    /// Waits until `fd` is ready, or until there is no more reason to wait.
    /// `output` also watches whether the agent still reads the output.
    pub fn until(
        &self,
        fd: Option<(BorrowedFd<'_>, PollFlags)>,
        until: Option<Instant>,
        output: bool,
    ) -> Wake {
        loop {
            let left = until.map_or(TICK, |until| {
                until.saturating_duration_since(Instant::now()).min(TICK)
            });
            let mut fds = vec![PollFd::new(&self.signals, PollFlags::IN)];
            // Linux reports a closed end in any case, Apple's system only to
            // whoever asks for something.
            let quiet = (rustix::stdio::stdout(), PollFlags::HUP);
            let output = output.then(|| push(&mut fds, quiet));
            let fd = fd.map(|fd| push(&mut fds, fd));
            match poll(&mut fds, Timespec::try_from(left).ok().as_ref()) {
                Ok(_) | Err(Errno::INTR) => {}
                // Nothing can be waited for any more.
                Err(_) => return Wake::Left(Left::Stopped),
            }
            let seen = |index: Option<usize>| {
                index
                    .and_then(|index| fds.get(index))
                    .map_or(PollFlags::empty(), PollFd::revents)
            };
            if !seen(Some(0)).is_empty() {
                return Wake::Left(Left::Stopped);
            }
            if seen(output).intersects(CLOSED) {
                // A dying agent closes its files just before it stops being
                // the parent, and the difference goes into the record.
                std::thread::sleep(DYING);
                return Wake::Left(if parent() == self.parent {
                    Left::OutputClosed
                } else {
                    Left::ParentGone
                });
            }
            if parent() != self.parent {
                return Wake::Left(Left::ParentGone);
            }
            if !seen(fd).is_empty() {
                return Wake::Ready;
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                return Wake::Late;
            }
        }
    }

    /// Reads stdin to its end, unless it is longer than `limit` or takes too long.
    pub fn input(&self, limit: usize, until: Instant) -> Option<Vec<u8>> {
        let stdin = rustix::stdio::stdin();
        let mut bytes = Vec::with_capacity(16 * 1024);
        let mut chunk = [0; 64 * 1024];
        loop {
            match self.until(Some((stdin, PollFlags::IN)), Some(until), false) {
                Wake::Ready => {}
                Wake::Late | Wake::Left(_) => return None,
            }
            match rustix::io::read(stdin, &mut chunk) {
                Ok(0) => return Some(bytes),
                Ok(length) => {
                    if bytes.len() + length > limit {
                        return None;
                    }
                    bytes.extend_from_slice(&chunk[..length]);
                }
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(_) => return None,
            }
        }
    }

    /// Writes `bytes` to stdout, in one call unless the system splits it.
    pub fn print(&self, bytes: &[u8], until: Instant) -> bool {
        let stdout = rustix::stdio::stdout();
        // A pipe holds less than the longest line. A blocking write would then
        // hang here for as long as the agent does not read.
        let _ = rustix::io::ioctl_fionbio(stdout, true);
        let mut rest = bytes;
        let mut open = true;
        while open && !rest.is_empty() {
            match rustix::io::write(stdout, rest) {
                Ok(length) => rest = rest.get(length..).unwrap_or_default(),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    let room = Some((stdout, PollFlags::OUT));
                    open = self.until(room, Some(until), true) == Wake::Ready;
                }
                Err(_) => open = false,
            }
        }
        let _ = rustix::io::ioctl_fionbio(stdout, false);
        open
    }
}
