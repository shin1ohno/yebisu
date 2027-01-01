//! The lab behind the public page: the same events for two versions of the
//! input code, and where each key went. Requests and answers are JSON.
use serde_json::{Value, json};
use yebisu_input::{Item, Phase};

use crate::{
    app::{App, Link, Name, Spot, Surface, Term},
    fresh::Fresh,
    ghost::{PASTED, State, Token, What, Word},
    legacy::Legacy,
    machine::Machine,
    sim::{Event, Sim},
    step::{Key, Reset, Source, Step, Tongue},
    uikit::{Job, Route, Timing},
};

/// Steps UIKit takes by itself in a row, at most.
const REST: usize = 32;

fn surface(name: &str) -> Option<Surface> {
    Surface::ALL
        .into_iter()
        .find(|surface| surface.name() == name)
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "letter" => Key::Letter,
        "second" => Key::Second,
        "accent" => Key::Accent,
        "return" => Key::Return,
        "escape" => Key::Escape,
        "delete" => Key::Delete,
        "arrow" => Key::Arrow,
        "quote" => Key::Quote,
        "option" => Key::Option,
        "alt-dead" => Key::AltDead,
        "command" => Key::Command,
        "prefix" => Key::Prefix,
        "space" => Key::Space,
        "comma" => Key::Comma,
        "tab" => Key::Tab,
        "function" => Key::Function,
        "interrupt" => Key::Interrupt,
        "control" => Key::Control,
        "paste" => Key::Paste,
        name => Key::Open(surface(name.strip_prefix("open:")?)?),
    })
}

/// A step by the name the page uses, `verb` or `verb:object`.
pub fn step(name: &str) -> Option<Step> {
    let (verb, object) = name.split_once(':').unwrap_or((name, ""));
    Some(match verb {
        "press" => Step::Press(key(object)?),
        "lift" => Step::Lift(key(object)?),
        "repeat" => Step::Repeat,
        "soft-letter" => Step::SoftLetter,
        "soft-return" => Step::SoftReturn,
        "soft-delete" => Step::SoftDelete,
        "band-control" => Step::BandControl,
        "band-escape" => Step::BandEscape,
        "dictate" => Step::Dictate,
        "hide-keyboard" => Step::HideKeyboard,
        "switch-source" => Step::SwitchSource,
        "switch-korean" => Step::SwitchKorean,
        "accept" => Step::Accept,
        "accept-part" => Step::AcceptPart,
        "abandon" => Step::Abandon,
        "turn" => Step::Turn,
        "quiet" => Step::Quiet,
        "refresh" => Step::Refresh,
        "remark" => Step::Remark,
        "told" => Step::Told(match object {
            "commits" => Reset::Commits,
            _ => Reset::Forgets,
        }),
        "acquire" => Step::Acquire,
        "resign" => Step::Resign,
        "open" => Step::TapOpen(surface(object)?),
        "close" => Step::TapClose,
        "tap-field" => Step::TapField(object.parse().ok()?),
        "tap-terminal" => Step::TapTerminal,
        "job" => Step::Job,
        "job-done" => Step::JobDone,
        "menu" => Step::Menu,
        "menu-gone" => Step::MenuGone,
        "tap-paste" => Step::TapPaste,
        "paste-ready" => Step::PasteReady,
        "paste-failed" => Step::PasteFailed,
        "switch-tab" => Step::SwitchTab(if object == "B" { Name::B } else { Name::A }),
        "answer" => Step::Answer,
        "answer-early" => Step::AnswerEarly,
        "answer-failed" => Step::AnswerFailed,
        "detach" => Step::Detach,
        "attach" => Step::Attach,
        "remote-focus" => Step::RemoteFocus(if object == "B" { Name::B } else { Name::A }),
        "popup" => Step::Popup,
        "popup-gone" => Step::PopupGone,
        "resize" => Step::Resize,
        "frame" => Step::Frame,
        "report-all" => Step::ReportAll,
        "drop" => Step::Drop,
        "redial" => Step::Redial,
        "background" => Step::Background,
        "foreground" => Step::Return,
        "switch-host" => Step::SwitchHost,
        _ => return None,
    })
}

