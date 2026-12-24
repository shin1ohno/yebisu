//! The one state machine. The app tells it what is open (`sync`), every key
//! and every callback of UIKit's text system, and does what it answers.
//!
//! Rules, each stated once and used for every surface:
//!
//! 1. The place is a function of `World`. Nothing else can close it, so no
//!    state exists that needs a tap to type again.
//! 2. A press belongs to the place that showed the cursor when it went down,
//!    until it goes up (`press`).
//! 3. Text belongs to the press that typed it, else to the composition it
//!    ends, else to the place now (`native`).
//! 4. A composition that loses its place is given to that place, once. What
//!    UIKit still says about it later is recognised and dropped.
//! 5. What waits for a terminal goes to that terminal or is refused aloud
//!    (`outbox`).
use std::collections::VecDeque;

use crate::{
    document::Document,
    effect::{Effect, Item, Keymap, Why},
    key::{Mods, Stroke},
    outbox::{Outbox, refuse},
    press::Held,
    world::{Dest, FieldId, LayerId, Place, Slot, World},
};

/// How far a wait on UIKit is: asked for in this turn of the main queue, or
/// before the marker that is on the queue now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Age {
    Fresh,
    Marked,
}

/// A press UIKit got first and whose text has not come yet.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Awaited<T> {
    pub place: Place<T>,
    /// What the key types if the layout does not hold it back as an accent.
    pub accent: Option<String>,
    /// Control went down after it: a Control chord comes later than its text.
    pub before_control: bool,
    pub age: Age,
    /// It repeats a key whose place was left: its text goes nowhere.
    pub muted: bool,
}

/// A composition whose place changed while a hardware press may still add
/// to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Leaving<T> {
    pub owner: Place<T>,
    pub text: String,
    pub age: Age,
}

/// Text of a composition the core ended. UIKit may not know yet, so the
/// same text can come once more, or in front of new text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Settled {
    /// What UIKit put in front of it.
    pub prefix: String,
    pub text: String,
    /// UIKit ended it itself and can only repeat itself at once.
    pub echo: bool,
}

impl Settled {
    pub(crate) fn whole(&self) -> String {
        format!("{}{}", self.prefix, self.text)
    }
    pub(crate) fn is(&self, text: &str) -> bool {
        self.text == text || self.whole() == text
    }
}

/// A press that must not overtake text still on its way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Late<T> {
    pub place: Place<T>,
    pub stroke: Stroke,
    pub lifted: bool,
    /// How often it repeated while it waited.
    pub repeats: u8,
}

/// What the app can read off the native text view at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Native {
    /// It is first responder, so UIKit's text system gets its keys.
    pub responder: bool,
    /// A hardware key is down.
    pub keys_down: bool,
}

