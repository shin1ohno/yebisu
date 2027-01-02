//! What a gesture leaves for a later one: an answer, a fact at a moment, whether an
//! item passed.
use super::{ClaimProgress, Session};
use crate::{
    catalog::{Claim, Gesture, Keep, Keepable},
    checks::{Check, Fact, Moment, Seen, Verdict, fact_before, words},
    event::{Event, Stamped},
    result::{ClaimResult, Status},
};
use serde_json::{Value, json};

/// What is kept of an item that the gesture decided nothing about.
const OPEN: &str = "open";

impl Session {
    /// Takes what the attempt that ends now leaves in the place of what an earlier
    /// one of this gesture did. As with the results an attempt that decided nothing takes
    /// nothing back, and one that was skipped (not `done`) leaves what it had shown.
    pub(super) fn keep(&mut self, progress: &[ClaimProgress], done: bool) {
        let Some(gesture) = self.gesture().filter(|_| self.void.is_none()) else {
            return;
        };
        let seen = self.seen(gesture);
        let keeps = gesture.keeps.iter();
        let new: Vec<Moment> = keeps
            .filter_map(|keep| {
                let new = moment(gesture, keep, &seen, progress)?;
                let open = matches!(keep.what, Keepable::Item(_)) && new.value == json!(OPEN);
                let known = self.kept.iter().any(|old| old.name == new.name);
                // How the gesture left it says nothing where the hand did not come to it.
                let left = matches!(keep.what, Keepable::Fact(_)) && keep.at.is_none();
                (!open || done && !known)
                    .then_some(new)
                    .filter(|_| done || !left)
            })
            .collect();
        self.kept
            .retain(|old| !new.iter().any(|new| new.name == old.name));
        self.kept.extend(new);
    }

    /// The earlier gesture without which this one can settle nothing: every claim of it
    /// asks for something that that one did not leave.
    pub fn waits_for(&self, gesture: &Gesture) -> Option<&Gesture> {
        let missing: Option<Vec<(&str, String)>> = gesture
            .claims
            .iter()
            .map(|claim| self.not_left(claim))
            .collect();
        let name = missing?.first()?.0.rsplit_once('/')?.0;
        self.catalog.gestures.iter().find(|one| one.id == name)
    }

    /// What `claim` asks for and no gesture left, with the condition in words.
    pub(super) fn not_left<'a>(&self, claim: &'a Claim) -> Option<(&'a str, String)> {
        let began = [Stamped {
            ms: 0,
            seq: 0,
            event: Event::Gesture {
                id: String::new(),
                attempt: 1,
            },
        }];
        let seen = Seen::new(&began, 0).after(&self.kept);
        claim.only_if.iter().find_map(|check| match check {
            Check::Is {
                fact: Fact::Kept(name),
                given,
                ..
            } if given.is_start() && check.judge(&seen) != Verdict::Pass => {
                Some((name.as_str(), words(check)))
            }
            _ => None,
        })
    }

    /// Passes over the gestures ahead that wait for one which was skipped or came out
    /// otherwise: the hand would do them for nothing. They can be done again later.
    pub(super) fn pass_over(&mut self) {
        let last = self.next_seq.saturating_sub(1);
        while let Some(gesture) = self.catalog.gestures.get(self.index)
            && self.waits_for(gesture).is_some()
        {
            let results = gesture.claims.iter().map(|claim| ClaimResult {
                items: claim.items.clone(),
                gesture: gesture.id.clone(),
                instead_of: claim.instead_of.clone(),
                attempt: 1,
                say: claim.say.clone(),
                source: claim.source,
                status: Status::NotObserved,
                why: self
                    .not_left(claim)
                    .map(|(_, condition)| format!("not given: {condition}"))
                    .unwrap_or_default(),
                at: Vec::new(),
                events: (last, last),
                ms: self.ms,
                notes: Vec::new(),
            });
            let results: Vec<ClaimResult> = results.collect();
            self.results.extend(results);
            self.index += 1;
        }
    }

    /// The event recorded last may end what was kept.
    pub(super) fn forget(&mut self) {
        if self.kept.iter().all(|moment| moment.until.is_none()) {
            return;
        }
        let last = Seen::new(&self.record, self.record.len().saturating_sub(1));
        self.kept.retain(|moment| {
            let until = moment.until.as_ref();
            until.is_none_or(|until| last.first(until).is_none())
        });
    }
}

fn moment(
    gesture: &Gesture,
    keep: &Keep,
    seen: &Seen<'_>,
    progress: &[ClaimProgress],
) -> Option<Moment> {
    let (value, from): (Value, usize) = match &keep.what {
        Keepable::Fact(fact) => {
            let at = match &keep.at {
                Some(at) => seen.hits(at).last().copied()?,
                None => seen.events.len(),
            };
            (fact_before(seen, fact, at)?, at)
        }
        Keepable::Question(question) => {
            let answer = crate::checks::answered(seen, question)?;
            let at = seen
                .events
                .iter()
                .position(|event| event.seq == answer.seq)?;
            match &answer.event {
                Event::Answer { choice, .. } => (json!(choice), at),
                _ => return None,
            }
        }
        Keepable::Item(item) => {
            let claims = gesture.claims.iter().zip(progress);
            let mine = claims.filter(|(claim, _)| claim.items.contains(item));
            let verdict = Verdict::all(mine.map(|(_, progress)| progress.verdict.clone()));
            let stands = match verdict {
                Verdict::Pass => "pass",
                Verdict::Fail { .. } => "fail",
                Verdict::Pending | Verdict::Undecided { .. } => OPEN,
            };
            (json!(stands), seen.events.len())
        }
    };
    let over = keep.until.as_ref().is_some_and(|until| {
        let mut ends = seen.hits(until).into_iter();
        ends.any(|end| end >= from)
    });
    (!over).then(|| Moment {
        name: format!("{}/{}", gesture.id, keep.name),
        value,
        until: keep.until.clone(),
    })
}
