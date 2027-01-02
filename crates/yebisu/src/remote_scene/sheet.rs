//! What the sheets share that lie over a remote window: the gallery
//! (`crate::gallery`) and the host's files (`files`).
use super::Around;
use crate::{
    settings_pages::sheet_layout::sheet_frame,
    shell::{
        style::{metric, radius, shadow, text, tint},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Bounds, Div, MouseButton, Pixels, Rgba, Role, SharedString, Stateful, Window, div, point,
    prelude::*, px, rgb, size,
};
use look::Look;

pub(crate) mod look;
pub(crate) mod parts;
pub(crate) mod picture;
pub(crate) mod search;

/// Where the sheet is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) bounds: Bounds<Pixels>,
    /// The list is beside the entry, not in its place.
    pub(crate) is_wide: bool,
    /// Room for the system's window controls at the ends of the header.
    pub(crate) leading: f32,
    pub(crate) trailing: f32,
}

pub(crate) fn place(window: &Window, around: &Around) -> Place {
    let safe = around.safe_area;
    let whole = window.viewport_size();
    let width = (f32::from(whole.width) - safe.left - safe.right).max(0.0);
    let foot = safe.bottom.max(around.keyboard);
    let height = (f32::from(whole.height) - safe.top - foot).max(0.0);
    let frame = sheet_frame(width, height);
    let bounds = Bounds::new(
        point(px(safe.left + frame.left), px(safe.top + frame.top)),
        size(px(frame.width), px(frame.height)),
    );
    // The controls lie in the band at the very top.
    let is_high = frame.top < crate::layout::SIDEBAR_HEADER_HEIGHT;
    let past = |reach: f32| if is_high { reach - frame.left } else { 0.0 };
    Place {
        bounds,
        is_wide: !frame.stacked,
        leading: past(around.leading).max(metric::INLINE_GAP),
        trailing: past(around.trailing).max(metric::INLINE_GAP),
    }
}

/// The sheet itself. The caller fills it from the top down.
pub(crate) fn panel(
    id: &'static str,
    label: impl Into<SharedString>,
    place: &Place,
    look: &Look,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Dialog)
        .aria_label(label)
        .absolute()
        .left(place.bounds.origin.x)
        .top(place.bounds.origin.y)
        .w(place.bounds.size.width)
        .h(place.bounds.size.height)
        .flex()
        .flex_col()
        .bg(rgb(look.surface))
        .text_color(rgb(look.text))
        .text_points(text::BASE)
        .border_1()
        .border_color(rgb(look.line))
        .rounded(px(radius::SHEET))
        .shadow(vec![shadow::SHEET.box_shadow()])
        .overflow_hidden()
        .occlude()
}

/// What lies behind a sheet and lets nothing through to the window below.
pub(crate) fn behind(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .absolute()
        .inset_0()
        .occlude()
        .bg::<Rgba>(tint::SHEET_SCRIM.into())
        .on_key_up(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
}
