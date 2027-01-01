//! What links gestures: one that goes on where another ended, what one keeps for
//! another, and the rounds of a cycle with the claims about them.
use super::super::{
    Catalog, Claim, Gesture, Keep, Keepable, WORD,
    cycle::{Cycle, Round, holds},
};
use crate::{
    Error, Result,
    checks::{Check, Fact, Pattern, words},
    event::chord,
};
use std::collections::BTreeSet;

fn refuse<T>(gesture: &Gesture, why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Catalog(format!("{}: {why}", gesture.id)))
}

/// The names of what a check reads from an earlier gesture.
fn kept_by(check: &Check) -> Vec<String> {
    fn gather(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(fields) => {
                let named = fields.get("kept").and_then(serde_json::Value::as_str);
                found.extend(named.map(str::to_owned));
                fields.values().for_each(|field| gather(field, found));
            }
            serde_json::Value::Array(values) => {
                values.iter().for_each(|value| gather(value, found));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    if let Ok(check) = serde_json::to_value(check) {
        gather(&check, &mut found);
    }
    found
}

impl Catalog {
    pub(super) fn validate_links(&self) -> Result<()> {
        for (index, gesture) in self.gestures.iter().enumerate() {
            let before = self.gestures.get(..index).unwrap_or_default();
            if gesture.goes_on {
                let last = before.last();
                if last.is_none_or(|last| last.stage != gesture.stage || last.alone) {
                    return refuse(gesture, "goes on, but no gesture of the hand is before it");
                }
                if gesture.alone {
                    return refuse(gesture, "goes on alone: nobody would see a break");
                }
            }
            gesture.validate_words()?;
            if gesture
                .hints
                .iter()
                .any(|hint| hint.say.is_empty() && hint.at.is_none())
            {
                return refuse(gesture, "has a hint that says and shows nothing");
            }
            for claim in &gesture.claims {
                self.validate_instead(gesture, claim)?;
            }
            gesture.validate_keeps()?;
            for claim in &gesture.claims {
                gesture.validate_kept(claim, before)?;
            }
            if let Some(cycle) = &gesture.cycle {
                gesture.validate_cycle(cycle)?;
            } else if let Some(check) = gesture.every_check().find(|check| check.is_of_a_cycle()) {
                return refuse(gesture, format!("{} without a cycle", words(check)));
            }
        }
        Ok(())
    }
}

impl Catalog {
    /// Both gestures ask for the items, and only one of them stands for the other.
    fn validate_instead(&self, gesture: &Gesture, claim: &Claim) -> Result<()> {
        let Some(first) = &claim.instead_of else {
            return Ok(());
        };
        let asked = |item: &String| {
            let mut gestures = self.gestures.iter().filter(|one| one.id == *first);
            gestures.any(|one| {
                let mut claims = one.claims.iter();
                claims.any(|claim| claim.instead_of.is_none() && claim.items.contains(item))
            })
        };
        if let Some(item) = claim.items.iter().find(|item| !asked(item)) {
            return refuse(
                gesture,
                format!("stands for {first}, which does not ask for {item}"),
            );
        }
        Ok(())
    }
}

impl Gesture {
    /// A word goes into JSON as it is.
    fn validate_words(&self) -> Result<()> {
        let text = serde_json::to_string(self)?;
        let plain = |word: &String| !word.is_empty() && !word.contains(['"', '\\', '{']);
        if text.contains(WORD) == self.words.is_empty() {
            return refuse(
                self,
                "has words that nothing uses, or uses one that it has not",
            );
        }
        if !self.words.iter().all(plain) {
            return refuse(self, "has a word with a sign that JSON keeps to itself");
        }
        if !self.words.is_empty() && self.in_attempt(1).is_none() {
            return refuse(self, "is no gesture any more with its word");
        }
        Ok(())
    }

    fn every_check(&self) -> impl Iterator<Item = &Check> {
        self.claims.iter().flat_map(Claim::every_check)
    }

    fn validate_keeps(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        for Keep {
            name,
            what,
            until,
            at,
        } in &self.keeps
        {
            if name.is_empty() || !names.insert(name) {
                return refuse(self, format!("keeps {name:?} twice or without a name"));
            }
            let there = match what {
                Keepable::Fact(Fact::Kept(_)) => false,
                Keepable::Fact(_) => true,
                Keepable::Question(id) => self.questions.iter().any(|one| one.id == *id),
                Keepable::Item(item) => self.claims.iter().any(|claim| claim.items.contains(item)),
            };
            if !there {
                return refuse(self, format!("keeps {name}, which it does not have"));
            }
            if at.is_some() && !matches!(what, Keepable::Fact(_)) {
                return refuse(
                    self,
                    format!("{name} has a moment, and only a fact has one"),
                );
            }
            // The event that ends it is looked at by itself.
            if until.as_ref().is_some_and(Pattern::is_a_sequence) {
                return refuse(self, format!("{name} ends with more than one event"));
            }
        }
        Ok(())
    }

    /// What a claim reads was kept by a gesture before this one. As a condition it must
    /// not be something of yebisu's that no claim was about.
    fn validate_kept(&self, claim: &Claim, before: &[Self]) -> Result<()> {
        for check in claim.every_check() {
            for name in kept_by(check) {
                let keep = before.iter().find_map(|gesture| {
                    let name = name.strip_prefix(&gesture.id)?.strip_prefix('/')?;
                    gesture.keeps.iter().find(|keep| keep.name == name)
                });
                let Some(keep) = keep else {
                    return refuse(self, format!("no gesture before it keeps {name}"));
                };
                let condition = claim.only_if.iter().flat_map(Check::all);
                let condition = condition.into_iter().any(|one| std::ptr::eq(one, check));
                if condition && matches!(&keep.what, Keepable::Fact(fact) if !fact.is_outside()) {
                    return refuse(
                        self,
                        format!(
                            "rests on {name}: when yebisu fails to bring that, no claim says so"
                        ),
                    );
                }
            }
        }
        Ok(())
    }

    fn validate_cycle(&self, cycle: &Cycle) -> Result<()> {
        let kinds = [
            cycle.keys.is_empty(),
            cycle.targets.is_empty(),
            cycle.asks.is_empty(),
        ];
        if kinds.iter().filter(|none| !**none).count() != 1 {
            return refuse(
                self,
                "a cycle has keys, texts to select or words, one of the three",
            );
        }
        if !cycle.vary.is_empty() && !cycle.states.is_empty() {
            return refuse(self, "a cycle varies options or lists its states");
        }
        let rounds = cycle.rounds();
        let mut names = BTreeSet::new();
        for target in &cycle.targets {
            if !names.insert(target.name.clone()) {
                return refuse(
                    self,
                    format!("text {} comes twice in the cycle", target.name),
                );
            }
            let round = |check: &Check| matches!(check, Check::InRound { round, .. } if *round == target.name);
            if !self.every_check().any(round) {
                return refuse(self, format!("no claim is about the text {}", target.name));
            }
        }
        for key in &cycle.keys {
            if !names.insert(chord(&key.press)) {
                return refuse(self, format!("{} comes twice in the cycle", key.press));
            }
            let mut mine = rounds.iter().filter_map(|round| match round {
                Round::Press(one, state) if std::ptr::eq(*one, key) => Some(state),
                _ => None,
            });
            let Some(unsaid) = mine.by_ref().find(|state| key.in_state(state).is_none()) else {
                continue;
            };
            return refuse(
                self,
                format!("nobody says what {} gives with {unsaid:?}", key.press),
            );
        }
        for check in self.every_check() {
            let about = |press: &Option<String>, within| {
                rounds.iter().any(|round| match round {
                    Round::Press(key, state) => {
                        press
                            .as_ref()
                            .is_none_or(|one| chord(one) == chord(&key.press))
                            && holds(state, within)
                    }
                    Round::Select(_) | Round::Do(_) => false,
                })
            };
            let there = match check {
                Check::KeyCycle { press, within } => about(press, within),
                Check::InRound { round, .. } => rounds
                    .iter()
                    .any(|one| !matches!(one, Round::Press(..)) && one.name() == round),
                _ => true,
            };
            if !there {
                return refuse(self, format!("{} is about no round", words(check)));
            }
        }
        // A press that no claim reads is one for nothing.
        for round in &rounds {
            let Round::Press(key, state) = round else {
                continue;
            };
            let read = self.every_check().any(|check| {
                matches!(check, Check::KeyCycle { press, within }
                    if press.as_ref().is_none_or(|one| chord(one) == chord(&key.press))
                        && holds(state, within))
            });
            if !read {
                return refuse(
                    self,
                    format!("no claim is about {} with {state:?}", key.press),
                );
            }
        }
        Ok(())
    }
}
