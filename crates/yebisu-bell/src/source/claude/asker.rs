//! Whether the process that asked is still there.
//!
//! Nothing reports an agent that was killed, and the files that describe its
//! session stay behind. Its number alone is not enough: after a while the
//! system gives it to another process, which started later.

use super::presence::ps;
use crate::hook::{process, wire::Parent};
use rustix::{io::Errno, process::Pid};
use std::time::Duration;
use tokio::time::Instant;

/// `ps` is asked first when the question has been announced, and then now and
/// then. The number itself is checked with every look.
const PS_FIRST: Duration = Duration::from_secs(1);
const PS_PAUSE: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub struct Asker {
    pid: u32,
    /// Its start on the kernel's clock, where the client can read that.
    started: Option<u64>,
    /// Its start as `ps` tells it, elsewhere.
    born: Option<String>,
    next: Instant,
}

/// The part that a blocking thread can find out.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pid: u32,
    started: Option<u64>,
}

impl Number {
    pub fn is_gone(self) -> bool {
        if self.started.is_some() {
            return process::started(self.pid) != self.started;
        }
        i32::try_from(self.pid)
            .ok()
            .and_then(Pid::from_raw)
            .is_none_or(|pid| rustix::process::test_kill_process(pid) == Err(Errno::SRCH))
    }
}

impl Asker {
    pub fn new(agent: &Parent) -> Self {
        Self {
            pid: agent.pid,
            started: agent.started,
            born: None,
            next: Instant::now() + PS_FIRST,
        }
    }

    pub fn number(&self) -> Number {
        Number {
            pid: self.pid,
            started: self.started,
        }
    }

    /// Whether another process has its number now, or it is dead and only not
    /// collected yet. Costs a process now and then where the kernel's clock
    /// cannot be read.
    pub async fn is_replaced(&mut self) -> bool {
        if self.started.is_some() || Instant::now() < self.next {
            return false;
        }
        self.next = Instant::now() + PS_PAUSE;
        let Some(line) = ps(&["stat=", "lstart="], self.pid).await else {
            return false;
        };
        let Some((state, born)) = line.split_once(' ') else {
            return false;
        };
        let born = born.trim();
        state.starts_with('Z') || self.born.get_or_insert_with(|| born.to_owned()) != born
    }
}
