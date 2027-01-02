//! The text of a field: what it takes, and what its keys do. The same in every
//! field.
use std::{borrow::Cow, ops::Range};

use crate::{
    core::{Core, Late, Out},
    document::Step,
    effect::{Effect, FieldEvent, Why},
    key::{Mods, Stroke},
    outbox::refuse,
    world::{Accept, FieldId, Place},
};

/// What a field made of a text. Unless it is `Whole`, the text at the cursor
/// is not what UIKit takes it to be, and UIKit has to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// The field has the text as it was given.
    Whole,
    /// It has another one: a plain digit for a wide one, `1` for `1k`.
    Changed,
    /// It has nothing of it.
    Refused,
}

impl<T: Clone + PartialEq> Core<T> {
    /// The clipboard's text, for the field that asked with `FieldEvent::Paste`.
    /// It goes in as a whole or not at all, but for the line end that a
    /// copied line often has.
    pub fn paste_text<C>(&mut self, id: FieldId, text: &str) -> Out<T, C> {
        let mut out = Vec::new();
        let line = text.trim_end_matches(ends_line);
        let half = self.as_taken(id, line);
        let mut text = &*half;
        if self.wants_digits(id) {
            text = text.trim();
            let number = !text.is_empty() && text.chars().all(|char| char.is_ascii_digit());
            if !number && !line.is_empty() {
                refuse(Why::FieldRefused, &mut out);
                return out;
            }
        }
        let text = text.to_owned();
        self.leave_accent(&mut out);
        let waits = self.busy || self.front_composing();
        if self.front == Place::Field(id) && waits && !self.drained {
            self.late.push_back(Late::Insert(text));
        } else {
            self.edited();
            self.insert_in_field(id, None, &text, &mut out);
        }
        self.ask(&mut out);
        out
    }

    /// `try_insert`, for a caller that has nothing to tell UIKit itself. In
    /// Korean the next key would take back what the field does not have.
    pub(crate) fn insert_in_field<C>(
        &mut self,
        id: FieldId,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) {
        if self.try_insert(id, range, text, out) != Taken::Whole {
            self.edited();
        }
    }

    /// Typed text takes the place of `range`, else of what is marked or
    /// selected. Without text that is a deletion.
    pub(crate) fn try_insert<C>(
        &mut self,
        id: FieldId,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) -> Taken {
        if self.world.field(id).is_none() {
            refuse(Why::FieldClosed, out);
            return Taken::Refused;
        }
        if text.is_empty() && range.is_none() {
            return Taken::Whole;
        }
        let given = text;
        let text = &*self.kept(id, given);
        let nothing = text.is_empty() && !given.is_empty();
        if nothing || !self.takes_at(id, range.clone(), text) {
            refuse(Why::FieldRefused, out);
            return Taken::Refused;
        }
        if is_cut(text, given) {
            refuse(Why::FieldRefused, out);
        }
        if let Some(document) = self.document_mut(id) {
            document.insert(range, text);
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
        if text == given {
            Taken::Whole
        } else {
            Taken::Changed
        }
    }

    /// `try_commit`, for a caller that tells UIKit in any case.
    pub(crate) fn commit_in_field<C>(&mut self, id: FieldId, text: &str, out: &mut Out<T, C>) {
        self.try_commit(id, text, out);
    }

    /// Composed text takes the place of the marked text. The composition is
    /// over in any case: if the field cannot hold the text, it has again what
    /// it had before. Without text the person took the composition back, and
    /// what it had replaced stays away.
    pub(crate) fn try_commit<C>(&mut self, id: FieldId, text: &str, out: &mut Out<T, C>) -> Taken {
        let (Some(field), Some(document)) = (self.world.field(id), self.field(id)) else {
            refuse(Why::FieldClosed, out);
            return Taken::Refused;
        };
        let shown = document.marked_text();
        // A job reads what the field shows, so that is what stays.
        // Pinyin's gaps are for the eye.
        let last = if field.enabled { text } else { shown }.replace(crate::core::GAP, "");
        let other = last != text;
        if last.is_empty() && shown.is_empty() {
            if other {
                refuse(Why::FieldRefused, out);
                return Taken::Refused;
            }
            return Taken::Whole;
        }
        let kept = self.kept(id, &last).into_owned();
        let holds = kept.is_empty() == last.is_empty() && self.holds(id, None, &kept);
        if let Some(document) = self.document_mut(id) {
            if holds {
                document.insert(None, &kept);
            } else {
                document.give_back();
            }
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
        if !holds || other || is_cut(&kept, &last) {
            refuse(Why::FieldRefused, out);
        }
        if !holds || other {
            Taken::Refused
        } else if kept == last {
            Taken::Whole
        } else {
            Taken::Changed
        }
    }

    pub(crate) fn wants_digits(&self, id: FieldId) -> bool {
        let field = self.world.field(id);
        field.is_some_and(|field| field.accept == Accept::Digits)
    }

    /// `text` as the field takes it. What is marked stays as UIKit has it.
    pub(crate) fn as_taken<'t>(&self, id: FieldId, text: &'t str) -> Cow<'t, str> {
        if self.wants_digits(id) {
            half_width(text).into()
        } else {
            text.into()
        }
    }

