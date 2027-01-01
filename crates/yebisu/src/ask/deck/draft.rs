//! What was picked for the card on the screen so far, and what the text
//! field belongs to.
use super::Item;
use crate::ask::{
    deck::press::recommended,
    model::{Ask, Card, Given},
};

/// What the owner's words go to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    /// The ask at this place, in the owner's own words.
    Ask(usize),
    /// The choice with this key.
    Choice(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Draft {
    /// The ask whose options are on the screen.
    pub(crate) active: usize,
    /// The text field is open for this.
    pub(crate) typing: Option<Target>,
    picks: Vec<Given>,
    /// The owner changed them: no later recommendation does.
    touched: bool,
}

impl Draft {
    pub(crate) fn picked(&self, ask: usize, option: usize) -> bool {
        self.picks
            .get(ask)
            .is_some_and(|given| given.options.contains(&option))
    }

    /// The words given for `ask`.
    pub(crate) fn own(&self, ask: usize) -> Option<&str> {
        let text = self.picks.get(ask)?.text.as_str();
        Some(text).filter(|text| !text.trim().is_empty())
    }

    pub(crate) fn answered(&self, ask: usize) -> bool {
        self.own(ask).is_some()
            || self
                .picks
                .get(ask)
                .is_some_and(|given| !given.options.is_empty())
    }

    pub(crate) fn complete(&self, card: &Card) -> bool {
        let asks = &card.question.asks;
        !asks.is_empty()
            && self.picks.len() == asks.len()
            && self
                .picks
                .iter()
                .zip(asks)
                .all(|(given, ask)| given.fits(ask))
    }

    pub(crate) fn answers(&self) -> Vec<Given> {
        self.picks.clone()
    }

    /// The ticks of an answer that was given: the owner's own from now on.
    pub(super) fn of(picks: Vec<Given>) -> Self {
        Self {
            picks,
            touched: true,
            ..Self::default()
        }
    }

    pub(super) fn is_touched(&self) -> bool {
        self.touched
    }

    /// Ticks what the recommendation proposes for a set, unless the owner
    /// began to answer. Words of its own in it are not taken over: a tick is
    /// drawn in one line, and words have to be read.
    pub(super) fn suggest(&mut self, item: &Item) {
        let (Some(card), Some(made)) = (item.card(), item.recommendation()) else {
            return;
        };
        if self.touched || !card.is_form() || card.is_single() {
            return;
        }
        if let Some(reply) = recommended(card, made).filter(|reply| !reply.answers.is_empty()) {
            self.picks = reply.answers;
            for given in &mut self.picks {
                if !given.text.trim().is_empty() {
                    *given = Given::default();
                }
            }
        }
    }

    fn ask(&mut self, place: usize) -> &mut Given {
        self.touched = true;
        if self.picks.len() <= place {
            self.picks.resize_with(place + 1, Given::default);
        }
        &mut self.picks[place]
    }

    /// Picks an option, or drops it where several can be picked.
    pub(super) fn pick(&mut self, place: usize, ask: &Ask, option: usize) {
        let given = self.ask(place);
        if !ask.multi {
            *given = Given {
                options: vec![option],
                text: String::new(),
            };
            return;
        }
        match given.options.binary_search(&option) {
            Ok(at) => {
                given.options.remove(at);
            }
            Err(at) => given.options.insert(at, option),
        }
    }

    pub(super) fn write(&mut self, place: usize, ask: &Ask, text: &str) {
        let given = self.ask(place);
        given.text = text.to_owned();
        if !ask.multi && !text.is_empty() {
            given.options.clear();
        }
    }

    /// Goes to the next ask without an answer, from the active one on; true
    /// when that is another one.
    pub(super) fn advance(&mut self, asks: usize) -> bool {
        let next = (0..asks)
            .map(|step| (self.active + step) % asks)
            .find(|ask| !self.answered(*ask));
        next.is_some_and(|next| std::mem::replace(&mut self.active, next) != next)
    }
}
