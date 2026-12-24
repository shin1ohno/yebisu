//! One run: the app, UIKit, the input code under test and the record of what
//! was typed, moved by one step at a time.
use std::collections::VecDeque;

use yebisu_input::{Answer, Item, Mods, Stroke};

use crate::{
    app::{App, Link, Name, Open, Spot, Surface},
    ghost::{Fault, Ghost, State, What},
    machine::{Machine, Out, Replaced},
    step::{Key, Reset, Source, Step},
    uikit::{Down, Job, Route, Timing, UiKit},
};

/// What the dead key types.
const ACCENT: &str = "^";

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
    /// Control is latched on the key band, for the next key here.
    pub latched: bool,
    /// A deletion was typed and may still have to happen.
    pub deleting: bool,
    /// The letter the next key types, when the page chooses it.
    pub next: Option<char>,
}

pub fn stroke(key: Key, char: char) -> Stroke {
    match key {
        Key::Letter | Key::Second | Key::Accent => {
            Stroke::typing(&char.to_string(), &char.to_string())
        }
        Key::Return => Stroke::new("enter", Mods::NONE),
        Key::Escape => Stroke::new("escape", Mods::NONE),
        Key::Delete => Stroke::new("backspace", Mods::NONE),
        Key::Arrow => Stroke::new("left", Mods::NONE),
        Key::Interrupt => Stroke::new("c", Mods::CONTROL),
        Key::Control => Stroke::new("e", Mods::CONTROL),
        Key::Open(Surface::Find) => Stroke::new("f", Mods::COMMAND),
        Key::Open(Surface::Palette) => Stroke::new("p", Mods::COMMAND.with(Mods::SHIFT)),
        Key::Open(_) => Stroke::new(",", Mods::COMMAND),
        Key::Paste => Stroke::new("v", Mods::COMMAND),
    }
}

/// A field for digits says no to an accent, and it says so.
fn takes_accent(cursor: Option<Spot>) -> Option<Spot> {
    cursor.filter(|spot| !matches!(spot, Spot::Field(surface, _) if surface.digits()))
}

impl<M: Machine> Sim<M> {
    pub fn new(mut app: App, timing: Timing) -> Self {
        app.small = app.tight && !app.hardware;
        let input = M::new(&app, timing);
        Self {
            app,
            uikit: UiKit::new(timing),
            input,
            ghost: Ghost::default(),
            paste: false,
            latched: false,
            deleting: false,
            next: None,
        }
    }

    /// A letter that stands for nothing yet.
    pub(crate) fn letter(&self) -> Option<char> {
        if self.next.is_some() {
            return self.next;
        }
        let mut held = self.input.holds() + &self.uikit.holds() + &self.uikit.marked;
        // A key has one name while it is down.
        held.extend(self.uikit.down.iter().map(|down| down.char));
        self.ghost.letter(&held)
    }

    fn fields(&self) -> Vec<((Surface, u8), String)> {
        self.app
            .open
            .iter()
            .flat_map(|open| (0..open.surface.fields()).map(|field| (open.surface, field)))
            .map(|(surface, field)| ((surface, field), self.input.field(surface, field)))
            .collect()
    }

