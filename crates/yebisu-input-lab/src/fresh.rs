//! The new input code: `yebisu_input::Core` with the thin layer the app puts
//! around it. `Fresh<Tape>` records as a device does.
use std::{fmt, hash::Hash};

use yebisu_input::{
    Accept, Answer, Arrival, Dest, Effect, Field, FieldEvent, FieldId, Keymap, Layer, LayerId,
    Mods, Native, Options, Place, Recorder, Route, Stroke, Where, World,
    trace::{Keep, Off, Tape, Trace},
};

use crate::{
    app::{App, Link, Name, Open, Surface, Term},
    ghost::PASTED,
    machine::{Did, Machine, Out, Quiet},
    step::Step,
    uikit::Timing,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Command {
    Open(Surface),
    Close,
    Paste,
    Chord,
}

/// The app's shortcuts for what is open.
struct Keys<'a> {
    top: Option<Surface>,
    /// The prefix key was pressed, and the next key is its command.
    armed: &'a mut bool,
}

impl Keymap for Keys<'_> {
    type Command = Command;
    fn armed(&self) -> bool {
        *self.armed
    }
    fn disarm(&mut self) {
        *self.armed = false;
    }
    fn route(&mut self, at: Where, stroke: &Stroke) -> Route<Command> {
        if std::mem::take(self.armed) {
            let letter = stroke.text.is_some() && stroke.mods.is_empty();
            return if letter {
                Route::Run(Command::Chord)
            } else {
                Route::Swallow
            };
        }
        if at == Where::Terminal && stroke.key == "a" && stroke.mods.only(Mods::CONTROL) {
            *self.armed = true;
            return Route::Swallow;
        }
        let shift = Mods::COMMAND.with(Mods::SHIFT);
        let command = match stroke.key.as_str() {
            "f" if stroke.mods.only(Mods::COMMAND) => Command::Open(Surface::Find),
            "p" if stroke.mods.only(shift) => Command::Open(Surface::Palette),
            "," if stroke.mods.only(Mods::COMMAND) => Command::Open(Surface::Settings),
            "v" if stroke.mods.only(Mods::COMMAND) && at == Where::Terminal => Command::Paste,
            "escape" if at == Where::Nowhere && self.top.is_some() => Command::Close,
            _ => return Route::Type,
        };
        match (command, self.top) {
            // The palette's own shortcut closes it.
            (Command::Open(Surface::Palette), Some(Surface::Palette)) => Route::Run(Command::Close),
            (Command::Open(Surface::Settings), Some(top)) if top != Surface::Settings => {
                Route::Run(command)
            }
            (Command::Open(_), Some(_)) => Route::Swallow,
            _ => Route::Run(command),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Fresh<K = Off> {
    core: Recorder<Term, K>,
    /// The state of the app's shortcuts (`Keys::armed`).
    armed: bool,
    arrival: Arrival,
}

/// All of the core: what is typed here is made up.
impl<K> fmt::Debug for Fresh<K> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let armed = if self.armed { "armed " } else { "" };
        write!(f, "{armed}{:?}", *self.core)
    }
}

impl Fresh<Tape<Term>> {
    pub fn trace(&self) -> &Trace {
        self.core.trace()
    }
}

const FIELDS: u16 = 4;

fn layer_id(surface: Surface) -> LayerId {
    LayerId(surface as u16)
}
fn field_id(surface: Surface, field: u8) -> FieldId {
    FieldId(surface as u16 * FIELDS + u16::from(field))
}
fn surface(id: FieldId) -> Option<Surface> {
    Surface::ALL.get(usize::from(id.0 / FIELDS)).copied()
}
fn place(id: FieldId) -> Option<(Surface, u8)> {
    Some((surface(id)?, u8::try_from(id.0 % FIELDS).ok()?))
}
fn request(name: Name) -> u64 {
    name as u64
}

