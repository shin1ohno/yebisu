//! What belongs to no single gesture: input that nobody asked for, input from
//! before the owner's turn, and the state the next gesture starts from.
use crate::{
    catalog::Gesture,
    checks::{Seen, Verdict, stream},
    event::{Event, Stamped},
};
use std::collections::BTreeSet;

/// Everything typed, marked, confirmed and received, one text a line.
pub(super) fn texts_of(events: &[Stamped]) -> String {
    let mut texts = stream::line(events, true);
    for event in events {
        if let Event::Mark { text, .. } | Event::Commit { text, .. } = &event.event {
            texts.push('\n');
            texts.push_str(text);
        }
    }
    texts
}

/// Input that no check of the gesture judges, unless the gesture says its
/// input is free.
pub(super) fn stray(gesture: &Gesture, seen: &Seen<'_>) -> Option<Verdict> {
    if gesture.free_input {
        return None;
    }
    let checks = || gesture.claims.iter().flat_map(|claim| &claim.checks);
    let stray: Vec<Stamped> = seen
        .events
        .iter()
        .enumerate()
        .filter(|(index, event)| {
            matches!(event.event, Event::Received { .. })
                && !checks().any(|check| check.covers(seen, *index))
        })
        .map(|(_, event)| event.clone())
        .collect();
    (!stray.is_empty()).then(|| {
        Verdict::fail(
            format!(
                "a host received {:?}, which nobody was asked to type",
                stream::line(&stray, true)
            ),
            stray.iter().map(|event| event.seq),
        )
    })
}

/// Input that arrived while the app still arranged the gesture
/// ([`Session::hand_over`]).
pub(super) fn early(seen: &Seen<'_>) -> Option<Verdict> {
    let at: Vec<u64> = seen
        .before
        .iter()
        .filter(|event| event.event.is_input())
        .map(|event| event.seq)
        .collect();
    (!at.is_empty()).then(|| {
        Verdict::fail(
            format!(
                "a host received {:?} before the owner's turn",
                stream::line(seen.before, true)
            ),
            at,
        )
    })
}

/// The last event of every fact, in order: the state the next gesture starts
/// from, without the history that led to it. What was known before events were
/// lost may have changed among them, so it is not known any more.
pub(super) fn state_of(record: Vec<Stamped>) -> Vec<Stamped> {
    let mut known = BTreeSet::new();
    let mut kept: Vec<Stamped> = record
        .into_iter()
        .rev()
        .take_while(|event| !matches!(event.event, Event::Lost { .. }))
        .filter(|event| event.event.fact_key().is_some_and(|key| known.insert(key)))
        .collect();
    kept.reverse();
    kept
}