impl Default for Native {
    fn default() -> Self {
        Self {
            responder: true,
            keys_down: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Core<T> {
    pub(crate) world: World<T>,
    pub(crate) place: Place<T>,
    /// The field each open surface has its cursor in.
    pub(crate) focus: Vec<(LayerId, FieldId)>,
    pub(crate) fields: Vec<(FieldId, Document)>,
    /// Marked text at the terminal; committed text leaves at once.
    pub(crate) terminal: Document,
    /// Text of an ended composition that UIKit still puts in front of this
    /// one: a key came before UIKit heard of the end.
    pub(crate) prefix: String,
    pub(crate) held: Vec<Held<T>>,
    pub(crate) awaited: VecDeque<Awaited<T>>,
    pub(crate) leaving: Option<Leaving<T>>,
    pub(crate) settled: Option<Settled>,
    pub(crate) late: VecDeque<Late<T>>,
    pub(crate) outbox: Outbox<T>,
    /// Modifiers tapped on the key band, for the next key.
    pub(crate) latch: Mods,
    /// UIKit holds a dead key; the next key is its too.
    pub(crate) dead: bool,
    pub(crate) native: Native,
    /// What the hardware key that UIKit types now has typed last.
    pub(crate) typing: Option<String>,
    /// What was marked behind the text UIKit just inserted. A composition
    /// that goes on with it is not a new key: no latch or prefix takes it.
    pub(crate) rest: String,
    /// As `typing`, for a key whose place was left while it was down. UIKit
    /// repeats it without a new press, and that text is for no place.
    pub(crate) muted: Option<String>,
    /// That key is up. Its last repeats can still be on the main queue.
    pub(crate) muted_up: Option<Age>,
    /// A marker is on the main queue.
    pub(crate) marker: bool,
    /// `Effect::AskTold` was asked and not answered.
    pub(crate) telling: bool,
}

impl<T> Default for Core<T> {
    fn default() -> Self {
        Self {
            world: World::default(),
            place: Place::Nowhere,
            focus: Vec::new(),
            fields: Vec::new(),
            terminal: Document::default(),
            prefix: String::new(),
            held: Vec::new(),
            awaited: VecDeque::new(),
            leaving: None,
            settled: None,
            late: VecDeque::new(),
            outbox: Outbox::default(),
            latch: Mods::NONE,
            dead: false,
            native: Native::default(),
            typing: None,
            rest: String::new(),
            muted: None,
            muted_up: None,
            marker: false,
            telling: false,
        }
    }
}

pub(crate) type Out<T, C> = Vec<Effect<T, C>>;

impl<T: Clone + PartialEq> Core<T> {
    /// The app changed what is open, or the terminal under it.
    pub fn sync<M: Keymap>(&mut self, world: World<T>, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if world == self.world {
            return out;
        }
        self.world = world;
        if let (Some(asked), Dest::Live(target) | Dest::Pending(target)) =
            (self.world.answers, &self.world.dest)
        {
            let target = target.clone();
            self.answered(asked, &target);
        }
        let world = &self.world;
        let open = |id: &LayerId| world.layers.iter().any(|layer| layer.id == *id);
        self.focus
            .retain(|(layer, field)| open(layer) && world.field(*field).is_some());
        for layer in &world.layers {
            if let Some(start) = layer.start
                && !self.focus.iter().any(|(id, _)| *id == layer.id)
                && !self.known(layer.id)
            {
                self.focus.push((layer.id, start));
            }
        }
        self.settle_place(keys, &mut out);
        let world = &self.world;
        self.fields.retain(|(id, _)| world.field(*id).is_some());
        for field in world.layers.iter().flat_map(|layer| &layer.fields) {
            if !self.fields.iter().any(|(id, _)| *id == field.id) {
                self.fields.push((field.id, Document::default()));
            }
        }
        self.forget_places();
        self.outbox.flush(&self.world, &mut out);
        self.run_late(keys, &mut out);
        self.ask(&mut out);
        out
    }

    /// Text on its way to a place that is gone stays without one, even if a
    /// place of the same name comes back.
    fn forget_places(&mut self) {
        let world = &self.world;
        let gone = |place: &Place<T>| match place {
            Place::Terminal(Slot::Known(target)) => !world.reaches(target),
            Place::Terminal(Slot::Expected(asked)) => world.dest != Dest::Expected(*asked),
            Place::Field(id) => world.field(*id).is_none(),
            Place::Nowhere => false,
        };
        let places = self
            .awaited
            .iter_mut()
            .map(|awaited| &mut awaited.place)
            .chain(self.late.iter_mut().map(|late| &mut late.place))
            .chain(self.leaving.iter_mut().map(|leaving| &mut leaving.owner));
        for place in places {
            if gone(place) {
                *place = Place::Nowhere;
            }
        }
    }

    /// Whether `layer` was already open: its cursor is where the person put
    /// it, or nowhere because its field went away.
    fn known(&self, layer: LayerId) -> bool {
        self.world
            .layers
            .iter()
            .find(|open| open.id == layer)
            .is_some_and(|open| {
                open.fields
                    .iter()
                    .any(|field| self.fields.iter().any(|(id, _)| *id == field.id))
            })
    }

    /// Request `asked` is answered by `target`: everything typed for the
    /// answer is typed for that terminal.
    fn answered(&mut self, asked: u64, target: &T) {
        self.outbox.answered(asked, target);
        let expected = Place::Terminal(Slot::Expected(asked));
        let known = || Place::Terminal(Slot::Known(target.clone()));
        if self.place == expected {
            self.place = known();
        }
        for awaited in &mut self.awaited {
            if awaited.place == expected {
                awaited.place = known();
            }
        }
        if let Some(leaving) = &mut self.leaving
            && leaving.owner == expected
        {
            leaving.owner = known();
        }
        for late in &mut self.late {
            if late.place == expected {
                late.place = known();
            }
        }
        for held in &mut self.held {
            held.answered(asked, target);
        }
    }

    /// The place `World` shows the cursor in.
    fn shown(&self) -> Place<T> {
        match self.world.layers.last() {
            Some(layer) => self
                .focus
                .iter()
                .find(|(id, _)| *id == layer.id)
                .map_or(Place::Nowhere, |(_, field)| Place::Field(*field)),
            None => match &self.world.dest {
                Dest::Gone => Place::Nowhere,
                Dest::Expected(asked) => Place::Terminal(Slot::Expected(*asked)),
                Dest::Pending(target) | Dest::Live(target) => {
                    Place::Terminal(Slot::Known(target.clone()))
                }
            },
        }
    }

    /// Moves to the place shown now: held keys are let go where they were
    /// pressed, and a composition is left with the place it was made in.
    pub(crate) fn settle_place<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        let next = self.shown();
        if next == self.place {
            return;
        }
        let old = std::mem::replace(&mut self.place, next);
        self.let_go(&old);
        if let Some(text) = self.lift_marked(&old) {
            // A second one cannot wait behind the first: UIKit has one.
            self.settle(None, out);
            self.leaving = Some(Leaving {
                owner: old,
                text,
                age: Age::Fresh,
            });
            if !self.world.options.text_is_late {
                self.settle(None, out);
            }
        }
        self.muted = self.typing.take().or(self.muted.take());
        self.latch = Mods::NONE;
        keys.disarm();
    }

    /// Takes the composition out of `place`, if it has one.
    fn lift_marked(&mut self, place: &Place<T>) -> Option<String> {
        match place {
            Place::Terminal(_) => {
                let text = std::mem::take(&mut self.terminal).text().to_owned();
                (!text.is_empty()).then_some(text)
            }
            Place::Field(id) => {
                let document = self.document_mut(*id)?;
                let text = document.marked_text().to_owned();
                (!text.is_empty()).then_some(text)
            }
            Place::Nowhere => None,
        }
    }

    /// The left composition is over: its place gets its text, `last` if
    /// UIKit said it once more. The same text can still come again.
    pub(crate) fn settle<C>(&mut self, last: Option<&str>, out: &mut Out<T, C>) {
        let Some(leaving) = self.leaving.take() else {
            return;
        };
        let text = last.unwrap_or(&leaving.text).to_owned();
        match &leaving.owner {
            Place::Terminal(slot) => {
                if !text.is_empty() {
                    self.send(slot.clone(), Item::Text(text.clone()), true, out);
                }
            }
            Place::Field(id) => {
                if let Some(document) = self.document_mut(*id) {
                    document.insert(None, &text);
                    out.push(Effect::Field(*id, crate::FieldEvent::Changed));
                }
            }
            Place::Nowhere => {}
        }
        self.remember(&text);
    }

    /// UIKit may still say `text`, which is over here.
    pub(crate) fn remember(&mut self, text: &str) {
        let mut prefix = std::mem::take(&mut self.prefix);
        let text = if text.is_empty() {
            // Nothing new was left, but UIKit still has the old text.
            std::mem::take(&mut prefix)
        } else {
            text.into()
        };
        self.settled = (!text.is_empty()).then_some(Settled {
            prefix,
            text,
            echo: false,
        });
        // An answer to an earlier question says nothing about this text.
        self.telling = false;
    }

    pub(crate) fn send<C>(&mut self, to: Slot<T>, item: Item, ready: bool, out: &mut Out<T, C>) {
        if !self.outbox.push(to, item, ready) {
            refuse(Why::QueueFull, out);
        }
        self.outbox.flush(&self.world, out);
    }

    /// Asks for the two signals that end a wait on UIKit.
    pub(crate) fn ask<C>(&mut self, out: &mut Out<T, C>) {
        let echo = self.settled.as_ref().map(|settled| settled.echo);
        if echo == Some(false) && !self.telling {
            self.telling = true;
            out.push(Effect::AskTold);
        }
        let waits = !self.awaited.is_empty()
            || self.leaving.is_some()
            || !self.late.is_empty()
            || self.muted_up.is_some()
            || echo == Some(true);
        if self.marker || !waits {
            return;
        }
        self.marker = true;
        for awaited in &mut self.awaited {
            awaited.age = Age::Marked;
        }
        if let Some(leaving) = &mut self.leaving {
            leaving.age = Age::Marked;
        }
        if let Some(muted) = &mut self.muted_up {
            *muted = Age::Marked;
        }
        out.push(Effect::AskQuiet);
    }

    /// The main queue ran everything that was on it at `Effect::AskQuiet`:
    /// UIKit has delivered the text of every press before it.
    pub fn quiet<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if !std::mem::take(&mut self.marker) {
            return out;
        }
        self.awaited.retain(|awaited| awaited.age == Age::Fresh);
        self.settled.take_if(|settled| settled.echo);
        if self.muted_up.take_if(|age| *age == Age::Marked).is_some() {
            self.muted = None;
        }
        if self
            .leaving
            .as_ref()
            .is_some_and(|leaving| leaving.age == Age::Marked)
        {
            self.settle(None, &mut out);
        }
        self.run_late(keys, &mut out);
        self.ask(&mut out);
        out
    }

    /// UIKit was told that its composition is gone, after `Effect::AskTold`,
    /// and said what it had to say.
    pub fn told(&mut self) {
        if std::mem::take(&mut self.telling) {
            self.settled.take_if(|settled| !settled.echo);
        }
    }

    /// The person tapped a field, or the terminal with no surface over it.
    pub fn focus<M: Keymap>(&mut self, field: FieldId, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        let layer = self
            .world
            .layers
            .iter()
            .find(|layer| layer.fields.iter().any(|open| open.id == field))
            .map(|layer| layer.id);
        if let Some(layer) = layer {
            self.focus.retain(|(id, _)| *id != layer);
            self.focus.push((layer, field));
            self.settle_place(keys, &mut out);
            self.ask(&mut out);
        }
        out
    }

    /// Takes the cursor out of the top surface's field, which stays open.
    pub fn blur<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if let Some(layer) = self.world.layers.last().map(|layer| layer.id) {
            self.focus.retain(|(id, _)| *id != layer);
            self.settle_place(keys, &mut out);
            self.ask(&mut out);
        }
        out
    }