fn layer(app: &App, open: &Open) -> Layer {
    let surface = open.surface;
    Layer {
        id: layer_id(surface),
        fields: (0..surface.fields())
            .map(|field| Field {
                accept: if surface.digits() {
                    Accept::Digits
                } else {
                    Accept::Line
                },
                enabled: !app.is_held(surface),
                ..Field::line(field_id(surface, field), 64)
            })
            .collect(),
        start: surface.starts_with_cursor().then(|| field_id(surface, 0)),
    }
}

/// What the app tells the core.
fn world(app: &App, step: Option<Step>, arrival: Arrival) -> World<Term> {
    let front = app.front();
    let dest = match (app.link, app.asked, front) {
        _ if app.small => Dest::Gone,
        (Link::Up, Some(name), _) => Dest::Expected(request(name)),
        (Link::Up, None, Some(term)) if app.waiting => Dest::Pending(term),
        (Link::Up, None, Some(term)) => Dest::Live(term),
        _ => Dest::Gone,
    };
    let answers = matches!(step, Some(Step::Answer | Step::AnswerEarly));
    let answered = answers.then_some(app.shown);
    let answers = answered.map(|name| (request(name), app.term(name)));
    let named = match &dest {
        Dest::Pending(term) | Dest::Live(term) => Some(*term),
        Dest::Gone | Dest::Expected(_) => None,
    };
    World {
        layers: app.open.iter().map(|open| layer(app, open)).collect(),
        dest,
        answers: answers.into_iter().collect(),
        // A window that is too small shows no cursor, but the host still
        // answers.
        waits: app
            .older
            .into_iter()
            .chain(app.asked.filter(|_| app.small && app.link == Link::Up))
            .map(request)
            .collect(),
        reach: [Name::A, Name::B, Name::Popup, Name::Other]
            .into_iter()
            .map(|name| app.term(name))
            .filter(|term| app.alive(*term) && Some(*term) != named)
            .collect(),
        options: Options {
            report_all: app.report_all,
            option_is_alt: app.option_is_alt,
            command_is_control: app.command_is_control,
            arrival,
        },
    }
}

impl<K: Keep<Term>> Fresh<K> {
    fn keys<'a>(app: &App, armed: &'a mut bool) -> Keys<'a> {
        Keys {
            top: app.top().map(|open| open.surface),
            armed,
        }
    }

    fn outs(&mut self, effects: Vec<Effect<Term, Command>>) -> Vec<Out> {
        let mut outs = Vec::new();
        for effect in effects {
            match effect {
                Effect::Send(term, item) => outs.push(Out::Send(term, item)),
                Effect::Run(Command::Open(surface), _) => {
                    outs.extend([Out::Did(Did::Open(surface)), Out::Open(surface)]);
                }
                Effect::Run(Command::Chord, _) => outs.push(Out::Did(Did::Chord)),
                Effect::Run(Command::Close, _) => {
                    outs.extend([Out::Did(Did::Close), Out::Close]);
                }
                Effect::Run(Command::Paste, _) => outs.extend(self.paste()),
                Effect::Field(id, event @ (FieldEvent::Submit(_) | FieldEvent::Cancel)) => {
                    let Some((surface, field)) = place(id) else {
                        continue;
                    };
                    let submit = event != FieldEvent::Cancel;
                    outs.push(Out::Did(if submit {
                        Did::Submit(surface, field)
                    } else {
                        Did::Cancel(surface, field)
                    }));
                    if !submit || surface.return_closes() {
                        outs.push(Out::Close);
                    }
                }
                // The app reads the clipboard while it carries this out, so
                // that no other key comes in between.
                Effect::Field(id, FieldEvent::Paste) => outs.extend(self.paste_into(id)),
                Effect::Field(..) | Effect::Copy(_) | Effect::EndSelection => {}
                Effect::Refused(why) => outs.push(Out::Refused(why.code())),
                Effect::AskQuiet => outs.push(Out::AskQuiet),
            }
        }
        outs
    }

    /// The app reads the clipboard for a terminal.
    fn paste(&mut self) -> Vec<Out> {
        let (taken, effects) = self.core.paste(1, false);
        let mut outs: Vec<_> = taken.then_some(Out::Paste).into_iter().collect();
        outs.extend(self.outs(effects));
        outs
    }
    fn paste_into(&mut self, id: FieldId) -> Vec<Out> {
        let effects = self.core.paste_text(id, &PASTED.to_string());
        self.outs(effects)
    }
}

