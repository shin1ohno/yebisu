//! The iPad's Background grace (docs/p5-design.md): while the system grants
//! a background task the links stay up for [`GRACE`]; at its end, when the
//! system grants no task, or at Disconnected they are given up as Background
//! always gave them up. No I/O: the caller hands in the time and the task,
//! arms the timer [`Leave::Hold`] asks for and acts on each answer
//! (`reconnect.rs`).
use crate::hosts::mutants::{Mutant, mutated};
use std::time::{Duration, SystemTime};

/// How long the links stay up after the app left the screen (owner, D1).
pub(crate) const GRACE: Duration = Duration::from_secs(20);
/// How much later than [`GRACE`] the timer may run and still have run in
/// the background. The system gives a background task about 30 s; a timer
/// later than that ran because the app came back after the system had
/// suspended it, and the Active that follows checks the links instead of
/// this timer giving them up in front of the user (review 14).
pub(crate) const OVERDUE: Duration = Duration::from_secs(10);

/// The background time the system granted; dropping it ends it.
pub(crate) type Task = Box<dyn std::any::Any>;

/// What a Background does to the links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Held: arm a timer that hands this hold's generation to
    /// [`Grace::expire`] after [`GRACE`].
    Hold(u64),
    /// Still held by an earlier Background: nothing more to arm.
    Held,
    /// Given up now, as Background always did.
    Release,
}

/// What an Active finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Return {
    /// Nothing was held: the return reconnects as it always did.
    AsBefore,
    /// The links were held. `late` when more than [`GRACE`] passed, or the
    /// clock went back: the system may have suspended the app meanwhile
    /// and taken its listening sockets.
    Held { late: bool },
}

enum Phase<T> {
    /// On screen, or back after the links were given up.
    Idle,
    Holding {
        task: T,
        since: SystemTime,
    },
    /// Off screen with the links given up.
    Released,
}

/// The grace's state. `T` is the background task.
pub(crate) struct Grace<T> {
    phase: Phase<T>,
    /// Counts holds, so a timer of an earlier hold is told apart.
    generation: u64,
}

impl<T> Default for Grace<T> {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            generation: 0,
        }
    }
}

impl<T> Grace<T> {
    /// A Background at `now`. The first asks `begin` for background time;
    /// the links are held when it grants some.
    pub(crate) fn background(
        &mut self,
        now: SystemTime,
        begin: impl FnOnce() -> Option<T>,
    ) -> Leave {
        if matches!(self.phase, Phase::Holding { .. }) {
            return Leave::Held;
        }
        if matches!(self.phase, Phase::Released) {
            return Leave::Release;
        }
        match begin() {
            Some(task) => {
                self.generation = self.generation.wrapping_add(1);
                self.phase = Phase::Holding { task, since: now };
                Leave::Hold(self.generation)
            }
            None => {
                self.phase = Phase::Released;
                Leave::Release
            }
        }
    }

    /// Disconnected: whatever is held goes now. The task back, for the
    /// caller to drop once it has given the links up.
    pub(crate) fn release(&mut self) -> Option<T> {
        match std::mem::replace(&mut self.phase, Phase::Released) {
            Phase::Holding { task, .. } => Some(task),
            Phase::Idle | Phase::Released => None,
        }
    }

    /// The timer of hold `generation` ran at `now`. The task back when the
    /// links are to go now: the hold is still the current one, and the
    /// timer ran in the background rather than overdue as the app came
    /// back. The caller gives the links up, then drops the task.
    pub(crate) fn expire(&mut self, generation: u64, now: SystemTime) -> Option<T> {
        let since = match &self.phase {
            Phase::Holding { since, .. } => *since,
            Phase::Idle | Phase::Released => return None,
        };
        if generation != self.generation && !mutated(Mutant::GraceIgnoresGeneration) {
            return None;
        }
        if now
            .duration_since(since)
            .is_ok_and(|held| held >= GRACE + OVERDUE)
        {
            return None;
        }
        match std::mem::replace(&mut self.phase, Phase::Released) {
            Phase::Holding { task, .. } => Some(task),
            Phase::Idle | Phase::Released => None,
        }
    }

    /// An Active at `now`: the hold ends, its task with it, and no timer of
    /// it gives anything up later.
    pub(crate) fn active(&mut self, now: SystemTime) -> Return {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Holding { since, .. } => {
                self.generation = self.generation.wrapping_add(1);
                let early = now.duration_since(since).is_ok_and(|held| held <= GRACE);
                Return::Held { late: !early }
            }
            Phase::Idle | Phase::Released => Return::AsBefore,
        }
    }

    /// Whether the links are held now.
    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn holding(&self) -> bool {
        matches!(self.phase, Phase::Holding { .. })
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "grace_seams.rs"]
pub(crate) mod seams;

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "grace_tests.rs"]
mod tests;