    /// What the native text view says now. Call it before each key and text
    /// callback and with each frame: a release that never came shows here.
    pub fn observe<C>(&mut self, native: Native) -> Out<T, C> {
        let mut out = Vec::new();
        self.native = native;
        if !native.responder {
            // UIKit's composition and its accent went with the responder.
            self.dead = false;
            self.settled = None;
            self.telling = false;
            self.prefix.clear();
        }
        if !native.keys_down {
            self.typing = None;
            if self.muted.is_some() && self.world.options.text_is_late {
                self.muted_up.get_or_insert(Age::Fresh);
            } else {
                self.muted = None;
            }
            for held in std::mem::take(&mut self.held) {
                self.lift(held.claim, &mut out);
            }
            self.outbox.flush(&self.world, &mut out);
        }
        self.ask(&mut out);
        out
    }

    /// The app left the foreground: releases will not come.
    pub fn inactive<C>(&mut self) -> Out<T, C> {
        self.observe(Native {
            keys_down: false,
            ..self.native
        })
    }

    /// Keeps a place in the terminal's order for a paste the app prepares.
    /// False when no terminal shows the cursor.
    pub fn paste<C>(&mut self, id: u64, ready: bool) -> (bool, Out<T, C>) {
        let mut out = Vec::new();
        let Place::Terminal(slot) = self.place.clone() else {
            return (false, out);
        };
        self.finish(&mut out);
        out.push(Effect::EndSelection);
        self.send(slot, Item::Paste(id), ready, &mut out);
        self.ask(&mut out);
        (true, out)
    }
    /// Whether the paste still waits here. One that does not was handed over
    /// or refused, and the app can forget its content.
    pub fn holds_paste(&self, id: u64) -> bool {
        self.outbox.holds_paste(id)
    }
    pub fn paste_ready<C>(&mut self, id: u64) -> Out<T, C> {
        let mut out = Vec::new();
        self.outbox.paste_ready(id);
        self.outbox.flush(&self.world, &mut out);
        out
    }
    /// Only the paste is given up; what was typed after it goes out.
    pub fn paste_failed<C>(&mut self, id: u64) -> Out<T, C> {
        let mut out = Vec::new();
        self.outbox.paste_failed(id);
        self.outbox.flush(&self.world, &mut out);
        out
    }

