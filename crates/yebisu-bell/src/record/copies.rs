//! The lines about questions that a satellite's hub writes into its own record
//! too, so that one record is enough for the report. They wait here from the
//! moment they are on disk until the hub says that it has them.

use super::recover::{MAX_LINES, is_copied};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::watch;
use yebisu_bell_core::record::Line;

/// Shared by the writer of the record and the link. A hub leaves it switched
/// off.
#[derive(Clone, Debug, Default)]
pub struct Copies(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    waiting: Mutex<Waiting>,
    /// The number of the newest line that waits.
    newest: watch::Sender<u64>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            waiting: Mutex::default(),
            newest: watch::Sender::new(0),
        }
    }
}

#[derive(Debug, Default)]
struct Waiting {
    on: bool,
    lines: VecDeque<Line>,
}

impl Copies {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts keeping lines, `earlier` ones first.
    pub(crate) fn begin(&self, earlier: Vec<Line>) {
        self.lock().on = true;
        self.written(earlier);
    }

    /// Called by the writer for lines that are on disk, in their order. When a
    /// hub stays away for thousands of questions, the oldest lines are given up;
    /// they are still in this host's own record.
    pub(super) fn written(&self, lines: impl IntoIterator<Item = Line>) {
        let mut waiting = self.lock();
        if !waiting.on {
            return;
        }
        let mut newest = None;
        for line in lines.into_iter().filter(|line| is_copied(&line.event)) {
            newest = Some(line.seq);
            waiting.lines.push_back(line);
            if waiting.lines.len() > MAX_LINES {
                waiting.lines.pop_front();
            }
        }
        drop(waiting);
        if let Some(newest) = newest {
            self.0.newest.send_replace(newest);
        }
    }

    /// At most `most` lines with a number above `after`, oldest first.
    pub(crate) fn next(&self, after: u64, most: usize) -> Vec<Line> {
        let waiting = self.lock();
        let lines = waiting.lines.iter().filter(|line| line.seq > after);
        lines.take(most).cloned().collect()
    }

    /// The hub has every line up to `seq`.
    pub(crate) fn taken(&self, seq: u64) {
        self.lock().lines.retain(|line| line.seq > seq);
    }

    /// Forgets lines from before `at_ms`: a new hub does not report on them.
    pub(crate) fn forget_before(&self, at_ms: u64) {
        self.lock().lines.retain(|line| line.at_ms >= at_ms);
    }

    pub(crate) fn newest(&self) -> watch::Receiver<u64> {
        self.0.newest.subscribe()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
