//! Dead keys. On an iPad such a key has no text of its own, and the key
//! translation puts its accent on the next letter, wherever the cursor is
//! then: `UIKey.characters` of that letter has both, whatever UIKit's text
//! system knows of it (docs/uikit-facts.md F31, F67, F70). So the dead key
//! stays here, UIKit never sees it, and every letter is typed from its press.
//!
//! An accent belongs to the place its key was pressed in. Together with a
//! letter it arrives only there; anywhere else the letter arrives plain, and
//! the accent where it was typed.
//!
//! On a Mac this was never recorded. There UIKit gets every key that some
//! layout holds back, and the key after it, and both come as one text.
use crate::{
    core::{Coming, Core, Late, Out},
    effect::{Answer, Effect, Why},
    key::{Mods, Stroke},
    outbox::refuse,
    press::Claim,
    world::{Arrival, Place},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Accent<T> {
    pub place: Place<T>,
    /// What it looks like alone; empty if nobody can say.
    pub text: String,
    /// The key was used as a key, such as Alt-e. The next letter has the
    /// accent all the same, and nobody wants it.
    pub void: bool,
}

impl<T: Clone + PartialEq> Core<T> {
    /// The accent to draw at the cursor. It waits for the next key.
    pub fn accent(&self) -> Option<&str> {
        self.accent
            .as_ref()
            .filter(|accent| self.is_here(accent) && !accent.text.is_empty())
            .map(|accent| accent.text.as_str())
    }

    fn is_here(&self, accent: &Accent<T>) -> bool {
        let digits = self.wants_digits_at(&accent.place);
        accent.place == self.place && !accent.void && !digits
    }

    fn wants_digits_at(&self, place: &Place<T>) -> bool {
        matches!(place, Place::Field(id) if self.wants_digits(*id))
    }

    /// One waits, here or in a place that was left.
    pub fn accent_waits(&self) -> bool {
        self.accent.as_ref().is_some_and(|accent| !accent.void)
    }

    /// Whether this key is a dead key, whose accent waits from now on.
    /// `armed`: it is the second key of an app's chord.
    pub(crate) fn opens_accent<C>(
        &mut self,
        stroke: &Stroke,
        latched: Mods,
        armed: bool,
        out: &mut Out<T, C>,
    ) -> bool {
        let mut alone = stroke.clone();
        alone.mods = alone.mods.without(latched);
        if stroke.text.is_some()
            || !alone.may_be_dead()
            || self.world.options.arrival != Arrival::AnyTime
        {
            return false;
        }
        let alt_key = self.world.options.option_is_alt
            && stroke.mods.has(Mods::ALT)
            && matches!(self.place, Place::Terminal(_));
        let void = alt_key || armed || !latched.is_empty();
        let nobody = !self.place.is_text();
        if !void && nobody {
            refuse(Why::NoCursor, out);
        } else if !void && matches!(self.place, Place::Terminal(_)) {
            out.push(Effect::EndSelection);
        }
        self.accent = Some(Accent {
            place: self.place.clone(),
            text: alone.accent(),
            void: void || nobody,
        });
        self.finish_before_accent(out);
        !void
    }

    /// Like any other key a dead key ends a Korean word at the terminal. UIKit
    /// is told before the next letter; told behind it, it would begin a new
    /// syllable with the one after that (F10).
    pub(crate) fn finish_before_accent<C>(&mut self, out: &mut Out<T, C>) {
        if self.accent_ends_word() {
            self.finish(out);
        }
    }

    /// Not before all that was pressed earlier has come.
    pub(crate) fn accent_ends_word(&self) -> bool {
        let here = |accent: &Accent<T>| !accent.void && accent.place == self.front;
        let comes = self.awaits_text() || self.awaits_delete() || !self.late.is_empty();
        self.accent.as_ref().is_some_and(here) && !comes && self.has_open_word()
    }

    /// A key goes down on a keyboard and ends the accent that waits. Whether
    /// it is used up by that; else it is left as it is to be typed. A key that
    /// is tapped on the glass does not reach the key translation, and the
    /// accent waits on.
    pub(crate) fn follows_accent<C>(&mut self, stroke: &mut Stroke, out: &mut Out<T, C>) -> bool {
        let Some(accent) = &self.accent else {
            return false;
        };
        let here = self.is_here(accent);
        let plain = stroke.mods.is_empty();
        if here && plain && stroke.key == "backspace" && self.latch.is_empty() {
            self.accent = None;
            return true;
        }
        let space = stroke.key == "space";
        let again = !space && !accent.text.is_empty() && stroke.text.as_ref() == Some(&accent.text);
        if again {
            // A dead key again: one accent is typed, and one waits (F69).
            self.end_accent(out);
            self.accent = Some(Accent {
                place: self.place.clone(),
                text: stroke.accent(),
                void: false,
            });
            return true;
        }
        if space {
            // The accent alone. In another place the space is one.
            self.end_accent(out);
            stroke.text = Some(" ".into());
            return here && plain && self.latch.is_empty();
        }
        let alone = stroke.alone();
        let types = stroke.plain_text(self.is_alt_key(stroke)).is_some();
        if here && types && self.latch.is_empty() && alone != stroke.text {
            // It has the accent on it.
            self.accent = None;
        } else {
            self.end_accent(out);
            stroke.text = alone;
        }
        false
    }

    /// A Delete that is no key of the keyboard takes away the accent that waits
    /// where it works.
    pub(crate) fn deletes_accent(&mut self) -> bool {
        let front = self.front.clone();
        if self.wants_digits_at(&front) {
            // There it is not drawn and nothing to delete.
            return false;
        }
        self.accent
            .as_mut()
            .filter(|accent| !accent.void && accent.place == front)
            .map(|accent| accent.void = true)
            .is_some()
    }

    /// Something is typed that is no key of the keyboard: the accent goes before
    /// it. The key translation knows nothing of that and has it still.
    pub(crate) fn leave_accent<C>(&mut self, out: &mut Out<T, C>) {
        if let Some(accent) = self.accent.clone().filter(|accent| !accent.void) {
            self.end_accent(out);
            self.accent = Some(Accent {
                void: true,
                ..accent
            });
        }
    }

    /// Another input source, or another keyboard, types from now on. A dead key
    /// ends with that. Its accent stays where it was typed, as in UIKit's own
    /// text, and the next letter is plain (docs/uikit-facts.md F70).
    pub fn source_changes<C>(&mut self) -> Out<T, C> {
        let mut out = Vec::new();
        self.end_accent(&mut out);
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    fn is_alt_key(&self, stroke: &Stroke) -> bool {
        self.world.options.option_is_alt
            && stroke.mods.has(Mods::ALT)
            && matches!(self.place, Place::Terminal(_))
    }

    /// No letter comes for it: it is typed as it is, where the key was.
    pub(crate) fn end_accent<C>(&mut self, out: &mut Out<T, C>) {
        let Some(accent) = self.accent.take() else {
            return;
        };
        if accent.void || accent.text.is_empty() {
            return;
        }
        let comes = self.awaits_text() || self.awaits_delete();
        let waits = comes || !self.late.is_empty() || self.front_composing();
        if accent.place == self.front && waits {
            self.late.push_back(Late::Insert(accent.text));
        } else {
            self.type_at(&accent.place, &accent.text, out);
        }
    }

    /// On a Mac: whether UIKit is to type this key, because the layout may make
    /// an accent of it, or put one on it.
    pub(crate) fn goes_to_uikit(&self, stroke: &Stroke, latched: Mods) -> bool {
        self.world.options.arrival == Arrival::NextTurn
            && self.place.is_text()
            && self.native.responder
            && latched.is_empty()
            && !self.is_alt_key(stroke)
            && (stroke.may_be_dead() || (self.has_dead_key() && stroke.plain_text(false).is_some()))
    }

    pub(crate) fn has_dead_key(&self) -> bool {
        self.coming
            .iter()
            .any(|coming| matches!(coming, Coming::Dead(..)))
    }

    /// UIKit types this key; its text comes back.
    pub(crate) fn pass(&mut self, stroke: Stroke) -> Answer {
        self.hold(&stroke.key, Claim::Native);
        self.deaf = false;
        self.done.clear();
        self.coming.push_back(if stroke.may_be_dead() {
            let accent = stroke.text.clone().unwrap_or_else(|| stroke.accent());
            Coming::Dead(self.place.clone(), accent)
        } else {
            self.busy = true;
            Coming::Letter(stroke)
        });
        Answer::Pass
    }

    /// The text of a key came whose place was left. The key can still be down,
    /// and repeats for nobody.
    fn stops_listening(&mut self) {
        self.deaf = self.coming.is_empty() && self.has_own_key();
    }

    /// On a Mac: `text` comes for keys that went to UIKit because one of them
    /// may be a dead key. What of it belongs to the front.
    pub(crate) fn part_from_accent<C>(&mut self, text: &str, out: &mut Out<T, C>) -> String {
        let Some(Coming::Dead(..)) = self.coming.front() else {
            return text.into();
        };
        let Some(Coming::Dead(place, accent)) = self.coming.pop_front() else {
            return text.into();
        };
        if accent == text {
            // It is no dead key on this layout, or was pressed twice.
            if place == self.front {
                return text.into();
            }
            self.type_at(&place, text, out);
            self.stops_listening();
            return String::new();
        }
        if let Some(Coming::Dead(other, _)) = self.coming.front()
            && let Some(rest) = text.strip_prefix(accent.as_str())
        {
            let other = other.clone();
            self.coming.pop_front();
            self.type_at(&place, &accent, out);
            self.type_at(&other, rest, out);
            if other != self.front {
                self.stops_listening();
            }
            return String::new();
        }
        let letter = match self.coming.front() {
            Some(Coming::Letter(stroke)) => stroke.alone(),
            _ => None,
        };
        if place == self.front {
            return text.into();
        }
        if accent.is_empty() {
            refuse(Why::NoCursor, out);
        } else {
            self.type_at(&place, &accent, out);
        }
        let rest = text
            .strip_prefix(accent.as_str())
            .filter(|_| !accent.is_empty());
        letter.unwrap_or_else(|| rest.unwrap_or(text).into())
    }
}
