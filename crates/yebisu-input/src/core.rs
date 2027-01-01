//! The one state machine. The app tells it what is open (`sync`), every key
//! and every callback of UIKit's text system, and does what it answers.
//!
//! Rules, each stated once and used for every surface:
//!
//! 1. The place is a function of `World`. Nothing else can close it, so no
//!    state exists that needs a tap to type again.
//! 2. A press belongs to the place that showed the cursor when it went down,
//!    until it goes up (`press`).
//! 3. UIKit edits the document of ONE place, the `front`. After the place
//!    changed the front stays behind until UIKit was made to deliver what it
//!    has: all of that was typed there. Only then UIKit is shown the document
//!    of the new place, and told (`block`).
//! 4. What the core does itself to text UIKit works on, it does between those
//!    two messages, and never at another time.
//! 5. Text and keys for a terminal leave in the order they were typed, and
//!    only to the terminal they were typed for (`outbox`).
use std::collections::VecDeque;

use crate::{
    accent::Accent,
    document::Document,
    effect::{Effect, Item, Keymap, Why},
    key::{Mods, Stroke},
    outbox::{Outbox, refuse},
    press::{Claim, Held},
    syllable::{WORD, ends_in_syllable},
    world::{Arrival, Dest, FieldId, Layer, LayerId, Place, Slot, World},
};

/// A press that UIKit was given and whose text is still to come.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Coming<T> {
    /// It types something.
    Text,
    /// A Delete. What it does shows by what UIKit takes back.
    Delete,
    /// A key that UIKit has and that the app was not asked about. Nothing else
    /// may be heard of it.
    Hidden,
    /// On a Mac: a dead key, with the place it was pressed in and its accent,
    /// if anybody can say. It comes with the next letter.
    Dead(Place<T>, String),
    /// On a Mac: a letter behind a dead key, as the key has it.
    Letter(Stroke),
}

/// How far one key has come that ends a word, as a comma in Pinyin: it marks
/// the word as it is to be, inserts it, and then inserts its own sign.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Ending {
    #[default]
    No,
    /// The word is marked as it is to be.
    Marked,
    /// It is inserted. A sign can follow.
    Inserted,
}

