//! Contacts by how they moved and how soon one followed another.
use super::{Pattern, hits as all, touched};
use crate::{
    checks::Seen,
    event::{Event, Pointer, TouchPhase},
};

/// The distance of two points.
fn apart((x, y): (f32, f32), (to_x, to_y): (f32, f32)) -> f32 {
    (to_x - x).hypot(to_y - y)
}

fn place(event: &Event) -> Option<(TouchPhase, Pointer, (f32, f32))> {
    match event {
        Event::Touch {
            phase,
            pointer,
            x,
            y,
            ..
        } if !event.is_off_the_app() => Some((*phase, *pointer, (*x, *y))),
        _ => None,
    }
}

pub(super) fn dragged(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    let Pattern::Dragged {
        pointer,
        on,
        at_least,
        at_most,
        within,
    } = pattern
    else {
        return Vec::new();
    };
    let began = Pattern::Touched {
        pointer: *pointer,
        phase: Some(TouchPhase::Began),
        on: on.clone(),
        ended_on: None,
        ended_off: None,
        within: None,
        button: None,
    };
    let begins = touched::hits(seen, &began);
    let far_enough = |begin: usize| {
        let first = seen.events.get(begin)?;
        let (_, by, from) = place(&first.event)?;
        let mut reached = None;
        for (index, event) in seen.events.iter().enumerate().skip(begin + 1) {
            let Some((phase, _, at)) = place(&event.event).filter(|(_, other, _)| *other == by)
            else {
                continue;
            };
            let way = apart(from, at);
            match phase {
                TouchPhase::Began => return None,
                _ if at_most.is_some_and(|most| way > most) => return None,
                _ if reached.is_none() && way >= *at_least => {
                    let soon = within.is_none_or(|within| event.ms <= first.ms + within);
                    reached = soon.then_some(index);
                    reached?;
                }
                _ => {}
            }
            let over = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
            // How far it goes at most is known only when it is over.
            if over || at_most.is_none() && reached.is_some() {
                return reached;
            }
        }
        None
    };
    begins.into_iter().filter_map(far_enough).collect()
}

pub(super) fn twice(seen: &Seen<'_>, of: &Pattern, within: u64, near: f32) -> Vec<usize> {
    let contacts: Vec<(usize, u64, (f32, f32))> = all(seen, of)
        .into_iter()
        .filter_map(|hit| {
            let event = seen.events.get(hit)?;
            Some((hit, event.ms, place(&event.event)?.2))
        })
        .collect();
    let mut found = Vec::new();
    let mut first: Option<(u64, (f32, f32))> = None;
    for (hit, ms, at) in contacts {
        match first {
            Some((since, from)) if ms <= since + within && apart(from, at) <= near => {
                found.push(hit);
                // A third one begins anew.
                first = None;
            }
            _ => first = Some((ms, at)),
        }
    }
    found
}
