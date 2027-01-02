//! Simulator QA for sidebar search (test-support Simulator builds only).
//!
//! Each frame the magnifier paints, `qa.state.search` carries the panel's
//! state: how it is presented, the filter, the field's text, whether it has
//! the cursor, the last event and the numbered recent ones. The same object
//! goes to app.jsonl as a `search-state` record whenever it changes, for
//! `scripts/ios/search-check.py`. While the panel is open the layer asks for
//! frames, so the state keeps being published.
use super::search::Presentation;
use crate::{app::Smoke, input_port::world::field, observation::Observation};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::VecDeque};

/// `1` makes the panel a sheet and `0` a popover, whatever the width: the
/// Simulator has no window below 352 pt (issue #138, T-S9).
pub(crate) const COMPACT_ENV: &str = "YEBISU_QA_SEARCH_COMPACT";

/// How many recent events a record carries: two can land in one frame, so
/// `last_event` alone can skip one.
const RECENT_EVENTS: usize = 16;

thread_local! {
    static LAST_EVENT: RefCell<String> = const { RefCell::new(String::new()) };
    /// The number of events so far and the last `RECENT_EVENTS` of them.
    static EVENTS: RefCell<(u64, VecDeque<String>)> = const { RefCell::new((0, VecDeque::new())) };
    static LAST_RECORD: RefCell<Option<Value>> = const { RefCell::new(None) };
}

pub(crate) fn forced_compact() -> Option<bool> {
    match std::env::var(COMPACT_ENV).ok().as_deref() {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

pub(super) fn event(event: &str) {
    let text = event.to_owned();
    EVENTS.with_borrow_mut(|(count, recent)| {
        *count += 1;
        recent.push_back(text.clone());
        if recent.len() > RECENT_EVENTS {
            recent.pop_front();
        }
    });
    LAST_EVENT.with_borrow_mut(|last| *last = text);
}

/// `[[number, event], ...]` for the recent events, numbered from 1.
fn recent_events() -> Value {
    EVENTS.with_borrow(|(count, recent)| {
        let first = count.saturating_sub(recent.len() as u64) + 1;
        recent
            .iter()
            .zip(first..)
            .map(|(event, number)| json!([number, event]))
            .collect()
    })
}

/// Taken while rendering the magnifier.
pub(crate) fn snapshot(app: &Smoke) -> Value {
    let session = app.shell.search.session.as_ref();
    let typed = app.input_port.core.field(field::SEARCH);
    json!({
        "open": session.is_some(),
        "presentation": session.map(|s| match s.presentation {
            Presentation::Popover => "Popover",
            Presentation::Sheet => "Sheet",
        }),
        "field_cursor": app.field_has_cursor(field::SEARCH),
        "field_text": typed.map(|typed| typed.text()),
        "field_marked": typed.is_some_and(|typed| typed.marked().is_some()),
        "message": session.and_then(|s| s.message),
        "filter": app.sidebar_filter(),
        "last_event": LAST_EVENT.with_borrow(Clone::clone),
        "events": recent_events(),
        "status": app.terminal.live.status,
        "sidebar_mode": format!("{:?}", app.sidebar_user_mode()),
        "find_open": app.find.is_some(),
    })
}

/// Publishes `mine`; called from paint.
pub(crate) fn publish(mine: Value, observation: &Observation) {
    let open = mine["open"].as_bool().unwrap_or(false);
    crate::qa_ax::report("search", || mine.clone());
    let changed = LAST_RECORD.with_borrow_mut(|last| {
        let changed = last.as_ref() != Some(&mine);
        if changed {
            *last = Some(mine.clone());
        }
        changed
    });
    if changed {
        let mut record = json!({"kind": "search-state"});
        if let (Some(record), Some(fields)) = (record.as_object_mut(), mine.as_object()) {
            record.extend(fields.clone());
        }
        observation.record_without_waiting(record);
    }
    if open {
        crate::qa_ax::request_frame();
    }
}
