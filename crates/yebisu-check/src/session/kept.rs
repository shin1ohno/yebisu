//! What a gesture leaves for a later one: an answer, a fact at a moment, whether an
//! item passed.
use super::{ClaimProgress, Session};
use crate::{
    catalog::{Gesture, Keep, Keepable},
    checks::{Moment, Seen, Verdict, fact_before},
};
use serde_json::{Value, json};

impl Session {
    /// Takes what the attempt that ends now leaves in the place of what an earlier
    /// one of this gesture did.
    pub(super) fn keep(&mut self, progress: &[ClaimProgress], done: bool) {
        let Some(gesture) = self.gesture() else {
            return;
        };
        let new: Vec<Moment> = if done && self.void.is_none() {
            let seen = self.seen(gesture);
            let keeps = gesture.keeps.iter();
            keeps
                .filter_map(|keep| moment(gesture, keep, &seen, progress))
                .collect()
        } else {
            Vec::new()
        };
        let mine = format!("{}/", gesture.id);
        self.kept.retain(|moment| !moment.name.starts_with(&mine));
        self.kept.extend(new);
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
                crate::event::Event::Answer { choice, .. } => (json!(choice), at),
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
                Verdict::Pending | Verdict::Undecided { .. } => "open",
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
