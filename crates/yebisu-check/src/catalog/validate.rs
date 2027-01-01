//! What a catalog must not say: a claim that could pass before anybody did
//! anything, one that could never fail, or one whose condition hides the fault
//! it is about.
use super::{Catalog, Claim, Gesture, Source};
use crate::{
    Error, Result,
    checks::{Check, Need, words},
};
use std::collections::BTreeSet;

impl Catalog {
    pub(super) fn validate(&self) -> Result<()> {
        let refuse = |why: String| Err(Error::Catalog(why));
        let mut stages = BTreeSet::new();
        for stage in &self.stages {
            if !stages.insert(&stage.id) {
                return refuse(format!("stage {} appears twice", stage.id));
            }
        }
        let mut ids = BTreeSet::new();
        let mut last_stage = 0;
        for gesture in &self.gestures {
            let id = &gesture.id;
            if !ids.insert(id) {
                return refuse(format!("gesture {id} appears twice"));
            }
            let Some(stage) = self.stages.iter().position(|s| s.id == gesture.stage) else {
                return refuse(format!("{id}: unknown stage {}", gesture.stage));
            };
            if stage < last_stage {
                return refuse(format!("{id}: stage {} comes back later", gesture.stage));
            }
            last_stage = stage;
            if gesture.claims.is_empty() || gesture.steps.is_empty() || gesture.seconds == 0 {
                return refuse(format!("{id}: needs steps, claims and a planned time"));
            }
            for claim in &gesture.claims {
                gesture.validate_claim(claim)?;
            }
            gesture.validate_questions()?;
        }
        Ok(())
    }

    /// Every claim about the hand or the eye can fail when yebisu does nothing
    /// (rule 4 of the vocabulary): it names the act after which silence is
    /// yebisu's, or a check of it counts presses and misses one by itself.
    pub fn notices_silence(&self) -> Result<()> {
        for gesture in &self.gestures {
            for claim in gesture.claims.iter().filter(|c| c.source != Source::Auto) {
                if !claim.names_an_act() && !claim.checks.iter().any(Check::notices_a_loss) {
                    return Err(Error::Catalog(format!(
                        "{}: claim {:?} names no act of the hand, so silence would leave it open",
                        gesture.id, claim.say
                    )));
                }
            }
        }
        Ok(())
    }

    /// Only items of the kind `record` may be settled by writing a value down.
    /// `is_record` knows the inventory, which this crate does not carry.
    pub fn records_only_records(&self, is_record: impl Fn(&str) -> bool) -> Result<()> {
        let notes = |claim: &&Claim| claim.checks.iter().any(Check::is_noted);
        for gesture in &self.gestures {
            for item in gesture.claims.iter().filter(notes).flat_map(|c| &c.items) {
                if !is_record(item) {
                    return Err(Error::Catalog(format!(
                        "{}: {item} asks for more than a record, so `noted` cannot settle it",
                        gesture.id
                    )));
                }
            }
        }
        Ok(())
    }
}

impl Gesture {
    fn validate_questions(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        for question in &self.questions {
            let refuse = |why: &str| {
                Err(Error::Catalog(format!(
                    "{}: question {} {why}",
                    self.id, question.id
                )))
            };
            if !ids.insert(&question.id) {
                return refuse("appears twice");
            }
            let choices: BTreeSet<&str> = question.choices.iter().map(|c| c.id.as_str()).collect();
            if choices.len() != question.choices.len() {
                return refuse("offers a choice twice");
            }
            let mut reading = self.claims.iter().flat_map(Claim::every_check);
            if !reading.any(|check| check.question().is_some_and(|(id, _)| id == question.id)) {
                return refuse("is asked for no claim");
            }
            if question.when.is_none() && question.holds_until.is_some() {
                return refuse("holds until something, but nothing says when it is asked");
            }
            if question
                .when
                .as_ref()
                .is_some_and(|when| !when.is_outside())
            {
                let noticed = question.when.iter().flat_map(crate::checks::Pattern::needs);
                if let Some(need) = self.unnoticed(noticed, None) {
                    return refuse(&format!("waits for {need}, which no claim checks"));
                }
            }
        }
        Ok(())
    }

    /// The first of `needs` that no claim but `own` fails for.
    fn unnoticed(
        &self,
        needs: impl IntoIterator<Item = Need>,
        own: Option<&Claim>,
    ) -> Option<String> {
        needs.into_iter().find_map(|need| {
            let noticed = self.claims.iter().any(|claim| {
                // A claim under the same condition would stay open with it.
                own.is_none_or(|own| !std::ptr::eq(own, claim))
                    && claim.checks.iter().any(|check| check.notices(&need))
                    && !claim.rests_on(&need)
            });
            (!noticed).then(|| match need {
                Need::Happens(pattern) => words(&pattern),
                Need::Painted(part) => format!("the painted {part}"),
                Need::Holds(fact, _) => words(&fact),
            })
        })
    }

