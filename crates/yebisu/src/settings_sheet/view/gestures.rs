//! Settings › Shortcuts and gestures: the rows of `settings_pages::gestures`,
//! above the keyboard shortcuts.
use super::group_heading;
use crate::{
    settings_pages::gestures::GESTURES,
    shell::style::{color, metric},
};
use gpui::{AnyElement, div, prelude::*, px, rgb};

pub(super) fn above(shortcuts: AnyElement) -> AnyElement {
    let mut page = div().flex().flex_col();
    let mut place = "";
    for (index, row) in GESTURES.iter().enumerate() {
        if row.place != place {
            page = page.child(
                group_heading(row.place)
                    .when(!place.is_empty(), |heading| heading.pt(px(metric::SIDE))),
            );
            place = row.place;
        }
        page = page.child(
            div()
                .id(("settings-gesture", index))
                .debug_selector(move || format!("settings-gesture-{index}"))
                .py(px(metric::SMALL_INSET))
                .border_b_1()
                .border_color(rgb(color::RAISED))
                .child(row.gesture)
                .child(div().text_color(rgb(color::MUTED)).child(row.result)),
        );
    }
    page.child(
        group_heading("KEYBOARD SHORTCUTS")
            .pt(px(metric::SIDE))
            .pb(px(metric::SMALL_INSET)),
    )
    .child(shortcuts)
    .into_any_element()
}
