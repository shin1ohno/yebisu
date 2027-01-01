//! Presses for an answer that did nothing. Each was meant for something, and
//! what follows it was meant to follow that (docs/answer-deck-screen.md, 6.2a).
use super::{
    Deck, Item,
    press::{Armed, Press},
};
use crate::ask::model::RELEASE;

impl Deck {
    /// The armed choice went away without the owner.
    pub(super) fn unarm(&mut self) {
        if let Some(front) = &mut self.front {
            front.unarmed = true;
        }
    }

    /// Whether the armed choice went away without the owner, who may not know
    /// it: true once.
    pub(crate) fn was_unarmed(&mut self) -> bool {
        let front = self.front.as_mut();
        front.is_some_and(|front| std::mem::take(&mut front.unarmed))
    }

    /// `press` for an answer did nothing, or a key that is no button: what
    /// comes next was meant to follow it. An armed choice of another button
    /// is taken back, and on this visit to the card what Return and Send
    /// would send is read before it goes.
    pub(crate) fn lose(&mut self, press: Option<&Press>) {
        let confirms = matches!(press, Some(Press::Confirm | Press::Suggested));
        let armed = self.armed.as_ref();
        let same = |armed: &Armed| confirms || Some(&armed.press) == press;
        // Opening the terminal answers nothing.
        if press == Some(&Press::Choice(RELEASE.into())) || armed.is_some_and(same) {
            return;
        }
        if self.armed.take().is_some() {
            self.unarm();
        }
        self.read_first();
    }

    /// What Return and Send would send is read before it goes, until the card
    /// is left.
    pub(crate) fn read_first(&mut self) {
        if let Some(front) = &mut self.front {
            front.read_first = true;
        }
    }

    /// Whether `press` takes a tick of the recommendation away, where several
    /// can be ticked. A digit may have meant the opposite.
    pub(crate) fn takes_tick_away(&self, press: &Press) -> bool {
        let Press::Option { ask, option } = press else {
            return false;
        };
        let made = self.current().and_then(Item::recommendation);
        let given = made.and_then(|made| made.answers.get(*ask));
        self.asked(*ask).is_some_and(|ask| ask.multi)
            && self.draft.picked(*ask, *option)
            && given.is_some_and(|given| given.options.contains(option))
    }

    /// Whether what `press` sends is spelled out although it stands on the
    /// screen: the owner did not choose it by its own button just now.
    pub(super) fn reads_first(&self, press: &Press) -> bool {
        let Some(front) = self.front.as_ref().filter(|front| front.read_first) else {
            return false;
        };
        match press {
            Press::Suggested | Press::Submit => true,
            Press::Choice(key) if key != RELEASE => {
                front.item.card().is_some_and(|card| card.is_form())
            }
            _ => false,
        }
    }
}
