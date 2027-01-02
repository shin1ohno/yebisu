//! Facts: what lasts between two events, as the record tells it.
use super::{Pattern, Seen, pattern::named};
use crate::event::{Event, Field, Origin, Stamped, WITHHELD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A part of the state that can be compared before and after something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    /// Terminal rows.
    Rows,
    /// Terminal columns.
    Columns,
    /// Columns and rows, as yebisu has them.
    Size,
    /// Columns and rows, as this practice host was told last.
    HostSize(String),
    /// The terminal's marked text and its clause.
    Composition,
    /// The same of another field.
    CompositionIn(Field),
    /// Who takes text.
    Focus,
    /// The view UIKit gives the keys to, and the text client it calls.
    Responder,
    Client,
    /// The selected text.
    Selection,
    /// The link generation of a practice host.
    Generation(String),
    /// How many connections a practice host has counted.
    Connection(String),
    /// A named fact of the screen.
    Screen(String),
    /// How a part was painted last; null when it is not.
    Drawn(String),
    /// The terminal surface that was painted last.
    Frame,
    /// The open menu of this name; null when it is closed.
    Menu(String),
    /// Where the software keyboard is.
    Keyboard,
    HardwareKeyboard,
    /// The input language.
    Language,
    /// `active`, `background`, ...
    Lifecycle,
    /// The window's width and height.
    Window,
    /// `portrait` or `landscape`.
    Orientation,
    /// The window is as large as the screen.
    FullScreen,
    /// `full`, `beside` (as high as the screen, next to another app) or `free`.
    WindowKind,
    /// The size of a terminal cell.
    Cell,
    /// The height of the terminal's area, in points.
    TerminalHeight,
    /// The modifier keys of the keyboard that are held.
    Modifiers,
    /// The window on the screen is one that this process opened again (on a Mac).
    Reopened,
    /// The text a part was painted with last; null when it is not.
    Text(String),
    /// How many parts of this name can be seen, such as `key_row:*`.
    Painted(String),
    /// The first or the last entry of a list, such as `palette.rows`.
    FirstOf(String),
    LastOf(String),
    /// What an earlier gesture of the session kept: `GESTURE/NAME`
    /// ([`crate::catalog::Keep`]).
    Kept(String),
}

/// What a gesture left for a later one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// `GESTURE/NAME`.
    pub name: String,
    pub value: Value,
    /// It is gone with this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Pattern>,
}

/// A screen fact that only reads back what the session or the owner set, or that iPadOS
/// says of the iPad (`system.wifi`): yebisu cannot spoil it.
pub(super) fn is_given(key: &str) -> bool {
    key.starts_with("mode.options.") || key == "mode.attached" || key.starts_with("system.")
}

impl Fact {
    /// Whether the hand, iPadOS or the session decides it, so a condition may
    /// rest on it.
    pub(crate) fn is_outside(&self) -> bool {
        match self {
            Self::Keyboard
            | Self::HardwareKeyboard
            | Self::Language
            | Self::Lifecycle
            | Self::Window
            | Self::Orientation
            | Self::FullScreen
            | Self::WindowKind
            | Self::Modifiers
            | Self::Reopened
            // The gesture that kept it says itself what was wrong then; whether it
            // may be a condition is the catalog's to refuse.
            | Self::Kept(_) => true,
            Self::Screen(key) => is_given(key),
            _ => false,
        }
    }
}

/// An entry of the list that the screen fact `key` holds.
fn entry(key: &str, event: &Event, last: bool) -> Option<Value> {
    let Event::Screen { key: at, value } = event else {
        return None;
    };
    let list = value.as_array().filter(|_| at == key)?;
    let found = if last { list.last() } else { list.first() };
    Some(found.cloned().unwrap_or(Value::Null))
}