    /// Conditions are for the hand, iPadOS and the practice host.
    fn validate_conditions(&self, claim: &Claim) -> std::result::Result<(), String> {
        for check in &claim.only_if {
            let Some(needs) = check.needs() else {
                return Err(format!("has the condition {}, which is none", words(check)));
            };
            // Another claim that asks for the very same is open or wrong with it.
            let asked = self.claims.iter().any(|other| {
                !std::ptr::eq(other, claim)
                    && other.checks.contains(check)
                    && !other.only_if.contains(check)
            });
            if asked {
                continue;
            }
            if let Some(need) = self.unnoticed(needs, Some(claim)) {
                return Err(format!(
                    "rests on {need}: when yebisu fails to bring that, no claim says so"
                ));
            }
        }
        for check in claim.every_check() {
            let given = check
                .given()
                .into_iter()
                .flat_map(crate::checks::Pattern::needs);
            if let Some(need) = self.unnoticed(given, Some(claim)) {
                return Err(format!(
                    "is judged only after {need}: when yebisu fails to bring that, no claim says so"
                ));
            }
        }
        Ok(())
    }

    fn validate_claim(&self, claim: &Claim) -> Result<()> {
        let refuse = |why: &str| {
            Err(Error::Catalog(format!(
                "{}: claim {:?} {why}",
                self.id, claim.say
            )))
        };
        if claim.items.is_empty() {
            return refuse("settles no item");
        }
        if claim.checks.is_empty() {
            return refuse("has no check");
        }
        let all: Vec<&Check> = claim.every_check().collect();
        if all.iter().any(|check| check.asks_nothing()) {
            return refuse("counts to zero, which nothing can show");
        }
        if let Some(mistake) = all.iter().find_map(|check| check.mistake()) {
            return refuse(mistake);
        }
        // An answer among the conditions settles nothing.
        let mut settling = claim.checks.iter().flat_map(Check::all);
        let answers = settling.any(|check| check.question().is_some());
        if claim.source == Source::Eye && !answers {
            return refuse("needs the owner's eye but asks nothing");
        }
        if claim.source != Source::Eye && answers {
            return refuse("reads an answer, so its source is the eye");
        }
        let conditions = claim.only_if.iter();
        if conditions
            .chain(&claim.checks)
            .all(Check::needs_no_stimulus)
        {
            // Rule 2. Writing an answer down needs the answer alone.
            if !claim
                .checks
                .iter()
                .all(|check| check.is_noted() && check.question().is_some())
            {
                return refuse("could pass before anybody did anything");
            }
        }
        if claim.source == Source::Hand
            && claim.only_if.is_empty()
            && claim
                .checks
                .iter()
                .all(|check| matches!(check, Check::Auto { .. }))
        {
            return refuse("needs the hand but only runs by itself");
        }
        for check in &all {
            self.validate_reading(check, &refuse)?;
        }
        self.validate_conditions(claim).or_else(|why| refuse(&why))
    }

    /// The choices a check reads are those the question offers, and some of
    /// them would fail it.
    fn validate_reading(&self, check: &Check, refuse: &dyn Fn(&str) -> Result<()>) -> Result<()> {
        let Some((id, any)) = check.question() else {
            return Ok(());
        };
        let Some(question) = self.questions.iter().find(|question| question.id == id) else {
            return refuse("reads a question the gesture does not ask");
        };
        let none = Vec::new();
        let (is, unsure) = match check {
            Check::Answer { is, unsure, .. } => (is, unsure),
            Check::Noted { unsure, .. } => (&none, unsure),
            _ => return Ok(()),
        };
        let offered = |choice: &String| question.choices.iter().any(|c| c.id == *choice);
        if !is.iter().chain(unsure).all(offered) {
            return refuse("accepts a choice the question does not offer");
        }
        if is.is_empty() && !any {
            return refuse("accepts no choice, so it cannot pass");
        }
        let settled: BTreeSet<&String> = is.iter().chain(unsure).collect();
        if settled.len() < is.len() + unsure.len() {
            return refuse("reads one choice in two ways");
        }
        if settled.len() >= question.choices.len() {
            return refuse(if any {
                "leaves every choice open"
            } else {
                "accepts every choice, so it cannot fail"
            });
        }
        Ok(())
    }
}

impl Claim {
    /// Its conditions and checks, with those inside them.
    pub fn every_check(&self) -> impl Iterator<Item = &Check> {
        self.only_if.iter().chain(&self.checks).flat_map(Check::all)
    }

    fn rests_on(&self, need: &Need) -> bool {
        let mut needs = self.only_if.iter().filter_map(Check::needs).flatten();
        needs.any(|other| other == *need)
    }
}

impl Check {
    fn is_noted(&self) -> bool {
        self.all()
            .iter()
            .any(|check| matches!(check, Self::Noted { .. }))
    }
}
