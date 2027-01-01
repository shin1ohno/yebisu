//! What the record says of an attempt besides its result: what was copied, by which
//! devices it was done, where its input went, and the facts that an item wants beside
//! it. The item is about the record, so what is missing in it is a failure, and a
//! gesture in which nothing of the kind happened leaves it open.
use super::{
    Files, Finding, Found, bad, open,
    rows::{self, Row},
};
use crate::event::{Event, Origin, Pointer, WITHHELD};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The word that the catalog has for a value of an event.
fn word(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Every text that yebisu copied in the attempt is in the record.
pub(super) fn copies(row: &Row<'_, '_>) -> Found {
    let mut texts = Vec::new();
    for event in row.attempt.turn {
        let Event::Clipboard {
            own: Some(true),
            text,
            ..
        } = &event.event
        else {
            continue;
        };
        match text.as_deref() {
            Some(text) if text != WITHHELD => texts.push(format!("{text:?}")),
            _ => {
                return bad(format!("copy {} has no text in the record", event.seq));
            }
        }
    }
    if texts.is_empty() {
        return open("nothing was copied");
    }
    Ok(texts.join(", "))
}

/// The pointers and the keyboards that took part.
pub(super) fn devices(row: &Row<'_, '_>) -> Found {
    let (mut pointers, mut keys) = (BTreeSet::new(), BTreeSet::new());
    for event in row.attempt.turn {
        match &event.event {
            Event::Touch {
                pointer, on: None, ..
            } if *pointer != Pointer::Synthetic => {
                pointers.insert(word(pointer));
            }
            Event::Key { origin, .. } if *origin != Origin::Synthetic => {
                keys.insert(word(origin));
            }
            _ => {}
        }
    }
    if pointers.is_empty() && keys.is_empty() {
        return open("no pointer and no key took part");
    }
    let all = |names: BTreeSet<String>| {
        let names: Vec<String> = names.into_iter().collect();
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(" and ")
        }
    };
    Ok(format!("pointer {}, keys {}", all(pointers), all(keys)))
}

/// Every input has the host and the pane that got it.
pub(super) fn destinations(row: &Row<'_, '_>) -> Found {
    let mut got: BTreeMap<String, usize> = BTreeMap::new();
    for event in row.attempt.turn {
        if let Event::Received { at, .. } = &event.event {
            if at.host.is_empty() || at.pane.is_empty() {
                return bad(format!("receipt {} names no pane", event.seq));
            }
            *got.entry(at.to_string()).or_default() += 1;
        }
    }
    if got.is_empty() {
        return open("no host got any input");
    }
    let got = got.into_iter().map(|(at, count)| format!("{at} {count}"));
    Ok(got.collect::<Vec<_>>().join(", "))
}

/// `mode.status+layout.pane@s156/d1-`: the facts, and the items whose attempts have to
/// have them.
fn parts(of: &str) -> Option<(Vec<&str>, &str)> {
    let (facts, items) = of.split_once('@')?;
    let facts: Vec<&str> = facts.split('+').collect();
    let named = facts.iter().all(|fact| fact.contains('.'));
    (named && super::items(items)).then_some((facts, items))
}

pub(super) fn reads(of: &str) -> bool {
    parts(of).is_some()
}

/// Each of the facts was known when the owner's turn began or became known in it. What
/// it was then, and what it was at the end, is the finding.
pub(super) fn facts(files: &Files<'_>, of: &str) -> Finding {
    let Some((facts, items)) = parts(of) else {
        return Finding::Bad(format!("{of} names no facts"));
    };
    rows::each(files, items, |row| {
        let mut said = Vec::new();
        for fact in &facts {
            let all = row.attempt.before.iter().chain(row.attempt.turn);
            let values = all.filter_map(|event| match &event.event {
                Event::Screen { key, value } if key == fact => Some((event.seq, value)),
                _ => None,
            });
            let first = row.attempt.turn.first().map_or(0, |event| event.seq);
            let (mut began, mut ended) = (None, None);
            for (seq, value) in values {
                if seq < first {
                    began = Some(value);
                }
                ended = Some(value);
            }
            let Some(ended) = ended.filter(|value| !value.is_null()) else {
                return bad(format!("{fact} is not in the record"));
            };
            if ended == WITHHELD {
                return bad(format!("{fact} is withheld"));
            }
            let began = began.filter(|began| *began != ended && !began.is_null());
            said.push(match began {
                Some(began) => format!("{fact} {} then {}", short(began), short(ended)),
                None => format!("{fact} {}", short(ended)),
            });
        }
        Ok(said.join(", "))
    })
}

/// Only the launch of this process can be asked about.
pub(super) fn is_launch(of: &str) -> bool {
    of == "launch"
}

/// What yebisu showed first after this launch, as it was painted: its own start page
/// lies over it and is no part.
pub(super) fn first_screen(files: &Files<'_>, _: &str) -> Finding {
    let shown = super::of_one_process(files.events)
        .iter()
        .find_map(|event| {
            let what = match &event.event {
                Event::Frame { .. } => "the last terminal",
                Event::Drawn {
                    part,
                    rect: Some(rect),
                    ..
                } if !rect.is_empty() => match part.as_str() {
                    "dialog:hosts" | "dialog:add_host" => "the Hosts sheet",
                    "hosts_screen.settings" => "the screen with the hosts",
                    _ => return None,
                },
                _ => return None,
            };
            Some(format!("{what} (event {})", event.seq))
        });
    shown.map_or_else(
        || Finding::Open("neither a terminal nor the hosts were painted yet".into()),
        Finding::Good,
    )
}

/// A value as it fits into a line.
fn short(value: &Value) -> String {
    const LONGEST: usize = 120;
    let text = word(value);
    if text.chars().count() <= LONGEST {
        return text;
    }
    let cut: String = text.chars().take(LONGEST).collect();
    format!("{cut}…")
}
