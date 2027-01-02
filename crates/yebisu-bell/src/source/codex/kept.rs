//! Which programs were there when a question was asked, kept in a file. The
//! server sends an open request again after every connect. Without this, a
//! restart of this program would forget that its terminal has closed since. The
//! same goes for who shows a thread that asks nothing yet.

use super::seats::Seat;
use crate::paths::StateDir;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::task::JoinHandle;

const FILE: &str = "codex-seats.json";
const LIMIT: usize = 1024 * 1024;
/// Turns kept at most, the newest ones.
const MAX_TURNS: usize = 128;
/// Threads of which is kept who shows them, the last opened ones.
const MAX_OPENED: usize = 256;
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

/// A thread and the programs of which one showed it last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Opened {
    thread: String,
    seats: Vec<(u32, String)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Turns {
    turns: Vec<Turn>,
    #[serde(default)]
    opened: Vec<Opened>,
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
        Some(seats_of(&found.seats))
    }

    /// The programs of which one showed this thread last.
    pub(super) fn openers(&self, thread: &str) -> Option<Vec<Seat>> {
        let kept = self.lock();
        let found = kept.opened.iter().find(|kept| kept.thread == thread)?;
        Some(seats_of(&found.seats))
    }

    /// Replaces that. `None` when no terminal is known to show it any more.
    pub(super) fn keep_openers(&self, thread: &str, seats: Option<&[Seat]>) {
        let new = seats
            .filter(|seats| seats.len() <= MAX_SEATS)
            .map(|seats| Opened {
                thread: thread.to_owned(),
                seats: names_of(seats),
            });
        let _ = self.change(|Turns { opened, .. }| {
            let old = opened.iter().position(|kept| kept.thread == thread);
            if old.and_then(|at| opened.get(at)) == new.as_ref() {
                return false;
            }
            opened.retain(|kept| kept.thread != thread);
            if opened.len() >= MAX_OPENED {
                opened.remove(0);
            }
            opened.extend(new);
            true
        });
    }

    /// Replaces what is known of a turn, also in the file before this returns:
    /// an older set could hold only programs that never showed it.
    pub(super) async fn keep(&self, thread: &str, turn: &str, seats: &[Seat]) {
        let new = Turn {
            thread: thread.to_owned(),
            turn: turn.to_owned(),
            seats: names_of(seats),
        };
        let writing = self.change(|Turns { turns, .. }| {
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
        let _ = self.change(|Turns { turns, .. }| {
            let before = turns.len();
            turns.retain(|kept| kept.thread != thread);
            turns.len() != before
        });
    }

    fn change(&self, change: impl FnOnce(&mut Turns) -> bool) -> Option<JoinHandle<()>> {
        let changed = change(&mut self.lock());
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

fn names_of(seats: &[Seat]) -> Vec<(u32, String)> {
    let name = |seat: &Seat| (seat.pid, seat.started.clone());
    seats.iter().map(name).collect()
}

fn seats_of(names: &[(u32, String)]) -> Vec<Seat> {
    let seat = |(pid, started): &(u32, String)| Seat {
        pid: *pid,
        started: started.clone(),
        ..Seat::default()
    };
    names.iter().map(seat).collect()
}

impl Turn {
    fn is(&self, thread: &str, turn: &str) -> bool {
        self.thread == thread && self.turn == turn
    }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