/// The name `step` takes for this step.
pub fn step_name(step: Step) -> String {
    let key = |key: Key| match key {
        Key::Letter => "letter".to_owned(),
        Key::Second => "second".into(),
        Key::Accent => "accent".into(),
        Key::Return => "return".into(),
        Key::Escape => "escape".into(),
        Key::Delete => "delete".into(),
        Key::Arrow => "arrow".into(),
        Key::Quote => "quote".into(),
        Key::Option => "option".into(),
        Key::AltDead => "alt-dead".into(),
        Key::Command => "command".into(),
        Key::Prefix => "prefix".into(),
        Key::Space => "space".into(),
        Key::Comma => "comma".into(),
        Key::Tab => "tab".into(),
        Key::Function => "function".into(),
        Key::Interrupt => "interrupt".into(),
        Key::Control => "control".into(),
        Key::Paste => "paste".into(),
        Key::Open(surface) => format!("open:{}", surface.name()),
    };
    let tab = |name: Name| if name == Name::B { "B" } else { "A" };
    match step {
        Step::Press(pressed) => format!("press:{}", key(pressed)),
        Step::Lift(lifted) => format!("lift:{}", key(lifted)),
        Step::Repeat => "repeat".into(),
        Step::SoftLetter => "soft-letter".into(),
        Step::SoftReturn => "soft-return".into(),
        Step::SoftDelete => "soft-delete".into(),
        Step::BandControl => "band-control".into(),
        Step::BandEscape => "band-escape".into(),
        Step::Dictate => "dictate".into(),
        Step::HideKeyboard => "hide-keyboard".into(),
        Step::SwitchSource => "switch-source".into(),
        Step::SwitchKorean => "switch-korean".into(),
        Step::Accept => "accept".into(),
        Step::AcceptPart => "accept-part".into(),
        Step::Abandon => "abandon".into(),
        Step::Turn => "turn".into(),
        Step::Quiet => "quiet".into(),
        Step::Refresh => "refresh".into(),
        Step::Remark => "remark".into(),
        Step::Told(Reset::Commits) => "told:commits".into(),
        Step::Told(_) => "told:forgets".into(),
        Step::Acquire => "acquire".into(),
        Step::Resign => "resign".into(),
        Step::TapOpen(surface) => format!("open:{}", surface.name()),
        Step::TapClose => "close".into(),
        Step::TapField(field) => format!("tap-field:{field}"),
        Step::TapTerminal => "tap-terminal".into(),
        Step::Job => "job".into(),
        Step::JobDone => "job-done".into(),
        Step::Menu => "menu".into(),
        Step::MenuGone => "menu-gone".into(),
        Step::TapPaste => "tap-paste".into(),
        Step::PasteReady => "paste-ready".into(),
        Step::PasteFailed => "paste-failed".into(),
        Step::SwitchTab(name) => format!("switch-tab:{}", tab(name)),
        Step::Answer => "answer".into(),
        Step::AnswerEarly => "answer-early".into(),
        Step::AnswerFailed => "answer-failed".into(),
        Step::Detach => "detach".into(),
        Step::Attach => "attach".into(),
        Step::RemoteFocus(name) => format!("remote-focus:{}", tab(name)),
        Step::Popup => "popup".into(),
        Step::PopupGone => "popup-gone".into(),
        Step::Resize => "resize".into(),
        Step::Frame => "frame".into(),
        Step::ReportAll => "report-all".into(),
        Step::Drop => "drop".into(),
        Step::Redial => "redial".into(),
        Step::Background => "background".into(),
        Step::Return => "foreground".into(),
        Step::SwitchHost => "switch-host".into(),
    }
}

fn terminal(term: Term) -> &'static str {
    match term.name {
        Name::A => "A",
        Name::B => "B",
        Name::Popup => "popup",
        Name::Other => "other",
    }
}

fn spot(spot: Option<Spot>) -> Value {
    match spot {
        None => Value::Null,
        Some(Spot::Terminal(term)) => json!({"terminal": terminal(term)}),
        Some(Spot::Switch(term)) => json!({"terminal": terminal(term), "switching": true}),
        Some(Spot::Field(surface, field)) => json!({"field": surface.name(), "index": field}),
    }
}

