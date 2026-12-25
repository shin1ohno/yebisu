//! The daily chain: find who waits, read the question, answer it.
use super::{
    Go, Handled, Mind,
    act::{Touched, describe},
    attend::STALE,
    knows::{self, Does},
    picture::{Thing, Who, Words, join},
    question::{self, Asked},
};
use crate::ux_lab::{
    goal::Meant,
    person::{Colour, Hunt},
};

/// A way towards the next answer.
enum Way {
    /// The terminal shows a question: answer it there.
    Shown,
    /// Read the card and answer on it.
    Card(Thing),
    /// Open the agent, by its row, its card, "next" or its space.
    Open(Thing),
    /// Open a list that is closed.
    Unfold(Thing),
    /// Look further in the list; `true` is down.
    Scroll(bool),
}

/// What reading a question led to.
enum Decision {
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
        let mut knows = false;
        loop {
            if self.handled.len() >= count && self.went_through()? {
                return Ok(());
            }
            if !knows {
                self.attend(reading)?;
                self.scanned = (false, false);
                self.think("how to answer")?;
            }
            knows = self.serve(meant)?;
        }
    }

    /// After the last answer: a look whether the agent took it.
    fn went_through(&mut self) -> Go<bool> {
        let Some(last) = self.handled.last().cloned() else {
            return Ok(true);
        };
        let patience = self.person.patience().max(1.2);
        let gone = self.watch(patience, "the answer goes through", |p| {
            let asks = |t: &Thing| t.does == Does::Card && t.who().is(&last.who);
            let shown = question::asked(&p.lines)
                .is_some_and(|q| question::same(&q.words(&p.lines), &last.question));
            !shown && !p.things.iter().any(asks)
        })?;
        if !gone {
            // It still asks: the answer did not arrive.
            self.note("again", last.who.to_string());
            self.handled.pop();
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
        self.handled.iter().any(|h| {
            h.at > self.opened_at && now - h.at < STALE / 2.0 && question::same(&words, &h.question)
        })
    }

    /// A question the terminal shows now, with numbered options or for text.
    fn shown_question(&self, meant: &[Meant]) -> Option<Asked> {
        let lines = &self.pic.lines;
        question::asked(lines)
            .or_else(|| question::asked_for_text(lines, meant))
            .filter(|asked| !self.is_handled(asked))
    }

    /// One step towards the next answer. `false`: nobody is known to wait.
    fn serve(&mut self, meant: &[Meant]) -> Go<bool> {
        self.look()?;
        self.takes_note(0.0);
        let mut ways = self.ways(meant);
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, way)) = ways.into_iter().next() else {
            // The whole list was gone through: nobody waits after all.
            self.waiting.iter_mut().for_each(|(_, open)| *open = false);
            return Ok(false);
        };
        match way {
            Way::Shown => self.answer_shown(meant)?,
            Way::Card(card) => self.answer_card(&card, meant)?,
            Way::Open(thing) => {
                self.search(&thing)?;
                self.open(&thing)?;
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
                let moved = self.flick(list, if down { 0.8 } else { -0.8 })?;
                if !moved && down {
                    self.scanned.0 = true;
                } else if !moved {
                    self.scanned.1 = true;
                }
                let list = |t: &&Thing| matches!(t.does, Does::Agent | Does::Card);
                let rows = self.pic.things.iter().filter(list).count();
                if !self.pic.things.iter().filter(list).any(Thing::asks) {
                    let seconds = self.person.absence(rows);
                    self.spend(seconds, "look", "not here")?;
                }
            }
        }
        Ok(true)
    }

    /// The ways on this screen, each with the seconds a practised user
    /// expects of it.
    fn ways(&self, meant: &[Meant]) -> Vec<(f64, Way)> {
        let pic = &self.pic;
        let key = self.key_cost();
        let open = self.opening + key;
        let mut ways = Vec::new();
        if self.shown_question(meant).is_some() {
            let pad = pic.doing(Does::AnswerShown).map(|b| self.reach(b.aim));
            ways.push((pad.fold(key, f64::min), Way::Shown));
        }
        let waits = |t: &&Thing| {
            t.asks() && t.aim.h > 6.0 && !self.just_handled(&t.who()) && !self.avoided(&t.who())
        };
        let enough = self.cards.0 / self.cards.1;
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
            ways.push((find + self.reach(card.aim) + open, Way::Open(card.clone())));
            let edge = self.list().map_or(0.0, |list| list.bottom());
            let below = card.at.bottom() > edge - 6.0 && !self.scanned.0;
            if answers.is_empty() && enough > 0.3 && below && index == 0 {
                // Its answers lie below the edge.
                ways.push((find + 1.6 + self.reach(card.aim), Way::Scroll(true)));
            }
        }
        let rows = pic.doing(Does::Agent).count();
        for (index, row) in pic.doing(Does::Agent).enumerate().filter(|(_, t)| waits(t)) {
            let find = self.find_cost(index + 1, rows);
            ways.push((find + self.reach(row.aim) + open, Way::Open(row.clone())));
        }
        let found = !ways.is_empty();
        for next in pic.doing(Does::Next) {
            let who = Who {
                name: next
                    .words
                    .get(1)
                    .map(|w| w.text.trim().into())
                    .unwrap_or_default(),
                place: None,
            };
            if !self.just_handled(&who) && !self.avoided(&who) {
                ways.push((0.3 + self.reach(next.aim) + open, Way::Open(next.clone())));
            }
        }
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
            let each = self.reach(space.aim) + self.opening + 1.0;
            ways.push((0.5 + tries * each + open, Way::Open(space.clone())));
        }
        if found {
            return ways;
        }
        for does in [Does::ShowWaiting, Does::List] {
            // The list button of a wide window closes the list that is open.
            if does == Does::List && rows + pic.doing(Does::Space).count() > 0 {
                continue;
            }
            for thing in pic.doing(does) {
                let cost = 0.3 + self.reach(thing.aim) + 0.4 + 0.6 + open;
                ways.push((cost, Way::Unfold(thing.clone())));
            }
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

    fn find_cost(&self, rank: usize, of: usize) -> f64 {
        self.person.mean_search(&Hunt {
            rank,
            of,
            colour: Colour::Shared(rank - 1),
            visits: 0,
        })
    }

    /// Two tries in a row brought no question: something else first.
    fn avoided(&self, who: &Who) -> bool {
        let now = self.now();
        let tries = self
            .fruitless
            .iter()
            .filter(|(w, at)| w.is(who) && now - at < 15.0);
        tries.count() >= 2
    }

    /// Opens an agent and waits until its terminal is there.
    pub(super) fn open(&mut self, thing: &Thing) -> Go {
        let before = self.pic.terminal_text();
        let start = self.now();
        if self.tap(thing)? == Touched::Gone {
            return Ok(());
        }
        let patience = self.person.patience().max(1.0);
        let changed = self.watch(patience, describe(thing), |p| {
            p.terminal.is_some() && p.terminal_text() != before && !p.lines.is_empty()
        })?;
        self.opened_at = self.now();
        if thing.asks() && question::asked(&self.pic.lines).is_none() && changed {
            // The first picture may be of the agent shown before; the rest of
            // the new one follows within a round trip.
            self.watch(patience / 2.0, "the question", |p| {
                question::asked(&p.lines).is_some()
            })?;
        }
        let who = thing.who();
        if question::asked(&self.pic.lines).is_some() {
            let took = self.now() - start;
            self.opening += (took - self.opening) * 0.3;
        } else {
            self.fruitless.push((who.clone(), self.now()));
        }
        self.opened = who;
        Ok(())
    }

    /// Reads and answers a card without opening its agent.
    fn answer_card(&mut self, card: &Thing, meant: &[Meant]) -> Go {
        self.search(card)?;
        let answers = self.pic.answers_on(card);
        let labels: Vec<String> = answers.iter().map(|a| option_of(a).1).collect();
        let read = self.read_card(card, &labels, meant)?;
        self.look()?;
        let Some(card) = self.pic.find(&card.name).cloned() else {
            return Ok(());
        };
        let answers: Vec<Thing> = self.pic.answers_on(&card).into_iter().cloned().collect();
        let labels: Vec<String> = answers.iter().map(|a| option_of(a).1).collect();
        self.cards.1 += 1.0;
        let options: Vec<&str> = labels.iter().map(String::as_str).collect();
        let decision = self.decide(&read, options.iter().copied(), meant);
        let words: Vec<Words> = answers.iter().flat_map(|a| a.words.clone()).collect();
        self.read_options(&words, &options, &decision)?;
        match decision {
            Decision::Option(index) => {
                self.cards.0 += 1.0;
                self.think(format!("answer {}", card.who()))?;
                if self.tap(&answers[index])? == Touched::Down {
                    self.handled(card.who(), read);
                }
                Ok(())
            }
            // Free text, or not enough to decide: the terminal has it all.
            decision => {
                self.look()?;
                // The rest of the card may lie below the edge of the list.
                let edge = self.list().map_or(0.0, |list| list.bottom());
                let cut = card.at.bottom() > edge - 6.0;
                if cut
                    && matches!(decision, Decision::NoOption)
                    && self.visited.insert(format!("scrolled to {}", card.name))
                    && let Some(list) = self.list()
                {
                    self.cards.1 -= 1.0;
                    self.flick(list, 0.4)?;
                    return Ok(());
                }
                self.note("not enough", card.text());
                // The card can show the rest of the question itself.
                let whole = self.pic.on(&card, Does::Whole);
                if let Some(whole) = whole
                    && self.visited.insert(whole.name.clone())
                {
                    self.search(&whole)?;
                    self.tap(&whole)?;
                    return self.wait(0.2);
                }
                match self.pic.find(&card.name).cloned() {
                    Some(card) => self.open(&card),
                    None => Ok(()),
                }
            }
        }
    }

    /// Reads a card as the terminal is read: from the line next to the answers
    /// upwards until it is clear what to answer; place and name come last.
    fn read_card(&mut self, card: &Thing, labels: &[String], meant: &[Meant]) -> Go<String> {
        let who = card.who();
        let telling = |w: &&Words| w.text.chars().any(char::is_alphanumeric);
        let (about, mut lines): (Vec<Words>, Vec<Words>) =
            card.words.iter().filter(telling).cloned().partition(|w| {
                let text = w.text.trim();
                text == who.name || Some(text) == who.place.as_deref()
            });
        let mut read = String::new();
        let options = || labels.iter().map(String::as_str);
        lines.splice(0..0, about);
        for line in lines.iter().rev() {
            self.read(std::slice::from_ref(line), "read")?;
            read = format!("{} {read}", line.text.trim());
            if !matches!(self.decide(&read, options(), meant), Decision::Unclear) {
                break;
            }
        }
        Ok(read)
    }

    /// What the owner means to answer, by the words read so far.
    fn decide<'a>(
        &self,
        read: &str,
        options: impl Iterator<Item = &'a str>,
        meant: &[Meant],
    ) -> Decision {
        let Some(meant) = question::meant(meant, read) else {
            return Decision::Unclear;
        };
        if let Some(want) = &meant.option {
            return match question::choose(options, want) {
                Ok(Some(index)) => Decision::Option(index),
                _ => Decision::NoOption,
            };
        }
        match &meant.text {
            Some(text) => Decision::Text(text.clone()),
            None => Decision::Unclear,
        }
    }

    /// Reads the question on the terminal and answers it there.
    fn answer_shown(&mut self, meant: &[Meant]) -> Go {
        let Some(asked) = self.shown_question(meant) else {
            return Ok(());
        };
        let lines = self.pic.lines.clone();
        // The last paragraph above the options, then the ones before it as
        // long as the words to decide by are missing.
        let mut from = asked.from;
        self.read(&lines[from..asked.above], "read")?;
        let options: Vec<&str> = asked.options.iter().map(|o| o.words.as_str()).collect();
        let decide = |mind: &Self, from: usize| {
            let read = join(lines[from..asked.above].iter());
            mind.decide(&read, options.iter().copied(), meant)
        };
        let mut decision = decide(self, from);
        while matches!(decision, Decision::Unclear) && from > 0 {
            let up = question::paragraph(&lines, from);
            self.read(&lines[up..from], "read further up")?;
            from = up;
            decision = decide(self, from);
        }
        self.read_options(&lines[asked.above..asked.below], &options, &decision)?;
        let who = std::mem::take(&mut self.opened);
        match decision {
            Decision::Option(index) => {
                self.think(format!("answer {who}"))?;
                self.press_option(&asked, index)?;
            }
            Decision::Text(text) => {
                self.think(format!("write to {who}"))?;
                if !self.ready_to_type()? {
                    return Ok(());
                }
                self.type_text(&text)?;
                self.press('\n')?;
            }
            Decision::NoOption | Decision::Unclear => {
                self.note("cannot decide", join(lines.iter()));
                self.fruitless.push((who.clone(), self.now()));
                self.fruitless.push((who.clone(), self.now()));
                return self.think("what this asks");
            }
        }
        self.handled(who, asked.words(&lines));
        Ok(())
    }

    /// Finds the option among the others. "Yes" and "no" in their usual words
    /// are found by eye; options of another kind are read before one is taken.
    fn read_options(&mut self, words: &[Words], options: &[&str], decision: &Decision) -> Go {
        let Decision::Option(index) = decision else {
            return Ok(());
        };
        if !options.iter().all(|option| knows::usual_option(option)) {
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

    /// Sends an option of the shown question: on the answer pad when it is
    /// there and nearer than the key.
    fn press_option(&mut self, asked: &Asked, index: usize) -> Go {
        let choice = &asked.options[index];
        self.look()?;
        let pad: Vec<Thing> = self.pic.doing(Does::AnswerShown).cloned().collect();
        let on_pad = pad.iter().position(|button| {
            let (key, words) = option_of(button);
            key.as_ref() == Some(&choice.key)
                || question::fit(&words, &choice.words) == question::Fit::Exact
        });
        if let Some(button) = on_pad.map(|at| &pad[at])
            && self.reach(button.aim) < self.key_cost() + 0.3
        {
            let seconds = self.person.search(&Hunt {
                rank: index + 1,
                of: pad.len(),
                colour: Colour::None,
                visits: 10,
            });
            self.spend(seconds, "search", describe(button))?;
            if self.tap(&button.clone())? == Touched::Gone {
                return self.press_option(asked, index);
            }
            return Ok(());
        }
        if self.ready_to_type()? {
            for key in choice.key.chars() {
                self.press(key)?;
            }
        }
        Ok(())
    }

    fn handled(&mut self, who: Who, question: String) {
        self.note("answered", who.to_string());
        let at = self.now();
        // A second answer to the same question is not a second agent.
        self.handled
            .retain(|h| !(h.who.is(&who) && question::same(&h.question, &question)));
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
        self.handled.push(Handled { who, question, at });
        self.scanned = (false, false);
    }
}

/// The key and the words of an answer button; the key stands beside them.
fn option_of(button: &Thing) -> (Option<String>, String) {
    let key = |w: &&Words| {
        let text = w.text.trim();
        text.len() <= 2 && text.chars().all(|c| c.is_ascii_digit())
    };
    if let Some(found) = button.words.iter().find(key) {
        let rest = button.words.iter().filter(|w| !key(w));
        return (Some(found.text.trim().to_owned()), join(rest));
    }
    let text = button.text();
    let (key, words) = question::key_and_words(&text);
    (key.map(str::to_owned), words.to_owned())
}
