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
    accent::Accent,
    document::Document,
    effect::{Effect, Item, Keymap, Why},
    key::{Mods, Stroke},
    outbox::{Outbox, refuse},
    press::{Claim, Held},
    syllable::{WORD, ends_in_syllable},
    world::{Arrival, Dest, FieldId, LayerId, Place, Quiet, Slot, World},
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
    /// A dead key: its accent comes with the next letter, or is marked.
    pub dead: bool,
    /// Control went down after it: a Control chord comes later than its text.
    pub before_control: bool,
    pub age: Age,
    /// It repeats a key whose place was left: its text goes nowhere.
    pub muted: bool,
    /// A Delete. What it does shows by what UIKit takes back.
    pub delete: bool,
}

/// A composition whose place changed while a hardware press may still add
/// to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Leaving<T> {
    pub owner: Place<T>,
    pub text: String,
    /// As in `Settled`.
    pub rest: String,
    pub age: Age,
}

/// Text of a composition the core ended. UIKit may not know yet, so the
/// same text can come once more, or in front of new text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Settled {
    /// What UIKit put in front of it.
    pub prefix: String,
    pub text: String,
    /// What came behind `text` before UIKit marked `text` alone. It does so
    /// to commit it, and marks the rest again after that.
    pub rest: String,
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

/// What a key of UIKit's own typed last, while it is down.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Typed {
    pub text: String,
    /// The composition was emptied since. Another key can have done that, so
    /// only the same text counts as a repeat.
    pub emptied: bool,
    /// Its repeats were for nobody already when the last place was left.
    pub before: bool,
}

impl From<char> for Typed {
    fn from(char: char) -> Self {
        Self {
            text: char.into(),
            emptied: false,
            before: false,
        }
    }
}

/// A press that ends the composition: a shortcut, or Control-C. Letters
/// typed before it can still be on their way, and belong to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ending {
    pub age: Age,
    /// Its text goes nowhere.
    pub drop: bool,
}

/// A press that must not overtake text still on its way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Late<T> {
    pub place: Place<T>,
    pub stroke: Stroke,
    pub lifted: bool,
    /// It was pressed after a prefix key of the app.
    pub armed: bool,
    /// How often it repeated while it waited.
    pub repeats: u8,
}

/// What the app can read off the native text view at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Native {
    /// It is first responder, so UIKit's text system gets its keys.
    pub responder: bool,
    /// Hardware keys that are down, modifiers not counted. More than the core
    /// was told of means that UIKit has one of its own.
    pub keys_down: usize,
}