/// What a step types.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    /// The language to compose in from now on.
    pub tongue: Option<Tongue>,
    /// The page gives every letter a code of its own, so that no two are taken
    /// for each other.
    pub char: Option<char>,
    /// The input source does not compose it: a digit or a sign in Korean, a
    /// space on the software keyboard.
    pub itself: bool,
}

/// One version of the input code with its own copy of the world.
#[derive(Clone)]
pub struct Side<M> {
    sim: Sim<M>,
    /// UIKit answers by itself after each step. Otherwise it does so in
    /// `rest`, and before a step that cannot come first.
    flows: bool,
}

impl<M: Machine> Side<M> {
    /// `filled`: fields open with the text they hold in the app, such as the
    /// name to change. The port of 2c5fd08 leaves them empty.
    pub fn new(hardware: bool, timing: Timing, flows: bool, filled: bool) -> Self {
        let app = App {
            hardware,
            filled,
            ..App::default()
        };
        Self {
            sim: Sim::new(app, timing),
            flows,
        }
    }

    /// Does a step if it is possible, and what UIKit does by itself before
    /// and after it.
    pub fn apply(&mut self, step: Step, typed: Typed) -> Value {
        let mut log = Vec::new();
        for _ in 0..REST {
            let Some(first) = self.first(step, typed.itself) else {
                break;
            };
            self.take(first, &mut log);
        }
        if self.possible(step) {
            let source = self.sim.uikit.source;
            if typed.itself {
                // As in a layout that composes nothing. It ends the syllable.
                self.sim.uikit.forget_word();
                self.sim.ghost.word = Word::Begins;
                self.sim.uikit.source = Source::Plain;
            }
            self.sim.next = typed.char;
            self.take(step, &mut log);
            self.sim.next = None;
            if typed.itself {
                self.sim.uikit.source = source;
            }
            if let Some(tongue) = typed.tongue
                && self.sim.uikit.marked.is_empty()
            {
                self.sim.app.tongue = tongue;
            }
            if self.flows {
                self.settle(&mut log);
            }
        }
        json!({"log": log, "state": self.state()})
    }

    /// Time passes until nothing is on its way out of UIKit.
    pub fn rest(&mut self) -> Value {
        let mut log = Vec::new();
        self.settle(&mut log);
        json!({"log": log, "state": self.state()})
    }

    fn settle(&mut self, log: &mut Vec<Value>) {
        for _ in 0..REST {
            let Some(step) = self.own() else {
                break;
            };
            self.take(step, log);
        }
    }

    /// What UIKit does next without anybody doing anything.
    fn own(&self) -> Option<Step> {
        let uikit = &self.sim.uikit;
        if !uikit.queue.is_empty() {
            return Some(uikit.next_turn());
        }
        if uikit.tell || self.sim.untold() {
            return Some(Step::Told(Reset::Forgets));
        }
        (!uikit.responder && uikit.wanted).then_some(Step::Acquire)
    }

    /// What comes before `step` can. `Sim::steps` does not offer a step until
    /// then: the app's block runs before the next thing a person does, and a
    /// finger does nothing while the text of a hardware key is on its way.
    fn first(&self, step: Step, itself: bool) -> Option<Step> {
        let uikit = &self.sim.uikit;
        if step.is_uikits() {
            return None;
        }
        if uikit.timing.is_mac() {
            let waits = uikit.types() || (step.is_by_hand() && !uikit.queue.is_empty());
            return waits.then_some(Step::Turn);
        }
        let source = matches!(
            step,
            Step::Accept
                | Step::AcceptPart
                | Step::Abandon
                | Step::SwitchSource
                | Step::SwitchKorean
                | Step::SoftLetter
                | Step::SoftReturn
                | Step::SoftDelete
                | Step::BandControl
                | Step::BandEscape
                | Step::Dictate
                | Step::HideKeyboard
        );
        if uikit.types() && (itself || source) {
            return Some(Step::Turn);
        }
        // After a stall the main queue comes behind all keys and touches that
        // waited. It is herdr-uikit that runs the core's block before each of
        // them (`Sim::before_input`); 2c5fd08 has nothing like that.
        let person = step.is_by_hand() && (!uikit.stalled || self.sim.input.strict());
        if uikit.queue.contains(&Job::Marker) && (person || uikit.told_early) {
            return Some(Step::Quiet);
        }
        let late = uikit.overdue && (uikit.tell || self.sim.untold());
        (late && person).then_some(Step::Told(Reset::Forgets))
    }

