//! The software keyboard against the window it lies in. UIKit reports the two halves
//! of a split one and a whole undocked one alike, so how wide it is and how far up it
//! lies says more than its name.
use super::{Pattern, plain};
use crate::{checks::Seen, event::Event};

/// Its edges may be a rounding error away from the window's.
const EDGE: f32 = 1.0;

pub(super) fn hits(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    let Pattern::Keyboard {
        wide,
        raised_over,
        raised_up_to,
        high,
        ..
    } = pattern
    else {
        return Vec::new();
    };
    let size = |event: &Event| match event {
        Event::Geometry { width, height, .. } => Some((*width, *height)),
        _ => None,
    };
    let mut window = seen
        .before
        .iter()
        .rev()
        .find_map(|event| size(&event.event));
    let about_its_place = wide.is_some() || raised_over.is_some() || raised_up_to.is_some();
    let mut found = Vec::new();
    for (index, event) in seen.events.iter().enumerate() {
        window = size(&event.event).or(window);
        if !plain::is(pattern, &event.event, seen.is_guessing()) {
            continue;
        }
        let Event::Keyboard { frame, .. } = &event.event else {
            continue;
        };
        if high.is_some_and(|high| frame.h < high) {
            continue;
        }
        let there = match window {
            _ if !about_its_place => true,
            Some((width, height)) if !frame.is_empty() => {
                let raised = height - frame.bottom();
                let spans = frame.x <= EDGE && frame.right() >= width - EDGE;
                wide.is_none_or(|wide| wide == spans)
                    && raised_over.is_none_or(|least| raised > least)
                    && raised_up_to.is_none_or(|most| raised <= most)
            }
            _ => false,
        };
        if there {
            found.push(index);
        }
    }
    found
}
