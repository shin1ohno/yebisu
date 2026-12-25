//! Records every call the lab makes on `Legacy`, with its answer and the
//! state after it. A test in a checkout of 2c5fd08 repeats the calls on the
//! real application and compares (README.md).
use serde_json::{Value, json};
use yebisu_input::{Answer, Item, Mods, Phase, Stroke};

use super::{Legacy, native::Phase as Field, retirement::Task};
use crate::{
    app::{App, Link, Surface},
    machine::{Machine, Out, Quiet, Replaced},
    step::Step,
    uikit::Timing,
    web::step_name,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Recorded {
    legacy: Legacy,
    /// One JSON value per call.
    log: Vec<String>,
    /// Surfaces `Legacy` opened by itself: the lab tells it so at once, and
    /// the application needs no telling.
    opened: Vec<Surface>,
    /// What UIKit has by itself, whatever the port makes of it.
    keys_down: usize,
}

fn app(app: &App) -> Value {
    json!({
        "link": match app.link { Link::Down => "down", Link::Dialed => "dialed", Link::Up => "up" },
        "shown": format!("{:?}", app.shown),
        "popup": app.popup,
        "asked": app.asked.map(|name| format!("{name:?}")),
        "waiting": app.waiting,
        "open": app.open.iter().map(|open| open.surface.name()).collect::<Vec<_>>(),
        "background": app.background,
        "small": app.small,
        "hardware": app.hardware,
    })
}

fn stroke(stroke: &Stroke) -> Value {
    json!({
        "key": stroke.key,
        "control": stroke.mods.has(Mods::CONTROL),
        "command": stroke.mods.has(Mods::COMMAND),
        "shift": stroke.mods.has(Mods::SHIFT),
        "text": stroke.text,
    })
}

/// What a terminal got, as the harness spells it.
fn item(item: &Item) -> String {
    match item {
        Item::Text(text) => format!("text {text}"),
        Item::Paste(_) => "paste".into(),
        Item::Key(stroke, phase) => format!(
            "{} {}{}",
            match phase {
                Phase::Press => "press",
                Phase::Repeat => "repeat",
                Phase::Release => "release",
            },
            if stroke.mods.has(Mods::CONTROL) {
                "ctrl-"
            } else {
                ""
            },
            stroke.key
        ),
    }
}

impl Recorded {
    pub fn log(&self) -> &[String] {
        &self.log
    }

    fn state(&self, app: &App) -> Value {
        let legacy = &self.legacy;
        let input = legacy.input();
        let mut fields = serde_json::Map::new();
        for surface in Surface::ALL {
            // UIKit keeps the text of its own fields.
            if legacy.is_open(surface) && !matches!(surface, Surface::Search | Surface::Rename) {
                for field in 0..surface.fields() {
                    fields.insert(
                        format!("{}.{field}", surface.name()),
                        legacy.field_text(surface, field).into(),
                    );
                }
            }
        }
        json!({
            "accepts": legacy.gate_takes_text(app),
            "marked": legacy.native.is_none().then(|| legacy.marked(app)),
            "before": legacy.native.is_none().then(|| legacy.before_caret(app)),
            "native": legacy.native.as_ref().map(|native| match native.phase {
                Field::Presenting => "presenting",
                Field::Open => "open",
                Field::Restoring => "restoring",
            }),
            "fields": fields,
            "composition": input.composition.text,
            "destination": input.destination.map(|to| format!("{:?}", to.term.name)),
            "ready": input.ready,
            "fenced": input.requires_gesture(),
            "tap_hold": input.held_until_tap().is_some(),
            "find_paused": legacy.find_handoff.paused,
            "find_asks": legacy.find_handoff.needs_request,
            "closing_press": legacy.find_handoff.closing_press.is_some(),
            "retiring": legacy.palette.retiring.is_some(),
            "reason": legacy.retirement.reason,
            "asks_view": legacy.tasks.contains(&Task::Retire),
            "status": legacy.terminal_status(app),
            "navigating": legacy.view().navigating,
            "restore_keys": legacy.view().restore_keys,
            "needs_focus": legacy.view().needs_focus,
            "focus": format!("{:?}", legacy.focus),
            "consumed": legacy.consumed,
            "preparing": legacy.handoff.preparing(),
            "behind_paste": legacy.handoff.waiting(),
            "flushed": input.flushed(),
            "latched": legacy.band.control,
        })
    }

    fn add(&mut self, call: Value, app_state: &App, out: &[Out]) {
        self.opened.extend(out.iter().filter_map(|out| match out {
            Out::Open(surface) => Some(*surface),
            _ => None,
        }));
        let mut call = call;
        call["app"] = app(app_state);
        call["sends"] = out
            .iter()
            .filter_map(|out| match out {
                Out::Send(term, sent) => {
                    Some(json!([format!("{:?}", term.name), term.link, item(sent)]))
                }
                _ => None,
            })
            .collect();
        call["keyboard"] = out.contains(&Out::Keyboard).into();
        call["gone"] = out
            .iter()
            .filter_map(|out| match out {
                Out::Gone(surface) => Some(surface.name()),
                _ => None,
            })
            .collect();
        self.log.push(call.to_string());
    }
}

impl Machine for Recorded {
    fn new(app: &App, timing: Timing) -> Self {
        let mut recorded = Self {
            legacy: Legacy::new(app, timing),
            log: Vec::new(),
            opened: Vec::new(),
            keys_down: 0,
        };
        let state = recorded.state(app);
        recorded.add(json!({"call": "new", "state": state}), app, &[]);
        recorded
    }

    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out> {
        if let Step::TapOpen(surface) = step
            && let Some(at) = self.opened.iter().position(|opened| *opened == surface)
        {
            self.opened.remove(at);
            return self.legacy.app_changed(app, step);
        }
        let small = self.legacy.small;
        let out = self.legacy.app_changed(app, step);
        // The lab lays the window out again with this step.
        let fits = small != app.small;
        let word = if fits { "fit".into() } else { step_name(step) };
        self.add(json!({"call": "change", "step": word}), app, &out);
        out
    }
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out> {
        let out = self.legacy.tap_field(app, field);
        self.add(json!({"call": "tap_field", "field": field}), app, &out);
        out
    }
    fn tap_terminal(&mut self, app: &App) -> Vec<Out> {
        let out = self.legacy.tap_terminal(app);
        self.add(json!({"call": "tap_terminal"}), app, &out);
        out
    }
    fn key_down(&mut self, app: &App, press: &Stroke, repeat: bool) -> (Answer, Vec<Out>) {
        let (answer, out) = self.legacy.key_down(app, press, repeat);
        let call = json!({
            "call": "key_down",
            "stroke": stroke(press),
            "repeat": repeat,
            "taken": answer == Answer::Taken,
        });
        self.add(call, app, &out);
        (answer, out)
    }
    fn key_up(&mut self, app: &App, key: &str) -> Vec<Out> {
        let out = self.legacy.key_up(app, key);
        self.add(json!({"call": "key_up", "key": key}), app, &out);
        out
    }
    fn ime_press(&mut self, app: &App, alt: bool) -> (bool, Vec<Out>) {
        let (first, out) = self.legacy.ime_press(app, alt);
        self.add(json!({"call": "ime_press", "first": first}), app, &out);
        (first, out)
    }
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out> {
        let out = self.legacy.insert(app, whole, text);
        let call = json!({"call": "insert", "whole": whole, "text": text});
        self.add(call, app, &out);
        out
    }
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out> {
        let out = self.legacy.mark(app, text);
        self.add(json!({"call": "mark", "text": text}), app, &out);
        out
    }
    fn before_caret(&self, app: &App) -> String {
        self.legacy.before_caret(app)
    }
    fn erase(&mut self, app: &App, count: usize) -> Vec<Out> {
        let out = self.legacy.erase(app, count);
        self.add(json!({"call": "erase", "count": count}), app, &out);
        out
    }
    fn band_control(&mut self, app: &App) -> Vec<Out> {
        let out = self.legacy.band_control(app);
        self.add(json!({"call": "band_control"}), app, &out);
        out
    }
    fn band_key(&mut self, app: &App, press: &Stroke) -> Vec<Out> {
        let out = self.legacy.band_key(app, press);
        self.add(json!({"call": "band_key", "key": press.key}), app, &out);
        out
    }

    fn observe(&mut self, app: &App, responder: bool, keys_down: usize) -> Vec<Out> {
        self.keys_down = keys_down;
        self.legacy.observe(app, responder, keys_down)
    }
    fn drains(&mut self) -> bool {
        self.legacy.drains()
    }
    fn quiet(&mut self, app: &App, did: Quiet) -> Vec<Out> {
        let task = self.legacy.tasks.front().map(|task| match task {
            Task::Retire => "retire",
            Task::FieldOpened => "field_opened",
            Task::InputRestored => "input_restored",
        });
        // `Restored::Text` is the SDK's to say: whether the text view took
        // first responder.
        let text = self.legacy.gate_takes_text(app);
        let out = self.legacy.quiet(app, did);
        let call = json!({
            "call": "quiet",
            "task": task,
            "text": text,
            "keys_down": self.keys_down,
        });
        self.add(call, app, &out);
        out
    }
    fn told(&mut self, app: &App) -> Vec<Out> {
        self.legacy.told(app)
    }
    fn paste_done(&mut self, app: &App, ok: bool) -> Vec<Out> {
        let out = self.legacy.paste_done(app, ok);
        self.add(json!({"call": "paste_done", "ok": ok}), app, &out);
        out
    }
    fn drawn(&mut self, app: &App) -> Vec<Out> {
        let out = self.legacy.drawn(app);
        let state = self.state(app);
        self.add(json!({"call": "drawn", "state": state}), app, &out);
        out
    }
    fn replaced(&mut self, app: &App, went: Replaced) -> Vec<Out> {
        let out = self.legacy.replaced(app, went);
        let state = self.state(app);
        let (held, first_responder) = match went {
            Replaced::KeyHeld => (true, false),
            Replaced::Done { first_responder } => (false, first_responder),
        };
        let call = json!({
            "call": "replaced",
            "held": held,
            "first_responder": first_responder,
            "state": state,
        });
        self.add(call, app, &out);
        out
    }

    fn accepts(&self, app: &App) -> bool {
        self.legacy.accepts(app)
    }
    fn marked(&self, app: &App) -> String {
        self.legacy.marked(app)
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        self.legacy.field(surface, field)
    }
    fn holds(&self) -> String {
        self.legacy.holds()
    }
    fn has_band(&self, app: &App) -> bool {
        self.legacy.has_band(app)
    }
    fn describe(&self, app: &App) -> Vec<(&'static str, String)> {
        self.legacy.describe(app)
    }
}
