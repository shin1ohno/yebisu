//! The round of a motion that the card names in a word.
use super::Standing;
use crate::{
    catalog::cycle::Ask,
    checks::{LOST_MS, Seen},
};

/// Where the hand did something else in the round of `ask`, or the same once more.
pub(super) fn slipped(part: &Seen<'_>, ask: &Ask) -> Option<usize> {
    let hand = part.first(&ask.hand);
    let slips = ask.slip.as_ref().map(|slip| part.hits(slip));
    let mut slips = slips.into_iter().flatten();
    slips.find(|slip| Some(*slip) != hand)
}

/// The same for a motion that the card names.
pub(super) fn asked_for(part: &Seen<'_>, now: u64, ask: &Ask) -> (Standing, bool, bool) {
    let hand = part.first(&ask.hand);
    let done = part.hits(&ask.done);
    let done = |from: usize| done.iter().copied().find(|done| *done >= from);
    let rested = |index: usize, ms: u64| {
        let event = part.events.get(index);
        event.is_some_and(|event| now >= event.ms.saturating_add(ms))
    };
    if let Some(slip) = slipped(part, ask) {
        let first = hand.filter(|hand| *hand < slip);
        if let Some(first) = first.filter(|first| done(*first).is_none_or(|done| done > slip)) {
            let why = "nothing came of it before the hand did it again".to_owned();
            let at = vec![part.seq(first), part.seq(slip)];
            return (Standing::Wrong { why, at }, rested(slip, LOST_MS), true);
        }
        let through = done(slip).is_some_and(|done| rested(done, ask.rest_ms));
        let why = "the hand did it twice, or in another way";
        return (
            Standing::Spoiled(why),
            through || rested(slip, LOST_MS),
            false,
        );
    }
    let Some(hand) = hand else {
        return (Standing::Open, false, false);
    };
    if done(hand).is_some_and(|done| rested(done, ask.rest_ms)) {
        (Standing::Clean, true, true)
    } else {
        (Standing::Open, false, true)
    }
}
