//! The second after an answer: the next card is on the screen, and nobody has
//! read it. A number, a key for Cancel or a tap that comes then was meant for
//! the card before (docs/answer-deck-screen.md, 6.2b).
use super::{AnswerDeckState, clock, tap::Tap};
use crate::{
    app::Smoke,
    ask::deck::press::{Ignored, Press},
};
use gpui::Context;
use std::time::{Duration, Instant};

/// Nobody reads a card in less.
const BEHIND: Duration = Duration::from_secs(1);
/// How much longer an answer can be undone while a finger rests on Undo. One
/// that nobody hears lift keeps no answer back.
const UNDOING: Duration = Duration::from_secs(1);

fn soon(at: Option<Instant>, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < BEHIND)
}

impl AnswerDeckState {
    /// Whether Return can be for the card on the screen. Behind a number or a
    /// tap it is their second step, and the card before took only one; here it
    /// is one only for what is armed here. Behind Return it is the way through
    /// the night.
    pub(super) fn return_counts(&self, now: Instant) -> bool {
        let by_hand = self.visit.as_ref().and_then(|visit| visit.by_hand);
        !soon(by_hand, now) || self.deck.armed(now).is_some()
    }

    /// Whether a number, or a tap for an answer, can be for it.
    pub(super) fn press_counts(&self, now: Instant) -> bool {
        let unread = self.visit.as_ref().and_then(|visit| visit.unread);
        !soon(unread, now)
    }

    /// A card was answered at `now`.
    pub(super) fn note_answer(&mut self, by_return: bool, now: Instant) {
        if let Some(visit) = &mut self.visit {
            visit.by_hand = (!by_return).then_some(now);
            visit.unread = Some(now);
        }
    }

    /// It was undone: the card that is there is the one he had read.
    pub(super) fn forget_answer(&mut self) {
        if let Some(visit) = &mut self.visit {
            visit.by_hand = None;
            visit.unread = None;
        }
    }
}

impl Smoke {
    /// Drops `press` when it comes too soon behind an answer: true then. The
    /// second begins again, and for this card the press is lost
    /// (`Deck::lose`). A second step, and words that were written here, are
    /// for this card.
    pub(super) fn drop_unread_press(
        &mut self,
        press: Option<&Press>,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = clock::now();
        let here = matches!(press, Some(Press::Confirm | Press::Text));
        if here || self.shell.deck.press_counts(now) {
            return false;
        }
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.unread = Some(now);
        }
        self.shell.deck.deck.lose(press);
        self.ignore_deck_press(Ignored::TooSoon, cx);
        true
    }

    /// What an Undo that is pressed now adds to the time of the answers.
    pub(super) fn kept_by_undo(&self) -> Duration {
        if self.deck_is_down(&Tap::Undo) {
            UNDOING
        } else {
            Duration::ZERO
        }
    }

    /// There is nothing to undo any more. What follows was meant for a card
    /// that does not come back.
    pub(super) fn undo_came_too_late(&mut self, cx: &mut Context<Self>) {
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        let any = visit.last_answer.is_some();
        visit.down = None;
        visit.unread = Some(clock::now());
        self.hear_no_keys(if any {
            "answer-deck-undo-late"
        } else {
            "answer-deck-typed-nowhere"
        });
        cx.notify();
    }
}
