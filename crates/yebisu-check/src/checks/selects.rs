//! What a drag over a printed text selected. The expected cells and text come
//! from the text and the two touched cells alone, never from what yebisu says it
//! selected.
use super::{
    Fact, Lack, Lines, Seen, Verdict,
    facts::before,
    printed::{
        grid::{self, Row},
        spot,
    },
    stream::JUST_NOW_MS,
};
use crate::event::{Cell, Cells, Event, Pointer, Spot, TouchPhase};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// The drag that made the last selection.
struct Drag<'a> {
    /// Position and number of its first event.
    began: usize,
    seq: u64,
    from: &'a Cell,
    to: &'a Cell,
}

fn is_selected(event: &Event) -> bool {
    matches!(event, Event::Selection { text: Some(_), .. })
}

fn drag<'a>(seen: &Seen<'a>, wanted: Pointer) -> Option<Drag<'a>> {
    let selected = seen.events.iter().rposition(|e| is_selected(&e.event));
    let mut found = None;
    let mut open: Option<(usize, u64, &Cell)> = None;
    for (index, event) in seen.events.iter().enumerate() {
        let Event::Touch {
            phase,
            pointer,
            cell,
            ..
        } = &event.event
        else {
            continue;
        };
        match phase {
            TouchPhase::Began => {
                open = cell
                    .as_ref()
                    .filter(|_| *pointer == wanted && !event.event.is_off_the_app())
                    .map(|cell| (index, event.seq, cell));
            }
            TouchPhase::Ended => {
                // A tap after the selection is not what made it.
                if let (Some((began, seq, from)), Some(to)) = (open.take(), cell)
                    && selected.is_none_or(|selected| began < selected)
                {
                    found = Some(Drag {
                        began,
                        seq,
                        from,
                        to,
                    });
                }
            }
            TouchPhase::Cancelled => open = None,
            TouchPhase::Moved | TouchPhase::Hover => {}
        }
    }
    found
}

/// A finger that moves sooner than this scrolls, and one that lifts sooner taps.
const HOLD_MS: u64 = 500;

/// Whether the contact at `began` was none that selects, and nothing was selected: a
/// finger that did not rest before it moved, or a click. That is the hand's slip.
pub(super) fn is_a_slip(seen: &Seen<'_>, began: usize, by: Pointer) -> bool {
    let Some(first) = seen.events.get(began) else {
        return false;
    };
    let mut moved = None;
    let mut ended = None;
    let mut selected = false;
    for event in &seen.events[began + 1..] {
        match &event.event {
            Event::Touch { phase, pointer, .. } if *pointer == by => match phase {
                TouchPhase::Began => break,
                TouchPhase::Moved => moved = moved.or(Some(event.ms)),
                TouchPhase::Ended | TouchPhase::Cancelled => ended = ended.or(Some(event.ms)),
                TouchPhase::Hover => {}
            },
            // A click marks a cell until it is over.
            Event::Selection { text, .. } => match (text, ended) {
                (Some(_), _) => selected = true,
                (None, None) => selected = false,
                (None, Some(ended)) if event.ms <= ended + JUST_NOW_MS => selected = false,
                (None, Some(_)) => {}
            },
            _ => {}
        }
    }
    let at_once = Fact::Screen("mode.select_mode".into());
    !selected
        && match by {
            Pointer::Trackpad | Pointer::Synthetic => moved.is_none(),
            Pointer::Finger | Pointer::Pencil => {
                before(seen, &at_once, began) != Some(json!(true))
                    && moved.or(ended).is_some_and(|ms| ms < first.ms + HOLD_MS)
            }
        }
}

/// What has to be selected: the columns of each row, and its text.
struct Expected {
    rows: BTreeMap<u16, Columns>,
    lines: String,
    one_line: String,
}

/// Columns of a row that have to be painted, and those that may be: behind the
/// end of a line there is nothing to see.
struct Columns {
    must: BTreeSet<u16>,
    may: BTreeSet<u16>,
}

