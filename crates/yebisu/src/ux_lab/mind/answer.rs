//! The daily chain: find who waits, read the question, answer it.
use super::{
    Go, Handled, Mind,
    act::{Touched, describe},
    attend::STALE,
    knows::Does,
    label::{self, Fit},
    picture::{Picture, THIN, Thing, Who, Words, join},
    question::{self, Asked},
    ways::{Way, goes_on, tried},
};
use crate::ux_lab::{
    goal::Meant,
    person::{Colour, Hunt},
};

/// A terminal lower than its eight lines shows no question of an agent whole,
/// points.
const LOW: f32 = 160.0;

/// What reading a question led to.
pub(super) enum Decision {
    Option(usize),
    Text(String),
    /// The owner knows what to answer, but the option cannot be read here.
    NoOption,
    /// The words to decide by were not there.
    Unclear,
}

impl Mind<'_> {
    /// Answers whoever waits until `count` agents were answered.
    pub(super) fn answer_all(
        &mut self,
        count: usize,
        reading: Option<&str>,
        meant: &[Meant],
    ) -> Go {
        let (mut knows, mut spare) = (false, 4_usize);
        loop {
            if self.handled.len() >= count && self.went_through()? {
                self.look()?;
                let Some(again) = self.still_waits().filter(|_| spare > 0) else {
                    // Nobody in sight; whoever remembers one more looks where
                    // the list shows who waits.
                    if spare > 0 && self.remembers_waiting() && self.looks_once_more()? {
                        spare = spare.saturating_sub(2);
                        continue;
                    }
                    return Ok(());
                };
                // To it: one miscounted, the same question again, or the next.
                spare -= 1;
                self.search(&again)?;
                self.open(&again)?;
                self.answer_shown(meant)?;
                continue;
            }
            if !knows {
                self.scans = 0;
                self.attend(reading)?;
                if self.nobody_left() {
                    return Ok(());
                }
                self.scanned = (false, false);
                self.since = self.now();
                self.think("how to answer")?;
            }
            knows = self.serve(meant)?;
            // One agent can ask twice; nobody is left then.
            if !knows && self.given >= count && self.went_through()? {
                return Ok(());
            }
        }
    }

    /// Moves the list to where it shows who waits; `false` when it is there.
    fn looks_once_more(&mut self) -> Go<bool> {
        let Some(list) = self.list().filter(|_| !self.past_waiting()) else {
            return Ok(false);
        };
        let page = self.page_of(list);
        self.flick(list, if self.habits.top_tells { -2.5 } else { page })
    }

    /// The row of an agent that is still seen to wait when all should be
    /// answered: one answer did not arrive, as when a finger missed its key,
    /// or one was counted twice.
    fn still_waits(&self) -> Option<Thing> {
        let row = |t: &&Thing| {
            matches!(t.does, Does::Agent | Does::Card)
                && t.asks()
                && !self.just_handled(&t.who())
                && !self.just_answered(t)
        };
        self.pic.things.iter().find(row).cloned()
    }

    /// After the last answer: a look whether the agent took it.
    fn went_through(&mut self) -> Go<bool> {
        let Some(last) = self.handled.last().cloned() else {
            return Ok(true);
        };
        // The finger came down beside the button: what opens instead is seen.
        if self.missed_tap.take().is_some()
            && let Some((before, _)) = self.by_card.clone()
        {
            self.watch(1.0, "what came", |p| p.turned(&before) && asks(p))?;
            self.card_opened()?;
            if self.by_card.is_none() {
                return Ok(false);
            }
        }
        let patience = self.person.patience().max(1.2);
        let mut gone = false;
        for _ in 0..5 {
            gone = self.watch(patience, "the answer goes through", |p| {
                let on_card = |t: &Thing| matches!(t.does, Does::Card | Does::Member);
                let asks = |t: &Thing| on_card(t) && t.asks() && t.who().is(&last.who);
                let shown = question::asked(&p.lines)
                    .is_some_and(|q| question::same_question(&q.words(&p.lines), &last.question));
                !shown && !held(p) && !p.things.iter().any(asks)
            })?;
            // As long as it can be taken back it has not been sent.
            if gone || !held(&self.pic) {
                break;
            }
        }
        if !gone {
            // It still asks: the answer did not arrive.
            self.note("again", last.who.to_string());
            let same = |h: &Handled| h.at == last.at && h.card == last.card;
            self.handled.retain(|h| !same(h));
        }
        Ok(gone)
    }

    /// The question on the terminal is one the person has just answered.
    pub(super) fn shown_is_handled(&self) -> bool {
        question::asked(&self.pic.lines).is_some_and(|asked| self.is_handled(&asked))
    }

    fn is_handled(&self, asked: &Asked) -> bool {
        let words = asked.words(&self.pic.lines);
        let now = self.now();
        // A choice still on the screen after a while was not taken. A text was
        // seen to go, and its question may stay in the transcript for long.
        let text = asked.options.is_empty();
        let shown = self.shown_who();
        self.handled.iter().any(|h| {
            let lately = now - h.at < STALE / 2.0;
            let same = question::same_question(&words, &h.question);
            let by_card = h.card.is_some() && h.who.is(&shown);
            h.at > self.opened_at && (same && (lately || text) || by_card && lately)
        })
    }

    /// A question the terminal shows now, with numbered options or for text.
    pub(super) fn shown_question(&self, meant: &[Meant]) -> Option<Asked> {
        let lines = &self.pic.lines;
        question::asked(lines)
            .or_else(|| question::asked_for_text(lines, meant))
            .filter(|asked| !self.is_handled(asked) && !self.was_undecided(asked))
    }

    /// The agent shown waits, takes text, and what it asks is not all in sight.
    pub(super) fn shows_an_end(&self) -> bool {
        let who = self.shown_who();
        let waits = self.waiting.iter().any(|(w, open)| *open && w.is(&who));
        waits
            && question::ends_in_question(&self.pic.lines)
            && !self.just_handled(&who)
            && !self.avoided(&who)
            && !self.visited.contains(&above(&who, self.given))
    }

    /// A question left aside a moment ago because nothing told what to do.
    fn was_undecided(&self, asked: &Asked) -> bool {
        let words = asked.words(&self.pic.lines);
        let now = self.now();
        let mut left = self.undecided.iter();
        left.any(|(question, at)| now - at < 20.0 && question::same_question(question, &words))
    }

    /// One step towards the next answer. `false`: nobody is known to wait.
    fn serve(&mut self, meant: &[Meant]) -> Go<bool> {
        self.look()?;
        self.next_by_itself()?;
        self.card_opened()?;
        self.takes_note(0.0);
        self.listen();
        let mut ways = self.ways(meant);
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, way)) = ways.into_iter().next() else {
            // The whole list was gone through: nobody waits after all.
            self.waiting.iter_mut().for_each(|(_, open)| *open = false);
            return Ok(false);
        };
        match way {
            Way::Shown => self.answer_shown(meant)?,
            Way::Card(card) => {
                if !self.make_room_for(&card)? && !self.bring_down(&card)? {
                    self.answer_card(&card, meant)?;
                }
            }
            Way::Open(thing) => {
                if thing.does == Does::Card {
                    if self.bring_down(&thing)? {
                        return Ok(true);
                    }
                    self.sees_wordy();
                }
                self.search(&thing)?;
                self.look()?;
                if !leaving(&self.pic) {
                    self.open(&thing)?;
                }
            }
            Way::Whole(button) => {
                self.search(&button)?;
                self.visited.insert(button.name.clone());
                self.tap(&button)?;
                self.wait(0.2)?;
            }
            Way::Await => {
                let old: Vec<Who> = self.pic.doing(Does::Card).map(Thing::who).collect();
                let fresh = |t: &Thing| !old.iter().any(|who| t.who().is(who));
                let next = |p: &Picture| p.doing(Does::Card).any(fresh);
                let came = self.watch(STALE, "the next card", next)?;
                // Nobody came after all: the others are looked for.
                self.cards_follow = came;
            }
            Way::Above => {
                let who = self.shown_who();
                self.visited.insert(above(&who, self.given));
                let seen = self.pic.lines.len();
                if self.screen.hands.keyboard.is_up() {
                    self.hide_keyboard()?;
                } else if let Some(terminal) = self.pic.terminal {
                    self.flick(terminal, -0.6)?;
                }
                let patience = self.person.patience();
                self.watch(patience, "the question", |p| p.lines.len() > seen)?;
            }
            Way::Settle(left) => {
                let asks = |p: &Picture| p.things.iter().filter(|t| t.asks()).count();
                let before = asks(&self.pic);
                self.watch(left, "it goes", |p| asks(p) != before)?;
            }
            Way::Unfold(thing) => {
                self.search(&thing)?;
                self.tap(&thing)?;
                let before = self.pic.things.len();
                let patience = self.person.patience();
                self.watch(patience, "list", |p| p.things.len() != before)?;
            }
            Way::Scroll(down) => {
                let Some(list) = self.list() else {
                    return Ok(false);
                };
                let last = self.pic.doing(Does::Card).last().cloned();
                if let Some(card) = last.filter(|_| down)
                    && self.make_room_for(&card)?
                {
                    return Ok(true);
                }
                let page = self.page_of(list);
                let moved = self.flick(list, if down { page } else { -2.5 })?;
                if !moved && down {
                    self.scanned.0 = true;
                } else if !moved {
                    self.scanned.1 = true;
                }
                let list = |t: &&Thing| matches!(t.does, Does::Agent | Does::Card);
                let rows = self.pic.things.iter().filter(list).count();
                if !self.pic.things.iter().filter(list).any(Thing::asks) {
                    let seconds = self.person.no_mark(rows, self.tinted_rows());
                    self.spend(seconds, "look", "not here")?;
                    self.scanned.0 |= self.past_waiting();
                }
            }
        }
        Ok(true)
    }

    /// Cards in sight that have no answers want words.
    fn sees_wordy(&mut self) {
        let pic = &self.pic;
        let bare = |card: &&Thing| {
            card.ends && pic.answers_on(card).is_empty() && pic.on(card, Does::Whole).is_none()
        };
        let bare: Vec<Who> = pic.doing(Does::Card).filter(bare).map(Thing::who).collect();
        self.wordy.extend(bare);
    }

    /// After an answer the next agent may open by itself: the title says so,
    /// and whoever has seen it before waits for it as long as it took then.
    fn next_by_itself(&mut self) -> Go {
        let Some(at) = self.handled.last().map(|h| h.at) else {
            return Ok(());
        };
        if at < self.opened_at || self.now() - at > 5.0 {
            return Ok(());
        }
        let page = self.pic.clone();
        let old = title(&page);
        let came = |p: &Picture| title(p).is_some() && title(p) != old && !leaving(p);
        if let Some(took) = self.habits.follows
            && self.remembers_waiting()
        {
            let left = at + 1.5 * took - self.now();
            let comes = |p: &Picture| leaving(p) || came(p);
            if !self.watch(left, "the next one", comes)? {
                self.habits.follows = None;
                return Ok(());
            }
        }
        if !leaving(&self.pic) && !came(&self.pic) {
            return Ok(());
        }
        let patience = self.person.patience() + 1.0;
        if self.watch(patience, "the next one", came)? {
            self.habits.follows = Some(self.now() - at);
            self.opened_at = self.now();
            self.opened = title(&self.pic).unwrap_or_default();
            self.opened_in = None;
            self.watch(patience / 2.0, "the question", |p| {
                p.turned(&page) && asks(p)
            })?;
            self.uncover()?;
        }
        Ok(())
    }

    /// Opens an agent and waits until its terminal is there. `false` when the
    /// page stayed as it was: the tap was lost, or it was shown already.
    pub(super) fn open(&mut self, thing: &Thing) -> Go<bool> {
        let before = self.pic.clone();
        let start = self.now();
        if self.tap(thing)? == Touched::Gone {
            return Ok(false);
        }
        let patience = self.person.patience().max(1.0);
        let turned = self.watch(patience, describe(thing), |p| p.turned(&before))?;
        self.opened_at = self.now();
        self.by_card = None;
        self.scrolled_back &= !turned;
        if thing.asks() && question::asked(&self.pic.lines).is_none() {
            // The first picture may be of the agent shown before; the rest of
            // the new one follows within a round trip.
            if turned {
                self.watch(patience / 2.0, "the question", asks)?;
            }
            self.uncover()?;
        }
        // The row may have been half in sight when the list still rolled.
        let mut who = thing.who();
        if who.name.is_empty() {
            who = self.pic.find(&thing.name).map_or(who, Thing::who);
        }
        if question::asked(&self.pic.lines).is_some() {
            let took = self.now() - start;
            self.habits.opening += (took - self.habits.opening) * 0.3;
        } else {
            self.fruitless.push((tried(thing), self.now()));
            let asks = question::ends_in_question(&self.pic.lines);
            self.past_asking += usize::from(goes_on(thing) && !asks);
        }
        if turned {
            self.opened_in = match thing.does {
                Does::Space => Some(before.place_of(thing)),
                _ => who.place.clone(),
            };
            self.opened = who;
        }
        Ok(turned)
    }

    /// Too little of the terminal is in sight to read or to write in it.
    pub(super) fn is_low(&self) -> bool {
        self.pic.terminal.is_none_or(|at| at.h < LOW)
    }

    /// The software keyboard goes before the page is moved above it, where an
    /// answer pad makes it useless. Without one the answer is a key, and to
    /// bring the keyboard back takes longer than to move the page.
    fn keyboard_goes_first(&self) -> bool {
        let pad = self.pic.doing(Does::AnswerShown).next().is_some();
        self.screen.hands.keyboard.is_up() && pad
    }

    /// The terminal is too low for the whole question: the software keyboard
    /// goes, or the page moves down.
    fn uncover(&mut self) -> Go {
        // Nobody goes through a question by three lines at a time.
        let low = self.screen.hands.keyboard.is_up() && self.is_low();
        if !low && !question::begins_above(&self.pic.lines) {
            return Ok(());
        }
        if low || self.keyboard_goes_first() {
            self.hide_keyboard()?;
        } else if let Some(terminal) = self.pic.terminal {
            self.flick(terminal, -0.5)?;
        }
        let patience = self.person.patience();
        let seen = self.pic.lines.len();
        self.watch(patience, "the question", |p| {
            let text = question::awaits_text(&p.lines) && p.lines.len() > seen;
            text || question::asked(&p.lines).is_some()
        })?;
        Ok(())
    }

    /// Whose terminal is shown: the title says it, else the last tap.
    pub(super) fn shown_who(&self) -> Who {
        let title = title(&self.pic).filter(|who| !who.name.is_empty());
        title.unwrap_or_else(|| self.opened.clone())
    }

    /// What the owner means to answer, by the words read so far.
    pub(super) fn decide<'a>(
        &self,
        read: &str,
        options: impl Iterator<Item = &'a str>,
        meant: &[Meant],
    ) -> Decision {
        let Some(meant) = question::meant(meant, read) else {
            return Decision::Unclear;
        };
        if let Some(want) = &meant.option {
            return match label::choose(options, want) {
                Ok(Some(index)) => Decision::Option(index),
                _ => Decision::NoOption,
            };
        }
        match &meant.text {
            Some(text) => Decision::Text(text.clone()),
            None => Decision::Unclear,
        }
    }

    /// Reads a question as daily users do, in the terminal and on a card: from
    /// the line next to its answers upwards, until it is clear what to answer.
    /// `read` has what was read below.
    pub(super) fn read_up(
        &mut self,
        lines: &[Words],
        read: &mut String,
        options: &[&str],
        meant: &[Meant],
    ) -> Go<Decision> {
        for line in lines.iter().rev() {
            self.read(std::slice::from_ref(line), "read")?;
            *read = format!("{} {read}", line.text.trim());
            let decision = self.decide(read, options.iter().copied(), meant);
            if !matches!(decision, Decision::Unclear) {
                return Ok(decision);
            }
        }
        Ok(Decision::Unclear)
    }

    /// Reads the question on the terminal and answers it there.
    fn answer_shown(&mut self, meant: &[Meant]) -> Go {
        let Some(asked) = self.shown_question(meant) else {
            return Ok(());
        };
        let lines = self.pic.lines.clone();
        let options: Vec<&str> = asked.options.iter().map(|o| o.words.as_str()).collect();
        let mut read = String::new();
        let all = join(lines[..asked.above].iter());
        self.recognise(self.is_familiar(&all, &self.shown_who(), meant));
        let mut decision = self.read_up(&lines[..asked.above], &mut read, &options, meant)?;
        if matches!(decision, Decision::Unclear) {
            self.recall_place(&mut read, meant)?;
            self.recognise(self.is_familiar(&read, &self.shown_who(), meant));
            decision = self.decide(&read, options.iter().copied(), meant);
        }
        // The rest stands above the edge of a low terminal.
        let mut seen = lines.clone();
        for _ in 0..3 {
            if !matches!(decision, Decision::Unclear) {
                break;
            }
            let fresh = self.page_above(&seen)?;
            decision = self.read_up(&fresh, &mut read, &options, meant)?;
            seen.extend(fresh);
        }
        let who = self.shown_who();
        let question = asked.words(&lines);
        // Another page came up under the eyes.
        self.look()?;
        let now = question::asked(&self.pic.lines).map(|q| q.words(&self.pic.lines));
        let other = now.is_some_and(|now| !question::same_question(&now, &question));
        if other && !asked.options.is_empty() && !self.scrolled_back {
            let seconds = self.person.react();
            return self.spend(seconds, "look", "another question");
        }
        match decision {
            Decision::Option(index) => {
                self.press_option(&asked, &lines, index, &who)?;
                self.habits.took(self.now() - self.since, false);
            }
            Decision::Text(text) => {
                self.think(format!("write to {who}"))?;
                if !self.ready_to_type()? {
                    return Ok(());
                }
                self.type_text(&text)?;
                self.send()?;
            }
            Decision::NoOption | Decision::Unclear => {
                // The end of the question may lie below, as this one went up.
                if std::mem::take(&mut self.scrolled_back)
                    && let Some(terminal) = self.pic.terminal
                {
                    self.flick(terminal, 2.5)?;
                    return Ok(());
                }
                self.note("cannot decide", join(lines.iter()));
                self.undecided.push((question, self.now()));
                self.fruitless.push((who.clone(), self.now()));
                self.fruitless.push((who.clone(), self.now()));
                return self.think("what this asks");
            }
        }
        self.keep(&read, &who, meant);
        self.handled(who, question, None);
        Ok(())
    }

    /// Makes room above the software keyboard, or moves the terminal's page
    /// down; the lines that come in at its top.
    fn page_above(&mut self, seen: &[Words]) -> Go<Vec<Words>> {
        let Some(terminal) = self.pic.terminal else {
            return Ok(Vec::new());
        };
        if self.keyboard_goes_first() {
            let before = self.pic.lines.len();
            self.hide_keyboard()?;
            let patience = self.person.patience();
            let more = |p: &Picture| p.lines.len() > before;
            self.watch(patience, "the question", more)?;
        } else {
            self.flick(terminal, -0.6)?;
        }
        let known = |line: &Words| seen.iter().any(|l| question::same(&l.text, &line.text));
        let lines = &self.pic.lines;
        // One line alike can be a rule or a bracket; two are the old page.
        let old = |two: &[Words]| two.iter().all(known);
        let end = lines.windows(2).position(old).unwrap_or(lines.len());
        // Of what was read already the eyes want nothing more.
        let read = |line: &&Words| known(line) && line.text.chars().any(char::is_alphanumeric);
        Ok(lines[..end].iter().filter(|l| !read(l)).cloned().collect())
    }

    /// Finds the option among the others. "Yes" and "no" in their usual words
    /// are found by eye; options of another kind are read before one is taken.
    pub(super) fn read_options(
        &mut self,
        words: &[Words],
        options: &[&str],
        decision: &Decision,
    ) -> Go {
        let Decision::Option(index) = decision else {
            return Ok(());
        };
        if !options.iter().all(|option| label::usual(option)) {
            self.read(words, "read")?;
            return self.choose(options.len(), options[*index]);
        }
        let seconds = self.person.search(&Hunt {
            rank: index + 1,
            of: options.len(),
            colour: Colour::None,
            visits: 4,
        });
        self.gaze = words.first().map_or(self.gaze, |w| w.at.centre());
        self.spend(seconds, "search", options[*index])
    }

    /// Finds the option meant and sends it. A practised hand takes the answer
    /// pad when it is there and nearer than the key, and then the eyes look
    /// for the words on the pad only.
    fn press_option(&mut self, asked: &Asked, lines: &[Words], index: usize, who: &Who) -> Go {
        let choice = &asked.options[index];
        let options: Vec<&str> = asked.options.iter().map(|o| o.words.as_str()).collect();
        let usual = options.iter().all(|option| label::usual(option));
        let (mut read, mut doubted) = (false, false);
        for _ in 0..4 {
            self.look()?;
            let pad: Vec<Thing> = self.pic.doing(Does::AnswerShown).cloned().collect();
            // Of a button under an edge there is nothing to read.
            let keyed = |button: &Thing| option_of(button).0.map(|key| key == choice.key);
            let in_sight = pad.iter().filter(|button| button.aim.h > THIN);
            let fits = in_sight
                .clone()
                .filter(|button| keyed(button) != Some(false));
            let fits = fits.map(|button| {
                let words = option_of(button).1;
                // A key with its digit alone says nothing wrong.
                let bare = words.is_empty() && keyed(button) == Some(true);
                let fit = if bare {
                    Fit::Meaning
                } else {
                    label::fit(&words, &choice.words)
                };
                (fit, button)
            });
            let on_pad = fits.max_by_key(|(fit, _)| *fit);
            let on_pad = on_pad.filter(|(fit, _)| *fit != Fit::No).map(|(_, b)| b);
            // The digit is the right one and the words are not.
            let odd = in_sight.clone().find(|button| keyed(button) == Some(true));
            if let Some(odd) = odd.filter(|_| on_pad.is_none() && !doubted) {
                doubted = true;
                let words = odd.words.clone();
                self.note("other words", odd.text());
                let seconds = self.person.react();
                self.spend(seconds, "look", "on the pad")?;
                self.read(&words, "read")?;
            }
            let near = |button: &&Thing| self.reach(button.aim) < self.key_cost() + 0.3;
            let button = on_pad.filter(near);
            let decision = Decision::Option(index);
            self.pad = button.map(|button| button.aim);
            let Some(button) = button else {
                if !std::mem::replace(&mut read, true) {
                    self.read_options(&lines[asked.above..asked.below], &options, &decision)?;
                    self.think_over(options.len(), format!("answer {who}"))?;
                }
                if self.ready_to_type()? {
                    for key in choice.key.chars() {
                        self.press(key)?;
                    }
                    self.scrolled_back = false;
                }
                return Ok(());
            };
            if !std::mem::replace(&mut read, true) {
                // What the options mean is explained in the terminal alone.
                if !usual {
                    self.read_options(&lines[asked.above..asked.below], &options, &decision)?;
                }
                self.look_at_pad(&pad, button, index)?;
                self.think_over(options.len(), format!("answer {who}"))?;
            }
            let before = self.pic.clone();
            if self.tap(&button.clone())? == Touched::Gone {
                continue;
            }
            // Over older lines the first press only brings the last ones back;
            // where they do not come, the finger missed.
            if !self.scrolled_back {
                return Ok(());
            }
            let moved = |p: &Picture| before.page_moved(p) > 4.0 || p.turned(&before);
            if self.watch(0.8, "the last lines", moved)? {
                self.scrolled_back = false;
                if !self.watch(0.4, "the question is back", asks)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn look_at_pad(&mut self, pad: &[Thing], button: &Thing, index: usize) -> Go {
        let seconds = self.person.search(&Hunt {
            rank: index + 1,
            of: pad.len(),
            colour: Colour::None,
            visits: 10,
        });
        self.gaze = button.aim.centre();
        self.spend(seconds, "search", describe(button))
    }

    pub(super) fn handled(&mut self, who: Who, question: String, card: Option<String>) {
        self.note("answered", who.to_string());
        let at = self.now();
        // A second answer to the same question is not a second agent. A card
        // and the terminal word one question differently.
        self.given += 1;
        self.handled.retain(|h| {
            let same = h.who.is(&who) || (card.is_some() && h.card == card);
            let elsewhere = h.card.is_some() != card.is_some();
            !(same && (elsewhere || question::same_question(&h.question, &question)))
        });
        let known = self
            .waiting
            .iter()
            .position(|(w, open)| *open && w.is(&who));
        let known = known.or_else(|| {
            // One of those known by their count alone.
            let unnamed = |(w, open): &(Who, bool)| *open && w.name.is_empty();
            self.waiting.iter().position(unnamed)
        });
        if let Some(known) = known {
            self.waiting[known].1 = false;
        }
        self.handled.push(Handled {
            who,
            question,
            card,
            at,
        });
        self.scanned = (false, false);
        self.since = at;
    }
}

/// Notes that the rest of this question was made visible, once an answer.
fn above(who: &Who, given: usize) -> String {
    format!("above {who} {given}")
}

/// An answer waits for its Undo to pass.
fn held(pic: &Picture) -> bool {
    pic.doing(Does::Undo).next().is_some()
}

/// The terminal shows that its agent wants something, whole or in part.
pub(super) fn asks(pic: &Picture) -> bool {
    let lines = &pic.lines;
    question::asked(lines).is_some()
        || question::begins_above(lines)
        || question::awaits_text(lines)
}

/// Whose terminal is shown, by the line above it.
pub(super) fn title(pic: &Picture) -> Option<Who> {
    pic.doing(Does::Title).next().map(Thing::who)
}

/// The title says that another agent opens in a moment.
fn leaving(pic: &Picture) -> bool {
    let mut titles = pic.doing(Does::Title);
    titles.any(|title| title.label().starts_with("Next: "))
}

/// The key and the words of an answer button; the key stands beside them.
pub(super) fn option_of(button: &Thing) -> (Option<String>, String) {
    let key = |w: &&Words| {
        let text = w.text.trim();
        text.len() <= 2 && text.chars().all(|c| c.is_ascii_digit())
    };
    if let Some(found) = button.words.iter().find(key) {
        let rest = button.words.iter().filter(|w| !key(w));
        return (Some(found.text.trim().to_owned()), join(rest));
    }
    let text = button.text();
    let (key, words) = label::key_and_words(&text);
    (key.map(str::to_owned), words.to_owned())
}
