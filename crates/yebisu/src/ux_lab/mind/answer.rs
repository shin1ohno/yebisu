//! The daily chain: find who waits, read the question, answer it.
use super::{
    Go, Handled, Mind,
    act::{Touched, describe},
    attend::STALE,
    knows::{self, Does},
    picture::{Picture, THIN, Thing, Who, Words, join},
    question::{self, Asked},
};
use crate::ux_lab::{
    goal::Meant,
    person::{Colour, Hunt},
};

/// A terminal lower than its eight lines shows no question of an agent whole,
/// points.
const LOW: f32 = 160.0;

/// A way towards the next answer.
enum Way {
    /// The terminal shows a question: answer it there.
    Shown,
    /// Read the card and answer on it.
    Card(Thing),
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
        let (mut knows, mut spare) = (false, 2);
        loop {
            if self.handled.len() >= count && self.went_through()? {
                self.look()?;
                let Some(again) = self.still_waits().filter(|_| spare > 0) else {
                    return Ok(());
                };
                // Back to it: the same question again, or its next one.
                spare -= 1;
                self.search(&again)?;
                self.open(&again)?;
                self.answer_shown(meant)?;
                continue;
            }
            if !knows {
                self.attend(reading)?;
                self.scanned = (false, false);
                self.think("how to answer")?;
            }
            knows = self.serve(meant)?;
            // One agent can ask twice; nobody is left then.
            if !knows && self.given >= count && self.went_through()? {
                return Ok(());
            }
        }
    }

    /// The row of an agent that was answered a while ago and is still seen to
    /// wait: the answer did not arrive, as when a finger missed its key.
    fn still_waits(&self) -> Option<Thing> {
        let now = self.now();
        let old = |who: &Who| {
            let mut handled = self.handled.iter();
            handled.any(|h| h.who.is(who) && now - h.at >= STALE)
        };
        let row = |t: &&Thing| {
            t.does == Does::Agent && t.asks() && old(&t.who()) && !self.just_handled(&t.who())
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
                let asks = |t: &Thing| t.does == Does::Card && t.asks() && t.who().is(&last.who);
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
    fn shown_question(&self, meant: &[Meant]) -> Option<Asked> {
        let lines = &self.pic.lines;
        question::asked(lines)
            .or_else(|| question::asked_for_text(lines, meant))
            .filter(|asked| !self.is_handled(asked) && !self.was_undecided(asked))
    }

    /// A question left aside a moment ago because nothing told what to do.
    fn was_undecided(&self, asked: &Asked) -> bool {
        let words = asked.words(&self.pic.lines);
        let now = self.now();
        let mut left = self.undecided.iter();
        left.any(|(question, at)| now - at < 20.0 && question::same_question(question, &words))
    }

    /// The finger came down beside the answer of a card, and the card opened its
    /// agent instead: another page with a question says so.
    fn card_opened(&mut self) -> Go {
        let turned = |(before, _): &(Picture, Who)| self.pic.turned(before) && asks(&self.pic);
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
                if !self.make_room_for(&card)? {
                    self.answer_card(&card, meant)?;
                }
            }
            Way::Open(thing) => {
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
        if let Some(took) = self.follows
            && self.remembers_waiting()
        {
            let left = at + 1.5 * took - self.now();
            let comes = |p: &Picture| leaving(p) || came(p);
            if !self.watch(left, "the next one", comes)? {
                self.follows = None;
                return Ok(());
            }
        }
        if !leaving(&self.pic) && !came(&self.pic) {
            return Ok(());
        }
        let patience = self.person.patience() + 1.0;
        if self.watch(patience, "the next one", came)? {
            self.follows = Some(self.now() - at);
            self.opened_at = self.now();
            self.opened = title(&self.pic).unwrap_or_default();
            self.watch(patience / 2.0, "the question", |p| {
                p.turned(&page) && asks(p)
            })?;
            self.uncover()?;
        }
        Ok(())
    }

    /// The card on which the last answers were given; its name can be hidden.
    fn just_answered(&self, card: &Thing) -> bool {
        let now = self.now();
        let mut last = self.handled.iter().filter(|h| now - h.at < STALE);
        last.any(|h| h.card.as_ref() == Some(&card.name))
    }

    /// Cards that end below the edge of their list, under a software keyboard
    /// that is of no use for them.
    fn make_room_for(&mut self, card: &Thing) -> Go<bool> {
        let edge = self.list().map_or(f32::INFINITY, |list| list.bottom());
        let cut = card.does == Does::Card && card.at.bottom() > edge - 6.0;
        let up = self.screen.hands.keyboard.is_up();
        if !cut || !up || !self.person.hides_keyboard {
            return Ok(false);
        }
        self.hide_keyboard()?;
        Ok(true)
    }

    /// The ways on this screen, each with the seconds a practised user
    /// expects of it.
    fn ways(&self, meant: &[Meant]) -> Vec<(f64, Way)> {
        let pic = &self.pic;
        // An answer pad that came with other agents will come with the next.
        let pad = self.pad.map(|pad| self.reach(pad));
        let key = self.key_cost().min(pad.unwrap_or(f64::INFINITY));
        let open = self.opening + key;
        let mut ways = Vec::new();
        if self.shown_question(meant).is_some() {
            let pad = pic.doing(Does::AnswerShown).map(|b| self.reach(b.aim));
            ways.push((pad.fold(key, f64::min), Way::Shown));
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
            // Its answers stand under a button that shows the whole question.
            if answers.is_empty()
                && let Some(whole) = pic.on(card, Does::Whole)
                && !self.visited.contains(&whole.name)
            {
                let next = 0.4 + 2.0 * self.reach(whole.aim);
                ways.push((find + next, Way::Whole(whole)));
            }
            // Its answers lie below the edge, where cards have answers.
            let edge = self.list().map_or(f32::INFINITY, |list| list.bottom());
            let below = card.at.bottom() > edge - 6.0 && !self.scanned.0;
            let answered = self.cards.0 > 2.0 || pic.doing(Does::AnswerCard).next().is_some();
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
            if !self.just_handled(&who) && !self.avoided(&tried(next)) {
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
            if does == Does::List && self.lists() {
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
            self.opening += (took - self.opening) * 0.3;
        } else {
            self.fruitless.push((tried(thing), self.now()));
        }
        if turned {
            self.opened = who;
        }
        Ok(turned)
    }

    /// Too little of the terminal is in sight to read or to write in it.
    pub(super) fn is_low(&self) -> bool {
        self.pic.terminal.is_none_or(|at| at.h < LOW)
    }

    /// The terminal is too low for the whole question: with an answer pad the
    /// software keyboard is of no use and goes, else the page moves down.
    fn uncover(&mut self) -> Go {
        // Nobody goes through a question by three lines at a time.
        let up = self.screen.hands.keyboard.is_up();
        let low = up && self.is_low();
        if !low && !question::begins_above(&self.pic.lines) {
            return Ok(());
        }
        let pad = self.pic.doing(Does::AnswerShown).next().is_some();
        if low || (pad && up) {
            self.hide_keyboard()?;
        } else if let Some(terminal) = self.pic.terminal {
            self.flick(terminal, -0.5)?;
        }
        let patience = self.person.patience();
        self.watch(patience, "the question", |p| {
            question::asked(&p.lines).is_some()
        })?;
        Ok(())
    }

    /// Whose terminal is shown: the title says it, else the last tap.
    fn shown_who(&self) -> Who {
        let title = title(&self.pic).filter(|who| !who.name.is_empty());
        title.unwrap_or_else(|| self.opened.clone())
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
                let shown = self.shown_who();
                self.missed_tap = None;
                if self.tap(&answers[index])? == Touched::Down {
                    self.by_card = (!shown.is(&card.who())).then(|| (self.pic.clone(), card.who()));
                    self.handled(card.who(), read, Some(card.name));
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
        let mut read = join(lines[from..asked.above].iter());
        let mut decision = self.decide(&read, options.iter().copied(), meant);
        while matches!(decision, Decision::Unclear) && from > 0 {
            let up = question::paragraph(&lines, from);
            self.read(&lines[up..from], "read further up")?;
            from = up;
            read = join(lines[from..asked.above].iter());
            decision = self.decide(&read, options.iter().copied(), meant);
        }
        // The rest stands above the edge of a low terminal.
        let mut seen = lines.clone();
        for _ in 0..3 {
            if !matches!(decision, Decision::Unclear) {
                break;
            }
            let fresh = self.page_above(&seen)?;
            let mut from = fresh.len();
            while matches!(decision, Decision::Unclear) && from > 0 {
                let up = question::paragraph(&fresh, from);
                self.read(&fresh[up..from], "read further up")?;
                read = format!("{} {read}", join(fresh[up..from].iter()));
                from = up;
                decision = self.decide(&read, options.iter().copied(), meant);
            }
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
        self.handled(who, question, None);
        Ok(())
    }

    /// Moves the terminal's page down; the lines that come in at its top.
    fn page_above(&mut self, seen: &[Words]) -> Go<Vec<Words>> {
        let Some(terminal) = self.pic.terminal else {
            return Ok(Vec::new());
        };
        self.flick(terminal, -0.6)?;
        let known = |line: &Words| seen.iter().any(|l| question::same(&l.text, &line.text));
        let lines = &self.pic.lines;
        // One line alike can be a rule or a bracket; two are the old page.
        let old = |two: &[Words]| two.iter().all(known);
        let end = lines.windows(2).position(old).unwrap_or(lines.len());
        Ok(lines[..end].to_vec())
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

    /// Finds the option meant and sends it. A practised hand takes the answer
    /// pad when it is there and nearer than the key, and then the eyes look
    /// for the words on the pad only.
    fn press_option(&mut self, asked: &Asked, lines: &[Words], index: usize, who: &Who) -> Go {
        let choice = &asked.options[index];
        let options: Vec<&str> = asked.options.iter().map(|o| o.words.as_str()).collect();
        let usual = options.iter().all(|option| knows::usual_option(option));
        let mut read = false;
        for _ in 0..4 {
            self.look()?;
            let pad: Vec<Thing> = self.pic.doing(Does::AnswerShown).cloned().collect();
            // Of a button under an edge there is nothing to read.
            let on_pad = pad.iter().position(|button| {
                let (key, words) = option_of(button);
                let fits = question::fit(&words, &choice.words) == question::Fit::Exact;
                button.aim.h > THIN && (key.as_ref() == Some(&choice.key) || fits)
            });
            let near = |button: &&Thing| self.reach(button.aim) < self.key_cost() + 0.3;
            let button = on_pad.map(|at| &pad[at]).filter(near);
            let decision = Decision::Option(index);
            self.pad = button.map(|button| button.aim);
            let Some(button) = button else {
                if !std::mem::replace(&mut read, true) {
                    self.read_options(&lines[asked.above..asked.below], &options, &decision)?;
                    self.think(format!("answer {who}"))?;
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
                if usual {
                    self.look_at_pad(&pad, button, index)?;
                } else {
                    let words: Vec<Words> = pad.iter().flat_map(|b| b.words.clone()).collect();
                    self.read_options(&words, &options, &decision)?;
                }
                self.think(format!("answer {who}"))?;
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

    fn handled(&mut self, who: Who, question: String, card: Option<String>) {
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
    }
}

/// Whom a control opens. A space that opened without a question speaks for
/// itself only: the row of its agent is another way.
fn tried(thing: &Thing) -> Who {
    if thing.does != Does::Space {
        return thing.who();
    }
    Who {
        name: thing.name.clone(),
        place: None,
    }
}

/// An answer waits for its Undo to pass.
fn held(pic: &Picture) -> bool {
    pic.doing(Does::Undo).next().is_some()
}

/// The terminal shows that its agent wants something, whole or in part.
fn asks(pic: &Picture) -> bool {
    let lines = &pic.lines;
    question::asked(lines).is_some()
        || question::begins_above(lines)
        || question::awaits_text(lines)
}

/// Whose terminal is shown, by the line above it.
fn title(pic: &Picture) -> Option<Who> {
    pic.doing(Does::Title).next().map(Thing::who)
}

/// The title says that another agent opens in a moment.
fn leaving(pic: &Picture) -> bool {
    let mut titles = pic.doing(Does::Title);
    titles.any(|title| title.label().starts_with("Next: "))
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