    /// Whether a dead key begins an accent. All accents have one name, so the
    /// record knows one at a time, as the search does (`Sim::typing_steps`).
    fn takes_accent(&self) -> bool {
        let uikit = &self.sim.uikit;
        uikit.source == Source::Plain
            && !uikit.dead
            && !uikit.accented
            && uikit.accent.is_none()
            && !self.sim.accent_used()
    }

    /// The lab prepares one paste at a time, and knows one pasted text in the
    /// open fields.
    fn pastes(&self) -> bool {
        let pasted = |token: &Token| token.what == What::Char(PASTED);
        let field = matches!(self.sim.app.cursor(), Some(Spot::Field(..)));
        !self.sim.paste && !(field && self.sim.ghost.tokens.iter().any(pasted))
    }

    fn possible(&self, step: Step) -> bool {
        let sim = &self.sim;
        let app = &sim.app;
        let down = |key: Key| sim.uikit.down.iter().any(|down| down.key == key);
        let soft = sim.uikit.responder && !sim.uikit.hidden;
        let up = app.link == Link::Up;
        match step {
            Step::Press(key) => {
                let takes = match key {
                    Key::Accent => self.takes_accent(),
                    Key::Paste => self.pastes(),
                    _ => true,
                };
                app.hardware && !down(key) && !app.background && takes
            }
            Step::Lift(key) => down(key),
            // It repeats when its text has come, and a letter that UIKit
            // types only in a composition (docs/uikit-facts.md F37).
            Step::Repeat => sim.repeating().is_some_and(|down| {
                let typed = down.key.is_letter() && down.route == Route::UiKit;
                let types = match sim.uikit.source {
                    Source::Composing => true,
                    Source::Plain => sim.uikit.timing.is_mac(),
                    Source::Syllables => false,
                };
                sim.uikit.queue.is_empty() && down.key != Key::Accent && (types || !typed)
            }),
            Step::SoftLetter
            | Step::SoftReturn
            | Step::SoftDelete
            | Step::BandControl
            | Step::BandEscape
            | Step::Dictate
            | Step::HideKeyboard => soft && !app.background,
            Step::Accept | Step::Abandon => !sim.uikit.marked.is_empty(),
            Step::AcceptPart => sim.uikit.marked.chars().nth(1).is_some(),
            Step::Turn => !sim.uikit.queue.is_empty(),
            Step::Quiet => sim.uikit.queue.contains(&Job::Marker),
            Step::Refresh => sim.uikit.marks_again(),
            Step::Remark => !sim.uikit.marked.is_empty(),
            Step::Told(_) => sim.uikit.tell || sim.untold(),
            Step::Acquire => !sim.uikit.responder && sim.uikit.wanted,
            Step::Resign => sim.uikit.responder,
            Step::TapOpen(surface) => {
                !app.background
                    && (app.top().is_none()
                        || (surface == Surface::Settings && !app.is_open(surface)))
            }
            Step::TapClose => app.top().is_some(),
            Step::TapField(field) => app.top().is_some_and(|top| field < top.surface.fields()),
            Step::Job => app.top().is_some_and(|top| top.surface.has_a_job()) && !app.busy,
            Step::JobDone => app.busy,
            Step::TapTerminal | Step::Menu => app.top().is_none() && !app.menu,
            Step::MenuGone => app.menu,
            Step::TapPaste => app.cursor().is_some() && !app.background && self.pastes(),
            Step::PasteReady | Step::PasteFailed => sim.paste,
            Step::SwitchTab(name) => {
                up && app.asked.is_none()
                    && app.top().is_none()
                    && !app.popup
                    && app.shown != Name::Other
                    && app.shown != name
            }
            Step::Detach => app.hardware,
            Step::Attach => !app.hardware,
            Step::Answer | Step::AnswerEarly | Step::AnswerFailed => up && app.asked.is_some(),
            Step::RemoteFocus(name) => {
                up && app.asked.is_none()
                    && !app.popup
                    && app.shown != name
                    && app.shown != Name::Other
            }
            Step::Popup => up && !app.popup && app.asked.is_none() && app.shown != Name::Other,
            Step::PopupGone => app.popup,
            Step::Resize => up && !app.waiting && app.asked.is_none(),
            Step::Frame => app.waiting || app.link == Link::Dialed,
            Step::Drop => up,
            Step::Redial => app.link == Link::Down,
            Step::Background => !app.background,
            Step::Return => app.background,
            Step::SwitchHost => {
                up && app.asked.is_none() && app.top().is_none() && !app.popup && !app.waiting
            }
            Step::SwitchSource | Step::SwitchKorean | Step::ReportAll => true,
        }
    }

