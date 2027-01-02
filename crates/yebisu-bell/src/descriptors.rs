//! File descriptors: every connection, file and pipe takes one. launchd gives a
//! launch agent 256, which a crowd at the hub's port uses up alone, and then
//! neither a hook nor the record gets one.

use rustix::{
    io::Errno,
    process::{Resource, Rlimit, getrlimit, setrlimit},
};
use std::io;

/// Many times what a busy hub needs, and few enough for every system.
const WANTED: u64 = 4_096;
/// What everything but the port for devices may need at once: 128 hooks, the
/// terminal servers, Apple, the record, the commands, and pipes to `git` and
/// `ps`.
const KEPT: usize = 208;
/// The port stays open for the owner's devices however few there are.
const FEWEST: usize = 24;

/// Asks the system for more, as far as it lets this user, and returns how many
/// there are now.
pub(crate) fn raise() -> usize {
    let now = getrlimit(Resource::Nofile);
    // `None` is no limit at all.
    let most = now.maximum.unwrap_or(WANTED).min(WANTED);
    let mut current = now.current.unwrap_or(u64::MAX);
    if current < most {
        let wanted = Rlimit {
            current: Some(most),
            maximum: now.maximum,
        };
        if setrlimit(Resource::Nofile, wanted).is_ok() {
            current = most;
        }
    }
    usize::try_from(current).unwrap_or(usize::MAX)
}

/// How many of `limit` may be connections of devices, at most `wanted`.
pub(crate) fn for_devices(limit: usize, wanted: usize) -> usize {
    limit.saturating_sub(KEPT).max(FEWEST).min(wanted)
}

/// Whether the system is only short of something at the moment. That is a
/// reason to wait, and none to give up listening.
pub(crate) fn is_short(error: &io::Error) -> bool {
    let short = [Errno::MFILE, Errno::NFILE, Errno::NOBUFS, Errno::NOMEM];
    let number = error.raw_os_error();
    number.is_some_and(|number| short.iter().any(|known| known.raw_os_error() == number))
}

#[cfg(test)]
#[path = "descriptors_tests.rs"]
mod tests;
