//! Attempts that nothing is wrong with and that can no longer be settled. Without
//! a word about them the owner would wait for a gesture that never closes.
use super::{Session, Standing, away::LEFT};
use crate::{
    catalog::{Claim, Question},
    checks::{Check, Verdict, What, is_asked, is_over},
    event::Event,
};

/// Why the owner has to repeat the gesture or go on without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsettled {
    /// The app left the screen in the middle, and marked text went with that.
    Left,
    /// The owner did not see what a question asks about.
    Unseen,
    /// What a question asks about is over, and it was not answered.
    Missed,
    /// The owner did it all, and the record has nothing of it.
    Nothing,
    /// The owner did it all, and so the record says. Only an answer is missing.
    Unanswered,
    /// A cycle is over, and the record has nothing of some of its rounds.
    Rounds,
}

impl Session {
    /// `None` while the gesture may still pass, and when it failed: `standing` is
    /// the one it was judged to have now.
    pub fn unsettled(&self, standing: &Standing) -> Option<Unsettled> {
        let gesture = self.gesture()?;
        if *standing != Standing::Open {
            return None;
        }
        let mut open = self.progress().into_iter().map(|claim| claim.verdict);
        if open.any(|one| matches!(one, Verdict::Undecided { why, .. } if why == LEFT)) {
            return Some(Unsettled::Left);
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
        if self.has_lost_rounds() {
            return Some(Unsettled::Rounds);
        }
        if self.asked_round().is_some() {
            // The card asks for the next one.
            return None;
        }
        // What the hand does after it said so is another try.
        let last = self.record[self.start..].iter().rev();
        last.map(|event| &event.event)
            .find(|event| !event.is_passive() || **event == Event::NothingHappened)
            .filter(|event| **event == Event::NothingHappened)?;
        // An owner who is sent back although it is all there does it in vain.
        let only_answers = gesture.claims.iter().all(|claim| {
            let mut open = claim.every_check();
            open.all(|check| {
                check.judge(&seen) == Verdict::Pass
                    || unsure(check).is_some_and(|(id, _)| {
                        let question = gesture.questions.iter().find(|one| one.id == id);
                        question.is_some_and(|question| is_asked(&seen, question))
                    })
            })
        });
        Some(if only_answers {
            Unsettled::Unanswered
        } else {
            Unsettled::Nothing
        })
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
