//! Where iPadOS put the row of terminal keys above the docked keyboard, and
//! what lies around it. Every rectangle was read back from UIKit or comes from
//! the paint pass. Without a docked software keyboard, in landscape, or on
//! another iPad than the item names, there is nothing to judge.
use super::{Files, Finding, Found, bad, of_one_process, open};
use crate::{
    catalog::Device,
    event::{Event, Placement, Rect, Stamped},
    result::Environment,
};
use std::collections::BTreeMap;

/// Edges that touch differ by rounding only.
const SLACK: f32 = 1.0;
/// Neighbours may share a hairline.
const SHARED: f32 = 0.5;
const KEYS: usize = 15;
/// What is asked of the row.
type Look = fn(&Row) -> Found;
/// With how many panes the item wants it, if it says so, and whether it is about
/// the iPad mini with its English keyboard.
type Given = (Option<usize>, bool);

const LOOKS: &[(&str, Given, Look)] = &[
    // keep-sorted start
    ("mini_apart", (None, true), apart),
    ("mini_ctrl", (None, true), ctrl),
    ("mini_on_keyboard", (None, true), on_keyboard),
    ("mini_whole", (None, true), whole),
    ("mini_widths", (None, true), widths),
    ("no_gap", (Some(1), false), no_gap),
    ("on_keyboard", (Some(2), false), on_keyboard),
    ("pager", (Some(2), false), pager),
    ("status", (Some(1), false), status),
    // keep-sorted end
];

pub(super) fn reads(of: &str) -> bool {
    LOOKS.iter().any(|(name, ..)| *name == of)
}

#[derive(Debug)]
struct Key {
    id: String,
    title: Option<String>,
    rect: Rect,
    /// Nothing of it or of its title was cut off.
    whole: bool,
}

struct Row {
    rect: Rect,
    keys: Vec<Key>,
    /// The docked keyboard as UIKit reports it, with the row or without.
    keyboard: Rect,
    window: Rect,
    status: Option<Rect>,
    pager: Option<Rect>,
}

pub(super) fn judge(files: &Files<'_>, of: &str) -> Finding {
    let Some((_, (panes, mini), look)) = LOOKS.iter().find(|(name, ..)| *name == of) else {
        return Finding::Bad(format!("nobody knows {of}"));
    };
    let files = &Files {
        events: of_one_process(files.events),
        ..*files
    };
    Finding::of(
        given(files, *panes, *mini)
            .and_then(|()| read(files.events))
            .and_then(|row| look(&row)),
    )
}

fn last<T>(events: &[Stamped], pick: impl Fn(&Event) -> Option<T>) -> Option<T> {
    events.iter().rev().find_map(|event| pick(&event.event))
}

/// What the items are about.
fn given(files: &Files<'_>, panes: Option<usize>, mini: bool) -> Result<(), Finding> {
    let events = files.events;
    let keyboard = last(events, |event| match event {
        Event::Keyboard {
            placement,
            hardware,
            language,
            ..
        } => Some((*placement, *hardware, language.clone().unwrap_or_default())),
        _ => None,
    });
    let language = match keyboard {
        Some((Placement::Docked, false, language)) => language,
        Some((_, true, _)) => return open("a hardware keyboard is attached"),
        _ => return open("no docked keyboard came up"),
    };
    let size = last(events, |event| match event {
        Event::Geometry { width, height, .. } => Some((*width, *height)),
        _ => None,
    });
    if size.is_none_or(|(width, height)| width > height) {
        return open("the iPad is not in portrait");
    }
    if let Some(wanted) = panes {
        let found = last(events, |event| match event {
            Event::Screen { key, value } if key == "layout.panes" => {
                Some(value.as_array().map_or(0, Vec::len))
            }
            _ => None,
        });
        if found != Some(wanted) {
            return open(format!(
                "the tab has {} panes, not {wanted}",
                found.unwrap_or(0)
            ));
        }
    }
    if mini {
        let build = files.results.map(|results| &results.build);
        // A model that is not known yet is told by its screen.
        let side = last(events, |event| match event {
            Event::Geometry {
                screen: Some(screen),
                ..
            } => Some(screen.w.min(screen.h)),
            _ => None,
        });
        if build.is_none_or(|build| {
            build.environment != Environment::Device
                || Device::of(build.environment, &build.model, side) != Device::IpadMini
        }) {
            return open("this is no iPad mini");
        }
        if !language.starts_with("en") {
            return open("the keyboard is not the English one");
        }
    }
    Ok(())
}

