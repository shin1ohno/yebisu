//! Paces the Live Activity of one device: always the newest state, one update
//! at a time, soon after a question opens or closes and rarely otherwise. iOS
//! gives an app a budget of urgent updates and starts, and does not say how big.
//!
//! The pacing follows the pinned fork's
//! `sheprd-remote-control/src/apns/pacer.rs` (see PROVENANCE.tsv); this one
//! shows the whole fleet in one activity and also starts and replaces it.
//!
//! A question never takes the place of another one directly. When the one on the
//! screen ends, an update without a question comes first, so that a finger on
//! its way to a button finds none instead of the next question's.

use super::{ActivityStep, ActivityView, Pace, PushDevice, TokenKind};
use crate::apns::DeviceToken;
use std::time::Duration;
use tokio::time::Instant;
use yebisu_bell_core::id::QuestionId;

/// iOS ends an activity after eight hours. An older one is replaced with the
/// next question, and none is started more often than this either: a started one
/// whose token never came back must not be joined by a second.
const LIFE_MS: u64 = 7 * 60 * 60 * 1_000;

#[derive(Debug, Default)]
pub(super) struct Activity {
    /// What was sent last.
    shown: Option<ActivityView>,
    /// The question whose buttons the device may show. Unlike `shown` this holds
    /// until Apple has taken an update without it, or the activity is gone.
    buttons: Option<QuestionId>,
    last: Option<Instant>,
    /// Questions that opened or closed since then.
    news: News,
    /// What the push that is on its way was sent for.
    sending: Option<News>,
    /// Not before this time, after a failure.
    hold: Option<Instant>,
    started_ms: Option<u64>,
    /// Ended by this program. The device may name it until it registers anew.
    ended: Option<DeviceToken>,
}

/// Both are the time of the first one, and lose their meaning after a while: a
/// change whose numbers never followed is not urgent, and a question that opened
/// long ago is no occasion to start an activity. The next one counts anew.
#[derive(Clone, Copy, Debug, Default)]
struct News {
    any: Option<Instant>,
    opened: Option<Instant>,
}

/// The next push and when it is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Due {
    pub(super) at: Instant,
    pub(super) step: ActivityStep,
    /// Because a question opened or closed.
    pub(super) urgent: bool,
    /// Without the question that waits, because the device may still show the
    /// buttons of another one.
    pub(super) bare: bool,
}

impl Due {
    pub(super) const fn token(&self) -> TokenKind {
        match self.step {
            ActivityStep::Start => TokenKind::ActivityStart,
            ActivityStep::Update | ActivityStep::End => TokenKind::Activity,
        }
    }
}

/// How sending ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    /// By Apple. For a start also when only its answer is missing: a second
    /// activity that nothing updates is worse than none.
    Accepted,
    /// Send the then newest state after this time.
    TryAgain(Duration),
    Refused,
}

impl Activity {
    pub(super) fn question_changed(&mut self, opened: bool, now: Instant, pace: &Pace) {
        let first = |known: Option<Instant>| {
            let known = known.filter(|since| is_fresh(*since, now, pace));
            Some(known.unwrap_or(now))
        };
        self.news.any = first(self.news.any);
        if opened {
            self.news.opened = first(self.news.opened);
        }
    }

    /// The device named another activity: it has seen nothing yet.
    pub(super) fn token_changed(&mut self) {
        self.shown = None;
        self.last = None;
        self.hold = None;
    }

