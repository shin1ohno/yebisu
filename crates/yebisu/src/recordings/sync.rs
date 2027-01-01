//! Fetching from the hosts: [`WORKERS`] threads, each with one host at a time.
//! `plan` says which host is next, `session` is one connection.
pub(crate) mod client;
pub(crate) mod link;
mod names;
pub(crate) mod plan;
mod queue;
mod reporting;
mod session;

use super::shared::{Shared, now};
use std::{
    io,
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};

/// Hosts synced at the same time.
pub(crate) const WORKERS: usize = 2;
/// A worker looks at the time at least this often.
const LONGEST: Duration = Duration::from_secs(30);

/// Starts the workers. They end when the plan is closed.
pub(crate) fn start(shared: &Arc<Shared>) -> io::Result<()> {
    for number in 0..WORKERS {
        let shared = Arc::clone(shared);
        thread::Builder::new()
            .name(format!("yebisu-rec-sync-{number}"))
            .spawn(move || work(&shared))?;
    }
    Ok(())
}

fn work(shared: &Shared) {
    let mut wait = LONGEST;
    loop {
        // Woken by any change of the plan, or when the next host is due.
        let mut soon = None;
        let next = shared.wait(wait, |plan| {
            if plan.closed {
                return Some(None);
            }
            plan.next(Instant::now())
                .map_err(|due| soon = due)
                .ok()
                .map(Some)
        });
        wait = soon
            .unwrap_or(LONGEST)
            .clamp(Duration::from_millis(5), LONGEST);
        match next {
            Some(Some(target)) => {
                shared.touch();
                shared.lines.fetch_add(1, Ordering::AcqRel);
                let after = session::run(shared, &target);
                tracing::debug!(?after, "recordings session ended");
                shared.change(|plan| plan.finished(&target, after, now()));
                wait = Duration::ZERO;
            }
            Some(None) => return,
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "sync/slow_tests.rs"]
mod slow_tests;
#[cfg(test)]
#[path = "sync/sync_tests.rs"]
mod tests;
