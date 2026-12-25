//! The text of a field: what it takes, and what its keys do. The same in every
//! field.
use std::{borrow::Cow, ops::Range};

use crate::{
    core::{Core, Late, Out},
    document::{Document, Step},
    effect::{Effect, FieldEvent, Why},
    key::{Mods, Stroke},
    outbox::refuse,
    world::{Accept, FieldId, Place},
};

impl<T: Clone + PartialEq> Core<T> {
    /// The clipboard's text, for the field that asked with `FieldEvent::Paste`.
    pub fn paste_text<C>(&mut self, id: FieldId, text: &str) -> Out<T, C> {
        let mut out = Vec::new();
        let waits = self.busy || self.front_composing();
        if self.front == Place::Field(id) && waits && !self.drained {
            self.late.push_back(Late::Insert(text.into()));
        } else {
            self.edited();
            self.insert_in_field(id, None, text, &mut out);
        }
        self.ask(&mut out);
        out
    }

    pub(crate) fn insert_in_field<C>(
        &mut self,
        id: FieldId,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) {
        let digits: String;
        let text = match self.world.field(id) {
            None => {
                refuse(Why::FieldClosed, out);
                return;
            }
            Some(field) if field.accept == Accept::Digits => {
                let half = self.as_taken(id, text);
                digits = half.chars().filter(char::is_ascii_digit).collect();
                if digits.trim() != half.trim() {
                    refuse(Why::FieldRefused, out);
                }
                &digits
            }
            Some(_) => text,
        };
        if text.is_empty() && range.is_none() {
            return;
        }
        if !self.takes(id, text) {
            refuse(Why::FieldRefused, out);
            return;
        }
        if let Some(document) = self.document_mut(id) {
            document.insert(range, text);
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
    }

    /// Composed text takes the place of the marked text. One the field cannot
    /// hold is refused, and the composition is over all the same.
    pub(crate) fn commit_in_field<C>(&mut self, id: FieldId, text: &str, out: &mut Out<T, C>) {
        let text = &*self.as_taken(id, text);
        let marked = self.field(id).map_or(0, |doc| doc.marked_text().len());
        let fits = self.fits(id, marked, text);
        if let Some(document) = self.document_mut(id) {
            if fits {
                document.insert(None, text);
            } else {
                document.cancel();
            }
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
        if !fits {
            refuse(Why::FieldRefused, out);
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

    /// Whether the field takes `text` over its selection.
    pub(crate) fn takes(&self, id: FieldId, text: &str) -> bool {
        let selected = self.field(id).and_then(Document::selected_text);
        self.fits(id, selected.map_or(0, str::len), text)
    }

    /// Whether the field takes `text` in place of `replaced` bytes.
    fn fits(&self, id: FieldId, replaced: usize, text: &str) -> bool {
        let (Some(field), Some(document)) = (self.world.field(id), self.field(id)) else {
            return false;
        };
        field.enabled
            && document.text().len() - replaced + text.len() <= field.limit
            && match field.accept {
                Accept::Line => !text.chars().any(char::is_control),
                Accept::Digits => text.chars().all(|char| char.is_ascii_digit()),
            }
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
            self.edited();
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
            self.settle_place(&mut crate::effect::NoKeys);
            if let Some(document) = self.document_mut(next) {
                document.select_all();
            }
            out.push(Effect::Field(next, FieldEvent::Changed));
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
