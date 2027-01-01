//! Until when a terminal was certainly heard. Every gap starts there: before it
//! nothing is missing that no other gap declares.
//!
//! [`crate::core::hearing`] proves that a stream had nothing to bring. That is
//! no proof at two times. While the core drops the output of a viewer that is far
//! behind, for some milliseconds, there is nothing, and then its drawing comes.
//! And while somebody has a full-screen program scrolled for its history, what it
//! draws is withheld. So a proof has to be confirmed: by plain output after it,
//! by another proof, or for a program that can be scrolled by time.

use super::terminal::{Desk, Tracked};
use crate::core::link::Channel;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// The core scrolls a program for 15 seconds at most, and then takes up to 14 to
/// put it back. The rest is for a busy host.
const WITHHELD: Duration = Duration::from_secs(45);

#[derive(Default)]
pub(super) struct Heard {
    until: Moment,
    /// Later proofs that are not confirmed yet, the oldest first, and when they
    /// came. There is one in a second. A gap covers all that came before it ended.
    open: VecDeque<(Moment, Instant)>,
}

impl Heard {
    pub fn until(&self) -> Moment {
        self.until
    }

    /// Certain without any proof of ours. Moments never step back.
    pub fn set(&mut self, until: Moment) {
        self.until = self.until.max(until);
    }

    /// Plain output has come after every proof so far.
    pub fn output(&mut self) {
        if let Some((until, _)) = self.open.back() {
            self.until = self.until.max(*until);
            self.open.clear();
        }
    }

    pub fn proof(&mut self, until: Moment, now: Instant, is_scrollable: bool) {
        while let Some((earlier, came)) = self.open.front()
            && (!is_scrollable || now.duration_since(*came) >= WITHHELD)
        {
            self.until = self.until.max(*earlier);
            self.open.pop_front();
        }
        self.open.push_back((until, now));
    }
}

impl Tracked {
    /// From when on something may be missing if anything is.
    pub fn sure(&self) -> Moment {
        match self.heard.until() {
            // Nothing is recorded yet.
            Moment(0) => self.last.max(self.created),
            until => until.max(self.created),
        }
    }

    /// Everything on this stream was read that the core had passed on before
    /// `until`, and has been worked through.
    pub fn prove(&mut self, desk: &mut Desk<'_>, channel: Channel, until: Moment) {
        let is_live = self.main.as_ref().is_some_and(|main| {
            // What is held back is not recorded yet.
            main.channel == channel && main.painted && !main.stale && !main.detector.holds()
        });
        if !is_live || self.lost.is_some() || self.refused.is_some() || self.prove_later(until) {
            return;
        }
        let scrolls = self.screen.as_mut().is_some_and(|s| s.is_scrollable());
        self.heard.proof(until, Instant::now(), scrolls);
        if !self.touched {
            // Nothing was printed, so the screen is still the core's.
            self.verified = self.verified.max(self.heard.until());
        }
        self.pass_on(desk);
    }

    /// Output was recorded, and nothing else came with it.
    pub fn heard_output(&mut self, desk: &mut Desk<'_>) {
        if desk.core.is_some_and(|core| !core.is_heard()) {
            // Of this core nothing better is known.
            if let Some(main) = &self.main {
                self.heard.set(main.whole_until());
            }
        }
        self.heard.output();
        self.pass_on(desk);
    }

    /// The recording says so as well, for the next recorder.
    pub fn pass_on(&mut self, desk: &mut Desk<'_>) {
        let until = self.heard.until();
        if self.vouched < until && self.lost.is_none() && self.refused.is_none() {
            self.vouched = until;
            desk.sink.heard(self.uid, until);
        }
    }
}
