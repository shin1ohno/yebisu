//! The client's end of `bell.sock`. Never blocks: every wait goes through
//! [`Wait`], so a stuck daemon cannot keep the agent waiting.

use super::{
    wait::{Wait, Wake},
    wire::{self, Frames, Left, MAX_FRAME, MAX_NOTE, Note, Order},
};
use rustix::{
    event::PollFlags,
    fd::{AsFd, OwnedFd},
    io::Errno,
    net::{AddressFamily, SocketAddrUnix, SocketType},
};
use serde::Serialize;
use std::{
    os::unix::fs::{FileTypeExt as _, MetadataExt as _},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const SOCKET: &str = "bell.sock";
/// How long a note may take; the listener reads notes all the time.
const NOTE: Duration = Duration::from_secs(1);
/// Between two attempts while the daemon's queue of new clients is full.
const RETRY: Duration = Duration::from_millis(5);

/// `$YEBISU_BELL_STATE`, else `$XDG_STATE_HOME/yebisu-bell`, else
/// `~/.local/state/yebisu-bell`.
pub fn state_directory() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let state = match (set("YEBISU_BELL_STATE"), set("XDG_STATE_HOME")) {
        (Some(state), _) => state,
        // The XDG specification says to ignore a relative path.
        (None, Some(state)) if state.is_absolute() => state.join("yebisu-bell"),
        (None, _) => set("HOME")?.join(".local/state/yebisu-bell"),
    };
    state.is_absolute().then_some(state)
}

/// Whether `state` belongs to this user alone. Only then can nobody else have
/// put a socket into it.
pub fn is_private(state: &Path) -> bool {
    std::fs::symlink_metadata(state).is_ok_and(|directory| {
        directory.is_dir()
            && directory.uid() == rustix::process::geteuid().as_raw()
            && directory.mode() & 0o077 == 0
    })
}

fn is_private_socket(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|socket| {
        socket.file_type().is_socket()
            && socket.uid() == rustix::process::geteuid().as_raw()
            && socket.mode() & 0o077 == 0
    })
}

/// The user at the other end of a connected socket.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn peer(socket: impl AsFd) -> Option<u32> {
    let peer = rustix::net::sockopt::socket_peercred(socket).ok()?;
    Some(peer.uid.as_raw())
}

/// Also answers after the other end has gone.
#[cfg(target_vendor = "apple")]
pub(crate) fn peer(socket: impl AsFd) -> Option<u32> {
    let (user, _) = nix::unistd::getpeereid(socket).ok()?;
    Some(user.as_raw())
}

#[derive(Debug)]
pub struct Link {
    socket: OwnedFd,
    frames: Frames,
}

/// What ended one wait for an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Order(Order),
    /// The listener is gone, too late, or not talking this protocol.
    Ended,
    Left(Left),
}

impl Link {
    pub fn connect(state: &Path, wait: &Wait, until: Instant) -> Option<Self> {
        let path = state.join(SOCKET);
        if !is_private(state) || !is_private_socket(&path) {
            return None;
        }
        let address = SocketAddrUnix::new(&path).ok()?;
        let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).ok()?;
        rustix::io::ioctl_fionbio(&socket, true).ok()?;
        loop {
            match rustix::net::connect(&socket, &address) {
                Ok(()) => break,
                Err(Errno::INTR) => {}
                // The queue of new clients is full: a burst, or a stuck daemon.
                Err(Errno::AGAIN) => {
                    let soon = (Instant::now() + RETRY).min(until);
                    let wake = wait.until(None, Some(soon), true);
                    if wake != Wake::Late || Instant::now() >= until {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        (peer(&socket)? == rustix::process::geteuid().as_raw()).then(|| Self {
            socket,
            frames: Frames::default(),
        })
    }

    /// Sends one value completely, or gives up.
    pub fn send<T: Serialize>(
        &mut self,
        value: &T,
        limit: usize,
        wait: &Wait,
        until: Instant,
    ) -> Option<()> {
        let bytes = wire::frame(value, limit)?;
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            match rustix::io::write(&self.socket, rest) {
                Ok(length) => rest = rest.get(length..)?,
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    let room = Some((self.socket.as_fd(), PollFlags::OUT));
                    if wait.until(room, Some(until), false) != Wake::Ready {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        Some(())
    }

    pub fn say(&mut self, note: Note, wait: &Wait) -> Option<()> {
        self.send(&note, MAX_NOTE, wait, Instant::now() + NOTE)
    }

    /// Waits for the next order; without `until`, for as long as the agent does.
    pub fn order(&mut self, wait: &Wait, until: Option<Instant>) -> Step {
        let mut chunk = [0; 16 * 1024];
        loop {
            match self.frames.next(MAX_FRAME) {
                Ok(Some(frame)) => {
                    return wire::parse(&frame).map_or(Step::Ended, Step::Order);
                }
                Ok(None) => {}
                Err(wire::Garbage) => return Step::Ended,
            }
            let news = Some((self.socket.as_fd(), PollFlags::IN));
            match wait.until(news, until, true) {
                Wake::Ready => {}
                Wake::Late => return Step::Ended,
                Wake::Left(why) => return Step::Left(why),
            }
            match rustix::io::read(&self.socket, &mut chunk) {
                Ok(0) => return Step::Ended,
                Ok(length) => self.frames.buffer().extend_from_slice(&chunk[..length]),
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(_) => return Step::Ended,
            }
        }
    }
}
