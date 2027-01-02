//! The ways towards the next answer that the screen offers, and the seconds a
//! daily user expects of each.
use super::{
    Mind,
    attend::STALE,
    knows::Does,
    picture::{Thing, Who},
};
use crate::ux_lab::{
    goal::Meant,
    person::{Colour, Hunt},
};

/// A way towards the next answer.
pub(super) enum Way {
    /// The terminal shows a question: answer it there.
    Shown,
    /// Read the card and answer on it.
    Card(Thing),
    /// The terminal shows the end of a question: make the rest visible.
    Above,
    /// Open the agent, by its row, its card, "next" or its space.
    Open(Thing),
    /// Let the card show its whole question, and with it the answers.
    Whole(Thing),
    /// Open a list that is closed.
    Unfold(Thing),
    /// Look further in the list; `true` is down.
    Scroll(bool),
    /// The place where questions are shown still has the one just answered:
    /// the next one comes there.
    Await,
    /// Of those who wait first in the list only the one just answered is left:
    /// look whether it goes, for these seconds.
    Settle(f64),
}

impl Mind<'_> {
    /// The ways on this screen, each with the seconds a practised user
    /// expects of it.
    pub(super) fn ways(&self, meant: &[Meant]) -> Vec<(f64, Way)> {
        let pic = &self.pic;
        // An answer pad that came with other agents will come with the next.
        let pad = self.pad.map(|pad| self.reach(pad));
        let key = self.key_cost().min(pad.unwrap_or(f64::INFINITY));
        let open = self.habits.opening + key;
        let mut ways = Vec::new();
        if self.shown_question(meant).is_some() {
            let pad = pic.doing(Does::AnswerShown).map(|b| self.reach(b.aim));
            ways.push((pad.fold(key, f64::min), Way::Shown));
        } else if self.shows_an_end() {
            ways.push((0.5 + key, Way::Above));
        }
        let waits = |t: &&Thing| {
            let who = t.who();
            t.asks()
                && t.aim.h > 6.0
                && !self.just_handled(&who)
                && !self.just_answered(t)
                && !self.avoided(&tried(t))
                && pic.on(t, Does::Undo).is_none()
        };
        let enough = self.habits.cards.0 / self.habits.cards.1;
        for (index, card) in pic.doing(Does::Card).filter(waits).enumerate() {
            let find = self.find_cost(index + 1, pic.doing(Does::Card).count());
            let answers = pic.answers_on(card);
            if let Some(first) = answers.first() {
                let again = (1.0 - enough) * (self.reach(card.aim) + open);
                ways.push((
                    find + self.reach(first.aim) + again,
                    Way::Card(card.clone()),
                ));
            }
            // A card for several opens none of them.
            if !self.is_shared(card) {
                ways.push((find + self.reach(card.aim) + open, Way::Open(card.clone())));
            }
            // Its answers stand under a button that shows the whole question.
            if answers.is_empty()
                && let Some(whole) = pic.on(card, Does::Whole)
                && !self.visited.contains(&whole.name)
            {
                let next = 0.4 + 2.0 * self.reach(whole.aim);
                ways.push((find + next, Way::Whole(whole)));
            }
            // Its answers lie below the edge, where cards have answers.
            let below = !card.ends && !self.scanned.0;
            let answered =
                self.habits.knows_cards() || pic.doing(Does::AnswerCard).next().is_some();
            if answers.is_empty() && answered && enough > 0.3 && below && index == 0 {
                ways.push((find + 1.6 + self.reach(card.aim), Way::Scroll(true)));
            }
        }
        let mut cards = pic.doing(Does::Card).peekable();
        let first = cards.peek().map(|card| self.reach(card.aim));
        if let Some(reach) = first.filter(|_| self.cards_follow && self.remembers_waiting())
            && cards.all(|card| self.just_handled(&card.who()) || self.just_answered(card))
        {
            ways.push((1.0 + reach, Way::Await));
        }
        let rows = pic.doing(Does::Agent).count();
        for (index, row) in pic.doing(Does::Agent).enumerate().filter(|(_, t)| waits(t)) {
            let find = self.find_cost(index + 1, rows);
            ways.push((find + self.reach(row.aim) + open, Way::Open(row.clone())));
        }
        let found = !ways.is_empty();
        for next in pic.doing(Does::Next) {
            let who = next.who();
            if !self.just_handled(&who)
                && !self.avoided(&tried(next))
                && !(goes_on(next) && self.past_asking > 1)
            {
                ways.push((0.3 + self.reach(next.aim) + open, Way::Open(next.clone())));
            }
        }
        ways.extend(self.way_back_to_cards(&ways));
        // What only says that somebody waits, but not who; the person knows it
        // still when it has left the screen.
        if self.cues(pic).is_empty() && !self.remembers_waiting() {
            return ways;
        }
        for space in pic.doing(Does::Space).filter(waits) {
            // The space opens at the tab it showed last, which need not be
            // the one that waits: the others must be tried one by one.
            let tabs = space.words.iter().find_map(|w| {
                let count = w
                    .text
                    .trim()
                    .strip_suffix("tabs")
                    .or(w.text.trim().strip_suffix("tab"));
                count?.trim().parse::<f64>().ok()
            });
            let tries = tabs.unwrap_or(3.0) / 2.0;
            let each = self.reach(space.aim) + self.habits.opening + 1.0;
            ways.push((0.5 + tries * each + open, Way::Open(space.clone())));
        }
        if found {
            return ways;
        }
        for does in [Does::ShowWaiting, Does::List] {
            // The list button of a wide window closes the list that is open.
            if does == Does::List && self.lists() {
                continue;
            }
            for thing in pic.doing(does) {
                let cost = 0.3 + self.reach(thing.aim) + 0.4 + 0.6 + open;
                ways.push((cost, Way::Unfold(thing.clone())));
            }
        }
        if let Some(left) = self.still_old() {
            ways.push((left, Way::Settle(left)));
        }
        if self.list().is_some() {
            match self.scanned {
                (false, _) => ways.push((self.flicks * 2.0 + 0.6 + open, Way::Scroll(true))),
                (true, false) => ways.push((2.0 * 2.0 + 0.6 + open, Way::Scroll(false))),
                _ => {}
            }
        }
        ways
    }

    /// The list ends with one that was answered a moment ago and with others
    /// that do not wait: the seconds until it would be a new question.
    fn still_old(&self) -> Option<f64> {
        let old = |t: &&Thing| {
            matches!(t.does, Does::Agent | Does::Card) && t.asks() && self.just_handled(&t.who())
        };
        self.pic.things.iter().find(old)?;
        let last = self.handled.iter().map(|h| h.at).fold(0.0, f64::max);
        let left = last + STALE - self.now();
        (self.past_waiting() && left > 0.0).then_some(left)
    }

    /// Cards have held whole questions, and none is in sight now: they stand
    /// behind the number of those who wait. It is one tap more for all that
    /// still wait, and then each costs what it cost on cards before and not
    /// what it costs in its terminal.
    fn way_back_to_cards(&self, ways: &[(f64, Way)]) -> Option<(f64, Way)> {
        // Those whose card had no answers want words, and so their terminal.
        let wordy = |who: &Who| self.wordy.iter().any(|other| other.is(who));
        let many = self
            .waiting
            .iter()
            .filter(|(who, open)| *open && !wordy(who));
        let many = many.count();
        let in_sight = self.pic.doing(Does::Card).next().is_some();
        // Whoever has a question before the eyes answers it first.
        let at_one = ways
            .iter()
            .any(|(_, way)| matches!(way, Way::Shown | Way::Above));
        if in_sight || at_one || many == 0 || !self.habits.knows_cards() {
            return None;
        }
        let count = self.pic.first(Does::ShowWaiting)?;
        let open = ways.iter().filter(|(_, way)| matches!(way, Way::Open(_)));
        let terminal = open.map(|(cost, _)| *cost).min_by(f64::total_cmp)?;
        // Both are found, and read, as quickly until it turned out otherwise.
        let card = self.find_cost(1, many) + 0.5;
        let saved = self.habits.saved_on_cards().unwrap_or(terminal - card);
        let show = 0.3 + self.reach(count.aim) + 0.4;
        let cost = terminal - saved.max(0.0) + show / many as f64;
        Some((cost, Way::Unfold(count)))
    }

    fn find_cost(&self, rank: usize, of: usize) -> f64 {
        self.person.mean_search(&Hunt {
            rank,
            of,
            colour: Colour::Shared(rank - 1),
            visits: 0,
        })
    }

    /// Two tries in a row brought no question: something else first.
    pub(super) fn avoided(&self, who: &Who) -> bool {
        let now = self.now();
        let tries = self
            .fruitless
            .iter()
            .filter(|(w, at)| w.is(who) && now - at < 15.0);
        tries.count() >= 2
    }
}

/// A walk through more than those who wait, "12 left", with those first.
pub(super) fn goes_on(next: &Thing) -> bool {
    next.does == Does::Next && next.words.iter().any(|w| w.text.trim().ends_with(" left"))
}

/// Whom a control opens. A space that opened without a question speaks for
/// itself only: the row of its agent is another way.
pub(super) fn tried(thing: &Thing) -> Who {
    if thing.does != Does::Space {
        return thing.who();
    }
    Who {
        name: thing.name.clone(),
        place: None,
    }
}
