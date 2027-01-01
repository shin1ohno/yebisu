//! How long something lasted: the distance of two events.
use super::{Pattern, hits as all};
use crate::{checks::Seen, event::Event};

pub(super) fn hits(
    seen: &Seen<'_>,
    from: &Pattern,
    to: &Pattern,
    at_least: Option<u64>,
    at_most: Option<u64>,
) -> Vec<usize> {
    let begins = all(seen, from);
    let mut ends = all(seen, to);
    ends.retain(|end| {
        let begin = begins.iter().rev().find(|begin| *begin < end);
        begin.is_some_and(|begin| {
            let (shortest, longest) = between(seen, *begin, *end);
            at_least.is_none_or(|least| shortest >= least)
                && at_most.is_none_or(|most| longest.is_some_and(|longest| longest <= most))
        })
    });
    ends
}

/// The least and the greatest time that can have passed. The record's clock
/// stands still while the iPad sleeps, so a trip away was at least as long as
/// the record says; only the wall clock says how long at most.
fn between(seen: &Seen<'_>, begin: usize, end: usize) -> (u64, Option<u64>) {
    let (Some(begin), Some(end)) = (seen.events.get(begin), seen.events.get(end)) else {
        return (0, None);
    };
    let recorded = end.ms.saturating_sub(begin.ms);
    match (&begin.event, &end.event) {
        (Event::Lifecycle { utc: a, .. }, Event::Lifecycle { utc: b, .. }) => match (a, b) {
            (Some(a), Some(b)) => {
                let took = b.saturating_sub(*a).max(recorded);
                (took, Some(took))
            }
            _ => (recorded, None),
        },
        _ => (recorded, Some(recorded)),
    }
}
