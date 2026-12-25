//! A list as a scrolling column that always has a definite height: a lazy
//! list in a chain without one would otherwise draw nothing. Only the rows
//! on the screen are laid out; the others are their heights.
use super::{Hit, Painter, Room};
use crate::{
    mod_view::{Kind, SceneNode, Style, lists::ListView, scene::List},
    shell::{
        scroll_indicator::contained,
        style::{color, metric},
    },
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
        // The region around it may scroll too.
        .on_scroll(contained(&view.handle))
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
        let grown = self.come_in(node, list, bounds, shown, window, cx);
        let bounds = bounds - point(px(0.), px(grown));
        let top = f64::from(shown.top() - bounds.top());
        let bottom = f64::from(shown.bottom() - bounds.top());
        let mut drawn = Vec::new();
        // Thousands of rounded heights would add up to a wrong place.
        let (mut y, mut row) = (0_f64, 0);
        let step = |height: f32| f64::from(height) + f64::from(self.gap);
        while row < list.sent {
            let next = y + step(self.view.height(list, row));
            if next > top {
                break;
            }
            (y, row) = (next, row + 1);
        }
        self.view.first.set(row);
        let mut changed = grown != 0.;
        while row < list.sent && y < bottom {
            let Some(element) = node
                .children
                .get(row)
                .and_then(|&child| self.painter.node(child, self.room, None))
            else {
                y += step(self.view.height(list, row));
                row += 1;
                continue;
            };
            let fixed = list.row_height(row);
            let mut element = cell(element, fixed);
            let height = natural(&mut element, bounds.size.width, window, cx);
            if fixed.is_none() {
                let width = bounds.size.width.into();
                changed |= self.view.measure(list, row, width, height) != 0.;
            }
            element.prepaint_at(bounds.origin + point(px(0.), px(y as f32)), window, cx);
            drawn.push(element);
            y += step(fixed.unwrap_or(height));
            row += 1;
        }
        if row >= list.sent
            && y < bottom
            && let Some(line) = unsent(self.index, list.unsent)
        {
            let at = bounds.origin + point(px(0.), px(y.max(top) as f32));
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

    /// Measures the rows that come in above the first one of the last frame,
    /// before any is placed: they grow upwards, and what the person looks at
    /// stays where it is. Returns by how much they grew.
    fn come_in(
        &self,
        node: &SceneNode,
        list: &List,
        bounds: Bounds<Pixels>,
        shown: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> f32 {
        let mut row = self.view.first.get().min(list.sent);
        let place = bounds.top() + px(self.view.top(list, row, self.gap));
        if place >= shown.bottom() {
            return 0.;
        }
        let mut above = f32::from(place - shown.top());
        let mut grown = 0.;
        // Drawing them takes from the frame, measuring them does not.
        let units = self.painter.units.get();
        while row > 0 && above > 0. {
            row -= 1;
            if !self.view.knows(list, row)
                && let Some(&child) = node.children.get(row)
                && let Some(element) = self.painter.node(child, self.room, None)
            {
                let width = bounds.size.width;
                let height = natural(&mut cell(element, None), width, window, cx);
                grown += self.view.measure(list, row, width.into(), height);
            }
            above -= self.view.height(list, row) + self.gap;
        }
        self.painter.units.set(units);
        if grown != 0. {
            let offset = self.view.handle.offset() - point(px(0.), px(grown));
            self.view.handle.set_offset(offset);
        }
        grown
    }

    fn tell(&self, list: &List, changed: bool, window: &mut Window, cx: &mut App) {
        let route = self.painter.route.clone();
        if self.view.unsettled(changed) {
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

/// The box of one row, `height` high where that is fixed.
fn cell(row: AnyElement, height: Option<f32>) -> AnyElement {
    div()
        .w_full()
        .when_some(height, |cell, height| cell.h(px(height)).overflow_hidden())
        .child(row)
        .into_any_element()
}

/// The height `row` takes when it is `width` wide.
fn natural(row: &mut AnyElement, width: Pixels, window: &mut Window, cx: &mut App) -> f32 {
    let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    f32::from(row.layout_as_root(space, window, cx).height)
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
    } else if room.takes_rest() {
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
