//! The bounded collector: one exec, one read of at most 64 KiB, one exit.
//!
//! It runs on the service's worker, never on the UI thread. Deadline and
//! cancel are checked before and after every slice (security-plan-2 section 4).
use super::{
    Error, MAX_BYTES,
    authority::ReadAuthority,
    exit::{Exit, classify},
};
use herdr_ssh::{Tunnel, TunnelExit};
use std::{
    io::{self, Read as _},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// One poll slice for reads and exit waits.
pub(super) const SLICE: Duration = Duration::from_millis(50);
const CHUNK: usize = 4096;

pub(super) enum Step {
    Data(usize),
    Idle,
    Eof,
}

/// What the collector needs from one running exec channel.
pub(super) trait Channel {
    /// Sends no data: closes the command's standard input.
    fn finish_input(&mut self) -> io::Result<()>;
    fn read_slice(&mut self, buffer: &mut [u8]) -> io::Result<Step>;
    fn wait_exit(&mut self, slice: Duration) -> Option<TunnelExit>;
    /// Ends the channel and waits for the SDK's receipt. True only for a
    /// complete receipt of this channel's own tunnel.
    fn end(&mut self) -> bool;
}

/// Starts exactly one command; the connector is the only place that dials.
pub(super) trait Connector: Send + Sync {
    fn open(&self, authority: &ReadAuthority, command: &str) -> Result<Box<dyn Channel>, Error>;
}

pub(super) struct SshConnector;

impl Connector for SshConnector {
    fn open(&self, authority: &ReadAuthority, command: &str) -> Result<Box<dyn Channel>, Error> {
        // The retained route: the jumps and pins the dial resolved.
        let (stream, tunnel) = herdr_ssh::exec_via(
            authority.route(),
            authority.target(),
            authority.key(),
            authority.pins(),
            command,
        )
        .map_err(|_| Error::Transport)?;
        stream
            .set_read_timeout(Some(SLICE))
            .and_then(|()| stream.set_write_timeout(Some(SLICE)))
            .map_err(|_| Error::Transport)?;
        Ok(Box::new(SshChannel { stream, tunnel }))
    }
}

struct SshChannel {
    stream: UnixStream,
    tunnel: Tunnel,
}

impl Channel for SshChannel {
    fn finish_input(&mut self) -> io::Result<()> {
        self.stream.shutdown(Shutdown::Write)
    }

    fn read_slice(&mut self, buffer: &mut [u8]) -> io::Result<Step> {
        match self.stream.read(buffer) {
            Ok(0) => Ok(Step::Eof),
            Ok(count) => Ok(Step::Data(count)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(Step::Idle)
            }
            Err(error) => Err(error),
        }
    }

    fn wait_exit(&mut self, slice: Duration) -> Option<TunnelExit> {
        self.tunnel.wait_exit(slice)
    }

    fn end(&mut self) -> bool {
        // Both halves of the local stream first, then the SDK's stop, then
        // the receipt. Dropping the tunnel alone proves nothing.
        let _ = self.stream.shutdown(Shutdown::Both);
        crate::tunnel_end::end(&self.tunnel) == crate::tunnel_end::Ended::Complete
    }
}

fn guard(deadline: Instant, cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    Ok(())
}

/// The file's bytes, or `None` for the reader's "missing" exit. An EOF alone
/// is never success: the exit must arrive inside the same total deadline.
pub(super) fn collect(
    channel: &mut dyn Channel,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Option<Vec<u8>>, Error> {
    guard(deadline, cancel)?;
    channel.finish_input().map_err(|_| Error::Transport)?;
    let mut body: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; CHUNK];
    loop {
        guard(deadline, cancel)?;
        // One byte past the cap is enough to see an overflow.
        let want = CHUNK.min(MAX_BYTES - body.len() + 1);
        match channel.read_slice(&mut chunk[..want]) {
            Ok(Step::Data(count)) => {
                guard(deadline, cancel)?;
                // Rejected before append: no prefix is ever accepted.
                if body.len() + count > MAX_BYTES {
                    return Err(Error::TooLarge);
                }
                body.extend_from_slice(&chunk[..count]);
            }
            Ok(Step::Idle) => {}
            Ok(Step::Eof) => break,
            Err(_) => return Err(Error::Transport),
        }
    }
    let exit = loop {
        guard(deadline, cancel)?;
        if let Some(exit) = channel.wait_exit(SLICE) {
            break exit;
        }
    };
    guard(deadline, cancel)?;
    match classify(&exit) {
        Exit::Present => Ok(Some(body)),
        // The reader writes nothing before "missing": bytes with it are an
        // invalid status/body combination, never a missing file (section 4).
        Exit::Missing if body.is_empty() => Ok(None),
        Exit::Missing => Err(Error::Protocol),
        Exit::Failed(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "collector_tests.rs"]
mod tests;
