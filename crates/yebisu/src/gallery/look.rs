//! The gallery's colours. Dark is the look of yebisu's other sheets; light is for
//! a light system appearance, which the host's window follows as well.
use crate::{remote_scene::is_dark, shell::style::color};
use gpui::{Rgba, Window, rgb};

/// `0xRRGGBB`, as in `shell::style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Look {
    /// Behind text that is typed, and behind a picture.
    pub(super) field: u32,
    /// The sheet.
    pub(super) surface: u32,
    /// What stands out from it: chips, chosen segments.
    pub(super) raised: u32,
    pub(super) line: u32,
    pub(super) text: u32,
    pub(super) muted: u32,
    pub(super) accent: u32,
    /// Text on the accent or on red.
    pub(super) on_accent: u32,
    pub(super) green: u32,
    pub(super) yellow: u32,
    pub(super) red: u32,
}

pub(super) const DARK: Look = Look {
    field: color::BACKGROUND,
    surface: color::SURFACE,
    raised: color::RAISED,
    line: color::RAISED,
    text: color::TEXT,
    muted: color::MUTED,
    accent: color::ACCENT,
    on_accent: color::BACKGROUND,
    green: color::GREEN,
    yellow: color::YELLOW,
    // `color::RED` is for dots; as text it is too dark on a sheet.
    red: 0xd5838b,
};

pub(super) const LIGHT: Look = Look {
    field: 0xffffff,
    surface: 0xf4f6f9,
    raised: 0xe5e9f0,
    line: 0xc3cad6,
    text: 0x1c1c22,
    muted: 0x4c566a,
    accent: 0x2a6479,
    on_accent: 0xffffff,
    green: 0x436130,
    yellow: 0x755400,
    red: 0xa3333f,
};

impl Look {
    pub(super) fn of(window: &Window) -> Self {
        if is_dark(window) { DARK } else { LIGHT }
    }

    /// The fill of a chosen row.
    pub(super) fn chosen(&self) -> Rgba {
        Rgba {
            a: 0.22,
            ..rgb(self.accent)
        }
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