impl<K: Keep<Term>> Fresh<K> {
    /// Tab went to another field of the surface on top: the app is to know.
    fn tabbed(&self, app: &App, mut outs: Vec<Out>) -> Vec<Out> {
        if let Some(top) = app.top()
            && let Place::Field(id) = self.core.place()
            && let Some((surface, field)) = place(*id)
            && surface == top.surface
            && top.cursor != Some(field)
        {
            outs.push(Out::Did(Did::Focus(surface, field)));
        }
        outs
    }
}

impl<K: Keep<Term> + Clone + Eq + Hash + Send> Machine for Fresh<K> {
    fn new(app: &App, timing: Timing) -> Self {
        let mut core = Recorder::default();
        core.keep_syllables(2);
        let mut armed = false;
        let arrival = match timing {
            Timing::Pad | Timing::Fast | Timing::Stalled => Arrival::AnyTime,
            _ => Arrival::NextTurn,
        };
        core.sync(world(app, None, arrival), &mut Self::keys(app, &mut armed));
        Self {
            core,
            armed,
            arrival,
        }
    }

    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out> {
        if step == Step::Background {
            let effects = self.core.inactive();
            return self.outs(effects);
        }
        let effects = self.core.sync(
            world(app, Some(step), self.arrival),
            &mut Self::keys(app, &mut self.armed),
        );
        self.outs(effects)
    }
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out> {
        let Some(top) = app.top() else {
            return Vec::new();
        };
        let effects = self.core.focus(
            field_id(top.surface, field),
            &mut Self::keys(app, &mut self.armed),
        );
        let mut outs = self.outs(effects);
        outs.push(Out::Keyboard);
        outs
    }
    fn tap_terminal(&mut self, _: &App) -> Vec<Out> {
        vec![Out::Keyboard]
    }

    fn key_down(&mut self, app: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>) {
        let (answer, effects) =
            self.core
                .key_down(stroke, repeat, &mut Self::keys(app, &mut self.armed));
        let outs = self.outs(effects);
        (answer, self.tabbed(app, outs))
    }
    fn key_up(&mut self, _: &App, key: &str) -> Vec<Out> {
        let effects = self.core.key_up(key);
        self.outs(effects)
    }
    fn before_caret(&self, _: &App) -> String {
        self.core.document().map_or_else(String::new, |document| {
            let caret = document.byte(document.selected().start);
            document.text()[..caret].to_owned()
        })
    }
    fn accent_waits(&self) -> bool {
        self.core.accent_waits()
    }
    fn waiting(&self) -> String {
        if self.core.has_open_word() {
            self.core.waiting().0.to_owned()
        } else {
            String::new()
        }
    }
    fn erase(&mut self, app: &App, count: usize) -> Vec<Out> {
        let Some(document) = self.core.document() else {
            return Vec::new();
        };
        let caret = document.selected().start;
        let range = caret - count..caret;
        self.core.select(range.clone());
        let effects = self
            .core
            .insert(Some(range), "", &mut Self::keys(app, &mut self.armed));
        self.outs(effects)
    }
    fn drains(&mut self) -> bool {
        self.core.drains()
    }
    fn tells(&mut self) -> bool {
        self.core.tells()
    }
    /// While herdr-uikit asks where a press goes, the app answers that nothing
    /// is marked, so the core hears of every key.
    fn holds_press(&self, _: &App) -> bool {
        false
    }
    fn last_word(&self) -> String {
        self.core.last_word().to_owned()
    }
    fn composes(&self, _: &App) -> bool {
        self.core.composes()
    }
    fn fill(&mut self, _: &App, of: Surface, field: u8, text: &str, selected: bool) -> bool {
        let id = field_id(of, field);
        self.core.set_text(id, text);
        if selected {
            self.core.select_in::<Command>(id, 0..usize::MAX);
        }
        true
    }
    fn ime_press(&mut self, app: &App, alt: bool) -> (bool, Vec<Out>) {
        let (first, effects) = self
            .core
            .ime_press(alt, &mut Self::keys(app, &mut self.armed));
        (first, self.outs(effects))
    }
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out> {
        let range = whole
            .then(|| self.core.document().and_then(|document| document.marked()))
            .flatten();
        let effects = self
            .core
            .insert(range, text, &mut Self::keys(app, &mut self.armed));
        let outs = self.outs(effects);
        self.tabbed(app, outs)
    }
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out> {
        let effects = self
            .core
            .mark(None, text, None, &mut Self::keys(app, &mut self.armed));
        let outs = self.outs(effects);
        self.tabbed(app, outs)
    }
    fn band_control(&mut self, _: &App) -> Vec<Out> {
        let (_, effects) = self.core.toggle_latch(Mods::CONTROL);
        self.outs(effects)
    }
    fn band_key(&mut self, app: &App, stroke: &Stroke) -> Vec<Out> {
        let effects = self.core.tap(stroke, &mut Self::keys(app, &mut self.armed));
        self.outs(effects)
    }

