//! Whether a terminal still shows a thread. The server tells nobody who does,
//! and it runs an allowed command also when nobody does. So this is concluded
//! from which programs were there when somebody surely did, and who left since.
//!
//! What is not certain is no reason to answer: such a question is told as one
//! for the terminal, and a device can answer it once there is a sure sign.

use super::seats::{Seat, all_there};
use std::{path::Path, sync::Arc};

/// The programs at an earlier moment.
#[derive(Clone, Debug)]
pub(super) struct Before {
    pub seats: Vec<Seat>,
    pub proof: Proof,
    /// Who showed the thread before that. When none of them was left by then,
    /// these here prove nothing.
    earlier: Option<Arc<Self>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Proof {
    /// One of them showed the thread while it asked.
    Asking,
    /// One of them began the turn, and may have closed since.
    Beginning,
    /// One of them has opened the thread, unless that was a program without a
    /// terminal.
    Opening,
    /// None is known to have shown it.
    None,
}

/// In the order of how sure it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Shown {
    /// One of the programs that are there now shows it.
    Surely,
    /// None is known to.
    Perhaps,
    /// There is no terminal that could.
    Nowhere,
}

impl Before {
    /// Nothing is known of earlier.
    pub(super) fn unknown() -> Self {
        Self::unproven(Vec::new())
    }

    /// Whoever comes after these may be the one that shows it.
    pub(super) fn unproven(seats: Vec<Seat>) -> Self {
        Self::new(seats, Proof::None)
    }

    pub(super) fn asking(seats: Vec<Seat>) -> Self {
        Self::new(seats, Proof::Asking)
    }

    pub(super) fn beginning(seats: Vec<Seat>) -> Self {
        Self::new(seats, Proof::Beginning)
    }

    pub(super) fn opening(seats: Vec<Seat>) -> Self {
        Self::new(seats, Proof::Opening)
    }

    fn new(seats: Vec<Seat>, proof: Proof) -> Self {
        Self {
            seats,
            proof,
            earlier: None,
        }
    }

    /// The same, if one of `earlier` still showed the thread at that moment.
    pub(super) fn after(self, earlier: Self) -> Self {
        Self {
            earlier: Some(Arc::new(earlier)),
            ..self
        }
    }

    /// Whether somebody came since.
    pub(super) fn has_come(&self, now: &[Seat]) -> bool {
        now.iter().any(|seat| self.is_new(seat))
    }

    fn is_new(&self, seat: &Seat) -> bool {
        !self.seats.iter().any(|old| old.is(seat))
    }

    pub(super) fn shown(&self, thread: &str, folder: &Path, now: &[Seat]) -> Shown {
        if now.is_empty() {
            return Shown::Nowhere;
        }
        let sure = match self.proof {
            Proof::Asking => all_there(&self.seats, now),
            Proof::Beginning | Proof::Opening => {
                all_there(&self.seats, now) || self.others_left(thread, folder, now)
            }
            Proof::None => false,
        };
        let was_shown = |earlier: &Arc<Self>| {
            let then = earlier.shown(thread, folder, &self.seats);
            then == Shown::Surely
        };
        let sure = sure && self.earlier.as_ref().is_none_or(was_shown);
        // One that was there before may have left the thread it was started
        // with. A new one shows it, and cannot leave an open question behind.
        let came = |seat: &Seat| self.is_new(seat) && seat.thread.as_deref() == Some(thread);
        if sure || now.iter().any(came) {
            Shown::Surely
        } else {
            Shown::Perhaps
        }
    }

    /// Whether only programs left that were at work in other folders, and one
    /// that began in this one is still there. A person who closes a terminal
    /// while another agent works should still be asked by that agent.
    fn others_left(&self, thread: &str, folder: &Path, now: &[Seat]) -> bool {
        let is_here = |seat: &&Seat| now.iter().any(|other| other.is(seat));
        let names_it = |seat: &Seat| seat.thread.as_deref() == Some(thread);
        let (stayed, left): (Vec<&Seat>, Vec<&Seat>) = self.seats.iter().partition(is_here);
        let elsewhere = |seat: &&Seat| {
            let other = seat.folder.as_deref().is_some_and(|of| of != folder);
            other && !seat.loose && !names_it(seat)
        };
        let of_it = |seat: &&Seat| names_it(seat) || seat.folder.as_deref() == Some(folder);
        left.iter().all(elsewhere) && stayed.iter().any(of_it)
    }
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod tests;
