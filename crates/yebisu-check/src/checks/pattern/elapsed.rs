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
/// the record says; only the wall clock of the lifecycle events says how long at
/// most, also when the trip lies between two other events.
fn between(seen: &Seen<'_>, begin: usize, end: usize) -> (u64, Option<u64>) {
    let Some(events) = seen.events.get(begin..=end) else {
        return (0, None);
    };
    let (Some(first), Some(last)) = (events.first(), events.last()) else {
        return (0, None);
    };
    let recorded = last.ms.saturating_sub(first.ms);
    let trip: Vec<(u64, Option<u64>)> = events
        .iter()
        .filter_map(|event| match event.event {
            Event::Lifecycle { utc, .. } => Some((event.ms, utc)),
            _ => None,
        })
        .collect();
    let (Some((left, from)), Some((back, to)), 2..) = (trip.first(), trip.last(), trip.len())
    else {
        return (recorded, Some(recorded));
    };
    match (from, to) {
        (Some(from), Some(to)) => {
            let slept = to.saturating_sub(*from).saturating_sub(back - left);
            (recorded + slept, Some(recorded + slept))
        }
        _ => (recorded, None),
    }
}
