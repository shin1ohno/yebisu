//! How lines of a difference are chosen and copied on the screen: the
//! presses on its rows, and the small bar that shows once some are chosen.
use super::select::{Copied, Rows, Selection};
use crate::{
    app::Smoke,
    qa_ax::ids,
    shell::{
        edit_bar::EDIT_BAR_HEIGHT,
        style::{color, metric, radius, shadow, text, weight},
        tab_row::icons::Icon,
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, DispatchPhase, Div, HitboxBehavior, LongPressEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Role, Stateful, TouchPhase, canvas, div,
    prelude::*, px, rgb,
};
use std::ops::RangeInclusive;

const COPY: &str = "Copy";
const CANCEL: &str = "Cancel selection";
const SIGNS: &str = "With + and -";
const HIDDEN: &str = "Hidden characters";
const CUT: &str = "Long lines whole";
const SEPARATOR: &str = " · ";

/// The presses on the rows it covers.
pub(super) fn presses(cx: &mut Context<Smoke>) -> AnyElement {
    let view = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let (down, over) = (view.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && over.is_hovered(window)
                {
                    let at = event.position;
                    let _ = down.update(cx, |this, cx| this.changes_press(at, false, cx));
                }
            });
            // Wherever the pointer went meanwhile.
            let moved = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = moved.update(cx, |this, cx| {
                    if event.dragging() {
                        this.changes_drag(event.position, cx);
                    } else {
                        // Its release was lost, for example to another app.
                        this.changes_release(cx);
                    }
                });
            });
            let up = view.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let _ = up.update(cx, |this, cx| this.changes_release(cx));
                }
            });
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let taken = match event.phase {
                    TouchPhase::Started => {
                        hitbox.is_hovered_at(event.start_position, window)
                            && !window.default_prevented()
                            && view
                                .update(cx, |this, cx| {
                                    this.changes_press(event.start_position, true, cx)
                                })
                                .unwrap_or(false)
                    }
                    TouchPhase::Moved => {
                        let _ = view.update(cx, |this, cx| this.changes_drag(event.position, cx));
                        false
                    }
                    TouchPhase::Ended => {
                        let _ = view.update(cx, |this, cx| this.changes_release(cx));
                        false
                    }
                    TouchPhase::Cancelled => {
                        let _ = view.update(cx, |this, cx| {
                            if this.shell.changes.lines.dragging() {
                                this.changes_deselect(cx);
                            }
                        });
                        false
                    }
                };
                if taken {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// The bar over the chosen lines, once the finger or the button is up. It is
/// at the bottom, or at the top where it would cover the lines there.
pub(super) fn bar(
    lines: &Selection,
    copied: Option<Copied>,
    rows: Option<(Rows<'_>, RangeInclusive<usize>)>,
    cx: &mut Context<Smoke>,
) -> Option<AnyElement> {
    if lines.dragging() {
        return None;
    }
    let (copied, (list, rows)) = (copied?, rows?);
    let count = match copied.lines {
        1 => "1 line".to_owned(),
        lines => format!("{lines} lines"),
    };
    let notes: Vec<&str> = [
        (copied.signs, SIGNS),
        (copied.hidden, HIDDEN),
        (copied.cut, CUT),
    ]
    .into_iter()
    .filter_map(|(is, words)| is.then_some(words))
    .collect();
    // Notes wrap below the count in a narrow window.
    let tall = if notes.is_empty() { 1. } else { 2. };
    let strip = px(tall * EDIT_BAR_HEIGHT + 2. * metric::ROW_GAP);
    let (top, bottom, height) = list.span(&rows);
    let covers_bottom = bottom > height - strip && top < height;
    let covers_top = top < strip && bottom > px(0.);
    let at_top = covers_bottom && !covers_top;
    let bar = div()
        .id("changes-bar")
        .debug_selector(|| "changes-bar".into())
        .min_w_0()
        .min_h(px(EDIT_BAR_HEIGHT))
        .flex()
        .items_center()
        .bg(rgb(color::RAISED))
        .text_color(rgb(color::TEXT))
        .rounded(radius::of(radius::EDIT_BAR))
        .shadow(vec![shadow::EDIT_BAR.box_shadow()])
        .occlude()
        .child(
            button("changes-copy", COPY)
                .px(px(metric::SIDE))
                .font_weight(weight::MEDIUM)
                .child(COPY)
                .children(crate::qa_ax::mark(ids::CHANGES_COPY, COPY))
                .on_click(cx.listener(|this, _, _, cx| this.copy_changes(cx))),
        )
        .child(
            div()
                .debug_selector(|| "changes-bar-says".into())
                .min_w_0()
                .px(px(metric::INSET))
                .py(px(metric::TIGHT_GAP))
                .border_l_1()
                .border_r_1()
                .border_color(rgb(color::SEPARATOR))
                .child(count)
                .when(!notes.is_empty(), |says| {
                    says.child(
                        div()
                            .debug_selector(|| "changes-bar-notes".into())
                            .text_points(text::SMALL)
                            .text_color(rgb(color::MUTED))
                            .child(notes.join(SEPARATOR)),
                    )
                }),
        )
        .child(
            button("changes-deselect", CANCEL)
                .w(px(EDIT_BAR_HEIGHT))
                .child(Icon::Cancel.element(color::TEXT))
                .children(crate::qa_ax::mark(ids::CHANGES_DESELECT, CANCEL))
                .on_click(cx.listener(|this, _, _, cx| this.changes_deselect(cx))),
        );
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .px(px(metric::ROW_GAP))
            .map(|place| match at_top {
                true => place.top(px(metric::ROW_GAP)),
                false => place.bottom(px(metric::ROW_GAP)),
            })
            .flex()
            .justify_center()
            .child(bar)
            .into_any_element(),
    )
}

fn button(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .h(px(EDIT_BAR_HEIGHT))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
}
