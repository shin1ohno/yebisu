//! What a catalog must not say: a claim that could pass before anybody did
//! anything, one that could never fail, or one whose condition hides the fault
//! it is about.
use super::{Act, Catalog, Claim, Gesture, Source};
use crate::{
    Error, Result,
    checks::{Check, Need, words},
};
use std::collections::BTreeSet;

mod linked;

impl Catalog {
    pub(super) fn validate(&self) -> Result<()> {
        let refuse = |why: String| Err(Error::Catalog(why));
        let mut stages = BTreeSet::new();
        for stage in &self.stages {
            if !stages.insert(&stage.id) {
                return refuse(format!("stage {} appears twice", stage.id));
            }
            // What yebisu decides is nothing that the owner gets ready.
            let needs = stage.ready_when.as_ref().map(Check::needs);
            if needs.is_some_and(|needs| needs.is_none_or(|needs| !needs.is_empty())) {
                return refuse(format!(
                    "stage {} waits for something that the owner does not do",
                    stage.id
                ));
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
            if gesture.alone {
                gesture.validate_alone()?;
            }
            // A right app would look dead while it waits for the host.
            let holds = |act: &&Act| !act.holder().is_some_and(|host| gesture.lets_go(host));
            let held = gesture
                .acts()
                .filter(holds)
                .map(Act::holds_back)
                .max()
                .unwrap_or_default();
            if held >= gesture.settle_ms {
                return refuse(format!(
                    "{id}: a host answers after {held} ms, and silence fails after {} ms",
                    gesture.settle_ms
                ));
            }
            for claim in &gesture.claims {
                gesture.validate_claim(claim)?;
            }
            gesture.validate_questions()?;
        }
        self.validate_links()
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

    /// Only items of the kind `record` may be settled by writing a value down. A
    /// claim about another item may write one down beside what it judges: then
    /// it has to be a claim without the note as well.
    /// `is_record` knows the inventory, which this crate does not carry.
    pub fn records_only_records(&self, is_record: impl Fn(&str) -> bool) -> Result<()> {
        for gesture in &self.gestures {
            for (index, claim) in gesture.claims.iter().enumerate() {
                if !claim.checks.iter().any(Check::is_noted) || gesture.judges_besides_notes(index)
                {
                    continue;
                }
                if let Some(item) = claim.items.iter().find(|item| !is_record(item)) {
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

/// The longest the owner may have to wait for the app at one go.
const ALONE_LIMIT: u32 = 90;

impl Gesture {
    /// Whether a cue has the host go on with what it holds back.
    fn lets_go(&self, holder: &str) -> bool {
        let mut cued = self.cues.iter().map(|cue| &cue.act);
        cued.any(|act| matches!(act, Act::LetGo { host } if host == holder))
    }

    /// Whether the claim at `index` still asks something of yebisu when its notes
    /// are taken away.
    fn judges_besides_notes(&self, index: usize) -> bool {
        let mut without = self.clone();
        let Some(claim) = without.claims.get_mut(index) else {
            return false;
        };
        claim.checks.retain(|check| !check.is_noted());
        let asks = !claim.checks.iter().all(Check::is_about_the_hand);
        asks && without
            .claims
            .get(index)
            .is_some_and(|claim| without.validate_claim(claim).is_ok())
    }

    /// A gesture that ends by itself would take away what the hand or the eye
    /// still has to do.
    fn validate_alone(&self) -> Result<()> {
        let refuse = |why: &str| Err(Error::Catalog(format!("{}: {why}", self.id)));
        if !self.questions.is_empty() || self.claims.iter().any(|c| c.source != Source::Auto) {
            return refuse("runs alone, but a claim needs the owner");
        }
        if self.seconds > ALONE_LIMIT {
            return refuse("lets the owner wait for too long");
        }
        Ok(())
    }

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
                if let Some(need) = self.unnoticed(noticed) {
                    return refuse(&format!("waits for {need}, which no claim checks"));
                }
            }
        }
        Ok(())
    }

    /// The first of `needs` that no claim fails for.
    fn unnoticed(&self, needs: impl IntoIterator<Item = Need>) -> Option<String> {
        needs.into_iter().find_map(|need| {
            let noticed = self.notices(&need, &mut Vec::new());
            (!noticed).then(|| match need {
                Need::Happens(pattern) => words(&pattern),
                Need::Painted(part) => format!("the painted {part}"),
                Need::Holds(fact, _) => words(&fact),
            })
        })
    }

    /// Whether a claim fails when yebisu does not bring `need`. One that itself
    /// waits for it, or for something that only a claim waiting for it notices
    /// (`path`), would stay open with it.
    fn notices(&self, need: &Need, path: &mut Vec<Need>) -> bool {
        path.push(need.clone());
        let noticed = self.claims.iter().any(|claim| {
            let mut noticing = claim.checks.iter().filter(|check| check.notices(need));
            noticing.any(|check| {
                let waits = check.all().into_iter().flat_map(Check::waits_for);
                let mut waits = waits.flat_map(crate::checks::Pattern::needs);
                self.can_fail(claim, path)
                    && waits.all(|other| !path.contains(&other) && self.notices(&other, path))
            })
        });
        path.pop();
        noticed
    }

    /// Whether the conditions of `claim` rest on nothing of `path`, and each
    /// that yebisu could spoil is noticed.
    fn can_fail(&self, claim: &Claim, path: &mut Vec<Need>) -> bool {
        let mut needs = claim.only_if.iter().filter_map(Check::needs).flatten();
        needs.all(|other| !path.contains(&other) && self.notices(&other, path))
    }

    /// Conditions are for the hand, iPadOS and the practice host.
    fn validate_conditions(&self, claim: &Claim) -> std::result::Result<(), String> {
        for check in &claim.only_if {
            let Some(needs) = check.needs() else {
                return Err(format!("has the condition {}, which is none", words(check)));
            };
            // Another claim that asks for the very same is open or wrong with it.
            let mut path = needs.clone();
            let asked = self.claims.iter().any(|other| {
                !std::ptr::eq(other, claim)
                    && other.checks.contains(check)
                    && self.can_fail(other, &mut path)
            });
            if asked {
                continue;
            }
            if let Some(need) = self.unnoticed(needs) {
                return Err(format!(
                    "rests on {need}: when yebisu fails to bring that, no claim says so"
                ));
            }
        }
        for check in claim.every_check() {
            let given = check
                .waits_for()
                .into_iter()
                .flat_map(crate::checks::Pattern::needs);
            if let Some(need) = self.unnoticed(given) {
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
}

impl Check {
    /// Whether it only says what the hand or iPadOS did.
    fn is_about_the_hand(&self) -> bool {
        match self {
            Self::Seen { what, .. } => what.is_start() || what.is_outside(),
            Self::Follows { then, .. } => then.is_outside(),
            Self::HardwareTyping { .. }
            | Self::ModifierFirst { .. }
            | Self::MiddleClause { .. } => true,
            _ => false,
        }
    }

    fn is_noted(&self) -> bool {
        self.all()
            .iter()
            .any(|check| matches!(check, Self::Noted { .. }))
    }
}