/// The value of a fact that `event` carries, as JSON.
pub(super) fn carried(fact: &Fact, event: &Event) -> Option<Value> {
    let marked = |wanted: Field| match event {
        _ if event.is_refused_leftover() => None,
        Event::Mark {
            field,
            text,
            selected,
            accepted: true,
            ..
        } if *field == wanted && !text.is_empty() => Some(json!([text, selected])),
        Event::Mark { field, .. } | Event::Commit { field, .. } | Event::Discard { field, .. }
            if *field == wanted =>
        {
            Some(json!(["", null]))
        }
        _ => None,
    };
    match (fact, event) {
        (Fact::Composition, _) => marked(Field::Terminal),
        (Fact::CompositionIn(field), _) => marked(*field),
        (Fact::Rows, Event::Geometry { rows, .. }) => Some(json!(rows)),
        (Fact::Columns, Event::Geometry { columns, .. }) => Some(json!(columns)),
        (Fact::Size, Event::Geometry { columns, rows, .. }) => Some(json!([columns, rows])),
        (Fact::HostSize(host), Event::Request { host: at, args, .. }) if host == at => {
            Some(json!([args.get("columns")?, args.get("rows")?]))
        }
        (
            Fact::Focus,
            Event::Focus {
                field, takes_text, ..
            },
        ) => Some(json!([field, takes_text])),
        (Fact::Responder, Event::Focus { responder, .. }) => Some(json!(responder)),
        (Fact::Client, Event::Focus { client, .. }) => Some(json!(client)),
        (Fact::Selection, Event::Selection { text, .. }) => Some(json!(text)),
        (
            Fact::Generation(host),
            Event::Link {
                host: at,
                generation,
                ..
            },
        ) if host == at => Some(json!(generation)),
        (
            Fact::Connection(host),
            Event::Received {
                at,
                link: Some(link),
                ..
            },
        ) if *host == at.host => Some(json!(link)),
        (Fact::Connection(host), Event::Request { host: at, args, .. }) if host == at => {
            args.get("link").cloned()
        }
        (Fact::Screen(key), Event::Screen { key: at, value }) if key == at => Some(value.clone()),
        (
            Fact::Drawn(wanted),
            Event::Drawn {
                part,
                field,
                text,
                on,
                rect,
                whole,
                covered,
                cells,
            },
        ) if wanted == part => Some(match rect {
            Some(rect) => json!({"field": field, "text": text, "on": on, "rect": rect,
                "whole": whole, "covered": covered, "cells": cells}),
            None => Value::Null,
        }),
        (Fact::Frame, Event::Frame { .. }) => {
            let mut value = serde_json::to_value(event).ok()?;
            value.as_object_mut()?.remove("k");
            Some(value)
        }
        (
            Fact::Menu(wanted),
            Event::Menu {
                name, items, id, ..
            },
        ) if wanted == name => Some(if items.is_empty() {
            Value::Null
        } else {
            json!({"id": id, "items": items})
        }),
        (Fact::Keyboard, Event::Keyboard { placement, .. }) => Some(json!(placement)),
        (Fact::HardwareKeyboard, Event::Keyboard { hardware, .. }) => Some(json!(hardware)),
        (Fact::Language, Event::Keyboard { language, .. }) => Some(json!(language)),
        (Fact::Lifecycle, Event::Lifecycle { phase, .. }) => Some(json!(phase)),
        (Fact::Window, Event::Geometry { width, height, .. }) => Some(json!([width, height])),
        (Fact::Orientation, Event::Geometry { width, height, .. }) => {
            Some(json!(if width > height {
                "landscape"
            } else {
                "portrait"
            }))
        }
        (
            Fact::FullScreen,
            Event::Geometry {
                width,
                height,
                screen: Some(screen),
                ..
            },
        ) => Some(json!(width >= &screen.w && height >= &screen.h)),
        (
            Fact::WindowKind,
            Event::Geometry {
                width,
                height,
                screen: Some(screen),
                ..
            },
        ) => Some(json!(match (width >= &screen.w, height >= &screen.h) {
            (true, true) => "full",
            (false, true) => "beside",
            _ => "free",
        })),
        (
            Fact::Cell,
            Event::Geometry {
                cell: Some(cell), ..
            },
        ) => Some(json!([cell.w, cell.h])),
        (Fact::TerminalHeight, Event::Geometry { terminal, .. }) => Some(json!(terminal.h)),
        (
            Fact::Modifiers,
            Event::Modifiers {
                ctrl,
                alt,
                shift,
                cmd,
                // Or GPUI learned by itself that none is held any more.
                origin: Some(Origin::Hardware | Origin::Software),
            },
        ) => Some(json!({"ctrl": ctrl, "alt": alt, "shift": shift, "cmd": cmd})),
        (Fact::Reopened, Event::Reopened) => Some(json!(true)),
        (Fact::Reopened, Event::Launch { .. }) => Some(json!(false)),
        (Fact::Text(wanted), Event::Drawn { part, text, .. }) if wanted == part => {
            Some(json!(text.as_ref().filter(|_| event.visible().is_some())))
        }
        (Fact::FirstOf(key), _) => entry(key, event, false),
        (Fact::LastOf(key), _) => entry(key, event, true),
        _ => None,
    }
}

