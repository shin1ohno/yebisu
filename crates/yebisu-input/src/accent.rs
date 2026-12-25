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
            .filter(|accent| accent.place == self.place && !self.is_for_digits(&accent.place))
            .map(|accent| accent.text.as_str())
    }

    fn is_for_digits(&self, place: &Place<T>) -> bool {
        matches!(place, Place::Field(id) if self.wants_digits(*id))
    }

    /// One waits, here or in a place that was left.
    pub fn accent_waits(&self) -> bool {
        self.accent.is_some()
    }

    /// UIKit marks `text`. Whether it is the accent of a dead key.
    pub(crate) fn opens_accent<C>(&mut self, text: &str, out: &mut Out<T, C>) -> bool {
        let dead = std::mem::take(&mut self.dead);
        if !dead
            && self
                .accent
                .as_ref()
                .is_some_and(|accent| accent.text == text)
        {
            // It says it again.
            return true;
        }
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

    /// UIKit types `text`. What of it is not the accent that waits: that goes
    /// where its key was, once.
    pub(crate) fn beside_accent<'t, C>(
        &mut self,
        text: &'t str,
        out: &mut Out<T, C>,
    ) -> Option<&'t str> {
        let Some(accent) = &self.accent else {
            return Some(text);
        };
        let rest = text.strip_prefix(accent.text.as_str());
        self.end_accent(out);
        match rest {
            Some("") => None,
            Some(rest) => Some(rest),
            None => Some(text),
        }
    }

    /// Another key goes down. Whether it is used up by the accent. `pressed`:
    /// on a keyboard. The key translation keeps the accent past a key that is
    /// tapped on the glass, so it waits on.
    pub(crate) fn follows_accent<C>(
        &mut self,
        stroke: &Stroke,
        pressed: bool,
        out: &mut Out<T, C>,
    ) -> bool {
        let Some(accent) = &self.accent else {
            return false;
        };
        let here = accent.place == self.place && !self.is_for_digits(&accent.place);
        if here && stroke.key == "backspace" && stroke.mods == Mods::NONE {
            if let Some(accent) = self.accent.take() {
                self.remember(&accent.text);
            }
            self.marked_over = true;
            return true;
        }
        let options = self.world.options;
        let alt_key = options.option_is_alt && matches!(self.place, Place::Terminal(_));
        if !pressed {
            return false;
        }
        if stroke.text.as_deref() == Some(accent.text.as_str()) {
            // The dead key again: one accent is typed, and one waits (F69).
            let text = accent.text.clone();
            self.end_accent(out);
            self.accent = Some(Accent {
                place: self.place.clone(),
                text,
            });
            return true;
        }
        // Its text begins with the accent, or has it on the letter. A letter as
        // the key has it came from another layout, chosen since.
        let on_it = stroke
            .plain_text(alt_key)
            .is_some_and(|text| text.to_lowercase() != stroke.key.to_lowercase());
        if on_it && self.latch.is_empty() {
            if let Some(accent) = self.accent.take() {
                self.remember(&accent.text);
            }
            self.marked_over = true;
        } else {
            self.end_accent(out);
        }
        false
    }

    /// A dead key while UIKit gets no keys: the next letter has the accent all
    /// the same. What it looks like alone is known if the key is named for it.
    pub(crate) fn opens_unseen_accent(&mut self, stroke: &Stroke) -> bool {
        if self.native.responder
            || !self.pressed
            || stroke.text.is_some()
            || !stroke.may_be_dead()
            || self.world.options.arrival != Arrival::AnyTime
        {
            return false;
        }
        let named = !stroke.key.chars().any(char::is_alphanumeric);
        self.accent = named.then(|| Accent {
            place: self.place.clone(),
            text: stroke.key.clone(),
        });
        true
    }

    /// A letter comes before UIKit marked the accent, as after a stall. It is
    /// on the letter already, and what UIKit says of it is over.
    pub(crate) fn overtakes_accent(&mut self, stroke: &Stroke) {
        if self.dead
            && self.pressed
            && stroke.text.is_some()
            && self.world.options.arrival == Arrival::AnyTime
            && let Some(awaited) = self.awaited.back_mut().filter(|one| one.dead)
        {
            awaited.muted = true;
            self.dead = false;
        }
    }

    /// No letter comes for it: it is typed as it is, where the key was.
    pub(crate) fn end_accent<C>(&mut self, out: &mut Out<T, C>) {
        if let Some(accent) = self.accent.take() {
            self.marked_over = true;
            self.type_at(&accent.place, &accent.text, out);
            self.remember(&accent.text);
        }
    }
}
