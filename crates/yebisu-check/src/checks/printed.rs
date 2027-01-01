//! A text that a practice host printed to be touched or selected, as the cells it
//! has on the screen. They come from the text and the width of its pane, never from
//! what yebisu says.
use super::Seen;
use crate::event::{Cells, Event, Spot, Stamped};

pub(super) mod grid;

/// Where the block was printed last before the event at `before`.
pub(super) fn spot<'a>(seen: &Seen<'a>, before: usize) -> Option<&'a Spot> {
    let all = seen.before.iter().chain(&seen.events[..before]);
    last_of(all.rev())
}

fn last_of<'a>(mut events: impl Iterator<Item = &'a Stamped>) -> Option<&'a Spot> {
    events.find_map(|event| printed(&event.event))
}

/// The place that `event` tells.
pub(super) fn printed(event: &Event) -> Option<&Spot> {
    match event {
        Event::Host {
            did,
            spot: Some(spot),
            ..
        } if did == "block" => Some(spot),
        _ => None,
    }
}

/// The cells of every `part` in the text that lies at `spot`; none when the record
/// does not say which text that is, or the part is not in it.
pub fn cells_of(spot: &Spot, part: &str) -> Vec<Vec<Cells>> {
    let Some(text) = spot.text.as_deref().filter(|_| !part.is_empty()) else {
        return Vec::new();
    };
    // Every character with its row, and the breaks of the text's own lines.
    let mut glyphs: Vec<(u16, u16, u16)> = Vec::new();
    let mut line = String::new();
    let mut starts: Vec<usize> = Vec::new();
    let rows = grid::rows(text, spot.columns);
    let count = rows.len();
    for (index, row) in rows.iter().enumerate() {
        for glyph in &row.glyphs {
            starts.push(line.len());
            line.push_str(&glyph.text);
            let row = spot.row.saturating_add(index as u16);
            glyphs.push((row, spot.column + glyph.column, spot.column + glyph.last()));
        }
        if !row.wrapped && index + 1 < count {
            starts.push(line.len());
            line.push('\n');
            glyphs.push((u16::MAX, 0, 0));
        }
    }
    let found = line
        .match_indices(part)
        .map(|(at, _)| (at, at + part.len()));
    found
        .map(|(from, to)| {
            let mut cells: Vec<Cells> = Vec::new();
            let inside = starts.iter().zip(&glyphs);
            let inside =
                inside.filter(|(at, (row, ..))| (from..to).contains(*at) && *row != u16::MAX);
            for (_, (row, first, last)) in inside {
                match cells.last_mut() {
                    Some(run) if run.0 == *row => run.2 = *last,
                    _ => cells.push(Cells(*row, *first, *last)),
                }
            }
            cells
        })
        .collect()
}