    /// The part of typed text that the field keeps: of `1k` a port keeps `1`.
    /// Every other field takes all of a text or nothing.
    fn kept<'t>(&self, id: FieldId, text: &'t str) -> Cow<'t, str> {
        let mut text = self.as_taken(id, text);
        if self.wants_digits(id) {
            text.to_mut().retain(|char| char.is_ascii_digit());
        }
        text
    }

    /// Whether the field takes `text` over `range`, else over what is marked
    /// or selected.
    pub(crate) fn takes_at(&self, id: FieldId, range: Option<Range<usize>>, text: &str) -> bool {
        let enabled = self.world.field(id).is_some_and(|field| field.enabled);
        enabled && self.holds(id, range, text)
    }

    /// Whether `text` is of the kind the field takes, and all of its text has
    /// room then. A name that is too long already may change and get shorter,
    /// but not longer.
    fn holds(&self, id: FieldId, range: Option<Range<usize>>, text: &str) -> bool {
        let (Some(field), Some(document)) = (self.world.field(id), self.field(id)) else {
            return false;
        };
        let fits = || {
            let mut after = document.clone();
            after.insert(range, text);
            after.text().len() <= field.limit.max(document.settled_text().len())
        };
        let kind = match field.accept {
            Accept::Line => !text.contains(|char: char| char.is_control() || ends_line(char)),
            Accept::Digits => text.chars().all(|char| char.is_ascii_digit()),
        };
        kind && fits()
    }

    /// A field's own keys. The same in every field.
    pub(crate) fn edit<C>(
        &mut self,
        id: FieldId,
        stroke: &Stroke,
        repeat: bool,
        out: &mut Out<T, C>,
    ) {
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
                self.next_field(id, mods.has(Mods::SHIFT));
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
            self.edited();
        }
        if let Some(event) = event {
            out.push(Effect::Field(id, event));
        }
    }

    /// Tab goes round the fields of the surface. That changes no text, so the
    /// app is told nothing.
    fn next_field(&mut self, id: FieldId, back: bool) {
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
            self.settle_place(&mut crate::effect::NoKeys);
            if let Some(document) = self.document_mut(next) {
                document.select_all();
            }
        }
    }
}

/// An East Asian input source types the digits of a port as wide ones.
fn half_width(text: &str) -> String {
    let half = |char: char| match char {
        '\u{ff10}'..='\u{ff19}' => char::from_digit(u32::from(char) - 0xff10, 10),
        _ => None,
    };
    text.chars()
        .map(|char| half(char).unwrap_or(char))
        .collect()
}

/// Whether something was left out of `text`. A digit counts, wide or not.
fn is_cut(kept: &str, text: &str) -> bool {
    kept.chars().count() < text.chars().count()
}

/// The line ends of every system and of Unicode.
fn ends_line(char: char) -> bool {
    matches!(char, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}
