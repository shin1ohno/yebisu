//! One theme on the Theme page: its name, and the mark of the chosen one.
use crate::shell::style::{color, metric};
use gpui::{Div, Role, SharedString, Stateful, div, prelude::*, px, rgb};

/// The chosen theme's row.
const SELECTED: u32 = 0x3b4252;

/// A full-width row. The mark keeps its width and the name wraps beside it, so
/// a long name never pushes the mark out of the row.
pub(crate) fn theme_row(
    id: &'static str,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label.clone())
        .min_h(px(metric::TOUCH))
        .p_2()
        .flex()
        .bg(rgb(if selected {
            SELECTED
        } else {
            color::BACKGROUND
        }))
        .child(
            div()
                .debug_selector(move || format!("{id}-label"))
                .min_w_0()
                .child(label),
        )
        .children(selected.then(|| {
            div()
                .debug_selector(move || format!("{id}-mark"))
                .flex_none()
                .child(" · selected")
        }))
}
