//! Questions on cards: read and answered without their terminal.
use super::{
    Go, Mind,
    act::Touched,
    answer::{Decision, asks, option_of, title},
    attend::STALE,
    knows::Does,
    label::{self, Sense},
    picture::{Picture, Thing, Who, Words},
    question,
};
use crate::ux_lab::goal::Meant;

impl Mind<'_> {
    /// The card on which the last answers were given; its name can be hidden.
    pub(super) fn just_answered(&self, card: &Thing) -> bool {
        let now = self.now();
        let name = self.known_as(card);
        let mut last = self.handled.iter().filter(|h| now - h.at < STALE);
        last.any(|h| h.card.as_ref() == Some(&name))
    }

    /// A card goes on under the software keyboard, which is of no use for it.
    pub(super) fn make_room_for(&mut self, card: &Thing) -> Go<bool> {
        let cut = card.does == Does::Card && !card.ends;
        let up = self.screen.hands.keyboard.is_up();
        if !cut || !up || !self.person.hides_keyboard {
            return Ok(false);
        }
        self.hide_keyboard()?;
        Ok(true)
    }

    /// The finger came down beside the answer of a card, and the card opened its
    /// agent instead: another page with the question of that card says so. The
    /// agent shown before can end its work meanwhile and wait for a prompt.
    pub(super) fn card_opened(&mut self) -> Go {
        let card = self.handled.iter().rev().find(|h| h.card.is_some());
        let said = card
            .map(|h| question::plain(&h.question))
            .unwrap_or_default();
        let same = |line: &Words| {
            let words = line.text.trim_start_matches(|c: char| !c.is_alphanumeric());
            words.chars().count() >= 6 && said.contains(&question::plain(words))
        };
        let turned = |(before, _): &(Picture, Who)| {
            let pic = &self.pic;
            pic.turned(before) && asks(pic) && pic.lines.iter().any(same)
        };
        let Some((_, who)) = self.by_card.take_if(|by| turned(by)) else {
            return Ok(());
        };
        if title(&self.pic).is_some_and(|shown| !shown.name.is_empty() && !shown.is(&who)) {
            return Ok(());
        }
        let seconds = self.person.react();
        self.spend(seconds, "look", format!("still asks: {who}"))?;
        // Its name can be out of sight, but it was the last card.
        if let Some(at) = self.handled.iter().rposition(|h| h.card.is_some()) {
            self.handled.remove(at);
            self.given -= 1;
        }
        let mut known = self.waiting.iter_mut();
        if let Some((_, open)) = known.find(|(known, _)| known.is(&who)) {
            *open = true;
        }
        self.opened = who;
        self.opened_at = self.now();
        Ok(())
    }

    /// Reads and answers a card without opening its agent.
    pub(super) fn answer_card(&mut self, card: &Thing, meant: &[Meant]) -> Go {
        if self.is_shared(card) {
            return self.answer_shared(card, meant);
        }
        self.search(card)?;
        self.recognise(self.is_familiar(&card.text(), &card.who(), meant));
        let answers = self.pic.answers_on(card);
        let labels: Vec<String> = answers.iter().map(|a| option_of(a).1).collect();
        let read = self.read_card(card, &labels, meant)?;
        self.look()?;
        let Some(card) = self.pic.find(&card.name).cloned() else {
            return Ok(());
        };
        let answers: Vec<Thing> = self.pic.answers_on(&card).into_iter().cloned().collect();
        let labels: Vec<String> = answers.iter().map(|a| option_of(a).1).collect();
        self.habits.cards.1 += 1.0;
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut decision = self.decide(&read, options.iter().copied(), meant);
        if matches!(decision, Decision::Unclear) && card.ends && !self.says_more(&card) {
            decision = self.decide_by_less(&read, &options, meant);
        }
        let words: Vec<Words> = answers.iter().flat_map(|a| a.words.clone()).collect();
        self.read_options(&words, &options, &decision)?;
        match decision {
            Decision::Option(index) => {
                self.habits.cards.0 += 1.0;
                self.think_over(options.len(), format!("answer {}", card.who()))?;
                let shown = self.shown_who();
                self.missed_tap = None;
                let before = self.pic.clone();
                if self.tap(&answers[index])? == Touched::Down {
                    if self.missed {
                        let took = self.sent_astray(&before)?;
                        if took.as_ref().is_none_or(|took| took.name != card.name) {
                            if let Some(other) = took {
                                self.handled(other.who(), other.text(), Some(other.name));
                            }
                            return Ok(());
                        }
                    }
                    self.habits.took(self.now() - self.since, true);
                    self.by_card = (!shown.is(&card.who())).then(|| (self.pic.clone(), card.who()));
                    self.keep(&read, &card.who(), meant);
                    self.handled(card.who(), read, Some(card.name));
                }
                Ok(())
            }
            // Free text, or not enough to decide: the terminal has it all.
            decision => {
                self.look()?;
                // The rest of the card may lie below the edge of the list.
                let cut = !card.ends;
                if cut
                    && matches!(decision, Decision::NoOption)
                    && self.visited.insert(format!("scrolled to {}", card.name))
                    && let Some(list) = self.list()
                {
                    self.habits.cards.1 -= 1.0;
                    self.flick(list, 0.4)?;
                    return Ok(());
                }
                self.note("not enough", card.text());
                if cut && self.screen.hands.keyboard.is_up() {
                    return self.hide_keyboard();
                }
                // The card can show the rest of the question itself.
                let whole = self.pic.on(&card, Does::Whole);
                if let Some(whole) = whole
                    && self.visited.insert(whole.name.clone())
                {
                    self.search(&whole)?;
                    self.tap(&whole)?;
                    return self.wait(0.2);
                }
                if let Some(card) = self.pic.find(&card.name).cloned() {
                    self.open(&card)?;
                }
                Ok(())
            }
        }
    }

    /// Reads a card as the terminal is read; place and name come last.
    fn read_card(&mut self, card: &Thing, labels: &[String], meant: &[Meant]) -> Go<String> {
        let who = card.who();
        let telling = |w: &&Words| w.text.chars().any(char::is_alphanumeric);
        let (about, mut lines): (Vec<Words>, Vec<Words>) =
            card.words.iter().filter(telling).cloned().partition(|w| {
                let text = w.text.trim();
                text == who.name || Some(text) == who.place.as_deref()
            });
        lines.splice(0..0, about);
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut read = String::new();
        self.read_up(&lines, &mut read, &options, meant)?;
        Ok(read)
    }

    /// The finger came down beside what was meant: the card that took an answer
    /// all the same, which can be another one. It can also open its agent.
    pub(super) fn sent_astray(&mut self, before: &Picture) -> Go<Option<Thing>> {
        let asked: Vec<Thing> = before
            .doing(Does::Card)
            .filter(|card| card.asks() && before.on(card, Does::Undo).is_none())
            .cloned()
            .collect();
        let sent = |p: &Picture| {
            let took = |card: &&Thing| {
                let now = p.find(&card.name);
                now.is_none_or(|now| !now.asks() || p.on(now, Does::Undo).is_some())
            };
            asked.iter().find(took).cloned()
        };
        let opened = |p: &Picture| p.turned(before) && asks(p);
        self.missed_tap = None;
        self.watch(0.8, "what came", |p| sent(p).is_some() || opened(p))?;
        if opened(&self.pic) {
            self.opened = Who::default();
            self.opened_at = self.now();
            return Ok(None);
        }
        Ok(sent(&self.pic))
    }

    /// The finger was to open something and came down on an answer of a card;
    /// the last look is from before that.
    pub(super) fn answered_astray(&mut self) -> Go<bool> {
        let before = self.pic.clone();
        let Some(card) = self.sent_astray(&before)? else {
            return Ok(false);
        };
        let seconds = self.person.react();
        self.spend(seconds, "look", "answered by mistake")?;
        self.handled(card.who(), card.text(), Some(card.name));
        Ok(true)
    }

    /// The upper part of a card lies above the edge of its list: it is brought
    /// into sight before the card is read or opened, once for each answer.
    pub(super) fn bring_down(&mut self, card: &Thing) -> Go<bool> {
        let once = format!("down to {} {}", card.name, self.given);
        if card.does != Does::Card || card.begins || !self.visited.insert(once) {
            return Ok(false);
        }
        let Some(list) = self.list() else {
            return Ok(false);
        };
        self.flick(list, -0.4)?;
        Ok(true)
    }

    /// The card says that it leaves something out.
    fn says_more(&self, card: &Thing) -> bool {
        let who = card.who();
        let about = |text: &str| text == who.name || Some(text) == who.place.as_deref();
        let more = |w: &Words| {
            let text = w.text.trim();
            let cut = text.ends_with('…') || text.ends_with("...");
            (cut || text.contains(" more line")) && !about(text)
        };
        self.pic.on(card, Does::Whole).is_some() || card.words.iter().any(more)
    }

    /// Nothing on the card says that the folder or the change is missing, and
    /// whoever does not miss it mostly answers by the command or the file
    /// alone: as is right for one of those that ask for it, or with yes.
    pub(super) fn decide_by_less(
        &mut self,
        read: &str,
        options: &[&str],
        meant: &[Meant],
    ) -> Decision {
        let half = question::half_read(meant, read);
        if half.is_empty() || !self.person.settles_for_less() {
            return Decision::Unclear;
        }
        let option = match half[..] {
            [_] => options
                .iter()
                .position(|o| label::sense(o) == Some(Sense::Once)),
            _ => {
                let one = half[self.person.pick(half.len())];
                let want = one.option.as_deref().unwrap_or_default();
                label::choose(options.iter().copied(), want).unwrap_or(None)
            }
        };
        option.map_or(Decision::Unclear, |index| {
            self.note("by less", read.to_owned());
            Decision::Option(index)
        })
    }
}
