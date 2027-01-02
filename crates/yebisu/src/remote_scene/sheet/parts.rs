//! Buttons and the header. Every control is 44 points high and says what it is.
use super::{Place, look::Look};
use crate::shell::style::{metric, radius, weight};
use gpui::{Div, ElementId, Role, SharedString, Stateful, div, prelude::*, px, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// What the person most likely wants.
    Main,
    Usual,
    Danger,
}

/// A button; the caller adds what it does unless it is off.
pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    is_on: bool,
    look: &Look,
) -> Stateful<Div> {
    let (id, label) = (id.into(), label.into());
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .when(!is_on, |button| {
            button
                .opacity(0.5)
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        })
        .relative()
        .flex_none()
        .max_w_full()
        .min_h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::SIDE))
        .py(px(metric::TIGHT_GAP))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .border_1()
        .font_weight(weight::SEMIBOLD)
        .map(|button| match tone {
            Tone::Main => button
                .bg(rgb(look.accent))
                .border_color(rgb(look.accent))
                .text_color(rgb(look.on_accent)),
            Tone::Usual => button
                .bg(rgb(look.raised))
                .border_color(rgb(look.line))
                .text_color(rgb(look.text)),
            Tone::Danger => button
                .bg(rgb(look.surface))
                .border_color(rgb(look.red))
                .text_color(rgb(look.red)),
        })
        .child(div().min_w_0().child(label))
}

/// A word that is a button, as in the headers of yebisu's sheets.
pub(crate) fn plain_button(id: &'static str, label: &'static str, look: &Look) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .h(px(metric::TOUCH))
        .min_w(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(look.accent))
        .child(label)
}

/// The band at the top of a sheet, clear of the window's own controls.
pub(crate) fn header(id: &'static str, place: &Place, look: &Look) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(metric::SHEET_HEADER))
        .flex_none()
        .flex()
        .items_center()
        .pl(px(place.leading))
        .pr(px(place.trailing))
        .border_b_1()
        .border_color(rgb(look.line))
}