/// What waits until UIKit has delivered the text that was typed before it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Late {
    Key {
        stroke: Stroke,
        /// The modifiers of `stroke` that came from the key band.
        latched: Mods,
        lifted: bool,
        /// It was pressed after a prefix key of the app.
        armed: bool,
        /// How often it repeated while it waited.
        repeats: u8,
        /// Its place was left since, even if it is back. It is a key of that
        /// place still, and no shortcut of the app any more.
        left: bool,
    },
    /// A paste into the terminal.
    Paste { id: u64, ready: bool },
    /// The clipboard's text for a field.
    Insert(String),
    /// The composition ends here.
    End,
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
    /// The place that shows the cursor.
    pub(crate) place: Place<T>,
    /// The place whose document UIKit edits (rule 3).
    pub(crate) front: Place<T>,
    /// The field each open surface has its cursor in.
    pub(crate) focus: Vec<(LayerId, FieldId)>,
    pub(crate) fields: Vec<(FieldId, Document)>,
    /// The composition at the front if that is a terminal, or a place that is
    /// gone. Committed text leaves at once.
    pub(crate) scratch: Document,
    pub(crate) held: Vec<Held<T>>,
    pub(crate) coming: VecDeque<Coming<T>>,
    /// All of it is for the front.
    pub(crate) late: VecDeque<Late>,
    /// UIKit can have text that did not come yet. It is given presses that
    /// nothing here is told of, so this ends only when it was made to deliver.
    pub(crate) busy: bool,
    /// The document at the front is not what UIKit thinks it is.
    pub(crate) stale: bool,
    /// Text that UIKit still has marked and that is over here: a letter that a
    /// latch took, or on a Mac a composition that a Control chord ended.
    pub(crate) over: String,
    pub(crate) ending: Ending,
    /// How often in a row the same text was marked again. New candidates do it
    /// once, also in front of a letter that is on its way (F16); a Space that
    /// changes nothing does it three times (F87).
    pub(crate) same: u8,
    /// A Delete did its work in front of a text that was typed before it, so
    /// the count is wrong: a Space was lost (F86), or the Delete is one more of
    /// a key that is held down. UIKit delivers all it has, and the count begins
    /// anew.
    pub(crate) recount: bool,
    /// A key typed the text that came last, and no touch.
    pub(crate) typed: bool,
    /// The composition that ended last, if keys typed it and none came since.
    /// UIKit can mark it once more as its candidates come (F78).
    pub(crate) done: String,
    /// Another key went down since, or its place was left: a letter that is
    /// still down does not repeat any more, so nobody types that word again.
    pub(crate) done_for_good: bool,
    /// UIKit ended the composition while a key waited that can be meant for
    /// it. It is still marked here.
    pub(crate) ended: bool,
    /// What was marked behind the text UIKit just inserted. A composition
    /// that goes on with it is not a new key: no latch or prefix takes it.
    pub(crate) rest: String,
    /// The composition was begun in Zhuyin. A space or a tone leaves none of its
    /// letters.
    pub(crate) zhuyin: bool,
    /// The part of a Korean word that the program has.
    pub(crate) given: String,
    /// The syllables of a word that are kept.
    pub(crate) word: usize,
    /// The jamo UIKit took back and did not insert again yet.
    pub(crate) took: String,
    /// UIKit inserted a Korean syllable and can still take it back.
    pub(crate) syllable: bool,
    pub(crate) outbox: Outbox<T>,
    /// Modifiers tapped on the key band, for the next key.
    pub(crate) latch: Mods,
    /// The accent of a dead key that waits for the next key.
    pub(crate) accent: Option<Accent<T>>,
    pub(crate) native: Native,
    /// A hardware key went down since the call before, and the app gets it.
    pub(crate) pressed: bool,
    /// One went down that UIKit has by now, if the app does not get it after
    /// all, as a chord.
    pub(crate) unasked: bool,
    /// UIKit was given a press whose count was not told yet: herdr-uikit asks
    /// where it goes first (`Core::ime_press`).
    pub(crate) given_first: bool,
    /// On a Mac: where the key went down that the app did not get yet.
    /// herdr-uikit keeps a Control chord behind typed text.
    pub(crate) owed: Option<Place<T>>,
    /// What UIKit says is for nobody: the app replaced the text it works on.
    /// On a Mac also while a key of its own is down whose place was left.
    pub(crate) deaf: bool,
    /// What was composed in a place that is gone, and was refused aloud.
    pub(crate) refused: String,
    /// The block of `Effect::AskQuiet` is on the main queue.
    pub(crate) marker: bool,
    /// In that block: UIKit was made to deliver.
    pub(crate) drained: bool,
    /// A key that waited has opened or closed something, or may have. What
    /// waits behind it is for the place that follows.
    pub(crate) moving: bool,
}

impl<T> Default for Core<T> {
    fn default() -> Self {
        Self {
            world: World::default(),
            place: Place::Nowhere,
            front: Place::Nowhere,
            focus: Vec::new(),
            fields: Vec::new(),
            scratch: Document::default(),
            held: Vec::new(),
            coming: VecDeque::new(),
            late: VecDeque::new(),
            busy: false,
            stale: false,
            over: String::new(),
            ending: Ending::No,
            same: 0,
            recount: false,
            typed: false,
            done: String::new(),
            done_for_good: false,
            ended: false,
            rest: String::new(),
            zhuyin: false,
            given: String::new(),
            word: WORD,
            took: String::new(),
            syllable: false,
            outbox: Outbox::default(),
            latch: Mods::NONE,
            accent: None,
            native: Native::default(),
            pressed: false,
            unasked: false,
            given_first: false,
            owed: None,
            deaf: false,
            refused: String::new(),
            marker: false,
            drained: false,
            moving: false,
        }
    }
}

