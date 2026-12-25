//! A dead key on an iPad. UIKit marks its accent inside the press, and the
//! accent goes on the next letter in the key translation, wherever the cursor
//! is then: `UIKey.characters` of that letter holds both (docs/uikit-facts.md
//! F31 to F34). So the accent is kept here and not shown to UIKit as marked
//! text. Every key after it reaches the app, a letter is typed from its own
//! press, and any other key finds the accent typed before it.
use crate::{
    core::{Core, Out},
    effect::Effect,
    key::{Mods, Stroke},
    world::{Arrival, Place},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Accent<T> {
    pub place: Place<T>,
    pub text: String,
}

impl<T: Clone + PartialEq> Core<T> {
    /// The accent to draw at the cursor. It waits for the next key.
    pub fn accent(&self) -> Option<&str> {
        self.accent
            .as_ref()
            .filter(|accent| accent.place == self.place)
            .map(|accent| accent.text.as_str())
    }

    /// UIKit marks `text`. Whether it is the accent of a dead key.
    pub(crate) fn opens_accent<C>(&mut self, text: &str, out: &mut Out<T, C>) -> bool {
        let dead = std::mem::take(&mut self.dead);
        if !dead || text.is_empty() || self.world.options.arrival != Arrival::AnyTime {
            return false;
        }
        self.end_accent(out);
        let place = self.typed_at(text);
        if self.awaited.is_empty() {
            // It came inside the press, and with it all UIKit has.
            self.busy = false;
        }
        if matches!(place, Place::Terminal(_)) {
            out.push(Effect::EndSelection);
        }
        self.accent = Some(Accent {
            place,
            text: text.into(),
        });
        true
    }

    /// Another key goes down. Whether it is used up by the accent.
    pub(crate) fn follows_accent<C>(&mut self, stroke: &Stroke, out: &mut Out<T, C>) -> bool {
        let Some(accent) = &self.accent else {
            return false;
        };
        let here = accent.place == self.place;
        if here && stroke.key == "backspace" && stroke.mods == Mods::NONE {
            self.accent = None;
            self.retell = true;
            return true;
        }
        let options = self.world.options;
        let alt_key = options.option_is_alt && matches!(self.place, Place::Terminal(_));
        let types = stroke.plain_text(alt_key).is_some() && self.latch.is_empty();
        if types && self.pressed {
            // Its text begins with the accent, or has it on the letter.
            self.accent = None;
            self.retell = true;
        } else {
            self.end_accent(out);
        }
        false
    }

    /// No letter comes for it: it is typed as it is, where the key was.
    pub(crate) fn end_accent<C>(&mut self, out: &mut Out<T, C>) {
        if let Some(accent) = self.accent.take() {
            self.retell = true;
            self.type_at(&accent.place, &accent.text, out);
        }
    }
}
