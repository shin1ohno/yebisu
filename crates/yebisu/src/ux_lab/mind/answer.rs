//! The daily chain: find who waits, read the question, answer it.
use super::{
    Go, Handled, Mind,
    act::{Touched, describe},
    attend::STALE,
    knows::Does,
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
    /// The words to decide by were not there, or the option was cut.
    Unclear,
}

/// The line a waiting or idle agent takes text on.
fn prompt(line: &Words) -> bool {
    let text = line.text.trim_start();
    text.starts_with(['›', '❯', '>']) && text.chars().skip(1).all(char::is_whitespace)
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
                self.alert = true;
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
            let shown = question::asked(&p.lines).is_some()
                && question::same(&p.terminal_text(), &last.question);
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
        let shown = self.pic.terminal_text();
        let now = self.now();
        self.handled.iter().any(|h| {
            h.at > self.opened_at && now - h.at < STALE / 2.0 && question::same(&shown, &h.question)
        })
    }

    /// A question the terminal shows now, with numbered options or for text.
    fn shown_question(&self, meant: &[Meant]) -> Option<Asked> {
        if self.shown_is_handled() {
            return None;
        }
        let lines = &self.pic.lines;
        question::asked(lines).or_else(|| {
            let last = lines.last().filter(|line| prompt(line))?;
            let near = lines.len().saturating_sub(12);
            let text = join(lines[near..].iter());
            let asks = question::meant(meant, &text).is_some_and(|m| m.text.is_some());
            (asks && !last.text.is_empty()).then_some(Asked {
                options: Vec::new(),
                above: lines.len() - 1,
            })
        })
    }

    /// One step towards the next answer. `false`: nobody is known to wait.
    fn serve(&mut self, meant: &[Meant]) -> Go<bool> {
        self.look()?;
        let mut ways = self.ways(meant);
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, way)) = ways.into_iter().next() else {
            self.alert = false;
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
                let rows = self.pic.doing(Does::Agent).count();
                if !self.pic.doing(Does::Agent).any(Thing::asks) {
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
        if self.cues(pic).is_empty() && !self.alert {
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
        if question::asked(&self.pic.lines).is_none() && changed {
            // The first picture may be of the agent shown before; the rest of
            // the new one follows within a round trip.
            self.watch(patience / 2.0, "the question", |p| {
                question::asked(&p.lines).is_some()
            })?;
        }
        let who = match thing.does {
            Does::Next => Who {
                name: thing
                    .words
                    .get(1)
                    .map(|w| w.text.trim().into())
                    .unwrap_or_default(),
                place: None,
            },
            _ => thing.who(),
        };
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
        self.read(&card.words, "read")?;
        self.look()?;
        let Some(card) = self.pic.find(&card.name).cloned() else {
            return Ok(());
        };
        let answers: Vec<Thing> = self.pic.answers_on(&card).into_iter().cloned().collect();
        let labels: Vec<String> = answers.iter().map(Thing::text).collect();
        let words: Vec<Words> = answers.iter().flat_map(|a| a.words.clone()).collect();
        self.read(&words, "read")?;
        self.cards.1 += 1.0;
        let options = labels.iter().map(|l| question::key_and_words(l).1);
        match self.decide(&card.text(), options, meant) {
            Decision::Option(index) => {
                self.cards.0 += 1.0;
                self.think(format!("answer {}", card.who()))?;
                self.choose(answers.len(), labels[index].clone())?;
                if self.tap(&answers[index])? == Touched::Down {
                    self.handled(card.who(), card.text());
                }
                Ok(())
            }
            // Free text, or not enough to decide: the terminal has it all.
            _ => {
                self.note("not enough", card.text());
                self.look()?;
                match self.pic.find(&card.name).cloned() {
                    Some(card) => self.open(&card),
                    None => Ok(()),
                }
            }
        }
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
                _ => Decision::Unclear,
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
        // From the start of the last paragraph down to the options, then
        // further up as long as the words to decide by are missing.
        let mut from = paragraph(&lines, asked.above);
        self.read(&lines[from..], "read")?;
        let options = || asked.options.iter().map(|o| o.words.as_str());
        let mut decision = self.decide(&join(lines[from..].iter()), options(), meant);
        while matches!(decision, Decision::Unclear) && from > 0 {
            let up = from.saturating_sub(6);
            self.read(&lines[up..from], "read further up")?;
            from = up;
            decision = self.decide(&join(lines[from..].iter()), options(), meant);
        }
        let who = std::mem::take(&mut self.opened);
        match decision {
            Decision::Option(index) => {
                self.think(format!("answer {who}"))?;
                self.choose(asked.options.len(), asked.options[index].words.clone())?;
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
            Decision::Unclear => {
                self.note("cannot decide", join(lines.iter()));
                self.fruitless.push((who.clone(), self.now()));
                self.fruitless.push((who.clone(), self.now()));
                return self.think("what this asks");
            }
        }
        self.handled(who, join(lines.iter()));
        Ok(())
    }

    /// Sends an option of the shown question: on the answer pad when it is
    /// there and nearer than the key.
    fn press_option(&mut self, asked: &Asked, index: usize) -> Go {
        let choice = &asked.options[index];
        self.look()?;
        let pad: Vec<Thing> = self.pic.doing(Does::AnswerShown).cloned().collect();
        let labels: Vec<String> = pad.iter().map(Thing::text).collect();
        let on_pad = labels.iter().position(|label| {
            let (key, words) = question::key_and_words(label);
            key == Some(choice.key.as_str())
                || question::fit(words, &choice.words) == question::Fit::Exact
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
        self.handled.push(Handled { who, question, at });
        // Whether another one waits, the next look tells.
        self.alert = false;
        self.scanned = (false, false);
    }
}

/// The first line of the paragraph that ends before `end`: after a gap, or at
/// a line that begins with an agent's bullet.
fn paragraph(lines: &[Words], end: usize) -> usize {
    let mut from = end;
    while from > 0 && end - from < 10 {
        from -= 1;
        let starts = |line: &Words| {
            line.text
                .trim_start()
                .starts_with(['●', '⏺', '•', '\u{fffd}'])
        };
        if starts(&lines[from]) {
            break;
        }
        let gap = from > 0 && lines[from].at.y - lines[from - 1].at.y > lines[from].size * 2.6;
        if gap {
            break;
        }
    }
    from
}
