//! The light under a trackpad or mouse pointer in every menu (issue 753).
use super::style::color;
use gpui::{prelude::*, rgb};

/// A row of a popup menu, whose fill follows the pointer.
pub(crate) trait MenuHover: InteractiveElement + FluentBuilder + Sized {
    /// Lights the row while the pointer is over it, if it can be chosen.
    fn menu_hover(self, enabled: bool) -> Self {
        self.when(enabled, |row| {
            row.hover(|style| style.bg(rgb(color::SEPARATOR)))
        })
    }
}

impl MenuHover for gpui::Stateful<gpui::Div> {}

#[cfg(test)]
#[path = "menu_hover_tests.rs"]
pub(crate) mod tests;