    /// `usable` says whether a kind of token is registered and not dead.
    pub(super) fn due(
        &self,
        device: &PushDevice,
        usable: impl Fn(TokenKind) -> bool,
        view: &ActivityView,
        (now, now_ms): (Instant, u64),
        pace: &Pace,
    ) -> Option<Due> {
        if self.sending.is_some() {
            return None;
        }
        let fresh = |since: &Instant| is_fresh(*since, now, pace);
        let opened = view.open > 0 && self.news.opened.as_ref().is_some_and(fresh);
        let step = self.step(device, usable, opened, now_ms)?;
        // A new activity shows nothing yet that could be pressed by mistake.
        let bare = step != ActivityStep::Start && self.would_swap(view);
        let changed = !self.shown.as_ref().is_some_and(|shown| {
            let card = view.card.as_ref().filter(|_| !bare);
            (shown.card.as_ref(), shown.open, &shown.fleet) == (card, view.open, &view.fleet)
        });
        let news = self.news.any.filter(|since| changed && fresh(since));
        let counts = view.fleet.total();
        let busy = view.open > 0 || counts.waiting > 0 || counts.working > 0;
        let after = |gap| self.last.map_or(now, |last| last + gap);
        let at = match news {
            Some(since) => (since + pace.activity_settle).max(after(pace.activity_gap)),
            None if changed => after(pace.activity_every),
            None if busy => after(pace.activity_refresh),
            None => return None,
        };
        Some(Due {
            at: self.hold.map_or(at, |hold| at.max(hold)),
            step,
            urgent: news.is_some(),
            bare,
        })
    }

    fn would_swap(&self, view: &ActivityView) -> bool {
        view.card.as_ref().is_some_and(|card| {
            self.buttons
                .is_some_and(|question| question != card.question)
        })
    }

    fn step(
        &self,
        device: &PushDevice,
        usable: impl Fn(TokenKind) -> bool,
        opened: bool,
        now_ms: u64,
    ) -> Option<ActivityStep> {
        let old = |since_ms: u64| now_ms.saturating_sub(since_ms) >= LIFE_MS;
        let may_start =
            opened && usable(TokenKind::ActivityStart) && self.started_ms.is_none_or(old);
        let running = device
            .activity
            .as_ref()
            .filter(|running| self.ended.as_ref() != Some(&running.token))
            .filter(|_| usable(TokenKind::Activity));
        match running {
            Some(running) if may_start && old(running.since_ms) => Some(ActivityStep::End),
            Some(_) => Some(ActivityStep::Update),
            None => may_start.then_some(ActivityStep::Start),
        }
    }

    /// Takes note that the push `due` goes out now, and returns what it shows.
    pub(super) fn send(&mut self, due: &Due, view: &ActivityView, now: Instant) -> ActivityView {
        let mut view = view.clone();
        self.sending = Some(std::mem::take(&mut self.news));
        if due.bare {
            view.card = None;
            // The question itself follows as soon as the distance allows.
            self.news.any = Some(now);
        } else if let Some(card) = &view.card {
            // Even if the push gets lost on the way back: it may be there.
            self.buttons = Some(card.question);
        }
        self.shown = Some(view.clone());
        self.last = Some(now);
        self.hold = None;
        view
    }

    /// `token` is the one the push went to.
    pub(super) fn finish(
        &mut self,
        step: ActivityStep,
        shown: Shown,
        token: Option<DeviceToken>,
        (now, now_ms): (Instant, u64),
    ) {
        let sent = self.sending.take().unwrap_or_default();
        let mut restore = |since: Instant| {
            self.news.any = sent.any.map(|_| since).or(self.news.any);
            self.news.opened = sent.opened.map(|_| since).or(self.news.opened);
        };
        match (step, shown) {
            (_, Shown::TryAgain(pause)) => {
                restore(now + pause);
                self.shown = None;
                self.hold = Some(now + pause);
            }
            // Refused or not, the old one gets no more updates: its successor
            // follows, or the next question tries again.
            (ActivityStep::End, _) => {
                restore(now);
                self.ended = token;
                self.token_changed();
                self.buttons = None;
            }
            (ActivityStep::Start, Shown::Accepted) => self.started_ms = Some(now_ms),
            (ActivityStep::Update, Shown::Accepted)
                if self.shown.as_ref().is_some_and(|view| view.card.is_none()) =>
            {
                self.buttons = None;
            }
            _ => {}
        }
    }
}

fn is_fresh(since: Instant, now: Instant, pace: &Pace) -> bool {
    now.saturating_duration_since(since) < pace.activity_every
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
