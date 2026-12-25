//! Dead keys. On an iPad UIKit never sees them: the accent waits in the core
//! and belongs to the place its key was pressed in.
use yebisu_input::{
    Arrival, Core, Mods, Stroke,
    trace::word::{Class, Count, Key, Types},
};

use super::{
    super::stage::{Spot, Stage, Term},
    Call, Judge, State, What,
};

impl Judge {
    /// A key goes down behind an accent that waits. What it types by itself:
    /// the accent is on it, or it is typed before the key, in the place it
    /// was pressed in. `None` if the key is used up by that.
    pub(super) fn follow_accent(
        &mut self,
        key: &Key,
        stroke: &Stroke,
        stage: &Stage,
    ) -> Option<Stroke> {
        let mut stroke = stroke.clone();
        let pressed = std::mem::take(&mut self.pressed);
        let on_it = matches!(key.types, Types::Other(_) | Types::Behind);
        let pad = stage.world.options.arrival == Arrival::AnyTime;
        let dead = pad && pressed && std::mem::take(&mut self.dead);
        let accent = self.accent.take();
        let delete = key.class == Class::Delete;
        let cursor = stage.cursor();
        let latched = self.latched;
        let Some(token) = accent.and_then(|accent| self.letter(accent)) else {
            if dead && key.class == Class::Space {
                stroke.text = Some(" ".into());
            } else if dead && on_it {
                stroke.text = alone(key, &stroke);
            }
            return Some(stroke);
        };
        let here = token.spots.iter().any(|spot| Some(*spot) == cursor);
        let waits = token.state == State::Way;
        if delete && (!pressed || (here && key.mods.is_empty())) {
            // One that UIKit made works where UIKit does, so that is not
            // certain.
            token.must = false;
            if pressed && waits {
                token.state = State::Over;
            }
            return None;
        }
        if !pressed {
            // One tapped on the glass comes behind it.
            return Some(stroke);
        }
        if key.class == Class::Space {
            let plain = key.mods.is_empty() && !latched;
            stroke.text = Some(" ".into());
            return (!here || !plain).then_some(stroke);
        }
        let alt = stage.world.options.option_is_alt
            && key.mods.has(Mods::ALT)
            && !matches!(cursor, Some(Spot::Field(_)));
        let types = stroke.plain_text(alt).is_some();
        if on_it && here && types && !latched {
            if waits {
                token.state = State::Over;
            }
        } else if on_it {
            stroke.text = alone(key, &stroke);
        }
        Some(stroke)
    }

    /// Whether the accent of this dead key waits from now on. It comes on the
    /// next letter, or alone; the core says what it looks like then.
    pub(super) fn opens_accent(&mut self, call: &Call, stage: &Stage, core: &Core<Term>) -> bool {
        self.dead = true;
        if !core.accent_waits() {
            return false;
        }
        let char = core.accent().and_then(|accent| accent.chars().next());
        let cursor: Vec<Spot> = stage.cursor().into_iter().collect();
        self.accent = char;
        match char.and_then(|char| self.letter(char)) {
            // The same one twice, and it looks the same.
            Some(token) if token.state == State::Way => token.again += 1,
            _ => {
                if let Some(char) = char {
                    let sure = !cursor.is_empty();
                    self.token(What::Letter(char), cursor, call.at, sure);
                }
            }
        }
        true
    }
}

/// What a key types without the accent of a dead key on it.
fn alone(key: &Key, stroke: &Stroke) -> Option<String> {
    let letter = key.class == Class::Letter && !key.mods.has(Mods::ALT);
    if letter && key.types == Types::Other(Count::new(1)) {
        return Some(stroke.key.clone());
    }
    let last = stroke.text.as_deref().and_then(|text| text.chars().last());
    last.map(String::from)
}
