//! The session as a UI test reads it: the field `check` of `qa.state`
//! (docs/ci-simulator.md, "Guided device session").
//!
//! XCUITest sees nothing of what GPUI draws. So the card says here which
//! gesture it shows and whose turn it is, where it lies, and which rows of a
//! practice host are drawn beside it. Only a Simulator launch with
//! `YEBISU_QA_AX` publishes it, and nothing of it goes into the record.
use super::{Edge, Placed};
use crate::{
    app::Smoke,
    device_check::{
        practice,
        view_model::{Card, Failures, State, Turn},
    },
    qa_ax,
};
use gpui::{Bounds, Pixels, ScrollHandle, px};
use serde_json::{Value, json};
use std::ops::Range;
use unicode_width::UnicodeWidthStr as _;

const FIELD: &str = "check";

/// What the card on the screen is, to be published with the place it gets.
pub(super) struct Shown {
    facts: Value,
    /// The part of the card that scrolls.
    body: Option<ScrollHandle>,
    /// UIKit's points per point of GPUI.
    scale: f32,
}

/// Nothing outside a UI test. `placed` says how the card lies beside the
/// terminal; a page over the whole app has no such place.
pub(super) fn shown(app: &Smoke, placed: Option<Placed>) -> Option<Shown> {
    qa_ax::enabled().then(|| Shown {
        facts: facts(app, placed),
        body: placed
            .filter(|placed| !placed.pill)
            .map(|_| app.device_check.look.scroll.clone()),
        scale: app.text_scale.in_force,
    })
}

/// No card is drawn.
pub(super) fn gone() {
    qa_ax::report(FIELD, || Value::Null);
}

impl Shown {
    /// The card lies at `bounds`; its text has its place already.
    pub(super) fn at(mut self, bounds: Bounds<Pixels>) {
        self.facts["card"] = rect(bounds, self.scale);
        self.facts["body"] = self
            .body
            .map_or(Value::Null, |body| rect(body.bounds(), self.scale));
        qa_ax::report(FIELD, || self.facts);
    }
}

fn rect(bounds: Bounds<Pixels>, scale: f32) -> Value {
    json!([
        f32::from(bounds.left()) * scale,
        f32::from(bounds.top()) * scale,
        f32::from(bounds.size.width) * scale,
        f32::from(bounds.size.height) * scale,
    ])
}

/// Everything but the card's place.
pub(super) fn facts(app: &Smoke, placed: Option<Placed>) -> Value {
    let check = &app.device_check;
    let Some(card) = &check.card else {
        return Value::Null;
    };
    let (drawn, progress) = match card {
        Card::Start(_) | Card::Paused(_) | Card::Summary(_) => (None, None),
        Card::Setup(setup) => (setup.drawn.clone(), Some(setup.place)),
        Card::Step(step) => (step.drawn.clone(), Some(step.place)),
    };
    let (gesture, attempt) = drawn.unzip();
    let mut facts = json!({
        "page": page(card),
        "gesture": gesture,
        "attempt": attempt,
        "done": progress.map(|place| place.done),
        "all": progress.map(|place| place.all),
        "warning": check.warning(),
        "reasons": check.look.reasons,
        "read": check.look.read.was_over(),
        "seq": check.recorded(),
        "pill": placed.map(|placed| placed.pill),
        "edge": placed.map(|placed| match placed.edge {
            Edge::Top => "top",
            Edge::Bottom => "bottom",
        }),
    });
    match card {
        Card::Start(start) => {
            facts["ready"] = start.ready.into();
            facts["unfinished"] = start.unfinished.is_some().into();
            let rest = start.unfinished.as_ref();
            facts["failures"] = rest.map_or(Value::Null, |rest| failures(&rest.failures));
        }
        Card::Step(step) => {
            let (turn, why) = turn(&step.turn);
            facts["turn"] = turn.into();
            facts["why"] = why.into();
            facts["alone"] = step.alone.into();
            facts["claims"] = step
                .claims
                .iter()
                .map(|claim| state(&claim.state))
                .collect();
            facts["asks"] = step
                .questions
                .iter()
                .map(|question| {
                    let choices = question.choices.iter().map(|choice| &choice.id);
                    json!({
                        "id": question.id,
                        "answered": question.answered,
                        "choices": choices.collect::<Vec<_>>(),
                    })
                })
                .collect();
        }
        Card::Summary(summary) => facts["failures"] = failures(&summary.failures),
        Card::Setup(_) | Card::Paused(_) => {}
    }
    terminal(app, &mut facts);
    facts
}