    /// Ends an open composition with the text it has.
    pub(crate) fn finish<C>(&mut self, out: &mut Out<T, C>) {
        let place = self.place.clone();
        if let Some(text) = self.lift_marked(&place) {
            self.settle(None, out);
            self.leaving = Some(Leaving {
                owner: place,
                text,
                age: Age::Fresh,
            });
            self.settle(None, out);
        }
    }

    pub fn place(&self) -> &Place<T> {
        &self.place
    }
    pub fn world(&self) -> &World<T> {
        &self.world
    }
    pub fn latch(&self) -> Mods {
        self.latch
    }
    /// Typed text it still holds for a terminal, a composition there
    /// included. Fields show their own.
    pub fn held_text(&self) -> String {
        let mut text = self.terminal.text().to_owned();
        if let Some(leaving) = &self.leaving {
            text.push_str(&leaving.text);
        }
        text.extend(
            self.late
                .iter()
                .filter_map(|late| late.stroke.text.as_deref()),
        );
        self.outbox.text(&mut text);
        text
    }
    /// Nothing waits: not for UIKit, not for a terminal.
    pub fn is_idle(&self) -> bool {
        self.outbox.len() == 0
            && self.awaited.is_empty()
            && self.leaving.is_none()
            && self.late.is_empty()
    }

    pub fn field(&self, id: FieldId) -> Option<&Document> {
        self.fields
            .iter()
            .find(|(field, _)| *field == id)
            .map(|(_, document)| document)
    }
    pub(crate) fn document_mut(&mut self, id: FieldId) -> Option<&mut Document> {
        self.fields
            .iter_mut()
            .find(|(field, _)| *field == id)
            .map(|(_, document)| document)
    }
    /// Replaces a field's text, such as a name to edit.
    pub fn set_text(&mut self, id: FieldId, text: &str) {
        let shown = self.place == Place::Field(id);
        if let Some(document) = self.document_mut(id) {
            let marked = document.marked_text().to_owned();
            document.set_text(text);
            if shown {
                self.remember(&marked);
            }
        }
    }
    /// The text UIKit edits: the field's, or the terminal's composition.
    pub fn document(&self) -> Option<&Document> {
        match &self.place {
            Place::Terminal(_) => Some(&self.terminal),
            Place::Field(id) => self.field(*id),
            Place::Nowhere => None,
        }
    }
    /// The composition at the terminal, for drawing.
    pub fn composition(&self) -> &Document {
        &self.terminal
    }
}
