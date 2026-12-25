//! Key presses. Each press is claimed once, when it goes down; repeats and
//! the release follow the claim, whatever opened or closed since.
use crate::{
    core::{Age, Awaited, Core, Ending, Late, Out},
    effect::{Answer, Effect, FieldEvent, Item, Keymap, Phase, Route, Why},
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
        let owed = self.owed.take().flatten();
        let chord = !repeat && stroke.mods.has(Mods::CONTROL);
        if let Some(place) = owed.filter(|place| chord && *place != self.place) {
            self.hold(&stroke.key, Claim::Spent);
            self.press_elsewhere(place, stroke.clone(), keys, &mut out);
            self.outbox.flush(&self.world, &mut out);
            return (Answer::Taken, out);
        }
        if self.pressed {
            // What UIKit takes back it puts back before the next press.
            self.took.clear();
        }
        if !repeat {
            self.overtakes_accent(stroke);
        }
        if !repeat && self.follows_accent(stroke, self.pressed, &mut out) {
            self.hold_on(stroke);
            self.pressed = false;
            self.ask(&mut out);
            return (Answer::Taken, out);
        }
        if !repeat && self.opens_unseen_accent(stroke) {
            self.hold(&stroke.key, Claim::Spent);
            self.pressed = false;
            self.ask(&mut out);
            return (Answer::Taken, out);
        }
        if !repeat && self.takes_back(stroke) {
            self.take_back(&mut out);
            return (Answer::Taken, out);
        }
        let answer = if repeat {
            let waits = self
                .late
                .iter_mut()
                .find(|late| late.stroke.key == stroke.key && !late.lifted);
            if let Some(late) = waits {
                if late.place == self.place {
                    late.repeats = late.repeats.saturating_add(1);
                }
                Answer::Taken
            } else {
                self.repeat(stroke, keys, &mut out)
            }
        } else {
            self.rest.clear();
            // A second press without a release: the release was lost.
            self.release(&stroke.key, &mut out);
            // UIKit keeps its own order: an accent and its letter go there at
            // once.
            self.ends_composition(stroke);
            let uikits = self.accents(stroke) || self.takes_syllable_apart(stroke);
            let to_uikit = may_pass && self.late.is_empty() && uikits;
            // Without a press it is a key UIKit made of one it was given
            // before those that wait.
            let in_turn = may_pass
                && !self.pressed
                && stroke.mods.is_empty()
                && self.world.options.arrival == Arrival::AnyTime;
            if !to_uikit && !in_turn && self.must_wait(stroke.mods.has(Mods::CONTROL)) {
                // Only the first one finishes the command.
                let armed = keys.armed() && !self.late.iter().any(|late| late.armed);
                self.late.push_back(Late {
                    place: self.place.clone(),
                    stroke: stroke.clone(),
                    lifted: false,
                    armed,
                    repeats: 0,
                });
                Answer::Taken
            } else {
                self.press(stroke, may_pass, keys, &mut out)
            }
        };
        self.pressed = false;
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        (answer, out)
    }

    pub fn key_up<C>(&mut self, key: &str) -> Out<T, C> {
        let mut out = Vec::new();
        if let Some(late) = self
            .late
            .iter_mut()
            .rev()
            .find(|late| late.stroke.key == key && !late.lifted)
        {
            late.lifted = true;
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
            if self.has_open_word() {
                // The next letter is a key, and no part of a syllable.
                self.edited_syllable();
                self.finish(&mut out);
                self.outbox.flush(&self.world, &mut out);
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
        if alt_key
            || digits
            || !self.place.is_text()
            || !self.native.responder
            || keys.armed()
            || !self.latch.is_empty()
            || !self.late.is_empty()
            || self.must_be_told()
        {
            return (false, out);
        }
        // An input source that composes puts no accent on a letter.
        self.end_accent(&mut out);
        self.pressed = false;
        self.owed = None;
        self.took.clear();
        self.await_text(None, false);
        self.ask(&mut out);
        (true, out)
    }

    /// UIKit has a composition that is over here, and a press comes before the
    /// block that is to tell it, as after a stall. It would make one word of
    /// the letter and that composition, in the wrong place. The letter is typed
    /// as it is instead, once the block ran.
    fn must_be_told(&self) -> bool {
        self.marker
            && self.world.options.arrival == Arrival::AnyTime
            && (self.left.is_some()
                || self.leaving.is_some()
                || self.ending.is_some()
                // One that UIKit ended itself it does not go on with.
                || self.settled.as_ref().is_some_and(|settled| !settled.echo))
    }

    fn await_text(&mut self, accent: Option<String>, dead: bool) {
        self.busy = true;
        if self.world.options.arrival != Arrival::AnyTime {
            // The accents of several dead keys come with the last of them.
            self.awaited.retain(|one| !(dead && one.dead));
        }
        self.awaited.push_back(Awaited {
            place: self.place.clone(),
            accent,
            dead,
            before_control: false,
            age: Age::Fresh,
            muted: false,
            delete: false,
        });
    }

    /// A letter or accent of a press is still to come.
    pub(crate) fn awaits_text(&self) -> bool {
        self.awaited.iter().any(|one| !one.delete)
    }

    pub(crate) fn awaits_delete(&self) -> bool {
        self.awaited.iter().any(|one| one.delete)
    }

    /// UIKit got a press, or repeats one, that `ime_press` and `key_down` did
    /// not bring: a key during a composition, or a held letter. herdr-uikit
    /// does not say so today. Without it a burst of keys after a stall can be
    /// taken apart in the wrong order on a Mac.
    pub fn forwarded_press<C>(&mut self, repeat: bool) -> Out<T, C> {
        let mut out = Vec::new();
        let muted = repeat && self.muted.is_some() && !self.composing();
        self.await_text(None, false);
        if let Some(awaited) = self.awaited.back_mut() {
            awaited.muted = muted;
        }
        self.ask(&mut out);
        out
    }

    /// A shortcut, or a key that means "stop" to the program, ends the
    /// composition once UIKit has typed what was pressed before it.
    fn ends_composition(&mut self, stroke: &Stroke) {
        let drop = matches!(self.place, Place::Terminal(_)) && stroke.interrupts();
        if self.world.options.arrival == Arrival::AnyTime
            && self.composing()
            && self.ending.is_none()
            && (drop
                || stroke.mods.has(Mods::COMMAND)
                || (self.has_open_word() && !self.takes_syllable_apart(stroke)))
        {
            self.ending = Some(Ending {
                age: Age::Fresh,
                drop,
            });
        }
    }

    /// The Control key went down.
    pub fn control_down(&mut self) {
        for awaited in &mut self.awaited {
            awaited.before_control = true;
        }
    }

    /// A press must not overtake text typed before it. On a Mac herdr-uikit
    /// holds Control chords back itself, so one can come after a later letter
    /// was pressed; when Control went down tells which came first.
    fn must_wait(&self, control: bool) -> bool {
        // Until UIKit was quiet after its place was left, nothing is certain.
        if self.ending.is_some() || self.left.is_some() {
            return true;
        }
        if control && self.composing() {
            // It is for the composition as it is, or stops all of it.
            return !self.late.is_empty();
        }
        !self.late.is_empty()
            || (self.busy && self.world.options.arrival == Arrival::AnyTime && !self.composing())
            || self
                .awaited
                .iter()
                .any(|awaited| awaited.accent.is_none() && (awaited.before_control || !control))
            || self.leaving.is_some()
    }

    /// Runs the presses that waited, in order, as far as they can go.
    pub(crate) fn run_late<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        if self.marker && self.world.options.arrival == Arrival::AnyTime {
            // More of what was typed before them can come until the block runs.
            return;
        }
        while let Some(late) = self.late.pop_front() {
            let rest = std::mem::take(&mut self.late);
            let blocked = self.must_wait(late.stroke.mods.has(Mods::CONTROL));
            self.late = rest;
            if blocked {
                self.late.push_front(late);
                return;
            }
            if late.place != self.place {
                if late.armed {
                    // It would have finished a command there.
                    keys.disarm();
                    continue;
                }
                for _ in 0..=late.repeats {
                    self.press_elsewhere(late.place.clone(), late.stroke.clone(), keys, out);
                }
                continue;
            }
            if late.armed && !keys.armed() {
                // The place was left in between, and that ended the command.
                continue;
            }
            let before = out.len();
            if !self.follows_accent(&late.stroke, true, out) {
                self.press(&late.stroke, false, keys, out);
            }
            for _ in 0..late.repeats {
                self.repeat(&late.stroke, keys, out);
            }
            if late.lifted {
                self.release(&late.stroke.key, out);
            }
            if out[before..].iter().any(Effect::may_move) {
                // The next press is for what this one opens or closes; the
                // app has to say what that is first.
                return;
            }
        }
    }

    /// A press that waited while its place was left. The place gets the key;
    /// an app shortcut for a view that is gone does nothing.
    pub(crate) fn press_elsewhere<M: Keymap>(
        &mut self,
        place: Place<T>,
        stroke: Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        if stroke.mods.has(Mods::CONTROL)
            && !matches!(keys.route(place.kind(), &stroke), Route::Type)
        {
            // A key of the app: the program there never gets it, and a prefix
            // means nothing in another place.
            keys.disarm();
            return;
        }
        if let Some(leaving) = self.leaving.take_if(|leaving| leaving.owner == place) {
            if stroke.interrupts() && matches!(place, Place::Terminal(_)) {
                self.remember(&leaving.text);
            } else {
                self.leaving = Some(leaving);
                self.settle(None, out);
            }
        }
        match place {
            Place::Terminal(to) if !stroke.mods.has(Mods::COMMAND) => {
                self.tap_terminal(to, stroke, out);
            }
            Place::Field(id) if self.world.field(id).is_some() => match stroke.plain_text(false) {
                Some(text) => {
                    let text = text.to_owned();
                    self.insert_in_field(id, None, &text, out);
                }
                None => self.edit(id, &stroke, false, out),
            },
            Place::Field(_) if stroke.plain_text(false).is_some() => {
                refuse(Why::FieldClosed, out);
            }
            // It was pressed while no terminal was shown.
            Place::Nowhere if self.world.layers.is_empty() => refuse(Why::NoCursor, out),
            _ => {}
        }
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
    /// key held now does anything until it is pressed again. What UIKit types
    /// for one it has is muted (`Core::muted`).
    pub(crate) fn let_go(&mut self, old: &Place<T>) {
        self.rest.clear();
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
        if self.composing() && !self.has_open_word() {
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
                    && !self.takes_syllable_apart(stroke) =>
            {
                self.press(stroke, false, keys, out)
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

    /// `may_pass`: UIKit can still be given this press.
    pub(crate) fn press<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        may_pass: bool,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        let at_terminal = matches!(self.place, Place::Terminal(_));
        let mut stroke = stroke.clone();
        let mut latched = Mods::NONE;
        if at_terminal && !self.latch.is_empty() {
            latched = std::mem::take(&mut self.latch);
            stroke.mods = stroke.mods.with(latched);
        }
        if self.takes_syllable_apart(&stroke) && may_pass {
            self.hold(&stroke.key, Claim::Native);
            self.await_text(None, false);
            if let Some(awaited) = self.awaited.back_mut() {
                awaited.delete = true;
            }
            return Answer::Pass;
        }
        if self.composing() {
            if self.has_open_word() {
                self.finish(out);
            } else if at_terminal && stroke.interrupts() {
                self.drop_composition();
            } else {
                return self.press_while_composing(&stroke, may_pass, keys, out);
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
                    if self.world.layers.is_empty() {
                        refuse(Why::NoCursor, out);
                    }
                    self.hold(&stroke.key, Claim::Spent);
                    Answer::Taken
                }
            },
        }
    }

    /// The composition is UIKit's: its keys go there. An app shortcut ends it
    /// and runs, on an iPad as on a Mac: its text arrives once, before
    /// anything the command does (UIKit commits it for Command-V too, F22).
    fn press_while_composing<M: Keymap>(
        &mut self,
        stroke: &Stroke,
        may_pass: bool,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> Answer {
        if stroke.mods.has(Mods::COMMAND)
            && let Route::Run(command) = keys.route(self.place.kind(), stroke)
        {
            self.finish(out);
            let repeats = keys.repeats(stroke);
            let claim = if repeats { Claim::Runs } else { Claim::Spent };
            self.hold(&stroke.key, claim);
            out.push(Effect::Run(command, self.place.kind()));
            return Answer::Taken;
        }
        let chord = stroke.mods.has(Mods::CONTROL) || stroke.mods.has(Mods::COMMAND);
        if chord && self.world.options.arrival == Arrival::NextTurn {
            // herdr-uikit would unmark the text and use the key up.
            self.finish(out);
            return self.press(stroke, false, keys, out);
        }
        if may_pass {
            self.hold(&stroke.key, Claim::Native);
            return Answer::Pass;
        }
        // The press waited behind the first letter of this composition, so
        // UIKit no longer takes it: Return and Escape mean what they mean to
        // an input source, any other key ends the composition first.
        match stroke.key.as_str() {
            "enter" => self.finish(out),
            "escape" => self.drop_composition(),
            "backspace" if stroke.mods.is_empty() => self.shorten(out),
            _ => {
                self.finish(out);
                return self.press(stroke, false, keys, out);
            }
        }
        self.hold_on(stroke);
        Answer::Taken
    }

    /// The key is used up. Held down it goes on as the key it is without a
    /// composition or an accent.
    fn hold_on(&mut self, stroke: &Stroke) {
        let claim = match (self.place.clone(), stroke.key.as_str()) {
            (Place::Terminal(to), _) => Claim::Sent {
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

    /// `latched`: the modifiers of `stroke` that came from the key band.
    fn press_terminal<C>(
        &mut self,
        to: Slot<T>,
        mut stroke: Stroke,
        latched: Mods,
        may_pass: bool,
        out: &mut Out<T, C>,
    ) -> Answer {
        let options = self.world.options;
        if options.command_is_control && stroke.mods.has(Mods::COMMAND) {
            stroke.mods = stroke.mods.without(Mods::COMMAND).with(Mods::CONTROL);
        }
        if stroke.mods.has(Mods::COMMAND) {
            // No shortcut and nothing a terminal can be sent.
            self.hold(&stroke.key, Claim::Native);
            return Answer::Pass;
        }
        // Alt on the key band is Alt, whatever Option on a keyboard is.
        let option_is_alt = options.option_is_alt || latched.has(Mods::ALT);
        let alt_key = option_is_alt && stroke.mods.has(Mods::ALT);
        if may_pass && !alt_key && self.is_accented(&stroke) {
            return self.pass(&stroke);
        }
        out.push(Effect::EndSelection);
        if let Some(text) = stroke.plain_text(option_is_alt) {
            let text = text.to_owned();
            self.hold(
                &stroke.key,
                Claim::Typed {
                    place: Place::Terminal(to.clone()),
                    text: text.clone(),
                },
            );
            self.send(to, Item::Text(text), true, out);
        } else {
            self.hold(
                &stroke.key,
                Claim::Sent {
                    to: to.clone(),
                    stroke: stroke.clone(),
                    release: options.report_all,
                },
            );
            self.send(to, Item::Key(stroke, Phase::Press), true, out);
        }
        Answer::Taken
    }

    fn press_field<C>(
        &mut self,
        id: FieldId,
        stroke: Stroke,
        may_pass: bool,
        out: &mut Out<T, C>,
    ) -> Answer {
        if may_pass && self.is_accented(&stroke) {
            return self.pass(&stroke);
        }
        if let Some(text) = stroke.plain_text(false) {
            let text = text.to_owned();
            self.hold(
                &stroke.key,
                Claim::Typed {
                    place: Place::Field(id),
                    text: text.clone(),
                },
            );
            self.insert_in_field(id, None, &text, out);
        } else {
            self.hold(
                &stroke.key,
                Claim::Edits {
                    field: id,
                    stroke: stroke.clone(),
                },
            );
            self.edit(id, &stroke, false, out);
        }
        Answer::Taken
    }

    /// Whether the layout may make an accent of this key, or put one on it.
    /// On an iPad a dead key has no text of its own; on a Mac that is not
    /// recorded, and every character some layout holds back counts.
    fn is_accented(&self, stroke: &Stroke) -> bool {
        let sure = stroke.text.is_none() || self.world.options.arrival != Arrival::AnyTime;
        self.native.responder
            && ((sure && stroke.may_be_dead()) || (self.dead && stroke.plain_text(false).is_some()))
    }

    /// `is_accented` where the place takes the text.
    fn accents(&self, stroke: &Stroke) -> bool {
        let options = self.world.options;
        let alt_key = options.option_is_alt && stroke.mods.has(Mods::ALT);
        self.place.is_text() && self.latch.is_empty() && !alt_key && self.is_accented(stroke)
    }

    /// UIKit types this key; its text comes back for the place now.
    fn pass(&mut self, stroke: &Stroke) -> Answer {
        self.hold(&stroke.key, Claim::Native);
        let accent = stroke.may_be_dead().then(|| stroke.text.clone()).flatten();
        let dead = stroke.text.is_none();
        self.dead = dead || accent.is_some();
        self.await_text(accent, dead);
        Answer::Pass
    }

    /// A field's own keys. The same in every field.
    fn edit<C>(&mut self, id: FieldId, stroke: &Stroke, repeat: bool, out: &mut Out<T, C>) {
        use crate::document::Step;
        let before = self.field(id).cloned();
        let mods = stroke.mods;
        let command = mods.has(Mods::COMMAND);
        let step = if command {
            Step::Line
        } else if mods.has(Mods::ALT) {
            Step::Word
        } else {
            Step::Char
        };
        let event = match stroke.key.as_str() {
            "enter" if !repeat => Some(FieldEvent::Submit(mods.has(Mods::SHIFT))),
            "escape" if !repeat => Some(FieldEvent::Cancel),
            "up" => Some(FieldEvent::Up),
            "down" => Some(FieldEvent::Down),
            "v" if command && !repeat => Some(FieldEvent::Paste),
            "tab" if !repeat => {
                self.next_field(id, mods.has(Mods::SHIFT), out);
                None
            }
            key => {
                let enabled = self.world.field(id).is_some_and(|field| field.enabled);
                let Some(document) = self.document_mut(id) else {
                    return;
                };
                let extend = mods.has(Mods::SHIFT);
                let copy = document.selected_text().map(str::to_owned);
                let changed = match key {
                    "left" | "right" => {
                        document.step(key == "left", step, extend);
                        false
                    }
                    "home" | "end" => {
                        document.step(key == "home", Step::Line, extend);
                        false
                    }
                    "a" if command => {
                        document.select_all();
                        false
                    }
                    "backspace" | "delete" if enabled => document.delete(key == "backspace", step),
                    "c" | "x" if command && !repeat => {
                        if let Some(copy) = copy {
                            out.push(Effect::Copy(copy));
                            key == "x" && enabled && document.delete(true, Step::Char)
                        } else {
                            false
                        }
                    }
                    _ => false,
                };
                changed.then_some(FieldEvent::Changed)
            }
        };
        if self.field(id) != before.as_ref() {
            self.edited_syllable();
        }
        if let Some(event) = event {
            out.push(Effect::Field(id, event));
        }
    }

    /// Tab goes round the fields of the surface.
    fn next_field<C>(&mut self, id: FieldId, back: bool, out: &mut Out<T, C>) {
        let Some(layer) = self
            .world
            .layers
            .iter()
            .find(|layer| layer.fields.iter().any(|field| field.id == id))
        else {
            return;
        };
        let count = layer.fields.len();
        let Some(at) = layer.fields.iter().position(|field| field.id == id) else {
            return;
        };
        let step = if back { count - 1 } else { 1 };
        let next = layer.fields[(at + step) % count].id;
        let layer = layer.id;
        if next != id {
            self.focus.retain(|(open, _)| *open != layer);
            self.focus.push((layer, next));
            self.settle_place(&mut crate::effect::NoKeys, &mut Vec::new());
            if let Some(document) = self.document_mut(next) {
                document.select_all();
            }
            out.push(Effect::Field(next, FieldEvent::Changed));
        }
    }
}