pub(crate) type Out<T, C> = Vec<Effect<T, C>>;

impl<T: Clone + PartialEq> Core<T> {
    /// The app changed what is open, or the terminal under it.
    pub fn sync<M: Keymap>(&mut self, world: World<T>, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if world == self.world {
            // The app may have replaced a field's text (`set_text`).
            self.ask(&mut out);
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
        self.forget_places(keys, &mut out);
        let world = &self.world;
        self.fields.retain(|(id, _)| world.field(*id).is_some());
        for field in world.layers.iter().flat_map(|layer| &layer.fields) {
            if !self.fields.iter().any(|(id, _)| *id == field.id) {
                self.fields.push((field.id, Document::default()));
            }
        }
        self.settle_place(keys);
        self.end_in_a_busy_field(&mut out);
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// Every place that is stored, to rename or to forget.
    fn places(&mut self) -> impl Iterator<Item = &mut Place<T>> {
        let coming = self.coming.iter_mut().filter_map(|coming| match coming {
            Coming::Dead(place, _) => Some(place),
            _ => None,
        });
        [&mut self.place, &mut self.front]
            .into_iter()
            .chain(self.accent.iter_mut().map(|accent| &mut accent.place))
            .chain(self.owed.iter_mut())
            .chain(coming)
    }

    /// Request `asked` is answered by `target`: everything typed for the
    /// answer is typed for that terminal.
    fn answered(&mut self, asked: u64, target: &T) {
        self.outbox.answered(asked, target);
        let expected = Place::Terminal(Slot::Expected(asked));
        for place in self.places().filter(|place| **place == expected) {
            *place = Place::Terminal(Slot::Known(target.clone()));
        }
        for held in &mut self.held {
            held.answered(asked, target);
        }
    }

    /// Text on its way to a place that is gone stays without one, even if a
    /// place of the same name comes back. Text for a terminal is refused
    /// aloud; a field that the person closed takes its text along.
    fn forget_places<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        let world = self.world.clone();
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
        if let Some(why) = self.accent.as_ref().and_then(|accent| why(&accent.place)) {
            refuse(why, out);
        }
        if gone(&self.front) && self.moving {
            // A key closed it, so nothing is left there, and what waits is for
            // the place that comes. If none does, UIKit has to be told all the
            // same: it goes on with a Korean word (F10).
            self.stale |= self.syllable;
        } else if gone(&self.front) {
            let text = !self.front_text().is_empty()
                || self.owes_deletes()
                || self.awaits_delete()
                || self.late_types(keys);
            if let Some(why) = why(&self.front).filter(|_| text) {
                refuse(why, out);
                self.refused = self.front_text().to_owned();
            }
            if let Place::Field(id) = self.front
                && let Some(document) = self.document_mut(id)
            {
                // UIKit goes on with it until it is told. What is composed has
                // been used or closed on purpose; only more of it is refused.
                self.scratch = std::mem::take(document);
                self.refused = self.front_text().to_owned();
            }
            self.given.clear();
            self.late.clear();
        }
        // The place shown is found anew.
        let shown = self.place.clone();
        for place in self.places().filter(|place| gone(place)) {
            *place = Place::Nowhere;
        }
        self.place = shown;
        if let Some(accent) = &mut self.accent {
            accent.void |= accent.place == Place::Nowhere;
        }
    }

    /// Whether a key waits that the place at the front would have got.
    fn late_types<M: Keymap>(&self, _: &M) -> bool {
        self.late.iter().any(|late| match late {
            Late::Key { stroke, .. } => {
                !stroke.mods.has(Mods::COMMAND) || self.world.options.command_is_control
            }
            Late::Paste { .. } | Late::Insert(_) => true,
            Late::End => false,
        })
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
    /// pressed. The front follows once UIKit has nothing left for it.
    pub(crate) fn settle_place<M: Keymap>(&mut self, keys: &mut M) {
        let next = self.shown();
        if next != self.place {
            let old = std::mem::replace(&mut self.place, next);
            self.let_go(&old);
            self.latch = Mods::NONE;
            keys.disarm();
        }
        if self.moving || self.is_clean() {
            self.follow();
        }
    }

    /// UIKit has nothing for the front, and nothing here waits for it.
    fn is_clean(&self) -> bool {
        let waits = |coming: &Coming<T>| !matches!(coming, Coming::Dead(..));
        !self.busy
            && !self.syllable
            && !self.coming.iter().any(waits)
            && self.late.is_empty()
            && self.front_text().is_empty()
    }

    /// See `done_for_good`.
    pub(crate) fn no_letter_repeats(&mut self) {
        self.done_for_good = !self.done.is_empty();
    }

    /// The front is the place shown now.
    fn follow(&mut self) {
        if self.front != self.place {
            self.front = self.place.clone();
            self.no_letter_repeats();
            self.scratch = Document::default();
            self.given.clear();
            self.stale |= self.syllable || self.drained;
            self.refused.clear();
            self.deaf = self.world.options.arrival == Arrival::NextTurn
                && self.has_own_key()
                && !self.has_dead_key();
        }
    }

    /// What is composed at the front and nobody else has yet.
    pub(crate) fn front_text(&self) -> &str {
        match &self.front {
            Place::Field(id) => self.field(*id).map_or("", Document::marked_text),
            _ if self.scratch.marked().is_some() => self.scratch.marked_text(),
            _ => self.untold_word(),
        }
    }

    /// `place` gets composed text that is over. The gaps that an input source
    /// draws between syllables are no part of it.
    pub(crate) fn hand_over<C>(&mut self, place: &Place<T>, text: &str, out: &mut Out<T, C>) {
        let text = &text.replace(GAP, "");
        match place {
            Place::Terminal(slot) => {
                if !text.is_empty() {
                    self.send(slot.clone(), Item::Text(text.clone()), true, out);
                }
            }
            Place::Field(id) => self.commit_in_field(*id, text, out),
            Place::Nowhere => {
                if !text.is_empty() && *text != self.refused.replace(GAP, "") {
                    refuse(Why::NoCursor, out);
                }
            }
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

    pub(crate) fn send<C>(&mut self, to: Slot<T>, item: Item, ready: bool, out: &mut Out<T, C>) {
        if !self.outbox.push(to, item, ready) {
            refuse(Why::QueueFull, out);
        }
        self.outbox.flush(&self.world, out);
    }

    /// Whether something waits for the block that nobody asked for yet.
    pub(crate) fn is_due(&self) -> bool {
        !self.marker && (self.must_deliver() || self.owes_deletes() || self.moving)
    }

    /// Asks for the block if something waits for it.
    pub(crate) fn ask<C>(&mut self, out: &mut Out<T, C>) {
        if self.is_due() {
            self.marker = true;
            out.push(Effect::AskQuiet);
        }
    }

    /// Whether UIKit has to be made to deliver, and told. That also ends a
    /// composition it has, or a syllable, so it is not for one that goes on.
    pub(crate) fn must_deliver(&self) -> bool {
        self.front != self.place
            || !self.late.is_empty()
            || (self.stale && !self.drained && !self.front_composing())
            || (self.recount && !self.front_composing())
            || (self.deaf && !self.has_own_key())
            // It is to go out at once when its key comes.
            || (self.busy && self.accent_waits() && !self.front_composing())
            || self.accent_ends_word()
    }

    /// First in the block that `Effect::AskQuiet` asked for: whether the app
    /// is to tell UIKit that the text changed (`textWillChange:` and
    /// `textDidChange:`), so that it delivers what it has. It changes the
    /// document UIKit has known all along.
    pub fn drains(&mut self) -> bool {
        self.drained = self.marker && self.must_deliver();
        self.drained
    }

    /// Next in that block, once UIKit has delivered: what waited runs, and the
    /// front follows the place.
    pub fn quiet<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if !std::mem::take(&mut self.marker) {
            return out;
        }
        self.took.clear();
        self.moving = false;
        self.give_deletes(&mut out);
        if self.drained {
            self.busy = false;
            self.deaf = false;
            // All text has come; a Delete that is left found nothing.
            self.coming
                .retain(|coming| matches!(coming, Coming::Dead(..) | Coming::Delete));
            self.same = 0;
            self.recount = false;
            self.forget_deletes();
            let waited = !self.late.is_empty();
            self.run_late(keys, &mut out);
            if self.late.is_empty() && (waited || self.front != self.place) {
                self.finish(&mut out);
                self.follow();
            }
            if waited {
                self.no_letter_repeats();
            }
            self.finish_before_accent(&mut out);
        }
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// Last in the block, after the effects of `quiet`: whether the app is to
    /// tell UIKit once more. The document has changed, and UIKit starts anew.
    pub fn tells(&mut self) -> bool {
        self.drained = false;
        if self.front_composing() {
            return false;
        }
        let stale = std::mem::take(&mut self.stale);
        if stale {
            // UIKit goes on with one that still stands there (F10).
            self.syllable &= ends_in_syllable(self.before_caret());
            self.over.clear();
        }
        stale
    }

    /// A key is down that nothing here was told of: UIKit has it, and it can
    /// repeat.
    pub(crate) fn has_own_key(&self) -> bool {
        let late = self
            .late
            .iter()
            .filter(|late| matches!(late, Late::Key { lifted: false, .. }));
        let ours = |held: &&Held<T>| held.claim != Claim::Native;
        self.native.keys_down > self.held.iter().filter(ours).count() + late.count()
    }

    /// How many keys are down that the core got no press of: letters that
    /// UIKit types, and repeats.
    pub(crate) fn letters_down(&self) -> usize {
        let unlifted = |late: &&Late| matches!(late, Late::Key { lifted: false, .. });
        let known = self.held.len() + self.late.iter().filter(unlifted).count();
        self.native.keys_down.saturating_sub(known)
    }

    /// The person tapped a field, or the terminal with no surface over it.
    pub fn focus<M: Keymap>(&mut self, field: FieldId, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        let has = |layer: &&Layer| layer.fields.iter().any(|open| open.id == field);
        if let Some(layer) = self.world.layers.iter().find(has).map(|layer| layer.id) {
            self.focus.retain(|(id, _)| *id != layer);
            self.focus.push((layer, field));
            self.settle_place(keys);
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
        let pressed = native.keys_down > self.native.keys_down;
        // A key that goes down while text is marked is UIKit's, unless the app
        // is asked about it next.
        let marked = self.composes();
        let news = pressed && !std::mem::take(&mut self.given_first);
        self.pressed = news && !marked;
        self.unasked = news && marked;
        if self.unasked {
            self.busy = true;
            self.coming.push_back(Coming::Hidden);
        }
        let mac = self.world.options.arrival == Arrival::NextTurn;
        if pressed && mac {
            self.owed = Some(self.place.clone());
        }
        let resigned = self.native.responder && !native.responder;
        self.native = native;
        if !native.responder {
            if self.has_open_word() {
                // Nobody can add to it any more.
                self.finish(&mut out);
            }
            // It ended the composition as it resigned, and not for a key
            // before the one that waits.
            self.ended &= !self.keeps_a_key();
            // UIKit's composition and its accent went with the responder. Text
            // that comes even later begins a syllable.
            self.syllable &= !resigned;
            self.over.clear();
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

    /// A key waits here, and not only a paste. It can be what UIKit ends a
    /// composition for.
    pub(crate) fn keeps_a_key(&self) -> bool {
        let key = |late: &Late| matches!(late, Late::Key { .. });
        self.late.iter().any(key)
    }

    /// Keeps a place in the terminal's order for a paste the app prepares.
    /// False when no terminal shows the cursor.
    pub fn paste<C>(&mut self, id: u64, ready: bool) -> (bool, Out<T, C>) {
        let mut out = Vec::new();
        let Place::Terminal(slot) = self.place.clone() else {
            return (false, out);
        };
        self.leave_accent(&mut out);
        let waits = self.busy || self.front_composing() || !self.late.is_empty();
        if self.front == self.place && waits && !self.drained {
            self.late.push_back(Late::Paste { id, ready });
        } else {
            out.push(Effect::EndSelection);
            self.send(slot, Item::Paste(id), ready, &mut out);
        }
        self.ask(&mut out);
        (true, out)
    }
    /// Whether the paste still waits here. One that does not was handed over
    /// or refused, and the app can forget its content.
    pub fn holds_paste(&self, id: u64) -> bool {
        self.outbox.holds_paste(id) || self.late.iter().any(|late| late.pastes(id))
    }
    pub fn paste_ready<C>(&mut self, id: u64) -> Out<T, C> {
        let mut out = Vec::new();
        for late in self.late.iter_mut().filter(|late| late.pastes(id)) {
            *late = Late::Paste { id, ready: true };
        }
        self.outbox.paste_ready(id);
        self.outbox.flush(&self.world, &mut out);
        out
    }
    /// Only the paste is given up; what was typed after it goes out.
    pub fn paste_failed<C>(&mut self, id: u64) -> Out<T, C> {
        let mut out = Vec::new();
        self.late.retain(|late| !late.pastes(id));
        if self.late.is_empty() && self.ended {
            // Only the paste kept the word here that UIKit has ended.
            self.finish(&mut out);
        }
        self.outbox.paste_failed(id);
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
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
    /// included, the oldest first. Fields show their own.
    pub fn held_text(&self) -> String {
        let mut text = self.sent_text();
        if !matches!(self.front, Place::Field(_)) {
            text.push_str(self.front_text());
        }
        if let Some(accent) = self.accent.as_ref().filter(|accent| !accent.void) {
            text.push_str(&accent.text);
        }
        for late in &self.late {
            match late {
                Late::Key { stroke, .. } => {
                    text.push_str(stroke.text.as_deref().unwrap_or_default());
                }
                Late::Insert(insert) => text.push_str(insert),
                Late::Paste { .. } | Late::End => {}
            }
        }
        text
    }
    /// The part of it that is sent and waits for its terminal. Nothing takes
    /// that back.
    pub fn sent_text(&self) -> String {
        let mut text = String::new();
        self.outbox.text(&mut text);
        text
    }
    /// Nothing is on its way.
    pub fn is_idle(&self) -> bool {
        self.outbox.len() == 0 && self.front == self.place && self.late.is_empty() && !self.marker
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
    /// Replaces a field's text, such as a name to edit. What was composed
    /// there is replaced with it. `sync` follows at once: until UIKit was told
    /// it can only say what it had typed into the old text.
    pub fn set_text(&mut self, id: FieldId, text: &str) {
        let front = self.front == Place::Field(id);
        if front && (self.busy || self.syllable || self.front_composing()) {
            let shown = self.front_text().to_owned();
            self.can_come_again(&shown);
            self.stale = true;
            self.deaf = true;
        }
        if let Some(document) = self.document_mut(id) {
            document.set_text(text);
        }
    }

    /// The text UIKit edits: a field's, or a terminal's composition.
    pub fn document(&self) -> Option<&Document> {
        match &self.front {
            Place::Terminal(_) => Some(&self.scratch),
            Place::Field(id) => self.field(*id),
            // UIKit goes on with what it had in the place that is gone.
            Place::Nowhere => {
                (self.front != self.place || !self.is_clean()).then_some(&self.scratch)
            }
        }
    }
    /// The terminal's text as UIKit reads it. `waiting` is what to draw.
    pub fn composition(&self) -> &Document {
        &self.scratch
    }
}

/// Pinyin draws this between syllables.
pub(crate) const GAP: char = '\u{2006}';

impl Late {
    fn pastes(&self, one: u64) -> bool {
        matches!(self, Self::Paste { id, .. } if *id == one)
    }
}
