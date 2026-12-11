//! The reader's fixed exit table (security-plan-2 section 4). Nothing else
//! decides what a remote end means: no stderr text, no signal guessing.
use super::Error;
use herdr_ssh::{Failure, TunnelExit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Exit {
    Present,
    Missing,
    Failed(Error),
}

pub(super) fn classify(exit: &TunnelExit) -> Exit {
    match exit {
        // The stderr tail describes the remote program; it is never read.
        TunnelExit::Remote {
            exit_status: Some(status),
            stderr_tail: _,
        } => by_status(*status),
        TunnelExit::Remote {
            exit_status: None,
            stderr_tail: _,
        } => Exit::Failed(Error::Protocol),
        TunnelExit::Ssh(Failure::Cancelled) => Exit::Failed(Error::Cancelled),
        TunnelExit::Ssh(_) => Exit::Failed(Error::Transport),
        // A failed jump of a route is a transport failure, as the destination's.
        TunnelExit::Jump { .. } => Exit::Failed(Error::Transport),
    }
}

fn by_status(status: u32) -> Exit {
    match status {
        0 => Exit::Present,
        40 => Exit::Missing,
        41 => Exit::Failed(Error::UnsafePath),
        42 => Exit::Failed(Error::PermissionDenied),
        // 126 and 127: the exact interpreter did not start. No fallback.
        43 | 126 | 127 => Exit::Failed(Error::UnsupportedReader),
        44 => Exit::Failed(Error::ChangedDuringRead),
        45 => Exit::Failed(Error::TooLarge),
        46 => Exit::Failed(Error::UnknownReaderFailure),
        _ => Exit::Failed(Error::Protocol),
    }
}

#[cfg(test)]
#[path = "exit_tests.rs"]
mod tests;