/// The columns of the character that covers `column`.
fn glyph_at(row: &Row, column: u16) -> (u16, u16) {
    row.glyphs
        .iter()
        .find(|glyph| (glyph.column..=glyph.last()).contains(&column))
        .map_or((column, column), |glyph| (glyph.column, glyph.last()))
}

/// `None` when the drag did not stay on the block.
fn expected(block: &str, spot: &Spot, drag: &Drag<'_>) -> Option<Expected> {
    let rows = grid::rows(block, spot.columns);
    let place = |cell: &Cell| {
        let row = usize::from(cell.row.checked_sub(spot.row)?);
        let column = cell.column.checked_sub(spot.column)?;
        (row < rows.len() && column < spot.columns).then_some((row, column))
    };
    let (mut first, mut last) = (place(drag.from)?, place(drag.to)?);
    if last < first {
        std::mem::swap(&mut first, &mut last);
    }
    let mut found = Expected {
        rows: BTreeMap::new(),
        lines: String::new(),
        one_line: String::new(),
    };
    for (index, row) in rows.iter().enumerate().take(last.0 + 1).skip(first.0) {
        let left = if index == first.0 {
            glyph_at(row, first.1).0
        } else {
            0
        };
        let right = if index == last.0 {
            glyph_at(row, last.1).1
        } else {
            spot.columns - 1
        };
        let inside = row
            .glyphs
            .iter()
            .filter(|glyph| (left..=right).contains(&glyph.column));
        let text: String = inside.clone().map(|glyph| glyph.text.as_str()).collect();
        let must = inside.flat_map(|glyph| glyph.column..=glyph.last());
        let on_the_grid = |column: u16| column + spot.column;
        let columns = Columns {
            must: must.map(on_the_grid).collect(),
            may: (left..=right).map(on_the_grid).collect(),
        };
        found.rows.insert(spot.row + index as u16, columns);
        for (all, kind) in [
            (&mut found.lines, Lines::Lines),
            (&mut found.one_line, Lines::OneLine),
        ] {
            if let Some(before) = index.checked_sub(1).filter(|_| index > first.0) {
                all.push_str(kind.between(rows[before].wrapped));
            }
            all.push_str(&text);
        }
    }
    Some(found)
}

/// All of `block` as it is copied out of the pane that `spot` names.
pub(super) fn whole(block: &str, spot: &Spot, lines: Lines) -> String {
    let rows = grid::rows(block, spot.columns);
    let mut all = String::new();
    for (index, row) in rows.iter().enumerate() {
        if let Some(before) = index.checked_sub(1).and_then(|before| rows.get(before)) {
            all.push_str(lines.between(before.wrapped));
        }
        all.extend(row.glyphs.iter().map(|glyph| glyph.text.as_str()));
    }
    all
}

/// Blanks at the end of a line are not a difference.
pub(super) fn trimmed(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').map(str::trim_end).collect();
    lines.join("\n")
}

/// Why the painted cells are not the expected ones.
fn misses(expected: &Expected, painted: &[Cells]) -> Option<String> {
    let mut found: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    for Cells(row, first, last) in painted {
        found.entry(*row).or_default().extend(*first..=*last);
    }
    for (row, columns) in &expected.rows {
        let painted = found.remove(row).unwrap_or_default();
        if let Some(column) = columns.must.difference(&painted).next() {
            return Some(format!("row {row}, column {column} is not highlighted"));
        }
        if let Some(column) = painted.difference(&columns.may).next() {
            return Some(format!("row {row}, column {column} is highlighted too"));
        }
    }
    let (row, _) = found.into_iter().find(|(_, columns)| !columns.is_empty())?;
    Some(format!("row {row} is highlighted too"))
}