    /// Does `step` and reports what arrived and what went wrong.
    pub fn apply(&mut self, step: Step) -> Vec<Event> {
        let mut events = Vec::new();
        let mut faults = Vec::new();
        let mut deleted = self.deleting;
        let before = self.app.cursor();
        if step.is_by_hand() && !matches!(step, Step::Lift(_)) {
            self.uikit.overdue = self.uikit.tell || self.untold();
        }
        self.observe(&mut events, &mut faults);
        self.act(step, &mut deleted, &mut events, &mut faults);
        // The input code can hold a deletion back until UIKit has caught up.
        self.deleting = deleted && !self.uikit.queue.is_empty();
        if self.uikit.queue.is_empty() {
            self.ghost
                .tokens
                .retain(|token| token.what != What::PasteKey);
        }
        let out = self.input.drawn(&self.app);
        self.take(out, &mut events, &mut faults);
        self.fit(&mut events, &mut faults);
        self.first_responder(&mut deleted, &mut events, &mut faults);
        if self.fit(&mut events, &mut faults) {
            self.first_responder(&mut deleted, &mut events, &mut faults);
        }
        self.observe(&mut events, &mut faults);
        let cursor = self.app.cursor();
        let stays = |spot| match (spot, cursor) {
            (Some(Spot::Switch(to)), Some(Spot::Terminal(now))) => to == now,
            (spot, now) => spot == now,
        };
        self.latched &= stays(before);
        if std::mem::take(&mut self.uikit.again) {
            if self.uikit.types() && stays(before) {
                self.uikit.again = true;
            } else if self.uikit.timing == Timing::Pad && !stays(before) {
                // A held key repeated just as the place changed: before it or
                // after it, nobody can tell.
                self.ghost.loosen(&self.uikit.holds());
            }
        }
        for down in &mut self.uikit.down {
            down.spot = cursor.filter(|_| stays(down.spot));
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

    /// The window is laid out again. A software keyboard can leave no room
    /// for the terminal; whether that changed.
    fn fit(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) -> bool {
        let small = self.app.tight && !self.app.hardware && self.uikit.responder;
        let changed = std::mem::replace(&mut self.app.small, small) != small;
        if changed {
            let out = self.input.app_changed(&self.app, Step::Frame);
            self.take(out, events, faults);
        }
        changed
    }

    /// GPUI asks whether text is accepted, and UIKit follows the answer.
    fn first_responder(
        &mut self,
        deleted: &mut bool,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let accepts = self.input.accepts(&self.app);
        // GPUI tells the window when the answer changes, and only then.
        let gained = !std::mem::replace(&mut self.uikit.accepted, accepts) && accepts;
        if accepts {
            if (gained || self.input.reclaims()) && !self.uikit.responder && !self.uikit.hidden {
                self.uikit.wanted = true;
            }
        } else if self.uikit.responder {
            self.drain(deleted, events, faults);
            self.uikit.responder = false;
            self.uikit.wanted = false;
            if !self.app.hardware && self.app.cursor().is_some() {
                // The keyboard closes under the cursor, and nobody hid it.
                faults.push(Fault::Dead);
            }
            self.commit_on_resign(events, faults);
        }
    }

    fn observe(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let out = self
            .input
            .observe(&self.app, self.uikit.responder, !self.uikit.down.is_empty());
        self.take(out, events, faults);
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
                // The text of a key comes before a person has it up again.
                self.uikit.accented &= !self.uikit.queue.is_empty();
                let Some(at) = self.uikit.down.iter().position(|down| down.key == key) else {
                    return;
                };
                let down = self.uikit.down.remove(at);
                if self.uikit.repeating == Some(key) {
                    self.uikit.repeating = None;
                }
                self.uikit.mixed &= !self.uikit.down.is_empty();
                if self.uikit.queue.contains(&Job::Chord(key)) {
                    self.uikit.queue.push_back(Job::ChordUp(key));
                    return;
                }
                let out = self.input.key_up(&self.app, &stroke(key, down.char).key);
                self.take(out, events, faults);
                self.stuck(faults);
            }
            Step::SoftLetter => {
                let Some(char) = self.letter() else {
                    return;
                };
                // No key types an accented letter, so it ends the latch.
                let accent = self.uikit.accent.is_some();
                let composing = !self.input.marked(&self.app).is_empty();
                let control = self.latched && !composing && !accent;
                self.typed_accent(cursor);
                self.ghost.typed_with(What::Char(char), cursor, control);
                self.latched &= composing;
                self.run(Job::Letter(char), deleted, events, faults);
            }
            Step::Dictate => {
                let Some(char) = self.letter() else {
                    return;
                };
                let control = std::mem::take(&mut self.latched);
                self.ghost.typed_with(What::Char(char), cursor, control);
                let out = self.input.insert(&self.app, false, &char.to_string());
                self.take(out, events, faults);
            }
            Step::SoftReturn | Step::SoftDelete => {
                if step == Step::SoftReturn && self.accent_open() {
                    let control = std::mem::take(&mut self.latched);
                    self.expect_key("enter", cursor, control);
                }
                let job = if step == Step::SoftReturn {
                    Job::Return
                } else {
                    Job::Delete
                };
                self.run(job, deleted, events, faults);
            }
            Step::BandControl => {
                self.latched =
                    !self.latched && matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_)));
                let out = self.input.band_control(&self.app);
                self.take(out, events, faults);
            }
            Step::BandEscape => {
                if self.uikit.marked.is_empty() {
                    let control = std::mem::take(&mut self.latched);
                    self.expect_key("escape", cursor, control);
                    let out = self.input.band_key(&self.app, &stroke(Key::Escape, ' '));
                    self.take(out, events, faults);
                    self.closed_by_key("escape", cursor);
                }
            }
            Step::HideKeyboard => {
                self.drain(deleted, events, faults);
                self.uikit.hidden = true;
                self.uikit.responder = false;
                self.uikit.wanted = false;
                self.commit_on_resign(events, faults);
            }
            Step::SwitchSource => {
                if !self.uikit.marked.is_empty() {
                    // The system ends the composition with the text it has.
                    self.accept(false, events, faults);
                }
                self.uikit.accent = None;
                self.uikit.source = match self.uikit.source {
                    Source::Plain => Source::Composing,
                    Source::Composing => Source::Plain,
                };
            }
            Step::Accept => self.accept(false, events, faults),
            Step::AcceptTwice => self.accept(true, events, faults),
            Step::AcceptPart => {
                let first: String = self.uikit.marked.chars().take(1).collect();
                self.uikit.marked.drain(..first.len());
                if self.uikit.timing == Timing::Pad {
                    let out = self.input.mark(&self.app, &first);
                    self.take(out, events, faults);
                    self.unmark(events, faults);
                } else {
                    let out = self.input.insert(&self.app, false, &first);
                    self.take(out, events, faults);
                }
                let out = self.input.mark(&self.app, &self.uikit.marked);
                self.take(out, events, faults);
            }
            Step::Abandon => self.run(Job::Escape, deleted, events, faults),
            Step::Turn => {
                self.uikit.accented = false;
                let queue = &mut self.uikit.queue;
                let next = if self.uikit.timing == Timing::Pad {
                    queue
                        .iter()
                        .position(|job| *job != Job::Marker)
                        .and_then(|at| queue.remove(at))
                } else {
                    queue.pop_front()
                };
                if let Some(job) = next {
                    self.run(job, deleted, events, faults);
                }
            }
            Step::Quiet => {
                self.uikit.accented = false;
                let delivered = self.input.drains();
                if delivered {
                    if self.uikit.types() {
                        self.drain(deleted, events, faults);
                    } else {
                        // Telling it with no key on its way ends its
                        // composition without a word.
                        self.uikit.marked.clear();
                    }
                }
                let queue = &mut self.uikit.queue;
                let marker = queue.iter().position(|job| *job == Job::Marker);
                if marker.and_then(|at| queue.remove(at)).is_some() {
                    let out = self.input.quiet(&self.app, delivered);
                    self.take(out, events, faults);
                }
            }
            Step::Remark => {
                let out = self.input.mark(&self.app, &self.uikit.marked);
                self.take(out, events, faults);
            }
            Step::Told(reset) => {
                self.uikit.overdue = false;
                if self.uikit.timing == Timing::Pad && self.uikit.types() {
                    // Telling makes UIKit deliver what it holds, and a
                    // composition survives it. The app tells again.
                    self.drain(deleted, events, faults);
                    return;
                }
                if self.input.marked(&self.app).is_empty() {
                    let text = std::mem::take(&mut self.uikit.marked);
                    match reset {
                        Reset::Forgets => {}
                        Reset::Commits => {
                            let out = self.input.insert(&self.app, false, &text);
                            self.take(out, events, faults);
                        }
                        Reset::Keeps => self.uikit.marked = text,
                    }
                }
                if std::mem::take(&mut self.uikit.tell) {
                    let out = self.input.told(&self.app);
                    self.take(out, events, faults);
                }
            }
            Step::Acquire => {
                self.uikit.responder = true;
                self.uikit.wanted = false;
            }
            Step::Resign => {
                self.drain(deleted, events, faults);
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
                self.take(out, events, faults);
            }
            Step::TapField(field) => {
                if let Some(top) = self.app.open.last_mut() {
                    top.cursor = Some(field);
                }
                self.uikit.hidden = false;
                let out = self.input.tap_field(&self.app, field);
                self.take(out, events, faults);
            }
            Step::TapTerminal => {
                self.uikit.hidden = false;
                let out = self.input.tap_terminal(&self.app);
                self.take(out, events, faults);
            }
            _ => {
                self.change(step);
                let out = self.input.app_changed(&self.app, step);
                self.take(out, events, faults);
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
                if let Some(open) = app.open.pop() {
                    self.ghost.closed(open.surface);
                }
            }
            Step::Menu => app.menu = true,
            Step::MenuGone => app.menu = false,
            Step::SwitchTab(name) => {
                app.menu = false;
                app.asked = Some(name);
            }
            Step::Answer => {
                if let Some(name) = app.asked.take() {
                    let term = app.term(name);
                    self.ghost.answered(term);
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
                self.uikit.repeating = None;
                self.uikit.mixed = false;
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

    fn take(&mut self, out: Vec<Out>, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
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
                    self.take(out, events, faults);
                }
                Out::Close => {
                    self.change(Step::TapClose);
                    let out = self.input.app_changed(&self.app, Step::TapClose);
                    self.take(out, events, faults);
                }
                Out::Paste => {
                    self.ghost.paste(self.app.cursor());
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
                        self.ghost.closed(surface);
                    }
                }
                Out::Replace { held_keys } => {
                    let went = self.replace_view(held_keys);
                    let out = self.input.replaced(&self.app, went);
                    self.take(out, events, faults);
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

    /// UIKit gets a letter and puts the accent on it that it held back.
    fn typed_accent(&mut self, cursor: Option<Spot>) {
        let accent = self.uikit.accent.is_some()
            || self
                .uikit
                .queue
                .iter()
                .any(|job| matches!(job, Job::Accent(_)));
        if accent && self.uikit.source == Source::Plain && !self.accent_used() {
            // It stands before its letter.
            let at = self.ghost.tokens.len();
            self.ghost.typed(What::Char('^'), takes_accent(cursor));
            if let Some(letter) = at.checked_sub(1)
                && self.ghost.tokens[letter].state == State::Open
                && self
                    .uikit
                    .down
                    .last()
                    .is_some_and(|down| down.key.is_letter())
            {
                self.ghost.tokens.swap(letter, at);
            }
        }
    }

    /// Control-C: the person takes the composition back, and a letter still
    /// held was part of it.
    fn interrupt(&mut self) {
        let text = self.input.marked(&self.app);
        if !text.is_empty() {
            self.ghost.void(&text);
            for down in &mut self.uikit.down {
                down.spot = None;
            }
        }
    }

    /// A key for the terminal is expected to arrive there.
    fn expect_key(&mut self, key: &'static str, cursor: Option<Spot>, control: bool) {
        if matches!(cursor, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.ghost.typed_with(What::Key(key), cursor, control);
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
            Key::Letter | Key::Second => match self.letter() {
                Some(char) => char,
                None => return,
            },
            Key::Accent => '^',
            _ => ' ',
        };
        let stroke = stroke(key, char);
        let app_marked = !self.input.marked(&self.app).is_empty();
        let chord = stroke.mods.has(Mods::COMMAND) || stroke.mods.has(Mods::CONTROL);
        let coming = self.coming(cursor);
        for char in self.uikit.holds().chars() {
            self.ghost.excuse(char, cursor);
        }
        // A Control chord means what it means when its turn comes.
        let waits = self.uikit.timing.is_mac() && matches!(key, Key::Interrupt | Key::Control);
        let control = self.latched && !app_marked;
        match key {
            Key::Letter | Key::Second => {
                self.ghost.typed_with(What::Char(char), cursor, control);
            }
            // With a latched modifier it is a key like any other. On an iPad
            // it is text from the start: an accent, marked.
            Key::Accent
                if self.latched || !self.uikit.responder || self.uikit.timing == Timing::Pad =>
            {
                self.ghost
                    .typed_with(What::Char(char), takes_accent(cursor), control);
            }
            // It types nothing before its letter.
            Key::Accent => {}
            // With marked text these are the input source's; it uses them up.
            Key::Return if app_marked && self.accent_open() && !self.uikit.types() => {
                self.expect_key("enter", cursor, control);
            }
            Key::Return | Key::Escape | Key::Delete | Key::Arrow if app_marked => {}
            // So they are when the letter before them is only on its way.
            Key::Return if !coming.is_empty() => {}
            Key::Escape if !coming.is_empty() => self.ghost.void(&coming),
            Key::Return => self.expect_key("enter", cursor, control),
            Key::Escape => self.expect_key("escape", cursor, control),
            Key::Delete => self.expect_key("backspace", cursor, control),
            Key::Arrow => self.expect_key("left", cursor, control),
            Key::Interrupt => {
                if !waits {
                    if !(self.accent_open() && self.uikit.types()) {
                        self.interrupt();
                    }
                    self.ghost.void(&coming);
                }
                self.expect_key("c", cursor, true);
            }
            // While a composition is open it is the input source's.
            Key::Control if app_marked && !waits => {}
            Key::Control => self.expect_key("e", cursor, true),
            Key::Paste => self.ghost.paste_key(cursor),
            Key::Open(_) => {}
        }
        *deleted |= key == Key::Delete;
        // The input source's keys do not use the latch up.
        self.latched &= app_marked && !chord;
        // herdr-uikit's routing (key_routing.rs).
        let mut route = Route::UiKit;
        let mut out = Vec::new();
        let printable = key.is_letter() || key == Key::Accent;
        let uikit_first = !chord
            && (app_marked
                || (printable && self.uikit.source == Source::Composing && {
                    let (first, asks) = self.input.ime_press(&self.app);
                    out = asks;
                    first
                }));
        self.uikit.accented |= key == Key::Accent;
        // Until all are up it cannot be told which one repeats.
        self.uikit.mixed |= !self.uikit.down.is_empty();
        // The press is down before the app hears of it.
        self.uikit.repeating = Some(key);
        self.uikit.down.push(Down {
            key,
            char,
            route,
            spot: cursor,
            control,
        });
        self.observe(events, faults);
        if self.uikit.timing.is_mac() && !waits {
            // Any other press makes the chords that wait run first.
            let chords: Vec<Job> = self
                .uikit
                .queue
                .iter()
                .copied()
                .filter(|job| matches!(job, Job::Chord(_) | Job::ChordUp(_)))
                .collect();
            self.uikit
                .queue
                .retain(|job| !matches!(job, Job::Chord(_) | Job::ChordUp(_)));
            for chord in chords {
                self.run(chord, deleted, events, faults);
            }
        }
        if chord && stroke.mods.has(Mods::CONTROL) {
            self.input.control_down();
        }
        if waits {
            route = Route::App;
            self.uikit.queue.push_back(Job::Chord(key));
        } else if !uikit_first {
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
            if key.is_letter() {
                self.typed_accent(cursor);
            }
            self.type_key(key, char, deleted, events, faults);
            if app_marked && uikit_first {
                self.announce(false, events, faults);
            }
        } else if route == Route::UiKit && !self.uikit.hidden {
            self.uikit.wanted = true;
        }
        self.take(out, events, faults);
    }

    /// The app hears of a press that UIKit gets without asking it.
    fn announce(&mut self, repeat: bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.timing == Timing::Announced {
            let out = self.input.forwarded_press(repeat);
            self.take(out, events, faults);
        }
    }

    /// UIKit delivers all it holds, in order. Markers stay.
    fn drain(&mut self, deleted: &mut bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.timing != Timing::Pad {
            return;
        }
        let queue = std::mem::take(&mut self.uikit.queue);
        let (markers, jobs): (VecDeque<_>, VecDeque<_>) =
            queue.into_iter().partition(|job| *job == Job::Marker);
        self.uikit.queue = markers;
        for job in jobs {
            self.run(job, deleted, events, faults);
        }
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
            Key::Letter | Key::Second => Job::Letter(char),
            Key::Accent => Job::Accent(char),
            // A key the app declined comes back as text only to end a
            // composition; it is not offered twice (herdr-uikit editing.rs).
            Key::Return | Key::Delete if !self.uikit.accepts_control() => return,
            Key::Return => Job::Return,
            Key::Escape => Job::Escape,
            Key::Delete => Job::Delete,
            _ => return,
        };
        match self.uikit.timing {
            Timing::AtOnce => self.run(job, deleted, events, faults),
            // UIKit ends a composition inside the press, and what was typed
            // before comes first.
            Timing::Pad if matches!(job, Job::Return | Job::Escape | Job::Accent(_)) => {
                self.drain(deleted, events, faults);
                self.run(job, deleted, events, faults);
            }
            _ => self.uikit.queue.push_back(job),
        }
    }

    fn repeat(&mut self, deleted: &mut bool, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let Some(down) = self.repeating() else {
            return;
        };
        let cursor = self.app.cursor();
        let stroke = stroke(down.key, down.char);
        *deleted |= down.key == Key::Delete;
        // Only the place the key went down in gets its repeats.
        let expected = down.spot.is_some();
        match down.route {
            Route::App => {
                // A repeat may not pass text that is still being composed.
                let expected = expected && self.input.marked(&self.app).is_empty();
                if expected && down.key.is_letter() {
                    self.ghost
                        .typed_with(What::Char(down.char), cursor, down.control);
                } else if expected && self.key_repeats(down.key) {
                    let control = down.control || stroke.mods.has(Mods::CONTROL);
                    self.expect_key(crate::ghost::name(&stroke.key), cursor, control);
                }
                let (_, out) = self.input.key_down(&self.app, &stroke, true);
                self.take(out, events, faults);
            }
            Route::UiKit if self.uikit.responder => {
                if down.key.is_letter() {
                    self.ghost
                        .typed(What::Char(down.char), cursor.filter(|_| expected));
                    self.uikit.again = expected;
                    if !expected && self.uikit.mixed {
                        self.ghost.excuse(down.char, cursor);
                    }
                }
                self.type_key(down.key, down.char, deleted, events, faults);
                self.announce(true, events, faults);
            }
            Route::UiKit => {}
        }
    }

    /// Keys a program is told of again while they are held. The app's own
    /// and the input source's are not among them.
    fn key_repeats(&self, key: Key) -> bool {
        matches!(
            key,
            Key::Arrow | Key::Delete | Key::Control | Key::Return | Key::Escape | Key::Interrupt
        )
    }

    /// Letters typed at the cursor that the input source has not marked yet.
    fn coming(&self, cursor: Option<Spot>) -> String {
        if self.uikit.source != Source::Composing {
            return String::new();
        }
        let here = |char: &char| {
            let what = What::Char(*char);
            let mut tokens = self.ghost.tokens.iter();
            tokens.any(|token| token.what == what && token.spot == cursor)
        };
        let letters = self.uikit.queue.iter().filter_map(|job| match job {
            Job::Letter(char) => Some(*char),
            _ => None,
        });
        letters.filter(here).collect()
    }

    /// UIKit waits for the letter of a dead key.
    fn accent_open(&self) -> bool {
        self.uikit.source == Source::Plain && self.uikit.marked == ACCENT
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
            Job::Marker => self.input.quiet(&self.app, false),
            Job::Chord(key) => {
                let app_marked = !self.input.marked(&self.app).is_empty();
                let used = key == Key::Control && app_marked;
                if key == Key::Interrupt {
                    self.interrupt();
                }
                let name = crate::ghost::name(&stroke(key, ' ').key);
                self.ghost.its_turn(name, cursor.filter(|_| !used));
                let (_, out) = self.input.key_down(&self.app, &stroke(key, ' '), false);
                out
            }
            Job::ChordUp(key) => self.input.key_up(&self.app, &stroke(key, ' ').key),
            Job::Letter(char) if self.uikit.source == Source::Composing => {
                self.uikit.marked.push(char);
                let out = self.input.mark(&self.app, &self.uikit.marked);
                if self.input.marked(&self.app).is_empty() {
                    // It was used as a key; holding it down adds nothing.
                    for down in &mut self.uikit.down {
                        down.spot = None;
                    }
                }
                out
            }
            Job::Letter(char) => {
                let mut text: String = self.uikit.accent.take().into_iter().collect();
                text.push_str(&std::mem::take(&mut self.uikit.marked));
                text.push(char);
                self.input.insert(&self.app, false, &text)
            }
            Job::Accent(char) if self.uikit.timing == Timing::Pad => {
                self.uikit.marked = char.into();
                self.input.mark(&self.app, &self.uikit.marked)
            }
            Job::Accent(char) => {
                self.uikit.accent = Some(char);
                Vec::new()
            }
            Job::Return if self.accent_open() => {
                // One string that ends in a carriage return.
                let text = std::mem::take(&mut self.uikit.marked) + "\r";
                self.input.insert(&self.app, false, &text)
            }
            Job::Escape if self.accent_open() => {
                // UIKit does not tell the app.
                self.uikit.marked.clear();
                self.ghost.loosen(ACCENT);
                Vec::new()
            }
            Job::Return if composing => {
                self.accept(false, events, faults);
                Vec::new()
            }
            Job::Return => {
                // A lone control character is a key (herdr-uikit editing.rs).
                let control = std::mem::take(&mut self.latched);
                self.expect_key("enter", cursor, control);
                self.tap(Key::Return)
            }
            Job::Escape if composing => {
                self.uikit.marked.clear();
                // Only what is shown as a composition can be taken back.
                let text = self.input.marked(&self.app);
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
                let gone: String = self.uikit.marked.pop().into_iter().collect();
                if self.input.marked(&self.app).contains(&gone) {
                    self.ghost.void(&gone);
                } else {
                    // herdr-uikit has nobody to tell.
                    self.ghost.loosen(&gone);
                }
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
                let control = std::mem::take(&mut self.latched);
                self.expect_key("backspace", cursor, control);
                self.tap(Key::Delete)
            }
        };
        self.take(out, events, faults);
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
        if self.uikit.timing == Timing::Pad && !twice {
            // docs/uikit-facts.md F13, F14a: marked once more, then unmarked.
            let out = self.input.mark(&self.app, &text);
            self.take(out, events, faults);
            self.uikit.marked.clear();
            self.unmark(events, faults);
            return;
        }
        // F14b: Escape in Zhuyin inserts the text. On a Mac an unmark can
        // come before the same insertion.
        if twice && self.uikit.timing != Timing::Pad {
            self.unmark(events, faults);
        }
        self.uikit.marked.clear();
        let out = self.input.insert(&self.app, false, &text);
        self.take(out, events, faults);
    }

    /// `unmarkText`: herdr-uikit reads the app's marked text and commits it.
    fn unmark(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let text = self.input.marked(&self.app);
        if !text.is_empty() {
            let out = self.input.insert(&self.app, true, &text);
            self.take(out, events, faults);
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
}
