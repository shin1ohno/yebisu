//! A list as a scrolling column that always has a definite height: a lazy
//! list in a chain without one would otherwise draw nothing.
use super::Room;
use crate::{
    mod_view::{Kind, Style, scene::List},
    shell::style::{color, metric},
};
use gpui::{AnyElement, Div, Stateful, div, prelude::*, px, rgb};

/// `element` (node `index`) with the published rows, and one line for those
/// the runner has not sent.
pub(super) fn rows(
    element: Stateful<Div>,
    index: usize,
    list: &List,
    style: &Style,
    room: Room,
    rows: impl Iterator<Item = Option<AnyElement>>,
) -> Stateful<Div> {
    let rows = rows.enumerate().filter_map(|(position, row)| {
        // The column scrolls; its rows never shrink to fit it.
        Some(
            div()
                .flex_none()
                .when_some(list.row_height(position), |cell, height| {
                    cell.h(px(height)).overflow_hidden()
                })
                .child(row?),
        )
    });
    sized(element.flex().flex_col(), list, style, room)
        .overflow_y_scroll()
        .children(rows)
        .children(unsent(index, list.unsent))
}

fn sized(element: Stateful<Div>, list: &List, style: &Style, room: Room) -> Stateful<Div> {
    if style.height.is_some() {
        element
    } else if room.gives_height(style) {
        element.min_h(px(list.least_height()))
    } else if room.definite && room.kind == Kind::Column {
        // It takes what its siblings leave.
        element.flex_1().min_h(px(list.least_height()))
    } else {
        element.flex_none().h(px(list.open_height()))
    }
}

fn unsent(index: usize, count: usize) -> Option<Div> {
    let words = match count {
        0 => return None,
        1 => "1 row not loaded".to_owned(),
        _ => format!("{count} rows not loaded"),
    };
    Some(
        div()
            .flex_none()
            .flex()
            .p(px(metric::SMALL_INSET))
            .text_color(rgb(color::MUTED))
            .child(
                div()
                    .debug_selector(move || format!("mod-list-unsent-{index}"))
                    .child(words),
            ),
    )
}
