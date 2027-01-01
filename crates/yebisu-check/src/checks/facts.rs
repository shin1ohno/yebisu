//! Facts: what lasts between two events, as the record tells it.
use super::Seen;
use crate::event::{Event, Field, Stamped, WITHHELD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
    /// The size of a terminal cell.
    Cell,
}

/// A screen fact that only reads back what the session or the owner set.
pub(super) fn is_option(key: &str) -> bool {
    key.starts_with("mode.options.") || key == "mode.attached"
}

impl Fact {
    /// Whether the hand, iPadOS or the session decides it, so a condition may
    /// rest on it.
    pub(super) fn is_outside(&self) -> bool {
        match self {
            Self::Keyboard
            | Self::HardwareKeyboard
            | Self::Language
            | Self::Lifecycle
            | Self::Window
            | Self::Orientation
            | Self::FullScreen => true,
            Self::Screen(key) => is_option(key),
            _ => false,
        }
    }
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
            Fact::Cell,
            Event::Geometry {
                cell: Some(cell), ..
            },
        ) => Some(json!([cell.w, cell.h])),
        _ => None,
    }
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
    value(fact, seen.events).or_else(|| value(fact, seen.before))
}

/// The fact before the event at `index` of the gesture.
pub(super) fn before(seen: &Seen<'_>, fact: &Fact, index: usize) -> Option<Value> {
    value(fact, &seen.events[..index]).or_else(|| value(fact, seen.before))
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
