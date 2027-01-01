//! Two pictures of the panes, compared: what one side gained another gave up, and
//! every other pane stayed as it was. And the cells of a painted part against those
//! of a printed text.
use super::{
    Fact, Lack, Pattern, Seen, Verdict,
    facts::{before, now},
    printed,
};
use crate::event::{Cells, Event};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Two rectangles in cells may differ by this much without being others.
const SAME: f64 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pane {
    at: [f64; 2],
    size: [f64; 2],
}

impl Pane {
    fn area(&self) -> f64 {
        self.size[0] * self.size[1]
    }
    fn is(&self, other: &Self) -> bool {
        let same = |one: &[f64; 2], other: &[f64; 2]| {
            (one[0] - other[0]).abs() <= SAME && (one[1] - other[1]).abs() <= SAME
        };
        same(&self.at, &other.at) && same(&self.size, &other.size)
    }
}

fn panes(value: &Value) -> Option<BTreeMap<String, Pane>> {
    let list = value.as_array()?.iter();
    let panes = list.map(|pane| {
        let side = |name: &str| pane["rect"][name].as_f64();
        Some((
            pane["id"].as_str()?.to_owned(),
            Pane {
                at: [side("x")?, side("y")?],
                size: [side("w")?, side("h")?],
            },
        ))
    });
    panes.collect()
}

/// Why the second picture is not the first with one border moved, or with the pane
/// `gone` given to its neighbours.
fn wrong(
    old: &BTreeMap<String, Pane>,
    new: &BTreeMap<String, Pane>,
    gone: Option<&str>,
) -> Option<String> {
    let ids: BTreeSet<&String> = old.keys().filter(|id| gone != Some(id.as_str())).collect();
    if ids != new.keys().collect() {
        return Some(format!(
            "the panes are {:?}, they were {:?}",
            new.keys().collect::<Vec<_>>(),
            old.keys().collect::<Vec<_>>()
        ));
    }
    let moved = old.iter().filter_map(|(id, was)| {
        let is = new.get(id)?;
        (!is.is(was)).then_some((id, was, is))
    });
    // What each of them gained in width and in height.
    let mut sides = [Vec::new(), Vec::new()];
    for (id, was, is) in moved {
        let gained = [is.size[0] - was.size[0], is.size[1] - was.size[1]];
        match gained.map(|by| by.abs() > SAME) {
            [true, false] => sides[0].push(gained[0]),
            [false, true] => sides[1].push(gained[1]),
            [false, false] => return Some(format!("{id} moved and kept its size")),
            [true, true] => return Some(format!("{id} changed in both directions")),
        }
    }
    let gained = match sides {
        [wide, high] if wide.is_empty() => high,
        [wide, high] if high.is_empty() => wide,
        _ => return Some("panes changed in both directions".to_owned()),
    };
    let area = |panes: &BTreeMap<String, Pane>| panes.values().map(Pane::area).sum::<f64>();
    let (Some(most), Some(least)) = (
        gained.iter().copied().reduce(f64::max),
        gained.iter().copied().reduce(f64::min),
    ) else {
        return Some("no pane changed".to_owned());
    };
    if gone.is_some() {
        // The borders between panes belong to none of them.
        return (least < 0.0).then(|| "a pane became smaller".to_owned());
    }
    if most <= 0.0 || least >= 0.0 {
        return Some("no side gained what another gave up".to_owned());
    }
    let even = |by: &f64| (by.abs() - most).abs() <= SAME;
    if !gained.iter().all(even) {
        return Some(format!(
            "one side gained {most}, another gave up {}",
            -least
        ));
    }
    let (was, is) = (area(old), area(new));
    // Panes of different heights beside one border change unlike areas by rounding
    // only.
    ((was - is).abs() > most.max(1.0) * old.len() as f64)
        .then(|| format!("the panes covered {was} cells, and now {is}"))
}

enum Found {
    Unknown,
    Right,
    Wrong(String, u64),
}

fn compare(seen: &Seen<'_>, across: &Pattern, gone: Option<&str>) -> Found {
    let Some(hit) = seen.first(across) else {
        return Found::Unknown;
    };
    let fact = Fact::Screen("layout.panes".to_owned());
    let old = before(seen, &fact, hit).as_ref().and_then(panes);
    let new = now(seen, &fact).as_ref().and_then(panes);
    let (Some(old), Some(new)) = (old, new) else {
        return Found::Unknown;
    };
    match wrong(&old, &new, gone) {
        None => Found::Right,
        Some(why) => Found::Wrong(why, seen.seq(hit)),
    }
}

pub(super) fn resized(seen: &Seen<'_>, across: &Pattern, gone: Option<&str>) -> Verdict {
    match compare(seen, across, gone) {
        Found::Right => Verdict::Pass,
        // The border may still be on its way.
        Found::Wrong(why, at) if seen.is_quiet() => Verdict::fail(why, [at]),
        Found::Wrong(..) | Found::Unknown => Verdict::Pending,
    }
}

pub(super) fn lack(seen: &Seen<'_>, across: &Pattern, gone: Option<&str>) -> Lack {
    match compare(seen, across, gone) {
        Found::Wrong(why, _) => Lack::Effect(why),
        _ if seen.first(across).is_none() => Lack::of(across),
        _ => Lack::Unknown,
    }
}

fn columns(cells: &[Cells]) -> BTreeSet<(u16, u16)> {
    let runs = cells.iter();
    runs.flat_map(|Cells(row, first, last)| (*first..=*last).map(|column| (*row, column)))
        .collect()
}

/// Each time `part` was painted after `given`, it had exactly the cells of `text` in
/// what was printed last. One that is gone again stays right.
pub(super) fn on_cells(seen: &Seen<'_>, part: &str, text: &str, given: &Pattern) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let mut right = false;
    for (index, event) in seen.events.iter().enumerate().skip(from) {
        let Event::Drawn {
            part: name,
            cells,
            rect: Some(_),
            ..
        } = &event.event
        else {
            continue;
        };
        if name != part {
            continue;
        }
        let Some(spot) = printed::spot(seen, index) else {
            return Verdict::Pending;
        };
        let places = printed::cells_of(spot, text);
        if places.is_empty() {
            return Verdict::Pending;
        }
        let painted = columns(cells);
        if !places.iter().any(|place| columns(place) == painted) {
            return Verdict::fail(
                format!("{part} covers {cells:?}, the text {places:?}"),
                [event.seq],
            );
        }
        right = true;
    }
    if right {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}