/// How many parts named like `wanted` can be seen after `events`; `None` while none
/// was ever painted.
fn painted<'a>(wanted: &str, events: impl Iterator<Item = &'a Stamped>) -> Option<Value> {
    let mut parts: BTreeMap<&str, bool> = BTreeMap::new();
    for event in events {
        if let Event::Drawn { part, .. } = &event.event
            && named(wanted, part)
        {
            parts.insert(part, event.event.visible().is_some());
        }
    }
    (!parts.is_empty()).then(|| json!(parts.values().filter(|seen| **seen).count()))
}

/// The last value of a fact in `events`; `None` when never recorded.
pub(super) fn value(fact: &Fact, events: &[Stamped]) -> Option<Value> {
    events
        .iter()
        .rev()
        .find_map(|event| carried(fact, &event.event))
}

/// The value now: from the gesture, or from before it.
pub(super) fn now(seen: &Seen<'_>, fact: &Fact) -> Option<Value> {
    before(seen, fact, seen.events.len())
}

/// The fact before the event at `index` of the gesture.
pub(crate) fn before(seen: &Seen<'_>, fact: &Fact, index: usize) -> Option<Value> {
    let events = &seen.events[..index];
    match fact {
        Fact::Painted(part) => painted(part, seen.before.iter().chain(events)),
        Fact::Kept(name) => {
            let mut kept = seen.kept().iter();
            kept.find(|moment| moment.name == *name)
                .map(|moment| moment.value.clone())
        }
        _ => value(fact, events).or_else(|| value(fact, seen.before)),
    }
}

/// Every value of the fact from the event at `from` on, each with the position of
/// the event that told it; the first is the one it had before.
pub(super) fn course(
    seen: &Seen<'_>,
    fact: &Fact,
    from: usize,
    to: usize,
) -> Vec<(Option<usize>, Value)> {
    let mut all: Vec<(Option<usize>, Value)> = before(seen, fact, from)
        .map(|value| (None, value))
        .into_iter()
        .collect();
    for (index, event) in seen.events.iter().enumerate().take(to).skip(from) {
        let now = match fact {
            Fact::Painted(part) => matches!(&event.event, Event::Drawn { part: name, .. }
                if named(part, name))
            .then(|| before(seen, fact, index + 1))
            .flatten(),
            _ => carried(fact, &event.event),
        };
        all.extend(now.map(|value| (Some(index), value)));
    }
    all
}

/// Whether the value holds a text that was withheld. Then it may be what is
/// wanted, and two such values may differ.
pub(super) fn is_withheld(value: &Value) -> bool {
    match value {
        Value::String(text) => text == WITHHELD,
        Value::Array(parts) => parts.iter().any(is_withheld),
        Value::Object(parts) => parts.values().any(is_withheld),
        _ => false,
    }
}

/// Whether `found` is what was wanted, as far as it is known: a withheld text
/// may be anything.
pub(super) fn may_be(wanted: &Value, found: &Value, slack: f64) -> bool {
    match (wanted, found) {
        (_, Value::String(text)) | (Value::String(text), _) if text == WITHHELD => true,
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| may_be(a, b, slack))
        }
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(key, a)| b.get(key).is_some_and(|b| may_be(a, b, slack))),
        _ => alike(wanted, found, slack),
    }
}

/// Whether `found` is what was wanted. Numbers may differ by `slack`; of an
/// object only the wanted parts count, so a check can name the text of a drawn
/// part without its place.
pub(super) fn alike(wanted: &Value, found: &Value, slack: f64) -> bool {
    match (wanted, found) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => a == b || (a - b).abs() <= slack,
            _ => a == b,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b, slack))
        }
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(key, a)| b.get(key).is_some_and(|b| alike(a, b, slack))),
        _ => wanted == found,
    }
}