impl Default for Native {
    fn default() -> Self {
        Self {
            responder: true,
            keys_down: 0,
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
    pub(crate) ending: Option<Ending>,
    /// UIKit said something since it was last made to deliver.
    pub(crate) said: bool,
    /// UIKit typed something since it was last quiet. It is given presses
    /// that nothing here is told of, so more text can be on its way.
    pub(crate) busy: bool,
    /// The place that was left while UIKit was busy: what comes before it is
    /// quiet was typed there.
    pub(crate) left: Option<Place<T>>,
    /// The part of a Korean word that the program has.
    pub(crate) given: String,
    /// The syllables of a word that are kept.
    pub(crate) word: usize,
    /// The jamo UIKit took back and did not insert again yet.
    pub(crate) took: String,
    /// UIKit inserted a Korean syllable and can still take it back.
    pub(crate) syllable: bool,
    /// Text came as UIKit was told of a place change, so it can go on with
    /// what it has. It is told once more.
    pub(crate) retell: bool,
    pub(crate) outbox: Outbox<T>,
    /// Modifiers tapped on the key band, for the next key.
    pub(crate) latch: Mods,
    /// UIKit still marks an accent that is over here.
    pub(crate) marked_over: bool,
    /// The accent of a dead key that waits for the next key.
    pub(crate) accent: Option<Accent<T>>,
    /// UIKit holds a dead key; the next key is its too.
    pub(crate) dead: bool,
    pub(crate) native: Native,
    /// A key went down while text was marked: UIKit has it, and the app was
    /// not told which it was.
    pub(crate) hidden: bool,
    /// A key went down that the app did not get yet: on a Mac herdr-uikit
    /// keeps a Control chord behind typed text. With the place it went down
    /// in, once that was left.
    pub(crate) owed: Option<Option<Place<T>>>,
    /// A hardware key went down since the call before, and the app gets it.
    pub(crate) pressed: bool,
    /// What the hardware key that UIKit types now has typed last.
    pub(crate) typing: Option<Typed>,
    /// UIKit typed something since keys are down without a break. One of
    /// them can be its own and repeat.
    pub(crate) repeats: bool,
    /// What was marked behind the text UIKit just inserted. A composition
    /// that goes on with it is not a new key: no latch or prefix takes it.
    pub(crate) rest: String,
    /// As `typing`, for a key whose place was left while it was down. UIKit
    /// repeats it without a new press, and that text is for no place.
    pub(crate) muted: Option<Typed>,
    /// That key is up. Its last repeats can still be on the main queue.
    pub(crate) muted_up: Option<Age>,
    /// A marker is on the main queue.
    pub(crate) marker: bool,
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
            ending: None,
            said: false,
            busy: false,
            left: None,
            retell: false,
            syllable: false,
            given: String::new(),
            word: WORD,
            took: String::new(),
            outbox: Outbox::default(),
            latch: Mods::NONE,
            marked_over: false,
            accent: None,
            dead: false,
            hidden: false,
            owed: None,
            pressed: false,
            native: Native::default(),
            typing: None,
            repeats: false,
            rest: String::new(),
            muted: None,
            muted_up: None,
            marker: false,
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
        for (asked, target) in std::mem::take(&mut self.world.answers) {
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
        self.forget_places(&mut out);
        self.outbox.flush(&self.world, &mut out);
        self.run_late(keys, &mut out);
        self.ask(&mut out);
        out
    }

    /// Text on its way to a place that is gone stays without one, even if a
    /// place of the same name comes back.
    /// Text for a terminal is refused aloud. A field that the person closed
    /// takes its text along.
    fn forget_places<C>(&mut self, out: &mut Out<T, C>) {
        let world = &self.world;
        let why = |place: &Place<T>| match place {
            Place::Terminal(Slot::Known(target)) if !world.reaches(target) => {
                Some(Why::TerminalGone)
            }
            Place::Terminal(Slot::Expected(asked)) if !world.expects(*asked) => {
                Some(Why::SwitchFailed)
            }
            _ => None,
        };
        let gone = |place: &Place<T>| {
            why(place).is_some() || matches!(place, Place::Field(id) if world.field(*id).is_none())
        };
        let late = self
            .late
            .iter()
            .filter(|late| !late.stroke.mods.has(Mods::COMMAND))
            .map(|late| &late.place);
        let left = self
            .leaving
            .iter()
            .filter(|leaving| !leaving.text.is_empty());
        for why in left
            .map(|leaving| &leaving.owner)
            .chain(late)
            .filter_map(why)
        {
            refuse(why, out);
        }
        let places = self
            .awaited
            .iter_mut()
            .map(|awaited| &mut awaited.place)
            .chain(self.late.iter_mut().map(|late| &mut late.place))
            .chain(self.leaving.iter_mut().map(|leaving| &mut leaving.owner))
            .chain(self.left.iter_mut());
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
        if let Some(accent) = &mut self.accent
            && accent.place == expected
        {
            accent.place = known();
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
        if self.left.as_ref() == Some(&expected) {
            self.left = Some(known());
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
        if let Some(owed) = &mut self.owed {
            owed.get_or_insert_with(|| old.clone());
        }
        // The composition goes with its place, not with the press.
        self.ending = None;
        let was_quiet = self.left.is_none();
        let owes = (self.busy || self.hidden) && self.world.options.arrival == Arrival::AnyTime;
        if self.syllable || owes {
            self.left.get_or_insert_with(|| old.clone());
        }
        self.let_go(&old);
        let lifted = self.lift_marked(&old);
        self.resume();
        if let Some(text) = lifted {
            // A second one cannot wait behind the first: UIKit has one.
            self.settle(None, out);
            self.leaving = Some(Leaving {
                owner: old,
                text,
                rest: String::new(),
                age: Age::Fresh,
            });
        }
        self.muted = self.typing.take().or_else(|| {
            let muted = self.muted.take()?;
            Some(Typed {
                before: muted.before || was_quiet,
                ..muted
            })
        });
        self.latch = Mods::NONE;
        keys.disarm();
    }

    /// Takes the composition out of `place`, if it has one.
    fn lift_marked(&mut self, place: &Place<T>) -> Option<String> {
        match place {
            Place::Terminal(slot) => {
                let document = std::mem::take(&mut self.terminal);
                if document.is_empty() && self.given.is_empty() {
                    None
                } else if document.marked().is_some() {
                    Some(document.text().to_owned())
                } else {
                    self.lift_word(slot, document.text())
                }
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
        self.hand_over(&leaving.owner, &text, out);
        self.remember(&text);
    }

    /// The left composition is over. Keys that were pressed in its place
    /// before the text came are for it, as they are in a composition here.
    fn end_leaving<C>(&mut self, out: &mut Out<T, C>) {
        while let Some(leaving) = &mut self.leaving
            && !leaving.text.is_empty()
            && !ends_in_syllable(&leaving.text)
            && let Some(late) = self.late.front()
            && late.place == leaving.owner
        {
            let key = late.stroke.key.as_str();
            if late.stroke.interrupts() && matches!(leaving.owner, Place::Terminal(_)) {
                // The program is to get it as well.
                let text = std::mem::take(&mut leaving.text);
                self.leaving = None;
                self.remember(&text);
                break;
            }
            if !late.stroke.edits() {
                break;
            }
            let ends = match key {
                "backspace" => {
                    leaving.text.pop();
                    false
                }
                "escape" => {
                    let text = std::mem::take(&mut leaving.text);
                    self.leaving = None;
                    self.remember(&text);
                    true
                }
                _ => true,
            };
            self.late.pop_front();
            if ends {
                break;
            }
        }
        self.settle(None, out);
    }

    /// `place` gets composed text that is over.
    pub(crate) fn hand_over<C>(&mut self, place: &Place<T>, text: &str, out: &mut Out<T, C>) {
        match place {
            Place::Terminal(slot) => {
                if !text.is_empty() {
                    self.send(slot.clone(), Item::Text(text.into()), true, out);
                }
            }
            Place::Field(id) => self.commit_in_field(*id, text, out),
            Place::Nowhere => {}
        }
    }

    /// Types `text` in `place`, which need not show the cursor.
    pub(crate) fn type_at<C>(&mut self, place: &Place<T>, text: &str, out: &mut Out<T, C>) {
        match place {
            Place::Field(id) => self.insert_in_field(*id, None, text, out),
            _ => self.hand_over(place, text, out),
        }
        self.outbox.flush(&self.world, out);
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
            rest: String::new(),
            echo: false,
        });
        // An answer to an earlier question says nothing about this text.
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
        // Text for the place shown now can take its time as long as nothing
        // was pressed after it.
        let waits = self.awaited.iter().any(|one| one.place != self.place)
            || self.leaving.is_some()
            || !self.late.is_empty()
            || self.ending.is_some()
            || self.left.is_some()
            || ((self.retell || self.marked_over) && !self.composing())
            || self.owes_deletes()
            || self.muted_up.is_some()
            || echo == Some(true)
            // UIKit is told until nothing comes with that.
            || (echo == Some(false) && !self.composing());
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
        if let Some(ending) = &mut self.ending {
            ending.age = Age::Marked;
        }
        out.push(Effect::AskQuiet);
    }

    /// The block that `Effect::AskQuiet` asked for runs. UIKit has delivered
    /// the text of every press before it: on a Mac by itself, on an iPad as
    /// it was told that the text changed.
    pub fn quiet<M: Keymap>(&mut self, app: Quiet, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if !std::mem::take(&mut self.marker) {
            return out;
        }
        let delivered = app == Quiet::Delivered;
        let told = app != Quiet::Ran;
        let over = |age: Age| delivered || age == Age::Marked;
        let idle: Vec<_> = self
            .awaited
            .iter()
            .filter(|one| one.delete && over(one.age))
            .map(|one| one.place.clone())
            .collect();
        self.awaited.retain(|awaited| !over(awaited.age));
        self.took.clear();
        self.hidden &= !delivered;
        for place in idle {
            self.delete_anyway(place, keys, &mut out);
        }
        let changed = self.left.take().is_some() || self.retell;
        self.retell = changed && (!told || self.said);
        self.marked_over &= !told || self.said;
        if delivered || !self.composing() {
            self.busy = false;
        }
        let ending = self.ending.take_if(|ending| over(ending.age));
        if let Some(ending) = ending
            && self.composing()
        {
            if ending.drop && !self.has_open_word() {
                self.drop_composition();
            } else {
                self.finish(&mut out);
            }
        }
        self.settled.take_if(|settled| settled.echo);
        self.give_deletes(&mut out);
        if self.muted_up.take_if(|age| over(*age)).is_some() {
            self.muted = None;
        }
        if self
            .leaving
            .as_ref()
            .is_some_and(|leaving| told || over(leaving.age))
        {
            self.end_leaving(&mut out);
        }
        if told && !self.said {
            // It had nothing to deliver, and then telling it ends its
            // composition. What it says from here on is new.
            self.settled = None;
            self.prefix.clear();
            // A syllable whose text did not change stays open (F10).
            self.syllable &= !changed;
        }
        self.run_late(keys, &mut out);
        // A key that UIKit has and repeats can always bring more.
        self.busy |= self.repeats;
        self.ask(&mut out);
        out
    }

    /// A key is down that nothing here was told of: UIKit has it, and it can
    /// repeat.
    pub(crate) fn has_own_key(&self) -> bool {
        let late = self.late.iter().filter(|late| !late.lifted).count();
        let ours = |held: &&Held<T>| held.claim != Claim::Native;
        self.native.keys_down > self.held.iter().filter(ours).count() + late
    }

    /// The key whose repeats are for nobody is up.
    pub(crate) fn unmute(&mut self) {
        if self.muted.is_some() {
            self.muted_up.get_or_insert(Age::Fresh);
        } else {
            self.muted = None;
        }
    }

    /// Whether UIKit is to deliver what it holds before `quiet`: on an iPad
    /// text can come later than any marker. Asked when the marker runs. The
    /// way to make it deliver (`textWillChange:`) also ends its composition
    /// unless a key is on its way, so it is not for one that goes on here.
    pub fn drains(&mut self) -> bool {
        self.said = false;
        !self.composing()
            || self.ending.is_some()
            // A key that waits ends the composition, and UIKit can have more
            // of it than was announced.
            || !self.late.is_empty()
            || self.awaited.iter().any(|one| one.age == Age::Marked)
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
        if self.native.keys_down != native.keys_down {
            // Whatever is marked next, a key had a part in it.
            self.rest.clear();
        }
        // A key that goes down while text is marked is UIKit's.
        let marks = self
            .document()
            .is_some_and(|document| document.marked().is_some());
        let pressed = native.keys_down > self.native.keys_down;
        self.pressed = pressed && !marks;
        self.hidden |= pressed && marks;
        if pressed && self.world.options.arrival == Arrival::NextTurn {
            self.owed = Some(None);
        }
        self.native = native;
        if !native.responder {
            if self.has_open_word() {
                // Nobody can add to it any more.
                self.finish(&mut out);
            }
            self.syllable = false;
            // UIKit's composition and its accent went with the responder.
            self.dead = false;
            self.settled = None;
            self.prefix.clear();
        }
        if !self.has_own_key() {
            self.typing = None;
            self.repeats = false;
            self.unmute();
        }
        if native.keys_down == 0 {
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
            keys_down: 0,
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
                rest: String::new(),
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
        let mut text = self.waiting().0.to_owned();
        if let Some(leaving) = &self.leaving {
            text.push_str(&leaving.text);
        }
        if let Some(accent) = &self.accent {
            text.push_str(&accent.text);
        }
        for late in &self.late {
            let stroke = &late.stroke;
            let accent = stroke.may_be_dead().then_some(stroke.key.as_str());
            text.push_str(stroke.text.as_deref().or(accent).unwrap_or_default());
        }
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
            self.edited_syllable();
            // With nothing marked here, what UIKit may still say is about the
            // place before.
            if shown && !marked.is_empty() {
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
    /// The terminal's text as UIKit reads it. `waiting` is what to draw.
    pub fn composition(&self) -> &Document {
        &self.terminal
    }
}
