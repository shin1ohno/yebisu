//! Why a Herdr 2 link ended before herdr-core said hello. The core client
//! sees only a closed stream; the reason is in the tunnel's exit, which must
//! be read before the stream, and the tunnel with it, is dropped. An exec
//! returns at once, so a jump or a host that failed is reported there too.
use crate::{Error, Result, host_text::excerpt, shell::hosts_sheet::tunnel_error};
use herdr_ssh::{Failure, TunnelExit};
use std::{
    io::{self, Read, Write},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How long an ended stream may take to say how it ended, as the SDK's own
/// bridge waits. The exit is recorded before the stream closes, so this is
/// only a bound.
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// herdr-core ran, or was looked for, and never answered.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartFailure {
    /// The connect command found no candidate (its exit 127).
    #[error("no herdr-core was found on the host; install Herdr 2 there")]
    Missing,
    /// Killed by a signal, as macOS does to a program whose signature is
    /// broken. A shell between reports 128 + the signal; without one sshd
    /// reports a signal and no status.
    #[error("herdr-core on the host was stopped when it started{}; reinstall or update Herdr there", exit_code(*.0))]
    Killed(Option<u32>),
    /// Any other exit, with the end of what it wrote to standard error.
    #[error("herdr-core on the host ended when it started{}{}", exit_code(Some(*.status)), said(.words))]
    Ended { status: u32, words: String },
}

fn exit_code(status: Option<u32>) -> String {
    status.map_or_else(String::new, |status| format!(" (exit {status})"))
}

fn said(words: &str) -> String {
    if words.is_empty() {
        String::new()
    } else {
        format!(": {words}")
    }
}

impl StartFailure {
    fn of(status: Option<u32>, stderr: &[u8]) -> Self {
        match status {
            Some(127) => Self::Missing,
            None | Some(129..=192) => Self::Killed(status),
            Some(status) => Self::Ended {
                status,
                words: excerpt(stderr),
            },
        }
    }
}

/// A stream that knows how its command ended.
pub(super) trait Exits {
    fn wait_exit(&self, timeout: Duration) -> Option<TunnelExit>;
}

/// `stream`, keeping its exit once it ends.
pub(super) struct Noted<S> {
    stream: S,
    exit: Arc<OnceLock<TunnelExit>>,
}

impl<S: Exits> Noted<S> {
    fn ended(&self) {
        if self.exit.get().is_none()
            && let Some(exit) = self.stream.wait_exit(EXIT_WAIT)
        {
            let _ = self.exit.set(exit);
        }
    }
}

impl<S: Read + Exits> Read for Noted<S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.stream.read(bytes);
        if matches!(read, Ok(0)) || read.as_ref().is_err_and(fatal) {
            self.ended();
        }
        read
    }
}

impl<S: Write + Exits> Write for Noted<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.stream.write(bytes);
        if written.as_ref().is_err_and(fatal) {
            self.ended();
        }
        written
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn fatal(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// The core `over` makes of `stream`. When the stream ended instead, the
/// error says how: which jump or host failed, or what herdr-core's start did.
/// `hops` reads the saved jumps to `target`, only for a failure.
pub(super) fn start<S: Exits, C>(
    stream: S,
    target: &str,
    hops: impl FnOnce() -> Vec<String>,
    over: impl FnOnce(Noted<S>) -> Result<C>,
) -> Result<C> {
    let exit = Arc::new(OnceLock::new());
    let noted = Noted {
        stream,
        exit: exit.clone(),
    };
    over(noted).map_err(|error| match (&error, exit.get()) {
        (
            Error::Core(sheprd_core_client::Error::Lost | sheprd_core_client::Error::Io(_)),
            Some(exit),
        ) => ended(exit, target, hops).unwrap_or(error),
        _ => error,
    })
}

/// The error an ended tunnel gives; `None` for one this app stopped itself.
fn ended(exit: &TunnelExit, target: &str, hops: impl FnOnce() -> Vec<String>) -> Option<Error> {
    let failure = match exit {
        TunnelExit::Remote {
            exit_status,
            stderr_tail,
        } => return Some(StartFailure::of(*exit_status, stderr_tail).into()),
        TunnelExit::Ssh(Failure::Cancelled) => return None,
        TunnelExit::Ssh(failure) => herdr_ssh::Error::Failure(*failure),
        TunnelExit::Jump { leg, failure } => herdr_ssh::Error::Jump {
            leg: *leg,
            failure: *failure,
        },
    };
    Some(tunnel_error(failure, &hops(), target))
}

#[cfg(test)]
#[path = "start_failure_tests.rs"]
mod tests;
