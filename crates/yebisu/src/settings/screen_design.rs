//! Settings › Sidebar: which screen is drawn, the app's as before or the one
//! the UX lab proposes (`shell/design/new_screen.rs`), so that the owner can
//! compare both in one build (docs/ux-lab.md, "On the owner's iPad"). Stored
//! with the other two-way choices (`input_options::FIELDS`) as
//! `"screen_design": "new"`; the screen as before, the default, is not
//! written. `shell/design/switch.rs` draws it.
use super::input_options::Field;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ScreenDesign {
    #[default]
    AsBefore,
    New,
}

/// The stored choice: `as-before` is the default and is not written.
pub(crate) const SCREEN_DESIGN: Field = Field {
    key: "screen_design",
    off: "as-before",
    on: "new",
    default: false,
    get: |values| values.screen_design == ScreenDesign::New,
    set: |values, new| {
        values.screen_design = if new {
            ScreenDesign::New
        } else {
            ScreenDesign::AsBefore
        }
    },
};

#[cfg(test)]
#[path = "screen_design_tests.rs"]
mod tests;
