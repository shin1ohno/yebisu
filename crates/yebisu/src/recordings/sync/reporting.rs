//! When a host may be asked for its report. It answers one request after the
//! other, so a report that takes long holds up everything else, and `serve` goes
//! on with one whose line was cut: every question that is given up costs the
//! machine that runs the owner's terminals the whole computation.
use std::time::{Duration, Instant};

/// When a host is asked for its report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Reports {
    #[default]
    First,
    /// It took too long: when all else is here, and with more patience.
    Last,
    /// It took too long even then. This was the last period asked for, and the
    /// host is asked again for another one only.
    Never(u64),
}

/// After a report nobody asks for the next one on their own before this many
/// times as long as it took.
const REST: u32 = 30;
/// The pause after a report that was given up doubles this often.
const DOUBLES: u32 = 4;

/// How a question for a report ended without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    /// The app or the owner wanted something else.
    Cut,
    /// The line ended. Once that can be the network, twice in a row it is the
    /// report.
    Broken,
    /// It took too long, or what came did not read.
    Useless,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reporting {
    /// The last period the host answered for, or refused.
    pub(crate) answered: u64,
    pub(crate) when: Reports,
    /// Not before this.
    after: Option<Instant>,
    cuts: u32,
    broke: bool,
}

impl Reporting {
    pub(crate) fn may_ask(&self) -> bool {
        self.after.is_none_or(|after| after <= Instant::now())
    }

    /// How long that is from now; `None` when it may be asked.
    pub(crate) fn waits(&self) -> Option<Duration> {
        let left = self.after?.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    /// The owner wants to see one now, whatever was given up before.
    pub(crate) fn hurry(&mut self) {
        self.after = None;
    }

    fn wait(&mut self, pause: Duration) {
        let until = Instant::now() + pause;
        self.after = Some(self.after.map_or(until, |after| after.max(until)));
    }

    /// The host was asked for the period `number` and has not answered.
    pub(crate) fn lost(&mut self, how: Lost, number: u64, pause: Duration) {
        self.wait(pause.saturating_mul(1 << self.cuts.min(DOUBLES)));
        self.cuts += 1;
        let again = std::mem::replace(&mut self.broke, how == Lost::Broken);
        if how == Lost::Cut || (how == Lost::Broken && !again) {
            return;
        }
        self.broke = false;
        self.when = match self.when {
            Reports::First => Reports::Last,
            Reports::Last | Reports::Never(_) => {
                self.answered = self.answered.max(number);
                Reports::Never(number)
            }
        };
    }

    /// The host answered for the period `number` after `took`.
    pub(crate) fn came(&mut self, number: u64, took: Duration, is_quick: bool) {
        *self = Self {
            answered: self.answered.max(number),
            when: if is_quick { Reports::First } else { self.when },
            after: Some(Instant::now() + took.saturating_mul(REST)),
            cuts: 0,
            broke: false,
        };
    }

    /// Takes in what is known of the same machine under another name.
    pub(crate) fn join(&mut self, other: &Self) {
        *self = Self {
            answered: self.answered.max(other.answered),
            when: self.when.max(other.when),
            after: self.after.max(other.after),
            cuts: self.cuts.max(other.cuts),
            broke: self.broke || other.broke,
        };
    }
}