/// The gestures that the page lists as failed.
fn failures(failures: &Failures) -> Value {
    failures
        .all
        .iter()
        .map(|one| one.gesture.as_str())
        .collect()
}

fn page(card: &Card) -> &'static str {
    match card {
        Card::Start(_) => "start",
        Card::Paused(_) => "paused",
        Card::Setup(_) => "setup",
        Card::Step(_) => "step",
        Card::Summary(_) => "summary",
    }
}

fn turn(turn: &Turn) -> (&'static str, Option<&str>) {
    match turn {
        Turn::Preparing => ("preparing", None),
        Turn::Open => ("open", None),
        Turn::Settled => ("settled", None),
        Turn::Failed => ("failed", None),
        Turn::Unsettled(_) => ("unsettled", None),
        Turn::Broken(why) => ("broken", Some(why)),
    }
}

fn state(state: &State) -> Value {
    match state {
        State::Waiting => json!(["waiting"]),
        State::Seen => json!(["seen"]),
        State::Recorded => json!(["recorded"]),
        State::Wrong(why) => json!(["wrong", why]),
    }
}

/// What a gesture looks at: the rows with text and the cursor's. Of a practice
/// host only; what a saved one shows is nobody's business.
fn terminal(app: &Smoke, facts: &mut Value) {
    if practice::name(&app.terminal.reconnect.target).is_none() {
        return;
    }
    let scale = app.text_scale.in_force;
    let Some((_, surface)) = app.terminal.coherent_frame() else {
        return;
    };
    facts["cursor"] = rect(app.terminal.geometry.cursor(Some(&surface)), scale);
    facts["rows"] = rows(app)
        .into_iter()
        .filter(|(_, text)| !text.is_empty())
        .map(|(row, text)| {
            json!([
                text,
                f32::from(row.start) * scale,
                f32::from(row.end) * scale
            ])
        })
        .collect();
}

/// The rows of the pane with the focus, or of the popup over it, as they were
/// drawn last, each with its place from top to bottom.
pub(in super::super) fn rows(app: &Smoke) -> Vec<(Range<Pixels>, String)> {
    let geometry = app.terminal.geometry;
    let Some((_, surface)) = app.terminal.coherent_frame() else {
        return Vec::new();
    };
    let (frame, area) = match &surface.popup {
        Some(popup) => (&popup.frame, None),
        None => {
            let pane = surface.panes.iter().find(|pane| pane.focused);
            (&surface.frame, pane.map(|pane| pane.inner_rect))
        }
    };
    let row = px(geometry.cell_height);
    // Panes with a frame of their own do not begin where the grid does.
    let top = frame.cursor.as_ref().map_or(geometry.grid.top(), |cursor| {
        geometry.cursor(Some(&surface)).top() - row * f32::from(cursor.y)
    });
    let (left, first, width, height) = area.map_or((0, 0, frame.width, frame.height), |area| {
        (area.x, area.y, area.width, area.height)
    });
    (first..first + height)
        .map(|line| {
            let from = usize::from(line) * usize::from(frame.width) + usize::from(left);
            let cells = frame.cells.get(from..from + usize::from(width));
            let mut text = String::new();
            let mut skip = 0;
            for cell in cells.unwrap_or_default() {
                // A wide character covers the cell behind it.
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                text.push_str(&cell.symbol);
                skip = cell.symbol.width().saturating_sub(1);
            }
            let top = top + row * f32::from(line);
            (top..top + row, text.trim_end().to_owned())
        })
        .collect()
}

#[cfg(test)]
#[path = "view_qa_tests.rs"]
mod tests;
