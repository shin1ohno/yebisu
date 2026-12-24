//! One run: the app, UIKit, the input code under test and the record of what
//! was typed, moved by one step at a time.
use yebisu_input::{Answer, Item, Mods, Stroke};

use crate::{
    app::{App, Link, Name, Open, Spot, Surface},
    ghost::{Fault, Ghost, State, What},
    machine::{Machine, Out, Replaced},
    step::{Key, Reset, Source, Step},
    uikit::{Down, Job, Route, Timing, UiKit},
};

/// What a step did, for the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `item` arrived in a terminal.
    Arrived(crate::app::Term, Item),
    Refused(&'static str),
    Fault(Fault),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sim<M> {
    pub app: App,
    pub uikit: UiKit,
    pub input: M,
    pub ghost: Ghost,
    /// A paste the app is preparing.
    pub paste: bool,
}

/// Characters a field may hold before the explorer stops typing into it.
const FIELD: usize = 2;
/// Presses whose text UIKit still owes.
const AHEAD: usize = 2;

pub fn stroke(key: Key, char: char) -> Stroke {
    match key {
        Key::Letter | Key::Accent => Stroke::typing(&char.to_string(), &char.to_string()),
        Key::Return => Stroke::new("enter", Mods::NONE),
        Key::Escape => Stroke::new("escape", Mods::NONE),
        Key::Delete => Stroke::new("backspace", Mods::NONE),
        Key::Arrow => Stroke::new("left", Mods::NONE),
        Key::Interrupt => Stroke::new("c", Mods::CONTROL),
        Key::Control => Stroke::new("a", Mods::CONTROL),
        Key::Open(Surface::Find) => Stroke::new("f", Mods::COMMAND),
        Key::Open(Surface::Palette) => Stroke::new("p", Mods::COMMAND.with(Mods::SHIFT)),
        Key::Open(_) => Stroke::new(",", Mods::COMMAND),
        Key::Paste => Stroke::new("v", Mods::COMMAND),
    }
}

impl<M: Machine> Sim<M> {
    pub fn new(app: App, timing: Timing) -> Self {
        let input = M::new(&app);
        Self {
            app,
            uikit: UiKit::new(timing),
            input,
            ghost: Ghost::default(),
            paste: false,
        }
    }

    fn fields(&self) -> Vec<((Surface, u8), String)> {
        self.app
            .open
            .iter()
            .flat_map(|open| (0..open.surface.fields()).map(|field| (open.surface, field)))
            .map(|(surface, field)| ((surface, field), self.input.field(surface, field)))
            .collect()
    }

    /// Every step that can happen now. `extra` allows steps that only the
    /// full exploration takes.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        let app = &self.app;
        let up = app.link == Link::Up;
        if !app.background {
            self.typing_steps(&mut steps);
            self.surface_steps(&mut steps);
        }
        if !self.uikit.queue.is_empty() {
            steps.push(Step::Turn);
        }
        if self.uikit.tell || (!self.uikit.marked.is_empty() && self.input.marked(app).is_empty()) {
            steps.push(Step::Told(Reset::Forgets));
            if !self.uikit.marked.is_empty() {
                steps.push(Step::Told(Reset::Commits));
            }
        }
        if self.uikit.responder {
            steps.push(Step::Resign);
        } else if self.uikit.wanted {
            steps.push(Step::Acquire);
        }
        if self.paste {
            steps.extend([Step::PasteReady, Step::PasteFailed]);
        }
        if up {
            match app.asked {
                Some(_) => steps.extend([Step::Answer, Step::AnswerFailed]),
                None => {
                    if app.waiting {
                        steps.push(Step::Frame);
                    } else {
                        steps.push(Step::Resize);
                    }
                    if app.popup {
                        steps.push(Step::PopupGone);
                    } else if app.shown != Name::Other {
                        steps.push(Step::Popup);
                        let other = if app.shown == Name::A {
                            Name::B
                        } else {
                            Name::A
                        };
                        steps.push(Step::RemoteFocus(other));
                    }
                }
            }
            steps.push(Step::Drop);
        } else {
            steps.push(if app.link == Link::Down {
                Step::Redial
            } else {
                Step::Frame
            });
        }
        steps.push(if app.background {
            Step::Return
        } else {
            Step::Background
        });
        steps
    }

    fn typing_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        let cursor = app.cursor();
        let room = self.ghost.letter().is_some()
            && self
                .ghost
                .tokens
                .iter()
                .filter(|token| token.spot == cursor)
                .count()
                < FIELD
            && self.uikit.queue.len() < AHEAD
            && self.uikit.marked.chars().count() < FIELD;
        let keys_waiting = self
            .ghost
            .tokens
            .iter()
            .any(|token| matches!(token.what, What::Key(_)));
        let composing = !self.uikit.marked.is_empty();
        if app.hardware && self.uikit.down.len() < 2 {
            let free = |key: Key| !self.uikit.down.iter().any(|down| down.key == key);
            if room && free(Key::Letter) {
                steps.push(Step::Press(Key::Letter));
                if self.uikit.source == Source::Plain
                    && self.uikit.accent.is_none()
                    && !self.accent_used()
                {
                    steps.push(Step::Press(Key::Accent));
                }
            }
            if self.uikit.queue.len() < AHEAD && !keys_waiting {
                let keys = [
                    Key::Return,
                    Key::Escape,
                    Key::Delete,
                    Key::Arrow,
                    Key::Interrupt,
                    Key::Control,
                ];
                steps.extend(keys.into_iter().filter(|key| free(*key)).map(Step::Press));
                steps.extend(
                    [Surface::Find, Surface::Palette, Surface::Settings]
                        .into_iter()
                        .map(Key::Open)
                        .filter(|key| free(*key))
                        .map(Step::Press),
                );
                if !self.paste && free(Key::Paste) {
                    steps.push(Step::Press(Key::Paste));
                }
            }
        }
        for down in &self.uikit.down {
            steps.push(Step::Lift(down.key));
        }
        if let Some(down) = self.uikit.down.last()
            && self.repeats(down)
        {
            steps.push(Step::Repeat);
        }
        if self.uikit.responder && !self.uikit.hidden {
            if room {
                steps.push(Step::SoftLetter);
                if !composing {
                    steps.push(Step::Dictate);
                }
            }
            if !keys_waiting {
                steps.extend([Step::SoftReturn, Step::SoftDelete]);
                if self.input.has_band(app) {
                    steps.extend([Step::BandEscape, Step::BandControl]);
                }
            }
            steps.push(Step::HideKeyboard);
        }
        if composing {
            steps.extend([Step::Accept, Step::AcceptTwice, Step::Abandon]);
        } else {
            steps.push(Step::SwitchSource);
        }
    }

    fn accent_used(&self) -> bool {
        self.ghost
            .tokens
            .iter()
            .any(|token| token.what == What::Char('^'))
    }

    /// At most one repeat is on its way, so the state stays finite.
    fn repeats(&self, down: &Down) -> bool {
        let waiting = |what| {
            self.ghost
                .tokens
                .iter()
                .filter(|token| token.what == what)
                .count()
        };
        match down.key {
            Key::Letter => {
                waiting(What::Char(down.char)) <= 1
                    && self.uikit.queue.len() < AHEAD
                    && self.uikit.marked.chars().count() < FIELD
            }
            Key::Arrow | Key::Delete | Key::Control => {
                !self
                    .ghost
                    .tokens
                    .iter()
                    .any(|token| matches!(token.what, What::Key(_)))
                    && self.uikit.queue.len() < AHEAD
            }
            _ => self.uikit.queue.len() < AHEAD,
        }
    }

    fn surface_steps(&self, steps: &mut Vec<Step>) {
        let app = &self.app;
        match app.top() {
            Some(top) => {
                steps.push(Step::TapClose);
                for field in 0..top.surface.fields() {
                    if top.cursor != Some(field) {
                        steps.push(Step::TapField(field));
                    }
                }
            }
            None => {
                steps.push(Step::TapTerminal);
                if app.menu {
                    steps.push(Step::MenuGone);
                } else {
                    steps.push(Step::Menu);
                }
                if app.link == Link::Up && app.asked.is_none() && !app.popup {
                    if app.shown != Name::Other {
                        let other = if app.shown == Name::A {
                            Name::B
                        } else {
                            Name::A
                        };
                        steps.push(Step::SwitchTab(other));
                    }
                    steps.push(Step::SwitchHost);
                }
            }
        }
        for surface in Surface::ALL {
            if app.top().is_none() || (surface == Surface::Settings && !app.is_open(surface)) {
                steps.push(Step::TapOpen(surface));
            }
        }
    }

    /// Does `step` and reports what arrived and what went wrong.
    pub fn apply(&mut self, step: Step) -> Vec<Event> {
        let mut events = Vec::new();
        let mut faults = Vec::new();
        let mut deleted = false;
        self.act(step, &mut deleted, &mut events, &mut faults);
        let out = self.input.drawn(&self.app);
        self.take(out, step, &mut events, &mut faults);
        if self.input.accepts(&self.app) {
            if !self.uikit.responder && !self.uikit.hidden && !matches!(step, Step::Resign) {
                self.uikit.wanted = true;
            }
        } else if self.uikit.responder {
            self.uikit.responder = false;
            self.uikit.wanted = false;
            self.commit_on_resign(&mut events, &mut faults);
        }
        let fields = self.fields();
        let mut held = self.input.holds();
        held.push_str(&self.uikit.holds());
        self.ghost
            .check(&self.app, &fields, &held, deleted, &mut faults);
        faults.sort();
        faults.dedup();
        events.extend(faults.into_iter().map(Event::Fault));
        events
    }

    /// The text view gives up first responder: UIKit ends its composition by
    /// unmarking it.
    fn commit_on_resign(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        self.unmark(events, faults);
        self.uikit.marked.clear();
        self.uikit.accent = None;
    }

    fn act(
        &mut self,
        step: Step,
        deleted: &mut bool,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let cursor = self.app.cursor();
        match step {
            Step::Press(key) => self.press(key, deleted, events, faults),
            Step::Repeat => self.repeat(deleted, events, faults),
            Step::Lift(key) => {
                let Some(at) = self.uikit.down.iter().position(|down| down.key == key) else {
                    return;
                };
                let down = self.uikit.down.remove(at);
                let out = self.input.key_up(&self.app, &stroke(key, down.char).key);
                self.take(out, step, events, faults);
                self.stuck(faults);
            }
            Step::SoftLetter => {
                let Some(char) = self.ghost.letter() else {
                    return;
                };
                self.ghost.typed(What::Char(char), cursor);
                self.run(Job::Letter(char), deleted, events, faults);
            }
            Step::Dictate => {
                let Some(char) = self.ghost.letter() else {
                    return;
                };
                self.ghost.typed(What::Char(char), cursor);
                let out = self.input.insert(&self.app, false, &char.to_string());
                self.take(out, step, events, faults);
            }
            Step::SoftReturn => self.run(Job::Return, deleted, events, faults),
            Step::SoftDelete => self.run(Job::Delete, deleted, events, faults),
            Step::BandControl => {
                let out = self.input.band_control(&self.app);
                self.take(out, step, events, faults);
            }
            Step::BandEscape => {
                if self.uikit.marked.is_empty() && self.input.has_band(&self.app) {
                    self.expect_key("escape", cursor);
                    let out = self.input.band_key(&self.app, &stroke(Key::Escape, ' '));
                    self.take(out, step, events, faults);
                    self.closed_by_key("escape", cursor);
                }
            }
            Step::HideKeyboard => {
                self.uikit.hidden = true;
                self.uikit.responder = false;
                self.uikit.wanted = false;
                self.commit_on_resign(events, faults);
            }
            Step::SwitchSource => {
                self.uikit.source = match self.uikit.source {
                    Source::Plain => Source::Composing,
                    Source::Composing => Source::Plain,
                };
            }
            Step::Accept => self.accept(false, events, faults),
            Step::AcceptTwice => self.accept(true, events, faults),
            Step::Abandon => self.run(Job::Escape, deleted, events, faults),
            Step::Turn => {
                if let Some(job) = self.uikit.queue.pop_front() {
                    self.run(job, deleted, events, faults);
                }
            }
            Step::Told(reset) => {
                if self.input.marked(&self.app).is_empty() {
                    let text = std::mem::take(&mut self.uikit.marked);
                    match reset {
                        Reset::Forgets => {}
                        Reset::Commits => {
                            let out = self.input.insert(&self.app, false, &text);
                            self.take(out, step, events, faults);
                        }
                        Reset::Keeps => self.uikit.marked = text,
                    }
                }
                if std::mem::take(&mut self.uikit.tell) {
                    let out = self.input.told(&self.app);
                    self.take(out, step, events, faults);
                }
            }
            Step::Acquire => {
                self.uikit.responder = true;
                self.uikit.wanted = false;
            }
            Step::Resign => {
                self.uikit.responder = false;
                self.uikit.wanted = false;
                self.commit_on_resign(events, faults);
            }
            Step::PasteReady | Step::PasteFailed => {
                self.paste = false;
                if step == Step::PasteFailed {
                    self.ghost.tokens.retain(|token| token.what != What::Paste);
                }
                let out = self.input.paste_done(&self.app, step == Step::PasteReady);
                self.take(out, step, events, faults);
            }
            Step::TapField(field) => {
                if let Some(top) = self.app.open.last_mut() {
                    top.cursor = Some(field);
                }
                self.uikit.hidden = false;
                let out = self.input.tap_field(&self.app, field);
                self.take(out, step, events, faults);
            }
            Step::TapTerminal => {
                self.uikit.hidden = false;
                let out = self.input.tap_terminal(&self.app);
                self.take(out, step, events, faults);
            }
            _ => {
                self.change(step);
                let out = self.input.app_changed(&self.app, step);
                self.take(out, step, events, faults);
            }
        }
    }

    /// Steps that only change what the app shows.
    fn change(&mut self, step: Step) {
        let app = &mut self.app;
        match step {
            Step::TapOpen(surface) => {
                app.menu = false;
                self.uikit.hidden = false;
                app.open.push(Open {
                    surface,
                    cursor: surface.starts_with_cursor().then_some(0),
                });
            }
            Step::TapClose => {
                app.open.pop();
            }
            Step::Menu => app.menu = true,
            Step::MenuGone => app.menu = false,
            Step::SwitchTab(name) => {
                app.menu = false;
                app.asked = Some(name);
            }
            Step::Answer => {
                if let Some(name) = app.asked.take() {
                    app.shown = name;
                    app.waiting = false;
                }
            }
            Step::AnswerFailed => app.asked = None,
            Step::RemoteFocus(name) => app.shown = name,
            Step::Popup => app.popup = true,
            Step::PopupGone => app.popup = false,
            Step::Resize => app.waiting = true,
            Step::Frame => {
                app.waiting = false;
                if app.link == Link::Dialed {
                    app.link = Link::Up;
                }
            }
            Step::ReportAll => app.report_all = !app.report_all,
            Step::Drop => {
                app.link = Link::Down;
                app.asked = None;
                app.popup = false;
                app.waiting = false;
            }
            Step::Redial => {
                app.link = Link::Dialed;
                app.generation = !app.generation;
            }
            Step::Background => {
                app.background = true;
                self.uikit.down.clear();
            }
            Step::Return => app.background = false,
            Step::SwitchHost => {
                app.menu = false;
                app.shown = if app.shown == Name::Other {
                    Name::A
                } else {
                    Name::Other
                };
            }
            _ => {}
        }
    }

    #[allow(clippy::only_used_in_recursion)]
    fn take(
        &mut self,
        out: Vec<Out>,
        step: Step,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        for out in out {
            match out {
                Out::Send(term, item) => {
                    self.ghost.sent(term, &item, faults);
                    self.ghost.owes(term, &item, self.app.report_all);
                    events.push(Event::Arrived(term, item));
                }
                Out::Open(surface) => {
                    self.change(Step::TapOpen(surface));
                    let out = self.input.app_changed(&self.app, Step::TapOpen(surface));
                    self.take(out, step, events, faults);
                }
                Out::Close => {
                    self.change(Step::TapClose);
                    let out = self.input.app_changed(&self.app, Step::TapClose);
                    self.take(out, step, events, faults);
                }
                Out::Paste => {
                    self.ghost.typed(What::Paste, self.app.cursor());
                    self.paste = true;
                }
                Out::AskQuiet => self.uikit.queue.push_back(Job::Marker),
                Out::AskTold => self.uikit.tell = true,
                Out::Keyboard => {
                    self.uikit.hidden = false;
                    if !self.uikit.responder {
                        self.uikit.wanted = true;
                    }
                }
                Out::Refused(why) => events.push(Event::Refused(why)),
                Out::Gone(surface) => {
                    let open = &mut self.app.open;
                    if let Some(at) = open.iter().rposition(|open| open.surface == surface) {
                        open.remove(at);
                    }
                }
                Out::EndComposition => {
                    self.uikit.marked.clear();
                    self.uikit.accent = None;
                }
                Out::Replace { held_keys } => {
                    let went = self.replace_view(held_keys);
                    let out = self.input.replaced(&self.app, went);
                    self.take(out, step, events, faults);
                }
            }
        }
    }

    /// herdr-uikit's retirement of the text view: the old view's callbacks
    /// reach nobody any more, and the new one is first responder if the old
    /// one was or was about to be.
    fn replace_view(&mut self, held_keys: bool) -> Replaced {
        let uikit = &mut self.uikit;
        if !held_keys && !uikit.down.is_empty() {
            return Replaced::KeyHeld;
        }
        uikit.marked.clear();
        uikit.accent = None;
        uikit.queue.retain(|job| *job == Job::Marker);
        uikit.responder |= std::mem::take(&mut uikit.wanted);
        Replaced::Done {
            first_responder: uikit.responder,
        }
    }

    /// A key for the terminal is expected to arrive there.
    fn expect_key(&mut self, key: &'static str, cursor: Option<Spot>) {
        if matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.ghost.typed(What::Key(key), cursor);
        }
    }

    /// The app may use Escape, or a closing Return, for itself.
    fn closed_by_key(&mut self, _: &'static str, _: Option<Spot>) {}

    fn press(
        &mut self,
        key: Key,
        deleted: &mut bool,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let cursor = self.app.cursor();
        let char = match key {
            Key::Letter => match self.ghost.letter() {
                Some(char) => char,
                None => return,
            },
            Key::Accent => '^',
            _ => ' ',
        };
        let stroke = stroke(key, char);
        let app_marked = !self.input.marked(&self.app).is_empty();
        let chord = stroke.mods.has(Mods::COMMAND) || stroke.mods.has(Mods::CONTROL);
        match key {
            Key::Letter | Key::Accent => self.ghost.typed(What::Char(char), cursor),
            // With marked text these are the input source's; it uses them up.
            Key::Return | Key::Escape | Key::Delete | Key::Arrow if app_marked => {}
            Key::Return => self.expect_key("enter", cursor),
            Key::Escape => self.expect_key("escape", cursor),
            Key::Delete => self.expect_key("backspace", cursor),
            Key::Arrow => self.expect_key("left", cursor),
            Key::Interrupt => {
                if app_marked {
                    let text = self.input.marked(&self.app);
                    self.ghost.void(&text);
                }
                self.expect_key("c", cursor);
            }
            // While a composition is open it is the input source's.
            Key::Control if app_marked => {}
            Key::Control => self.expect_key("a", cursor),
            Key::Open(_) | Key::Paste => {}
        }
        *deleted |= key == Key::Delete;
        // herdr-uikit's routing (key_routing.rs).
        let mut route = Route::UiKit;
        let mut out = Vec::new();
        let printable = matches!(key, Key::Letter | Key::Accent);
        let uikit_first = !chord
            && (app_marked
                || (printable && self.uikit.source == Source::Composing && {
                    let (first, asks) = self.input.ime_press(&self.app);
                    out = asks;
                    first
                }));
        // The press is down before the app hears of it.
        self.uikit.down.push(Down { key, char, route });
        if !uikit_first {
            let (answer, asks) = self.input.key_down(&self.app, &stroke, false);
            if answer == Answer::Taken {
                route = Route::App;
            }
            out.extend(asks);
        }
        if let Some(down) = self.uikit.down.last_mut() {
            down.route = route;
        }
        if route == Route::UiKit && self.uikit.responder {
            self.type_key(key, char, deleted, events, faults);
        } else if route == Route::UiKit && !self.uikit.hidden {
            self.uikit.wanted = true;
        }
        self.take(out, Step::Press(key), events, faults);
    }

    /// UIKit's text system gets a press.
    fn type_key(
        &mut self,
        key: Key,
        char: char,
        deleted: &mut bool,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let job = match key {
            Key::Letter => Job::Letter(char),
            Key::Accent => Job::Accent(char),
            Key::Return => Job::Return,
            Key::Escape => Job::Escape,
            Key::Delete => Job::Delete,
            _ => return,
        };
        match self.uikit.timing {
            Timing::AtOnce => self.run(job, deleted, events, faults),
            Timing::Queued => self.uikit.queue.push_back(job),
        }
    }

    fn repeat(&mut self, deleted: &mut bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let Some(down) = self.uikit.down.last().copied() else {
            return;
        };
        let cursor = self.app.cursor();
        let stroke = stroke(down.key, down.char);
        *deleted |= down.key == Key::Delete;
        let before = self.ghost.clone();
        if down.key == Key::Letter {
            self.ghost.typed(What::Char(down.char), cursor);
        }
        match down.route {
            Route::App => {
                let expected = self.ghost.clone();
                self.ghost = before;
                let (_, out) = self.input.key_down(&self.app, &stroke, true);
                // A repeat may be dropped once its place changed; what does
                // arrive must be for the place the key went down in.
                let sends = out.iter().any(|out| matches!(out, Out::Send(..)))
                    || self.input.holds().contains(down.char)
                    || self.input.holds_repeat();
                if down.key == Key::Letter {
                    if sends || cursor.is_some_and(|spot| matches!(spot, Spot::Field(..))) {
                        self.ghost = expected;
                        self.forgive(down.char);
                    }
                } else if sends {
                    self.expect_key(crate::ghost::name(&stroke.key), cursor);
                }
                self.take(out, Step::Repeat, events, faults);
            }
            Route::UiKit if self.uikit.responder => {
                self.type_key(down.key, down.char, deleted, events, faults);
            }
            Route::UiKit => self.ghost = before,
        }
    }

    /// A repeated letter that the input code did not take is not typed.
    fn forgive(&mut self, char: char) {
        let shown: usize = self
            .fields()
            .iter()
            .map(|(_, text)| text.matches(char).count())
            .sum();
        let held = self.input.holds().matches(char).count();
        let known = self
            .ghost
            .tokens
            .iter()
            .filter(|token| token.what == What::Char(char))
            .count();
        if known > shown + held && matches!(self.app.cursor(), Some(Spot::Field(..))) {
            self.ghost.tokens.pop();
        }
    }

    /// The input source works on one key.
    fn run(
        &mut self,
        job: Job,
        deleted: &mut bool,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let cursor = self.app.cursor();
        let composing = !self.uikit.marked.is_empty();
        let out = match job {
            Job::Marker => self.input.quiet(&self.app),
            Job::Letter(char) if self.uikit.source == Source::Composing => {
                self.uikit.marked.push(char);
                self.input.mark(&self.app, &self.uikit.marked)
            }
            Job::Letter(char) => {
                let mut text: String = self.uikit.accent.take().into_iter().collect();
                text.push(char);
                self.input.insert(&self.app, false, &text)
            }
            Job::Accent(char) => {
                self.uikit.accent = Some(char);
                Vec::new()
            }
            Job::Return if composing => {
                self.accept(false, events, faults);
                Vec::new()
            }
            Job::Return => {
                // A lone control character is a key (herdr-uikit editing.rs).
                self.expect_key("enter", cursor);
                self.tap(Key::Return)
            }
            Job::Escape if composing => {
                let text = std::mem::take(&mut self.uikit.marked);
                self.ghost.void(&text);
                if self.input.marked(&self.app).is_empty() {
                    Vec::new()
                } else {
                    self.input.insert(&self.app, true, "")
                }
            }
            Job::Escape => Vec::new(),
            Job::Delete if composing => {
                *deleted = true;
                let gone = self.uikit.marked.pop();
                self.ghost.void(&gone.into_iter().collect::<String>());
                if self.uikit.marked.is_empty() {
                    if self.input.marked(&self.app).is_empty() {
                        Vec::new()
                    } else {
                        self.input.insert(&self.app, true, "")
                    }
                } else {
                    self.input.mark(&self.app, &self.uikit.marked)
                }
            }
            Job::Delete => {
                *deleted = true;
                self.expect_key("backspace", cursor);
                self.tap(Key::Delete)
            }
        };
        self.take(out, Step::Turn, events, faults);
    }

    fn tap(&mut self, key: Key) -> Vec<Out> {
        let stroke = stroke(key, ' ');
        let (_, mut out) = self.input.key_down(&self.app, &stroke, false);
        out.extend(self.input.key_up(&self.app, &stroke.key));
        out
    }

    /// The composition is accepted: UIKit inserts its text, and at times
    /// unmarks it first and then inserts the same text.
    fn accept(&mut self, twice: bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = self.uikit.marked.clone();
        if twice {
            self.unmark(events, faults);
        }
        self.uikit.marked.clear();
        let out = self.input.insert(&self.app, false, &text);
        self.take(out, Step::Accept, events, faults);
    }

    /// `unmarkText`: herdr-uikit reads the app's marked text and commits it.
    fn unmark(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = self.input.marked(&self.app);
        if !text.is_empty() {
            let out = self.input.insert(&self.app, true, &text);
            self.take(out, Step::Accept, events, faults);
        }
    }

    fn stuck(&self, faults: &mut Vec<Fault>) {
        let down: Vec<_> = self
            .uikit
            .down
            .iter()
            .map(|down| crate::ghost::name(&stroke(down.key, down.char).key))
            .collect();
        if self.ghost.owed.iter().any(|(_, key)| !down.contains(key)) {
            faults.push(Fault::Stuck);
        }
    }

    /// Lets everything that is on its way arrive, without a tap on the
    /// terminal, closes every surface and types once more. Whatever is still
    /// missing then never comes.
    pub fn probe(&self) -> Vec<Fault> {
        let mut sim = self.clone();
        let mut faults = Vec::new();
        let run = |sim: &mut Self, step: Step, faults: &mut Vec<Fault>| {
            for event in sim.apply(step) {
                if let Event::Fault(fault) = event {
                    faults.push(fault);
                }
            }
        };
        if sim.app.background {
            run(&mut sim, Step::Return, &mut faults);
        }
        sim.settle(&mut faults, &run);
        if sim.pending() {
            faults.push(Fault::Lost);
        }
        while sim.app.top().is_some() {
            run(&mut sim, Step::TapClose, &mut faults);
            sim.settle(&mut faults, &run);
        }
        sim.ghost.tokens.clear();
        for source in [Source::Plain, Source::Composing] {
            if sim.uikit.source != source {
                run(&mut sim, Step::SwitchSource, &mut faults);
            }
            let typed = if sim.app.hardware {
                Step::Press(Key::Letter)
            } else {
                Step::SoftLetter
            };
            if !sim.app.hardware && sim.uikit.hidden {
                break;
            }
            let before = sim.ghost.letter();
            run(&mut sim, typed, &mut Vec::new());
            if !sim.uikit.marked.is_empty() {
                run(&mut sim, Step::Accept, &mut Vec::new());
            }
            let mut after = Vec::new();
            sim.settle(&mut after, &run);
            let arrived = before.is_some_and(|char| {
                !sim.ghost
                    .tokens
                    .iter()
                    .any(|token| token.what == What::Char(char))
            });
            if !arrived || !after.is_empty() || sim.uikit.responder && sim.app.cursor().is_none() {
                faults.push(Fault::Dead);
            }
            sim.ghost.tokens.clear();
        }
        faults.sort();
        faults.dedup();
        faults
    }

    fn pending(&self) -> bool {
        self.ghost
            .tokens
            .iter()
            .any(|token| token.state == State::Open)
    }

    /// Lets time pass until nothing is on its way.
    fn settle(&mut self, faults: &mut Vec<Fault>, run: &impl Fn(&mut Self, Step, &mut Vec<Fault>)) {
        for _ in 0..40 {
            let step = if !self.uikit.queue.is_empty() {
                Step::Turn
            } else if let Some(down) = self.uikit.down.last() {
                Step::Lift(down.key)
            } else if !self.uikit.marked.is_empty() && !self.input.marked(&self.app).is_empty() {
                Step::Accept
            } else if self.uikit.tell || !self.uikit.marked.is_empty() {
                Step::Told(Reset::Forgets)
            } else if self.app.link == Link::Down {
                Step::Redial
            } else if self.app.link == Link::Dialed || self.app.waiting {
                Step::Frame
            } else if self.app.asked.is_some() {
                Step::Answer
            } else if self.paste {
                Step::PasteReady
            } else if !self.uikit.responder && self.uikit.wanted {
                Step::Acquire
            } else {
                return;
            };
            run(self, step, faults);
        }
    }
}
