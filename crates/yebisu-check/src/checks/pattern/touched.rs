//! Contacts by what they touched: the part that was painted there last.
use super::Pattern;
use crate::{
    checks::{Seen, printed},
    event::{Event, Over, Rect, Spot, TouchPhase},
};
use std::collections::BTreeMap;

/// Parts that are the terminal's own picture: a finger on one of them is on the
/// terminal.
const IN_THE_TERMINAL: &[&str] = &[
    // keep-sorted start
    "caret",
    "clause",
    "composition",
    "copy_cursor",
    "find.match",
    "find.matches",
    "highlight",
    "underline",
    // keep-sorted end
];

/// Whether `name` is meant by `wanted`, which may end in `*`.
pub(in crate::checks) fn named(wanted: &str, name: &str) -> bool {
    match wanted.strip_suffix('*') {
        Some(beginning) => name.starts_with(beginning),
        None => wanted == name,
    }
}

/// What is on the screen while the record is read.
#[derive(Default)]
struct Ground<'a> {
    parts: BTreeMap<&'a str, Rect>,
    terminal: Rect,
    /// The panes by id, for records whose touches name no cell.
    panes: BTreeMap<String, Rect>,
    /// What a practice host printed last.
    printed: Option<&'a Spot>,
}

impl<'a> Ground<'a> {
    fn take(&mut self, event: &'a Event) {
        match event {
            Event::Drawn { part, .. } => {
                match event.visible() {
                    Some(rect) => self.parts.insert(part, rect),
                    None => self.parts.remove(part.as_str()),
                };
            }
            Event::Geometry { terminal, .. } => self.terminal = *terminal,
            Event::Screen { key, value } if key == "layout.panes" => {
                let panes = value.as_array().into_iter().flatten();
                self.panes = panes
                    .filter_map(|pane| {
                        let id = pane["id"].as_str()?.to_owned();
                        Some((id, serde_json::from_value(pane["rect"].clone()).ok()?))
                    })
                    .collect();
            }
            Event::Host { .. } => self.printed = printed::printed(event).or(self.printed),
            _ => {}
        }
    }

    /// Whether the cell under the contact is one of `text` in what was printed.
    fn on_text(&self, text: &str, event: &Event) -> bool {
        let Event::Touch {
            cell: Some(cell), ..
        } = event
        else {
            return false;
        };
        let spot = self.printed.filter(|spot| spot.pane == cell.pane);
        let places = spot.map(|spot| printed::cells_of(spot, text));
        places
            .into_iter()
            .flatten()
            .flatten()
            .any(|cells| cells.0 == cell.row && (cells.1..=cells.2).contains(&cell.column))
    }

    fn holds(&self, part: &str, event: &Event) -> bool {
        let Event::Touch { x, y, cell, on, .. } = event else {
            return false;
        };
        if *on == Some(Over::Card) {
            return part == "card";
        }
        if let Some(text) = part.strip_prefix("text:") {
            return self.on_text(text, event);
        }
        let inside = |rect: &Rect| rect.contains(*x, *y);
        // What lies in front of the terminal takes the finger.
        let in_front = || {
            let mut parts = self.parts.iter();
            parts.any(|(name, rect)| !IN_THE_TERMINAL.contains(name) && inside(rect))
        };
        match part.strip_prefix("pane:") {
            Some(id) => match cell {
                Some(cell) => cell.pane == id,
                None => self.panes.get(id).is_some_and(inside) && !in_front(),
            },
            None if part == "terminal" => cell.is_some() || (inside(&self.terminal) && !in_front()),
            None => {
                let mut parts = self.parts.iter();
                parts.any(|(name, rect)| named(part, name) && inside(rect))
            }
        }
    }

    /// Whether the contact lay near the middle of the part it is on.
    fn is_in_the_middle(&self, part: &str, near: f32, event: &Event) -> bool {
        let Event::Touch { x, y, .. } = event else {
            return false;
        };
        let mut parts = self.parts.iter();
        parts.any(|(name, rect)| {
            let (beside, above) = (
                (x - rect.x - rect.w / 2.0).abs(),
                (y - rect.y - rect.h / 2.0).abs(),
            );
            named(part, name)
                && rect.contains(*x, *y)
                && beside <= near.min(rect.w / 4.0)
                && above <= near
        })
    }

    /// The names of the parts under the contact that `wanted` means.
    fn under(&self, wanted: &str, event: &Event) -> Vec<&'a str> {
        let Event::Touch { x, y, .. } = event else {
            return Vec::new();
        };
        let parts = self.parts.iter();
        parts
            .filter(|(name, rect)| named(wanted, name) && rect.contains(*x, *y))
            .map(|(name, _)| *name)
            .collect()
    }
}

/// The parts like `wanted` that lay under the contact at `index`.
pub(in crate::checks) fn under<'a>(seen: &Seen<'a>, wanted: &str, index: usize) -> Vec<&'a str> {
    let mut ground = Ground::default();
    for event in seen.before.iter().chain(&seen.events[..=index]) {
        ground.take(&event.event);
    }
    let event = seen.events.get(index);
    event.map_or_else(Vec::new, |event| ground.under(wanted, &event.event))
}

pub(super) fn hits(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    let Pattern::Touched {
        pointer,
        phase,
        on,
        ended_on,
        ended_off,
        within,
        button,
    } = pattern
    else {
        return Vec::new();
    };
    let mut ground = Ground::default();
    for event in seen.before {
        ground.take(&event.event);
    }
    let mut began_there = false;
    let mut found = Vec::new();
    for (index, stamped) in seen.events.iter().enumerate() {
        ground.take(&stamped.event);
        let Event::Touch {
            phase: now,
            pointer: by,
            button: pressed,
            on: over,
            ..
        } = &stamped.event
        else {
            continue;
        };
        let there = on
            .as_deref()
            .is_none_or(|part| ground.holds(part, &stamped.event));
        if *now == TouchPhase::Began {
            began_there = there;
        }
        let ended = |part: &String| ground.holds(part, &stamped.event);
        let place = if ended_on.is_some() || ended_off.is_some() {
            *now == TouchPhase::Ended
                && began_there
                && ended_on.as_ref().is_none_or(ended)
                && !ended_off.as_ref().is_some_and(ended)
        } else {
            there
        };
        let part = ended_on.as_ref().or(on.as_ref());
        let place = place
            && within.is_none_or(|near| {
                part.is_some_and(|part| ground.is_in_the_middle(part, near, &stamped.event))
            });
        let asked = phase.map_or(*now != TouchPhase::Hover, |phase| phase == *now)
            && (over.is_none() || on.as_deref() == Some("card"));
        if asked
            && place
            && pointer.is_none_or(|pointer| pointer == *by)
            && button.is_none_or(|button| Some(button) == *pressed)
        {
            found.push(index);
        }
    }
    found
}
