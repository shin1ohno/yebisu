//! How the app itself looks, in the settings file: the sidebar's side, the
//! interface text's size and the corners. One table (`FIELDS`) reads, writes
//! and tracks them.
//!
//! A missing key, or a value this build does not offer, loads the default and
//! never fails the file. A default is not written, so the file of an owner who
//! never changed these stays as older builds wrote it.
use crate::{
    layout::SidebarSide,
    shell::{style, text_size},
    theme_picker::custom::CustomTheme,
};
use serde_json::{Map, Value};
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub(crate) sidebar_side: SidebarSide,
    pub(crate) interface_text: InterfaceText,
    pub(crate) corners: Corners,
    /// The imported theme, in its own file (`theme_file`); `Values::theme` says
    /// whether it is the one shown.
    pub(crate) imported: Option<Arc<CustomTheme>>,
}

/// The points body text has (`style::text::BASE` by default); every other
/// interface size keeps its proportion to it. The terminal's font is separate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InterfaceText(f32);

impl Default for InterfaceText {
    fn default() -> Self {
        Self(style::text::BASE)
    }
}

impl InterfaceText {
    /// Below 11 nothing gets smaller (`text_size`); above 18 a tab's name no
    /// longer fits its row.
    const RANGE: std::ops::RangeInclusive<f32> = 11.0..=18.0;

    /// `None` for a size this build does not offer, NaN included.
    pub(crate) fn from_points(points: f32) -> Option<Self> {
        Self::RANGE.contains(&points).then_some(Self(points))
    }

    pub(crate) fn points(self) -> f32 {
        self.0
    }

    /// One point larger or smaller; `None` at the end of the range.
    pub(crate) fn step(self, delta: f32) -> Option<Self> {
        Self::from_points(self.0 + delta)
    }

    fn scale(self) -> f32 {
        self.0 / style::text::BASE
    }
}

/// How round corners are: 1 as designed, 0 square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Corners(f32);

impl Default for Corners {
    fn default() -> Self {
        Self::ROUND
    }
}

impl Corners {
    pub(crate) const ROUND: Self = Self(1.0);
    pub(crate) const SLIGHT: Self = Self(0.5);
    pub(crate) const SQUARE: Self = Self(0.0);

    /// `None` outside 0 to 1, NaN included.
    pub(crate) fn from_factor(factor: f32) -> Option<Self> {
        (0.0..=1.0).contains(&factor).then_some(Self(factor))
    }
}

impl Look {
    /// Sets what views without a `Context` read, before each frame is built.
    pub(crate) fn apply_to_frame(&self) {
        text_size::set_interface_scale(self.interface_text.scale());
        style::radius::set_factor(self.corners.0);
    }
}

/// The settings, in `FIELDS` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    SidebarSide,
    InterfaceText,
    Corners,
}

struct Field {
    key: Key,
    name: &'static str,
    /// The stored value; `None` for the default.
    encode: fn(&Look) -> Option<Value>,
    /// Takes a stored value, or changes nothing when it is not offered.
    decode: fn(&mut Look, &Value),
    copy: fn(&mut Look, &Look),
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

fn unless_default<T: Default + PartialEq>(value: T, stored: Value) -> Option<Value> {
    (value != T::default()).then_some(stored)
}

const FIELDS: [Field; 3] = [
    Field {
        key: Key::SidebarSide,
        name: "sidebar_side",
        encode: |look| unless_default(look.sidebar_side, "right".into()),
        decode: |look, value| {
            if value == "right" {
                look.sidebar_side = SidebarSide::Right;
            }
        },
        copy: |to, from| to.sidebar_side = from.sidebar_side,
    },
    Field {
        key: Key::InterfaceText,
        name: "interface_text_size",
        encode: |look| unless_default(look.interface_text, look.interface_text.0.into()),
        decode: |look, value| {
            if let Some(size) = number(value).and_then(InterfaceText::from_points) {
                look.interface_text = size;
            }
        },
        copy: |to, from| to.interface_text = from.interface_text,
    },
    Field {
        key: Key::Corners,
        name: "corner_radius",
        encode: |look| unless_default(look.corners, look.corners.0.into()),
        decode: |look, value| {
            if let Some(corners) = number(value).and_then(Corners::from_factor) {
                look.corners = corners;
            }
        },
        copy: |to, from| to.corners = from.corners,
    },
];

pub(super) fn load(root: &Path, document: &Value) -> Look {
    let mut look = Look {
        imported: super::theme_file::load(root),
        ..Look::default()
    };
    for field in &FIELDS {
        if let Some(value) = document.get(field.name) {
            (field.decode)(&mut look, value);
        }
    }
    look
}

pub(super) fn save(document: &mut Map<String, Value>, look: &Look) {
    for field in &FIELDS {
        match (field.encode)(look) {
            Some(value) => document.insert(field.name.to_owned(), value),
            None => document.remove(field.name),
        };
    }
}

/// Which settings the user changed before the file was read; those win over it.
#[derive(Debug, Default)]
pub(super) struct Edits([bool; FIELDS.len()]);

impl Edits {
    /// A choice counts even when it is the value already shown.
    pub(super) fn choose(&mut self, key: Key) {
        for (edited, field) in self.0.iter_mut().zip(&FIELDS) {
            *edited |= field.key == key;
        }
    }

    pub(super) fn track(&mut self, old: &Look, new: &Look) {
        for (edited, field) in self.0.iter_mut().zip(&FIELDS) {
            let mut same = old.clone();
            (field.copy)(&mut same, new);
            *edited |= same != *old;
        }
    }

    pub(super) fn merge(&self, draft: &mut Look, stored: &Look) {
        // Only an import sets one, so one already here is newer than the file.
        if draft.imported.is_none() {
            draft.imported.clone_from(&stored.imported);
        }
        for (edited, field) in self.0.iter().zip(&FIELDS) {
            if !edited {
                (field.copy)(draft, stored);
            }
        }
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