/// What followed the drag: the last selected text, the highlight while it was
/// selected and the last copy, each with its number.
#[derive(Default)]
struct Outcome<'a> {
    text: Option<(u64, &'a str)>,
    painted: Option<(u64, &'a [Cells])>,
    copied: Option<(u64, Option<&'a str>)>,
}

fn outcome<'a>(seen: &Seen<'a>, drag: &Drag<'_>) -> Outcome<'a> {
    let mut found = Outcome::default();
    let mut lasts = false;
    // The text may be selected although its highlight is gone.
    let mut vanished = false;
    for event in &seen.events[drag.began..] {
        match &event.event {
            Event::Selection { text, .. } => {
                lasts = text.is_some();
                if let Some(text) = text {
                    found.text = Some((event.seq, text));
                }
            }
            // Once it is copied the range may go, and its highlight goes a moment sooner.
            Event::Drawn { part, cells, .. } if part == "highlight" => {
                vanished = cells.is_empty() && found.copied.is_none();
                if !cells.is_empty() {
                    found.painted = Some((event.seq, cells));
                }
            }
            Event::Clipboard { text, own, .. } if *own != Some(false) => {
                found.copied = Some((event.seq, text.as_deref()));
            }
            _ => {}
        }
    }
    if lasts && vanished {
        found.painted = None;
    }
    found
}

pub(super) fn judge(
    seen: &Seen<'_>,
    pointer: Pointer,
    block: &str,
    clipboard: Option<Lines>,
) -> Verdict {
    let Some(drag) = drag(seen, pointer) else {
        return Verdict::Pending;
    };
    let Some(expected) = spot(seen, drag.began).and_then(|spot| expected(block, spot, &drag))
    else {
        return Verdict::Pending;
    };
    let found = outcome(seen, &drag);
    let (Some((text_at, text)), Some((painted_at, painted))) = (found.text, found.painted) else {
        return Verdict::Pending;
    };
    // The last frame of the drag may still be on its way.
    let last = seen.events.last().map_or(0, |event| event.ms);
    let wrong = |why: String, at: u64| {
        if seen.now < last + JUST_NOW_MS {
            Verdict::Pending
        } else {
            Verdict::fail(why, [drag.seq, at])
        }
    };
    if trimmed(text) != trimmed(&expected.lines) {
        return wrong(
            format!("{text:?} is selected, wanted {:?}", expected.lines),
            text_at,
        );
    }
    if let Some(why) = misses(&expected, painted) {
        return wrong(why, painted_at);
    }
    let Some(lines) = clipboard else {
        return Verdict::Pass;
    };
    let wanted = match lines {
        Lines::Lines => &expected.lines,
        Lines::OneLine => &expected.one_line,
    };
    match found.copied {
        None => Verdict::Pending,
        Some((_, Some(copied))) if trimmed(copied) == trimmed(wanted) => Verdict::Pass,
        Some((at, copied)) => wrong(
            format!(
                "{:?} was copied, wanted {wanted:?}",
                copied.unwrap_or("an unknown text")
            ),
            at,
        ),
    }
}

pub(super) fn lack(
    seen: &Seen<'_>,
    pointer: Pointer,
    block: &str,
    clipboard: Option<Lines>,
) -> Lack {
    let Some(drag) = drag(seen, pointer) else {
        return Lack::Hand;
    };
    if is_a_slip(seen, drag.began, pointer) {
        return Lack::Hand;
    }
    let Some(spot) = spot(seen, drag.began) else {
        return Lack::Unknown;
    };
    if expected(block, spot, &drag).is_none() {
        return Lack::Hand;
    }
    let found = outcome(seen, &drag);
    Lack::Effect(
        match (found.text, found.painted, found.copied, clipboard) {
            (None, ..) => "nothing was selected",
            (_, None, ..) => "nothing was highlighted",
            (_, _, None, Some(_)) => "nothing was copied",
            _ => return Lack::Unknown,
        }
        .to_owned(),
    )
}
