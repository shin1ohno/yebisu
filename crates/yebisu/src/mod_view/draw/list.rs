//! A list as a scrolling column that always has a definite height: a lazy
//! list in a chain without one would otherwise draw nothing. Only the rows
//! on the screen are laid out; the others are their heights.
use super::{Hit, Painter, Room};
use crate::{
    mod_view::{Kind, SceneNode, Style, lists::ListView, scene::List},
    shell::style::{color, metric},
};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, Pixels, Stateful, Window, canvas, div, point,
    prelude::*, px, relative, rgb, size,
};
use std::rc::Rc;

/// `element` (node `index`) with the rows on the screen, and one line where
/// the runner has not sent some.
pub(super) fn rows(
    element: Stateful<Div>,
    index: usize,
    node: &SceneNode,
    list: &List,
    room: Room,
    painter: &Painter,
) -> Stateful<Div> {
    let view = painter.lists.view(list);
    let gap = node.style.gap;
    view.answer(list, node.style.padding, gap);
    let content = view.content(list, gap);
    let rows = Rows {
        index,
        room: room.inside(node),
        gap,
        painter: painter.clone(),
        view: view.clone(),
    };
    sized(element.flex().flex_col(), list, &node.style, room)
        .overflow_y_scroll()
        .track_scroll(&view.handle)
        .child(
            canvas(
                move |bounds, window, cx| rows.lay_out(bounds, window, cx),
                |_, rows, window, cx| {
                    for mut row in rows {
                        row.paint(window, cx);
                    }
                },
            )
            .flex_none()
            .w_full()
            .h(px(content)),
        )
}

struct Rows {
    index: usize,
    room: Room,
    gap: f32,
    painter: Painter,
    view: Rc<ListView>,
}

impl Rows {
    /// The rows that show in `bounds`, the box of all rows.
    fn lay_out(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let scene = self.painter.scene.clone();
        let Some(node) = scene.node(self.index) else {
            return Vec::new();
        };
        let Some(list) = &node.list else {
            return Vec::new();
        };
        let shown = window.content_mask().bounds;
        let top = f32::from(shown.top() - bounds.top());
        let bottom = f32::from(shown.bottom() - bounds.top());
        let mut drawn = Vec::new();
        let (mut y, mut row) = (0_f32, 0);
        while row < list.sent {
            let next = y + self.view.height(list, row) + self.gap;
            if next > top {
                break;
            }
            (y, row) = (next, row + 1);
        }
        let mut changed = false;
        while row < list.sent && y < bottom {
            let Some(element) = node
                .children
                .get(row)
                .and_then(|&child| self.painter.node(child, self.room))
            else {
                y += self.view.height(list, row) + self.gap;
                row += 1;
                continue;
            };
            let fixed = list.row_height(row);
            let mut element = div()
                .w_full()
                .when_some(fixed, |cell, height| cell.h(px(height)).overflow_hidden())
                .child(element)
                .into_any_element();
            let space = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            let height = f32::from(element.layout_as_root(space, window, cx).height);
            if fixed.is_none() {
                let width = bounds.size.width.into();
                let more = self.view.measure(list, row, width, height);
                changed |= more != 0.;
                // A row that comes in at the top grows upwards: what the
                // person looks at stays where it is.
                if y < top && more != 0. {
                    y -= more;
                    let offset = self.view.handle.offset();
                    let offset = point(offset.x, offset.y - px(more));
                    self.view.handle.set_offset(offset);
                }
            }
            element.prepaint_at(bounds.origin + point(px(0.), px(y)), window, cx);
            drawn.push(element);
            y += fixed.unwrap_or(height) + self.gap;
            row += 1;
        }
        if row >= list.sent
            && y < bottom
            && let Some(line) = unsent(self.index, list.unsent)
        {
            let at = bounds.origin + point(px(0.), px(y.max(top)));
            let space = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            let mut line = line.into_any_element();
            line.prepaint_as_root(at, space, window, cx);
            drawn.push(line);
        }
        self.tell(list, changed, window, cx);
        drawn
    }

    fn tell(&self, list: &List, changed: bool, window: &mut Window, cx: &mut App) {
        let route = self.painter.route.clone();
        if changed {
            // The box of all rows has another height from the next frame on.
            let route = route.clone();
            window.defer(cx, move |window, cx| route(Hit::Resized, window, cx));
        }
        if list.follows {
            let offset = self.view.handle.offset();
            let (x, y) = (-f32::from(offset.x), -f32::from(offset.y));
            route(Hit::Scroll(self.index, x, y), window, cx);
        }
    }
}

fn sized(element: Stateful<Div>, list: &List, style: &Style, room: Room) -> Stateful<Div> {
    // The rows are not there to give it a width.
    let has_width = style.width.is_some() || style.fill || style.full_width;
    let across = room.kind == Kind::Row && !has_width;
    let sized = high(element, list, style, room);
    if across {
        sized.flex_1().min_w_0()
    } else if room.kind == Kind::Column && room.center && !has_width {
        sized.w_full()
    } else {
        sized
    }
}

fn high(element: Stateful<Div>, list: &List, style: &Style, room: Room) -> Stateful<Div> {
    if style.height.is_some() {
        element
    } else if room.gives_height(style) {
        element.min_h(px(list.least_height()))
    } else if room.definite && room.kind == Kind::Column {
        // It takes what its siblings leave.
        element.flex_1().min_h(px(list.least_height()))
    } else if room.definite && room.kind == Kind::Div {
        // At most the box around it.
        let open = element.flex_none().h(px(list.open_height()));
        open.max_h(relative(1.))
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
