//! A card for several agents that ask the same: everybody on it is looked at,
//! and whoever must not have the answer of the others is left out, if the row
//! was not taken for one like the others.
use super::{
    Go, Mind,
    act::Touched,
    answer::Decision,
    knows::Does,
    picture::{Picture, Thing, Words, join},
};
use crate::ux_lab::goal::Meant;

/// The agents on a card, from top to bottom.
fn members(pic: &Picture, card: &Thing) -> Vec<Thing> {
    let on = |t: &&Thing| card.at.holds(t.at.centre());
    pic.doing(Does::Member).filter(on).cloned().collect()
}

/// What a row says of its agent: the name, or where it works.
fn about(member: &Thing, name: bool) -> Vec<Words> {
    let who = member.who().name;
    let telling = |w: &&Words| w.text.chars().any(char::is_alphanumeric);
    let words = member.words.iter().filter(telling);
    words
        .filter(|w| (w.text.trim() == who) == name)
        .cloned()
        .collect()
}

/// The words of an answer without those below it that say for whom it is.
fn label(answer: &Thing) -> String {
    let size = answer.words.iter().map(|w| w.size).fold(0.0, f32::max);
    join(answer.words.iter().filter(|w| w.size > size - 0.5))
}

/// For each row, from top to bottom, the one it is taken for: itself, or the
/// one below it, which was read just before, where it was `overlooked`. The
/// row that is read first is like no other yet.
fn taken_for(overlooked: &[bool]) -> Vec<usize> {
    let mut taken: Vec<usize> = (0..overlooked.len()).collect();
    for at in (0..overlooked.len().saturating_sub(1)).rev() {
        if overlooked[at] {
            taken[at] = taken[at + 1];
        }
    }
    taken
}

impl Mind<'_> {
    /// What tells this card from the one that takes its place: a card for
    /// several goes, and one of its agents can ask alone where it stood.
    pub(super) fn known_as(&self, card: &Thing) -> String {
        match self.is_shared(card) {
            true => format!("{} for several", card.name),
            false => card.name.clone(),
        }
    }

    pub(super) fn is_shared(&self, card: &Thing) -> bool {
        card.does == Does::Card && !members(&self.pic, card).is_empty()
    }

    /// Reads a shared card from its answers upwards: first every agent on it,
    /// then what they ask, until it is clear for each what to answer.
    pub(super) fn answer_shared(&mut self, card: &Thing, meant: &[Meant]) -> Go {
        self.search(card)?;
        let all = members(&self.pic, card);
        let answers: Vec<Thing> = self.pic.answers_on(card).into_iter().cloned().collect();
        let options: Vec<String> = answers.iter().map(label).collect();
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        let lines: Vec<Words> = card.words.clone();
        let whole = join(lines.iter());
        self.recognise(self.is_familiar(&whole, &card.who(), meant));
        // As on the card of one agent the names come last, if at all.
        for member in all.iter().rev() {
            self.read(&about(member, false), "read")?;
        }
        let overlooked: Vec<bool> = all.iter().map(|_| self.person.overlooks_row()).collect();
        let taken = taken_for(&overlooked);
        let mut read = String::new();
        let mut decisions = Vec::new();
        for line in lines.iter().rev() {
            self.read(std::slice::from_ref(line), "read")?;
            read = format!("{} {read}", line.text.trim());
            let of = |row: &usize| {
                let text = format!("{read} {}", all[*row].text());
                self.decide(&text, options.iter().copied(), meant)
            };
            decisions = taken.iter().map(of).collect();
            let unclear = |d: &Decision| matches!(d, Decision::Unclear);
            if !decisions.iter().any(unclear) {
                break;
            }
        }
        if decisions.iter().any(|d| matches!(d, Decision::Unclear)) {
            for member in &all {
                self.read(&about(member, true), "read")?;
            }
        }
        self.look()?;
        let Some(card) = self.pic.find(&card.name).cloned() else {
            return Ok(());
        };
        if members(&self.pic, &card).len() != all.len() {
            // Somebody came or went: it is another card now.
            let seconds = self.person.react();
            return self.spend(seconds, "look", "others ask it now");
        }
        self.habits.cards.1 += 1.0;
        let chosen: Option<Vec<usize>> = decisions.iter().map(option).collect();
        let Some(chosen) = chosen.filter(|chosen| !chosen.is_empty()) else {
            return self.one_by_one(&card);
        };
        for (at, member) in all.iter().enumerate() {
            let says = format!("{read} {}", member.text());
            let says = option(&self.decide(&says, options.iter().copied(), meant));
            if says != Some(chosen[at]) {
                self.note("overlooked", member.text());
            }
        }
        // What most of them get; the others are left out.
        let count = |index: &usize| chosen.iter().filter(|other| *other == index).count();
        let index = chosen.iter().copied().max_by_key(count).unwrap_or(0);
        self.habits.cards.0 += 1.0;
        self.think_over(answers.len(), format!("answer {} agents", all.len()))?;
        let mut given = Vec::new();
        // Whoever is left out already stays so.
        let asking = all.iter().zip(&chosen).filter(|(member, _)| member.asks());
        for (member, choice) in asking {
            if *choice == index {
                given.push(member.clone());
                continue;
            }
            self.search(member)?;
            if self.tap(member)? == Touched::Gone {
                return Ok(());
            }
            let out = |p: &Picture| p.find(&member.name).is_none_or(|t| !t.asks());
            let patience = self.person.patience();
            if !self.watch(patience, "it is left out", out)? {
                return Ok(());
            }
        }
        let Some(button) = self.pic.find(&answers[index].name).cloned() else {
            return Ok(());
        };
        let words: Vec<Words> = answers.iter().flat_map(|a| a.words.clone()).collect();
        self.read_options(&words, &options, &Decision::Option(index))?;
        self.missed_tap = None;
        let before = self.pic.clone();
        if self.tap(&button)? != Touched::Down {
            return Ok(());
        }
        if self.missed
            && self
                .sent_astray(&before)?
                .is_none_or(|t| t.name != card.name)
        {
            return Ok(());
        }
        let seconds = (self.now() - self.since) / given.len().max(1) as f64;
        self.habits.took(seconds, true);
        let name = self.known_as(&card);
        for member in given {
            let text = format!("{} {read}", member.text());
            self.keep(&text, &member.who(), meant);
            self.handled(member.who(), text, Some(name.clone()));
        }
        Ok(())
    }

    /// No answer of the card is for all: each asks for itself from now on.
    fn one_by_one(&mut self, card: &Thing) -> Go {
        self.recognise(false);
        let on = |t: &&Thing| card.at.holds(t.at.centre());
        let Some(button) = self.pic.doing(Does::OneByOne).find(on).cloned() else {
            return Ok(());
        };
        self.search(&button)?;
        if self.tap(&button)? == Touched::Down {
            let patience = self.person.patience();
            let gone = |p: &Picture| p.find(&button.name).is_none();
            self.watch(patience, "each by itself", gone)?;
        }
        Ok(())
    }
}

fn option(decision: &Decision) -> Option<usize> {
    match decision {
        Decision::Option(index) => Some(*index),
        _ => None,
    }
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