fn read(events: &[Stamped]) -> Result<Row, Finding> {
    let mut parts: BTreeMap<&str, (&Event, Option<Rect>)> = BTreeMap::new();
    let (mut keyboard, mut window) = (Rect::default(), Rect::default());
    for event in events {
        match &event.event {
            Event::Drawn { part, rect, .. } => {
                parts.insert(part, (&event.event, rect.filter(|rect| !rect.is_empty())));
            }
            Event::Keyboard { frame, .. } => keyboard = *frame,
            Event::Geometry { width, height, .. } => {
                window = Rect {
                    x: 0.,
                    y: 0.,
                    w: *width,
                    h: *height,
                };
            }
            _ => {}
        }
    }
    let place = |part: &str| parts.get(part).and_then(|(_, rect)| *rect);
    let Some(rect) = place("key_row") else {
        return bad("there is no row above the keyboard");
    };
    let keys = parts
        .iter()
        .filter_map(|(part, (event, rect))| {
            let Event::Drawn { text, whole, .. } = event else {
                return None;
            };
            Some(Key {
                id: part.strip_prefix("key_row:")?.to_owned(),
                title: text.clone(),
                rect: (*rect)?,
                whole: *whole,
            })
        })
        .collect();
    Ok(Row {
        rect,
        keys,
        keyboard,
        window,
        status: place("status_bar"),
        pager: place("pager"),
    })
}

fn fifteen(row: &Row) -> Result<(), Finding> {
    if row.keys.len() == KEYS {
        Ok(())
    } else {
        bad(format!("the row has {} keys, not {KEYS}", row.keys.len()))
    }
}

/// Its top is the keyboard's when UIKit counts it in, else its bottom is.
fn touches(row: &Row) -> Result<f32, Finding> {
    let top = (row.rect.y - row.keyboard.y).abs();
    let bottom = (row.rect.bottom() - row.keyboard.y).abs();
    let off = top.min(bottom);
    if row.keyboard.is_empty() {
        return open("UIKit gave no place for the keyboard");
    }
    if off > SLACK {
        return bad(format!("the row is {off:.1} pt off the keyboard"));
    }
    Ok(off)
}

fn on_keyboard(row: &Row) -> Found {
    fifteen(row)?;
    let off = touches(row)?;
    Ok(format!("{KEYS} keys, {off:.1} pt off the keyboard"))
}

/// How far the lower edge of `above` is from the row.
fn gap(row: &Row, name: &str, above: Option<Rect>) -> Result<f32, Finding> {
    let Some(above) = above else {
        return bad(format!("the {name} was not painted"));
    };
    let gap = row.rect.y - above.bottom();
    if gap.abs() > SLACK {
        return bad(format!("{gap:.1} pt between the {name} and the keys"));
    }
    Ok(gap)
}

// While the keyboard slides in, a band can touch the row in passing. So each of
// these wants the row at its place too.
fn pager(row: &Row) -> Found {
    touches(row)?;
    let gap = gap(row, "pager", row.pager)?;
    Ok(format!("{gap:.1} pt between the pager and the keys"))
}

fn no_gap(row: &Row) -> Found {
    touches(row)?;
    if row.pager.is_some() {
        return bad("the pager is there with one pane");
    }
    let gap = gap(row, "status bar", row.status)?;
    Ok(format!(
        "no band, {gap:.1} pt between the status bar and the keys"
    ))
}

fn status(row: &Row) -> Found {
    let off = touches(row)?;
    let gap = gap(row, "status bar", row.status)?;
    Ok(format!(
        "{gap:.1} pt above the keys, which are {off:.1} pt off the keyboard"
    ))
}

fn widths(row: &Row) -> Found {
    fifteen(row)?;
    let least = row
        .keys
        .iter()
        .map(|key| key.rect.w)
        .fold(f32::INFINITY, f32::min);
    let most = row.keys.iter().map(|key| key.rect.w).fold(0., f32::max);
    if most - least > SLACK {
        return bad(format!("the keys are {least:.1} to {most:.1} pt wide"));
    }
    Ok(format!("{KEYS} keys, {least:.1} to {most:.1} pt wide"))
}

fn apart(row: &Row) -> Found {
    fifteen(row)?;
    for (index, key) in row.keys.iter().enumerate() {
        let over = row.keys[index + 1..]
            .iter()
            .find(|other| key.rect.overlaps(&other.rect, SHARED));
        if let Some(other) = over {
            return bad(format!("{} and {} overlap", key.id, other.id));
        }
    }
    Ok(format!("{KEYS} keys, none over another"))
}

fn whole(row: &Row) -> Found {
    fifteen(row)?;
    for key in &row.keys {
        if !key.whole {
            return bad(format!("{} or its title is cut off", key.id));
        }
        if !row.rect.holds(&key.rect, SHARED) || !row.window.holds(&key.rect, SHARED) {
            return bad(format!("{} reaches out of the row", key.id));
        }
    }
    Ok(format!("{KEYS} keys with their titles inside the row"))
}

fn ctrl(row: &Row) -> Found {
    let title = |id: &str| row.keys.iter().find(|key| key.id == id);
    let (Some(ctrl), Some(caret)) = (title("ctrl"), title("caret")) else {
        return bad("the row has no Control key or no caret key");
    };
    if ctrl.title.as_deref() != Some("ctrl") || !ctrl.whole {
        return bad(format!("the Control key reads {:?}", ctrl.title));
    }
    if caret.title.as_deref() != Some("^") {
        return bad(format!("the caret key reads {:?}", caret.title));
    }
    Ok("ctrl and ^".into())
}