    fn observe(&mut self, _: &App, responder: bool, keys_down: usize) -> Vec<Out> {
        let effects = self.core.observe(Native {
            responder,
            keys_down,
        });
        self.outs(effects)
    }
    fn source_changes(&mut self, _: &App) -> Vec<Out> {
        let effects = self.core.source_changes();
        self.outs(effects)
    }
    fn quiet(&mut self, app: &App, _: Quiet) -> Vec<Out> {
        let effects = self.core.quiet(&mut Self::keys(app, &mut self.armed));
        let outs = self.outs(effects);
        self.tabbed(app, outs)
    }
    fn told(&mut self, _: &App) -> Vec<Out> {
        Vec::new()
    }
    fn tap_paste(&mut self, _: &App) -> Vec<Out> {
        match *self.core.place() {
            Place::Terminal(_) => self.paste(),
            Place::Field(id) => self.paste_into(id),
            Place::Nowhere => Vec::new(),
        }
    }
    fn paste_done(&mut self, _: &App, ok: bool) -> Vec<Out> {
        let effects = if ok {
            self.core.paste_ready(1)
        } else {
            self.core.paste_failed(1)
        };
        self.outs(effects)
    }

    /// With a hardware keyboard the text view stays first responder, so no
    /// press meets a gap between two responders. A terminal that is only
    /// hidden keeps the keyboard that hides it: closing it would show the
    /// terminal, which would open it again.
    fn accepts(&self, app: &App) -> bool {
        let hidden = app.small && app.top().is_none();
        app.hardware || hidden || self.core.place().is_text()
    }
    fn reclaims(&self) -> bool {
        true
    }
    fn strict(&self) -> bool {
        true
    }
    fn marked(&self, _: &App) -> String {
        self.core
            .document()
            .map(|document| document.marked_text().to_owned())
            .unwrap_or_default()
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        self.core
            .field(field_id(surface, field))
            .map(|document| document.text().to_owned())
            .unwrap_or_default()
    }
    fn holds(&self) -> String {
        self.core.held_text()
    }
    fn handed(&self) -> String {
        self.core.sent_text()
    }
    fn describe(&self, _: &App) -> Vec<(&'static str, String)> {
        let place = match self.core.place() {
            Place::Terminal(_) => "terminal",
            Place::Field(id) => surface(*id).map_or("field", Surface::name),
            Place::Nowhere => "nowhere",
        };
        vec![("place", place.into()), ("waiting", self.core.held_text())]
    }
}