    /// Does `step` and writes down what came of it, where the cursor was
    /// and whether the input source was at work, so that it uses up the keys.
    fn take(&mut self, step: Step, log: &mut Vec<Value>) {
        let sim = &self.sim;
        let uikit = &sim.uikit;
        // Behind a shortcut that waits it is the place that leads to.
        let cursor = spot(sim.place_to_be());
        let accent = uikit.dead || uikit.accent.is_some() || sim.accent_open();
        // Deletes on their way take the last of the composition: a key behind
        // them is no longer for it.
        let emptied = uikit.source == Source::Composing
            && !uikit.marked.is_empty()
            && sim.composition_left(sim.place_to_be()).is_empty();
        let composing = !sim.accent_open()
            && !emptied
            && (!uikit.marked.is_empty()
                || !sim.input.marked(&sim.app).is_empty()
                || (uikit.source == Source::Composing && uikit.types()));
        let syllable = sim.has_syllable() || !sim.input.waiting().is_empty();
        let here = uikit.dead && sim.ghost.accent_at(sim.place_to_be());
        let events: Vec<Value> = self
            .sim
            .apply(step)
            .into_iter()
            .map(|event| match event {
                Event::Arrived(term, item) => {
                    let (kind, text) = match item {
                        Item::Text(text) => ("text", text),
                        Item::Paste(_) => ("paste", String::new()),
                        Item::Key(stroke, Phase::Release) => ("release", stroke.key),
                        Item::Key(stroke, Phase::Repeat) => ("repeat", key_name(&stroke)),
                        Item::Key(stroke, Phase::Press) => ("key", key_name(&stroke)),
                    };
                    json!({"arrived": terminal(term), "kind": kind, "text": text})
                }
                Event::Refused(why) => json!({"refused": why}),
                Event::Fault(fault) => json!({"fault": fault.name()}),
            })
            .collect();
        log.push(json!({
            "step": step_name(step),
            "cursor": cursor,
            "composing": composing,
            "syllable": syllable,
            "accent": accent,
            "accent_here": here,
            "events": events,
            // The syllables UIKit works on, by their letters: one character
            // each for the program.
            "word": self.sim.uikit.word.iter().chain([&self.sim.uikit.open]).collect::<Vec<_>>(),
        }));
    }

