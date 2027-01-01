//! Attempts that nothing is wrong with and that can no longer be settled. Without
//! a word about them the owner would wait for a gesture that never closes.
use super::{Session, Standing};
use crate::{
    catalog::{Claim, Question},
    checks::{Check, What, is_over},
    event::Event,
};

/// Why the owner has to repeat the gesture or go on without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsettled {
    /// The owner did not see what a question asks about.
    Unseen,
    /// What a question asks about is over, and it was not answered.
    Missed,
    /// The owner did it all, and the record has nothing of it.
    Nothing,
}

impl Session {
    /// `None` while the gesture may still pass, and when it failed: `standing` is
    /// the one it was judged to have now.
    pub fn unsettled(&self, standing: &Standing) -> Option<Unsettled> {
        let gesture = self.gesture()?;
        if *standing != Standing::Open {
            return None;
        }
        let asked = gesture.claims.iter().flat_map(Claim::every_check);
        let unseen = asked.filter_map(unsure).any(|(question, unsure)| {
            self.answered(question)
                .is_some_and(|choice| unsure.iter().any(|one| one == choice))
        });
        if unseen {
            return Some(Unsettled::Unseen);
        }
        let seen = self.seen(gesture);
        let missed =
            |question: &Question| is_over(&seen, question) && self.answered(&question.id).is_none();
        if gesture.questions.iter().any(missed) {
            return Some(Unsettled::Missed);
        }
        // What the hand does after it said so is another try.
        let last = self.record[self.start..].iter().rev();
        last.map(|event| &event.event)
            .find(|event| !event.is_passive() || **event == Event::NothingHappened)
            .is_some_and(|event| *event == Event::NothingHappened)
            .then_some(Unsettled::Nothing)
    }

    /// The answer of the owner that counts for this question now.
    pub fn answered(&self, question: &str) -> Option<&str> {
        let seen = self.seen(self.gesture()?);
        crate::checks::answered(&seen, question).and_then(|stamped| match &stamped.event {
            Event::Answer { choice, .. } => Some(choice.as_str()),
            _ => None,
        })
    }
}

/// The question a check reads, with the answers that leave it open.
fn unsure(check: &Check) -> Option<(&str, &[String])> {
    match check {
        Check::Answer {
            question, unsure, ..
        }
        | Check::Noted {
            what: What::Question(question),
            unsure,
            ..
        } => Some((question, unsure)),
        _ => None,
    }
}
