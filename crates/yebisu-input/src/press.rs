//! Key presses. Each press is claimed once, when it goes down; repeats and
//! the release follow the claim, whatever opened or closed since.
use crate::{
    core::{Coming, Core, Ending, Late, Out},
    effect::{Answer, Effect, Item, Keymap, Phase, Route, Why},
    key::{Mods, Stroke},
    outbox::refuse,
    world::{Arrival, FieldId, Place, Slot},
};

/// More keys than hands hold; the oldest is forgotten beyond it.
const HELD: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Held<T> {
    pub key: String,
    pub claim: Claim<T>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Claim<T> {
    /// Sent to a terminal as a key. The release goes there if it was asked
    /// for when the key went down.
    Sent {
        to: Slot<T>,
        stroke: Stroke,
        release: bool,
    },
    /// Typed text here; a repeat types it again.
    Typed { place: Place<T>, text: String },
    /// An editing key of a field; a repeat edits again.
    Edits { field: FieldId, stroke: Stroke },
    /// UIKit types it and repeats it.
    Native,
    /// A shortcut that runs again with each repeat.
    Runs,
    /// Done: a shortcut, or a key whose place is gone.
    Spent,
}

impl<T: Clone + PartialEq> Held<T> {
    pub(crate) fn answered(&mut self, asked: u64, target: &T) {
        let expected = Slot::Expected(asked);
        match &mut self.claim {
            Claim::Sent { to, .. } if *to == expected => *to = Slot::Known(target.clone()),
            Claim::Typed { place, .. } if *place == Place::Terminal(expected) => {
                *place = Place::Terminal(Slot::Known(target.clone()));
            }
            _ => {}
        }
    }
}

impl<T: Clone + PartialEq> Core<T> {
    /// A key went down, or repeats. `Pass` means UIKit is to have it.
    pub fn key_down<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        repeat: bool,
        keys: &mut M,
    ) -> (Answer, Out<T, M::Command>) {
        self.down(stroke, repeat, true, keys)
    }

    /// `may_pass` is false for a key that UIKit cannot be given.
    fn down<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        repeat: bool,
        may_pass: bool,
        keys: &mut M,
    ) -> (Answer, Out<T, M::Command>) {
        let mut out = Vec::new();
        self.ending = Ending::No;
        let owed = self.owed.take();
        let owed = owed.filter(|place| stroke.mods.has(Mods::CONTROL) && *place != self.place);
        let asked = !repeat && may_pass && self.is_asked();
        let pressed = std::mem::take(&mut self.pressed) || asked;
        let mac = self.world.options.arrival == Arrival::NextTurn;
        let left = self.deaf || self.front != self.place;
        if left && mac && may_pass && !pressed && !repeat && stroke.key == "backspace" {
            // UIKit gives a Delete back that found nothing, and its place was
            // left. One that was not counted is a repeat, and for nobody.
            if self.awaits_delete() {
                self.press_at_front(stroke, keys, &mut out);
                self.outbox.flush(&self.world, &mut out);
                self.ask(&mut out);
            }
            return (Answer::Taken, out);
        }
        // Without a press UIKit made it of one it was given: Return on the
        // software keyboard, or a Delete that found nothing before the caret.
        let uikits = may_pass
            && !pressed
            && stroke.mods.is_empty()
            && stroke.plain_text(false).is_none()
            && self.world.options.arrival == Arrival::AnyTime
            && !self.is_marked();
        let answer = if repeat {
            self.goes_on(stroke, keys, &mut out)
        } else if uikits {
            self.press_at_front(stroke, keys, &mut out);
            Answer::Taken
        } else if let Some(place) = owed {
            self.hold(&stroke.key, Claim::Spent);
            if place == self.front {
                self.wait(stroke.clone(), Mods::NONE, keys);
                // That place was left before anybody asked about the key.
                if let Some(Late::Key { left, .. }) = self.late.back_mut() {
                    *left = true;
                }
            } else {
                self.press_elsewhere(place, stroke, Mods::NONE, keys, &mut out);
            }
            Answer::Taken
        } else {
            self.goes_down(stroke, pressed, may_pass, keys, &mut out)
        };
        self.no_letter_repeats();
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        (answer, out)
    }

    /// The app is asked about the key that went down in a composition, so it is
    /// none that UIKit just has.
    fn is_asked(&mut self) -> bool {
        let asked = std::mem::take(&mut self.unasked);
        if asked {
            self.coming.pop_back_if(|one| *one == Coming::Hidden);
        }
        asked
    }

    fn goes_down<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        pressed: bool,
        may_pass: bool,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        if pressed {
            // What UIKit takes back it puts back before the next press.
            self.took.clear();
        }
        self.rest.clear();
        // A second press without a release: the release was lost.
        self.release(&stroke.key, out);
        let mut stroke = stroke.clone();
        if !pressed {
            self.leave_accent(out);
        } else if self.follows_accent(&mut stroke, out) {
            self.hold_on(&stroke);
            return Answer::Taken;
        }
        let latched = self.take_latch(&mut stroke);
        if pressed && self.opens_accent(&stroke, latched, keys.armed(), out) {
            self.hold(&stroke.key, Claim::Spent);
            return Answer::Taken;
        }
        if self.front == self.place {
            // UIKit keeps its own order.
            let uikits = may_pass
                && self.late.is_empty()
                && (self.goes_to_uikit(&stroke, latched)
                    || self.takes_syllable_apart(&stroke, pressed));
            if !uikits && self.must_wait(&stroke, latched, may_pass) {
                self.wait(stroke, latched, keys);
                return Answer::Taken;
            }
        }
        self.press(stroke, latched, may_pass, pressed, keys, out)
    }

    fn goes_on<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        let here = self.front == self.place;
        for late in &mut self.late {
            if let Late::Key {
                stroke: waits,
                lifted: false,
                repeats,
                left,
                ..
            } = late
                && waits.key == stroke.key
            {
                *repeats = repeats.saturating_add(u8::from(here && !*left));
                return Answer::Taken;
            }
        }
        self.repeat(stroke, keys, out)
    }

    pub fn key_up<C>(&mut self, key: &str) -> Out<T, C> {
        let mut out = Vec::new();
        // A press that was over before its count was told.
        self.given_first = false;
        let waits = self.late.iter_mut().rev().find_map(|late| match late {
            Late::Key { stroke, lifted, .. } if stroke.key == key && !*lifted => Some(lifted),
            _ => None,
        });
        if let Some(lifted) = waits {
            *lifted = true;
        } else {
            self.release(key, &mut out);
        }
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// A key without a release of its own: the key band's. UIKit has no press
    /// to type it from, so an accent key types its character here.
    pub fn tap<M: Keymap>(&mut self, stroke: &Stroke, keys: &mut M) -> Out<T, M::Command> {
        let (_, mut out) = self.down(stroke, false, false, keys);
        out.extend(self.key_up(&stroke.key));
        out
    }

    /// Latches or unlatches a modifier for the next key at the terminal.
    pub fn toggle_latch<C>(&mut self, mods: Mods) -> (Mods, Out<T, C>) {
        let mut out = Vec::new();
        if matches!(self.place, Place::Terminal(_)) {
            if self.composing() {
                // The next letter is a key, and no part of a word.
                self.late.push_back(Late::End);
                self.ask(&mut out);
            }
            self.latch = if self.latch.has(mods) {
                self.latch.without(mods)
            } else {
                self.latch.with(mods)
            };
        }
        (self.latch, out)
    }
    pub fn clear_latch(&mut self) {
        self.latch = Mods::NONE;
    }

    /// UIKit is about to be given a printable press first, because the input
    /// source composes. Whether it should be: a field for digits has nothing
    /// to compose. `alt`: Option is down.
    pub fn ime_press<M: Keymap>(&mut self, alt: bool, keys: &mut M) -> (bool, Out<T, M::Command>) {
        let mut out = Vec::new();
        let alt_key =
            alt && self.world.options.option_is_alt && matches!(self.place, Place::Terminal(_));
        let digits = matches!(self.place, Place::Field(id) if self.wants_digits(id));
        // UIKit has text that is over here, and a press comes before the block
        // that is to tell it, as after a stall. It would make one word of the
        // letter and that text, in the wrong place. The letter is typed as it
        // is instead.
        let untold = self.world.options.arrival == Arrival::AnyTime && self.marker && self.stale;
        if alt_key
            || digits
            || untold
            || !self.place.is_text()
            || self.front != self.place
            || !self.native.responder
            || self.takes_keys(keys)
            || !self.late.is_empty()
        {
            return (false, out);
        }
        let counted = std::mem::take(&mut self.pressed) || self.is_asked();
        self.given_first = !counted;
        // An input source that composes puts no accent on a letter.
        self.end_accent(&mut out);
        self.owed = None;
        self.deaf = false;
        self.ending = Ending::No;
        self.took.clear();
        self.busy = true;
        self.awaits_one_more();
        self.ask(&mut out);
        (self.late.is_empty(), out)
    }

    /// Whether the next letter is a key, for a latch or an app's prefix.
    pub(crate) fn takes_keys<M: Keymap>(&self, keys: &M) -> bool {
        self.front == self.place && (keys.armed() || !self.latch.is_empty())
    }

    /// A press at the front must not overtake text typed before it, and one
    /// that ends the composition does it once UIKit has delivered all of it.
    fn must_wait(&self, stroke: &Stroke, latched: Mods, may_pass: bool) -> bool {
        if !self.late.is_empty() {
            return true;
        }
        if stroke.mods.has(Mods::CONTROL) && self.world.options.arrival == Arrival::NextTurn {
            // herdr-uikit held it back itself until that text came.
            return false;
        }
        if self.composes() {
            // UIKit loses letters that are still on their way when it gets a
            // Return, or commits nothing (F74, F75), and an Escape then does
            // nothing (F82, F83). And behind a Delete that
            // empties the composition it uses any such key up without a word.
            let is = |what: Coming<T>| self.coming.iter().filter(|one| **one == what).count();
            let deletes = is(Coming::Delete);
            let shown = self
                .front_text()
                .chars()
                .filter(|char| *char != crate::core::GAP);
            let left = shown.count() + is(Coming::Text);
            let emptied = deletes > 0 && deletes >= left;
            return !may_pass
                || !latched.is_empty()
                || stroke.mods.has(Mods::COMMAND)
                || (matches!(stroke.key.as_str(), "enter" | "escape") && self.awaits_letters())
                || (emptied && stroke.text.is_none() && stroke.key != "backspace")
                || (stroke.interrupts() && matches!(self.place, Place::Terminal(_)));
        }
        self.busy || self.front_composing()
    }

    fn wait<M: Keymap>(&mut self, stroke: Stroke, latched: Mods, keys: &M) {
        let first = |late: &Late| matches!(late, Late::Key { armed: true, .. });
        // Only the first one finishes the command.
        let armed = keys.armed() && self.front == self.place && !self.late.iter().any(first);
        self.late.push_back(Late::Key {
            stroke,
            latched,
            lifted: false,
            armed,
            repeats: 0,
            left: false,
        });
    }

    /// Runs what waited, in order, as far as it can go. UIKit has delivered
    /// all that was typed before.
    pub(crate) fn run_late<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        // Behind a shortcut that means nothing any more: it was for the place
        // the shortcut would have led to.
        let mut astray = false;
        while let Some(late) = self.late.pop_front() {
            if std::mem::take(&mut self.ended) {
                // UIKit ended it for a key before this one.
                self.finish(out);
            }
            let (stroke, latched, lifted, armed, repeats, left) = match late {
                Late::Key {
                    stroke,
                    latched,
                    lifted,
                    armed,
                    repeats,
                    left,
                } => (stroke, latched, lifted, armed, repeats, left),
                Late::Paste { id, ready } => {
                    self.finish(out);
                    match self.front.clone() {
                        Place::Terminal(to) => self.send(to, Item::Paste(id), ready, out),
                        _ => refuse(Why::TerminalGone, out),
                    }
                    continue;
                }
                Late::Insert(text) => {
                    self.finish(out);
                    self.type_at(&self.front.clone(), &text, out);
                    self.edited();
                    continue;
                }
                Late::End => {
                    self.finish(out);
                    continue;
                }
            };
            if left {
                // An app's chord that began there means nothing any more.
                if astray {
                    refuse(Why::NoCursor, out);
                } else if !armed {
                    let front = self.front.clone();
                    let routed = self.is_apps(&front, &stroke, keys);
                    for _ in 0..=repeats {
                        self.press_elsewhere(front.clone(), &stroke, latched, keys, out);
                    }
                    astray = routed;
                }
                continue;
            }
            if armed && !keys.armed() {
                // The place was left in between, and that ended the command.
                continue;
            }
            if self.is_marked()
                && self.is_sources(&stroke, latched)
                && !stroke.edits()
                && self.edits_next()
            {
                continue;
            }
            let before = out.len();
            self.press(stroke.clone(), latched, false, true, keys, out);
            for _ in 0..repeats {
                self.repeat(&stroke, keys, out);
            }
            if lifted {
                self.release(&stroke.key, out);
            }
            if out[before..].iter().any(Effect::may_move) {
                // What waits behind it is for what this one opens or closes;
                // the app has to say what that is first.
                self.moving = true;
                return;
            }
        }
    }

    /// Whether an input source would have this key to itself while it composes.
    fn is_sources(&self, stroke: &Stroke, latched: Mods) -> bool {
        let stops = stroke.interrupts() && matches!(self.front, Place::Terminal(_));
        latched.is_empty() && !stroke.mods.has(Mods::COMMAND) && !stops && stroke.text.is_none()
    }

    /// Whether Return, Escape or Delete comes next of the keys that wait, or
    /// after others of an input source. It ends the composition, and those
    /// before it do nothing.
    fn edits_next(&self) -> bool {
        let next = self.late.iter().find_map(|late| match late {
            Late::Key { stroke, .. } if stroke.edits() => Some(true),
            Late::Key {
                stroke, latched, ..
            } if self.is_sources(stroke, *latched) => None,
            _ => Some(false),
        });
        next.unwrap_or_default()
    }

    /// Whether the app has a shortcut for this key in `place`, which may lead
    /// somewhere else.
    fn is_apps<M: Keymap>(&self, place: &Place<T>, stroke: &Stroke, keys: &mut M) -> bool {
        let chord = stroke.mods.has(Mods::CONTROL) || stroke.mods.has(Mods::COMMAND);
        let runs = chord && matches!(keys.route(place.kind(), stroke), Route::Run(_));
        if chord {
            keys.disarm();
        }
        runs
    }

    /// A key that UIKit made itself works where UIKit does.
    fn press_at_front<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        let deletes = stroke.key == "backspace";
        // One that was given to UIKit was pressed before the accent, which
        // waits on.
        if !(deletes && self.pop_delete()) {
            if deletes && self.latch.is_empty() && self.deletes_accent() {
                return;
            }
            self.leave_accent(out);
        }
        if self.front == self.place {
            // herdr-uikit counts a key once until it hears of its release. So
            // one that is pressed again after a lost release looks the same.
            self.release(&stroke.key, out);
            let mut stroke = stroke.clone();
            let latched = self.take_latch(&mut stroke);
            self.press(stroke, latched, false, false, keys, out);
        } else {
            self.press_elsewhere(self.front.clone(), stroke, Mods::NONE, keys, out);
        }
    }

    /// The modifiers latched on the key band are for this key.
    fn take_latch(&mut self, stroke: &mut Stroke) -> Mods {
        if !matches!(self.place, Place::Terminal(_)) {
            return Mods::NONE;
        }
        let latched = std::mem::take(&mut self.latch);
        stroke.mods = stroke.mods.with(latched);
        latched
    }

    /// A press that was made while the cursor was in `place`. That gets the
    /// key; an app shortcut for a view that was left does nothing.
    pub(crate) fn press_elsewhere<M: Keymap>(
        &mut self,
        place: Place<T>,
        stroke: &Stroke,
        latched: Mods,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        let chord = stroke.mods.has(Mods::CONTROL) || stroke.mods.has(Mods::COMMAND);
        if chord && !matches!(keys.route(place.kind(), stroke), Route::Type) {
            // The program there never gets it, and a prefix means nothing in
            // another place. The composition ends with it all the same.
            keys.disarm();
            if place == self.front {
                self.finish(out);
            }
            return;
        }
        if place == self.front && self.front_composing() && self.ends_with(stroke, out) {
            return;
        }
        match place {
            Place::Terminal(to) => self.tap_terminal(to, stroke, latched, out),
            Place::Field(id) => match stroke.plain_text(false) {
                Some(text) => self.insert_in_field(id, None, text, out),
                None => self.edit(id, stroke, false, out),
            },
            // It was pressed while no terminal was shown.
            Place::Nowhere => refuse(Why::NoCursor, out),
        }
    }

    /// The composition at the front ends with a key that UIKit cannot be given
    /// any more. Return, Escape and Delete mean what they mean to an input
    /// source; whether the key is used up by that.
    fn ends_with<C>(&mut self, stroke: &Stroke, out: &mut Out<T, C>) -> bool {
        if self.has_open_word() {
            self.finish(out);
            return false;
        }
        if self.front == Place::Nowhere {
            // It was for nobody, and the person sees none.
            self.drop_composition();
            return false;
        }
        let plain = stroke.mods.is_empty();
        match stroke.key.as_str() {
            // Zhuyin commits it (docs/uikit-facts.md F20).
            "escape" if plain && !self.zhuyin => self.drop_composition(),
            "enter" | "escape" if plain => self.finish(out),
            "backspace" if plain => self.shorten(out),
            _ if stroke.interrupts() && matches!(self.front, Place::Terminal(_)) => {
                self.drop_composition();
                return false;
            }
            _ => {
                self.finish(out);
                return false;
            }
        }
        true
    }

    pub(crate) fn hold(&mut self, key: &str, claim: Claim<T>) {
        self.held.retain(|held| held.key != key);
        if self.held.len() >= HELD {
            self.held.remove(0);
        }
        self.held.push(Held {
            key: key.into(),
            claim,
        });
    }

    fn release<C>(&mut self, key: &str, out: &mut Out<T, C>) {
        let Some(at) = self.held.iter().position(|held| held.key == key) else {
            return;
        };
        let claim = self.held.remove(at).claim;
        self.lift(claim, out);
    }

    pub(crate) fn lift<C>(&mut self, claim: Claim<T>, out: &mut Out<T, C>) {
        if let Claim::Sent {
            to,
            stroke,
            release: true,
        } = claim
        {
            self.send(to, Item::Key(stroke, Phase::Release), true, out);
        }
    }

    /// The place changes: terminals get the releases they asked for, and no
    /// key held now does anything until it is pressed again.
    pub(crate) fn let_go(&mut self, old: &Place<T>) {
        self.rest.clear();
        for late in &mut self.late {
            if let Late::Key { left, .. } = late {
                // What waits behind a key that led here is for this place.
                *left |= !self.moving;
            }
        }
        for held in &mut self.held {
            if held.claim == Claim::Native {
                continue;
            }
            let claim = std::mem::replace(&mut held.claim, Claim::Spent);
            if let Claim::Sent {
                to,
                stroke,
                release: true,
            } = claim
                && *old == Place::Terminal(to.clone())
            {
                self.outbox
                    .push(to, Item::Key(stroke, Phase::Release), true);
            }
        }
    }

    fn repeat<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        if self.front == self.place && self.is_marked() {
            // Text typed since is not committed yet; a repeat would pass it.
            return Answer::Taken;
        }
        let claim = self
            .held
            .iter()
            .find(|held| held.key == stroke.key)
            .map(|held| held.claim.clone());
        match claim {
            Some(Claim::Sent { to, stroke, .. }) => {
                self.send(to, Item::Key(stroke, Phase::Repeat), true, out);
                Answer::Taken
            }
            Some(Claim::Typed { place, text }) => {
                match place {
                    Place::Terminal(to) => self.send(to, Item::Text(text), true, out),
                    Place::Field(id) => self.insert_in_field(id, None, &text, out),
                    Place::Nowhere => {}
                }
                Answer::Taken
            }
            Some(Claim::Edits { field, stroke }) => {
                self.edit(field, &stroke, true, out);
                Answer::Taken
            }
            // The syllable is gone, and the program is to delete now.
            Some(Claim::Native)
                if stroke.key == "backspace"
                    && !self.awaits_delete()
                    && !self.takes_syllable_apart(stroke, false) =>
            {
                self.press(stroke.clone(), Mods::NONE, false, false, keys, out)
            }
            Some(Claim::Native) => Answer::Pass,
            Some(Claim::Runs) => {
                if let Route::Run(command) = keys.route(self.place.kind(), stroke) {
                    out.push(Effect::Run(command, self.place.kind()));
                }
                Answer::Taken
            }
            Some(Claim::Spent) | None => Answer::Taken,
        }
    }

    /// A press at the place shown now. `latched`: the modifiers that came from
    /// the key band. `may_pass`: UIKit can still be given it. `pressed`: on a
    /// keyboard.
    pub(crate) fn press<M: Keymap>(
        &mut self,
        stroke: Stroke,
        latched: Mods,
        may_pass: bool,
        pressed: bool,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        if self.front == self.place {
            if may_pass && self.takes_syllable_apart(&stroke, pressed) {
                // What was held before it does not repeat any more.
                self.deaf = false;
                self.hold(&stroke.key, Claim::Native);
                self.busy = true;
                self.coming.push_back(Coming::Delete);
                return Answer::Pass;
            }
            if self.composes() && may_pass {
                let control = stroke.mods.has(Mods::CONTROL);
                if !control || self.world.options.arrival == Arrival::AnyTime {
                    // It is for the composition as it is.
                    self.hold(&stroke.key, Claim::Native);
                    self.busy = true;
                    // Every other key acts inside its press (F5).
                    if stroke.key == "backspace" {
                        self.coming.push_back(Coming::Delete);
                    } else if stroke.plain_text(false).is_some() {
                        self.awaits_one_more();
                    }
                    return Answer::Pass;
                }
                // herdr-uikit would unmark the text and use the key up.
                self.over = self.front_text().to_owned();
            }
            if self.front_composing() && self.ends_with(&stroke, out) {
                self.hold_on(&stroke);
                return Answer::Taken;
            }
        }
        match keys.route(self.place.kind(), &stroke) {
            Route::Run(command) => {
                let repeats = keys.repeats(&stroke);
                let claim = if repeats { Claim::Runs } else { Claim::Spent };
                self.hold(&stroke.key, claim);
                out.push(Effect::Run(command, self.place.kind()));
                Answer::Taken
            }
            Route::Swallow => {
                self.hold(&stroke.key, Claim::Spent);
                Answer::Taken
            }
            Route::Type => match self.place.clone() {
                Place::Terminal(to) => self.press_terminal(to, stroke, latched, may_pass, out),
                Place::Field(id) => self.press_field(id, stroke, may_pass, out),
                Place::Nowhere => {
                    let fields = self.world.layers.last().map(|layer| layer.fields.len());
                    if fields.is_none_or(|fields| fields > 0 && stroke.text.is_some()) {
                        refuse(Why::NoCursor, out);
                    }
                    self.hold(&stroke.key, Claim::Spent);
                    Answer::Taken
                }
            },
        }
    }

    /// The key is used up. Held down it goes on as the key it is without a
    /// composition or an accent.
    fn hold_on(&mut self, stroke: &Stroke) {
        let claim = match (self.place.clone(), stroke.key.as_str()) {
            (Place::Terminal(to), "enter" | "escape" | "backspace") => Claim::Sent {
                to,
                stroke: stroke.clone(),
                release: false,
            },
            (Place::Field(field), "backspace") => Claim::Edits {
                field,
                stroke: stroke.clone(),
            },
            _ => Claim::Spent,
        };
        self.hold(&stroke.key, claim);
    }

    /// What a terminal gets for a key: its text, or the key itself. `None` for
    /// a Command key, which nothing there takes.
    fn terminal_item(&self, stroke: &Stroke, latched: Mods) -> Option<Item> {
        let options = self.world.options;
        let mut stroke = stroke.clone();
        if options.command_is_control && stroke.mods.has(Mods::COMMAND) {
            stroke.mods = stroke.mods.without(Mods::COMMAND).with(Mods::CONTROL);
        }
        if stroke.mods.has(Mods::COMMAND) {
            return None;
        }
        // Alt on the key band is Alt, whatever Option on a keyboard is.
        let option_is_alt = options.option_is_alt || latched.has(Mods::ALT);
        Some(match stroke.plain_text(option_is_alt) {
            Some(text) => Item::Text(text.into()),
            None => Item::Key(stroke, Phase::Press),
        })
    }

    fn press_terminal<C>(
        &mut self,
        to: Slot<T>,
        stroke: Stroke,
        latched: Mods,
        may_pass: bool,
        out: &mut Out<T, C>,
    ) -> Answer {
        let Some(item) = self.terminal_item(&stroke, latched) else {
            self.hold(&stroke.key, Claim::Native);
            return if may_pass {
                Answer::Pass
            } else {
                Answer::Taken
            };
        };
        if may_pass && self.goes_to_uikit(&stroke, latched) {
            return self.pass(stroke);
        }
        out.push(Effect::EndSelection);
        let claim = match &item {
            Item::Key(stroke, _) => Claim::Sent {
                to: to.clone(),
                stroke: stroke.clone(),
                release: self.world.options.report_all,
            },
            _ => Claim::Typed {
                place: Place::Terminal(to.clone()),
                text: stroke.alone().unwrap_or_default(),
            },
        };
        self.hold(&stroke.key, claim);
        self.send(to, item, true, out);
        Answer::Taken
    }

    /// A key that goes down and up at once in a terminal.
    pub(crate) fn tap_terminal<C>(
        &mut self,
        to: Slot<T>,
        stroke: &Stroke,
        latched: Mods,
        out: &mut Out<T, C>,
    ) {
        let Some(item) = self.terminal_item(stroke, latched) else {
            return;
        };
        if self.place == Place::Terminal(to.clone()) {
            out.push(Effect::EndSelection);
        }
        let release = match &item {
            Item::Key(stroke, _) if self.world.options.report_all => {
                Some(Item::Key(stroke.clone(), Phase::Release))
            }
            _ => None,
        };
        self.send(to.clone(), item, true, out);
        if let Some(release) = release {
            self.send(to, release, true, out);
        }
    }

    fn press_field<C>(
        &mut self,
        id: FieldId,
        stroke: Stroke,
        may_pass: bool,
        out: &mut Out<T, C>,
    ) -> Answer {
        if may_pass && self.goes_to_uikit(&stroke, Mods::NONE) {
            return self.pass(stroke);
        }
        if let Some(text) = stroke.plain_text(false) {
            let claim = Claim::Typed {
                place: Place::Field(id),
                text: stroke.alone().unwrap_or_default(),
            };
            self.hold(&stroke.key, claim);
            self.insert_in_field(id, None, text, out);
        } else {
            let claim = Claim::Edits {
                field: id,
                stroke: stroke.clone(),
            };
            self.hold(&stroke.key, claim);
            self.edit(id, &stroke, false, out);
        }
        Answer::Taken
    }
}
