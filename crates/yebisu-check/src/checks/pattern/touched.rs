//! Contacts by what they touched: the part that was painted there last.
use super::Pattern;
use crate::{
    checks::Seen,
    event::{Event, Over, Rect, TouchPhase},
};
use std::collections::BTreeMap;

/// Parts that are the terminal's own picture: a finger on one of them is on the
/// terminal.
const IN_THE_TERMINAL: &[&str] = &[
    // keep-sorted start
    "caret",
    "clause",
    "composition",
    "highlight",
    "underline",
    // keep-sorted end
];

/// Whether `name` is meant by `wanted`, which may end in `*`.
pub(super) fn named(wanted: &str, name: &str) -> bool {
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
}

impl<'a> Ground<'a> {
    fn take(&mut self, event: &'a Event) {
        match event {
            Event::Drawn {
                part,
                rect,
                covered,
                ..
            } => {
                match rect.filter(|_| !covered) {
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
            _ => {}
        }
    }

    fn holds(&self, part: &str, event: &Event) -> bool {
        let Event::Touch { x, y, cell, on, .. } = event else {
            return false;
        };
        if *on == Some(Over::Card) {
            return part == "card";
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
}

pub(super) fn hits(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    let Pattern::Touched {
        pointer,
        phase,
        on,
        ended_on,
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
        let place = match ended_on {
            Some(part) => {
                *now == TouchPhase::Ended && began_there && ground.holds(part, &stamped.event)
            }
            None => there,
        };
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