    pub fn state(&self) -> Value {
        let sim = &self.sim;
        let app = &sim.app;
        let uikit = &sim.uikit;
        let open: Vec<Value> = app
            .open
            .iter()
            .map(|open| {
                let fields: Vec<String> = (0..open.surface.fields())
                    .map(|field| sim.input.field(open.surface, field))
                    .collect();
                json!({"surface": open.surface.name(), "cursor": open.cursor, "fields": fields})
            })
            .collect();
        let tokens: Vec<Value> = sim
            .ghost
            .tokens
            .iter()
            .filter_map(|token| {
                let (kind, text) = match token.what {
                    What::Char(char) => ("text", char.to_string()),
                    What::Key(key) => ("key", key.into()),
                    What::Erase => ("key", "backspace".into()),
                    What::Paste => ("paste", String::new()),
                    What::PasteKey => return None,
                };
                let state = match token.state {
                    State::Open => "open",
                    State::Landed => "landed",
                    State::Void | State::Loose => "void",
                };
                let spot = spot(token.spot);
                Some(json!({"kind": kind, "text": text, "spot": spot, "state": state}))
            })
            .collect();
        let inside: serde_json::Map<String, Value> = sim
            .input
            .describe(app)
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        json!({
            "cursor": spot(app.cursor()),
            "open": open,
            "link": match app.link { Link::Up => "up", Link::Down => "down", Link::Dialed => "dialed" },
            "shown": terminal(app.term(app.shown)),
            "popup": app.popup,
            "asked": app.asked.map(|name| terminal(app.term(name))),
            "waiting": app.waiting,
            "menu": app.menu,
            "background": app.background,
            "marked": sim.input.marked(app),
            // The end of a Korean word at the terminal, drawn like marked
            // text.
            "syllable": sim.input.waiting(),
            // The accent of a dead key, drawn there as well.
            "accent": sim.input.accent_waits() && sim.ghost.accent_at(sim.app.cursor()),
            "accented": uikit.dead
                || uikit.accent.is_some()
                || uikit.queue.iter().any(|job| matches!(job, Job::Accent(_)))
                || sim.accent_open(),
            "takes_accent": self.takes_accent(),
            "held": sim.input.holds(),
            "uikit": {
                "marked": sim.uikit.marked,
                // Typed, and not with the app yet.
                "holds": sim.uikit.holds(),
                "queued": sim.uikit.queue.len(),
                "responder": sim.uikit.responder,
                "hidden": sim.uikit.hidden,
                "source": match sim.uikit.source {
                    Source::Plain => "plain",
                    Source::Composing => "composing",
                    Source::Syllables => "syllables",
                },
                "down": sim.uikit.down.len(),
            },
            "paste": sim.paste,
            "typed": tokens,
            "inside": inside,
            // What typing would do now, if nobody touched the terminal.
            "stuck": sim.probe().iter().map(|fault| fault.name()).collect::<Vec<_>>(),
        })
    }
}

fn key_name(stroke: &yebisu_input::Stroke) -> String {
    use yebisu_input::Mods;
    let mut name = String::new();
    if stroke.mods.has(Mods::CONTROL) {
        name.push_str("ctrl-");
    }
    if stroke.mods.has(Mods::ALT) {
        name.push_str("alt-");
    }
    name + &stroke.key
}

/// Both versions side by side.
pub struct Session {
    fresh: Side<Fresh>,
    legacy: Side<Legacy>,
}

impl Session {
    pub fn new(request: &Value) -> Self {
        let flag = |name: &str, default: bool| request[name].as_bool().unwrap_or(default);
        let timing = match request["timing"].as_str() {
            Some("mac") => Timing::Queued,
            Some("stall") => Timing::Stalled,
            _ => Timing::Pad,
        };
        let hardware = flag("hardware", true);
        let flows = flag("flows", true);
        let filled = flag("filled", false);
        Self {
            fresh: Side::new(hardware, timing, flows, filled),
            legacy: Side::new(hardware, timing, flows, filled),
        }
    }

    /// `{"new": {...}}` starts over; `{"step": name, "char": "k"}` does one
    /// step in both versions, `rest` lets time pass; `{"flows": bool}` lets
    /// UIKit run by itself after each step.
    pub fn call(&mut self, request: &Value) -> Value {
        if request["new"].is_object() {
            *self = Self::new(&request["new"]);
        }
        if let Some(flows) = request["flows"].as_bool() {
            self.fresh.flows = flows;
            self.legacy.flows = flows;
        }
        let typed = Typed {
            char: request["char"]
                .as_str()
                .and_then(|text| text.chars().next()),
            itself: request["itself"] == true,
            tongue: match request["tongue"].as_str() {
                Some("ja") => Some(Tongue::Japanese),
                Some("zh") => Some(Tongue::Pinyin),
                Some("zhuyin") => Some(Tongue::Zhuyin),
                _ => None,
            },
        };
        let name = request["step"].as_str();
        if name == Some("rest") {
            return json!({"fresh": self.fresh.rest(), "legacy": self.legacy.rest()});
        }
        match name.map(step) {
            Some(Some(step)) => json!({
                "fresh": self.fresh.apply(step, typed),
                "legacy": self.legacy.apply(step, typed),
            }),
            Some(None) => json!({"error": "unknown step"}),
            None => json!({
                "fresh": {"log": [], "state": self.fresh.state()},
                "legacy": {"log": [], "state": self.legacy.state()},
            }),
        }
    }
}
