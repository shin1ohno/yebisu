//! Which programs were there when a question was asked, kept in a file. The
//! server sends an open request again after every connect. Without this, a
//! restart of this program would forget that its terminal has closed since.

use super::seats::Seat;
use crate::paths::StateDir;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::task::JoinHandle;

const FILE: &str = "codex-seats.json";
const LIMIT: usize = 256 * 1024;
/// Turns kept at most, the newest ones.
const MAX_TURNS: usize = 128;
/// Programs kept for one turn. With more of them nothing is kept, and the
/// question waits at its terminal after a restart.
const MAX_SEATS: usize = 64;

/// One turn that asks. No word of a question is in here.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Turn {
    thread: String,
    turn: String,
    seats: Vec<(u32, String)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Turns {
    turns: Vec<Turn>,
}

/// Shared by all connections.
#[derive(Clone, Debug, Default)]
pub(super) struct Kept {
    turns: Arc<Mutex<Turns>>,
    /// Held while the file is written, so that it ends with the latest state.
    writing: Arc<Mutex<()>>,
    state: Option<StateDir>,
}

impl Kept {
    /// What an earlier run of this program left. A file that cannot be read
    /// only means that nothing is known.
    pub(super) fn open(state: StateDir) -> Self {
        let bytes = state.read(FILE, LIMIT).ok().flatten();
        let turns = bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            turns: Arc::new(Mutex::new(turns.unwrap_or_default())),
            writing: Arc::default(),
            state: Some(state),
        }
    }

    /// The programs that were there when this turn asked.
    pub(super) fn seats(&self, thread: &str, turn: &str) -> Option<Vec<Seat>> {
        let kept = self.lock();
        let found = kept.turns.iter().find(|kept| kept.is(thread, turn))?;
        let seat = |(pid, started): &(u32, String)| Seat {
            pid: *pid,
            started: started.clone(),
            ..Seat::default()
        };
        Some(found.seats.iter().map(seat).collect())
    }

    /// Replaces what is known of a turn, also in the file before this returns:
    /// an older set could hold only programs that never showed it.
    pub(super) async fn keep(&self, thread: &str, turn: &str, seats: &[Seat]) {
        let seats = seats.iter().map(|seat| (seat.pid, seat.started.clone()));
        let new = Turn {
            thread: thread.to_owned(),
            turn: turn.to_owned(),
            seats: seats.collect(),
        };
        let writing = self.change(|turns| {
            if turns
                .iter()
                .any(|kept| kept.is(thread, turn) && kept.seats == new.seats)
            {
                return false;
            }
            turns.retain(|kept| !kept.is(thread, turn));
            if new.seats.len() > MAX_SEATS {
                return true;
            }
            if turns.len() >= MAX_TURNS {
                turns.remove(0);
            }
            turns.push(new);
            true
        });
        if let Some(writing) = writing {
            let _ = writing.await;
        }
    }

    /// The thread has ended its turn.
    pub(super) fn forget(&self, thread: &str) {
        let _ = self.change(|turns| {
            let before = turns.len();
            turns.retain(|kept| kept.thread != thread);
            turns.len() != before
        });
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Turn>) -> bool) -> Option<JoinHandle<()>> {
        let changed = change(&mut self.lock().turns);
        let state = self.state.clone().filter(|_| changed)?;
        let kept = self.clone();
        Some(tokio::task::spawn_blocking(move || {
            let _writing = kept.writing.lock();
            let bytes = serde_json::to_vec(&*kept.lock()).unwrap_or_default();
            if state.write_private(FILE, &bytes).is_err() {
                // What it still says is out of date. A full disk lets go of it.
                let _ = state.remove(FILE);
            }
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Turns> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Turn {
    fn is(&self, thread: &str, turn: &str) -> bool {
        self.thread == thread && self.turn == turn
    }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
