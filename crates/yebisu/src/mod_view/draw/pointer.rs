//! Presses, drags and taps on a text view, as places in its text.
use super::{
    Hit, Route,
    document::{Drawing, Layouts},
};
use crate::mod_view::{
    markdown::Document,
    selection::{Spot, TextHit},
};
use gpui::{
    App, Bounds, ClickEvent, DispatchPhase, Div, FocusHandle, Hitbox, HitboxBehavior,
    LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Stateful, TextLayout, TouchPhase, Window, canvas, prelude::*, px,
};
use std::sync::Arc;

/// A press that moved further is a drag, not a tap on a link.
const TAP: f32 = 4.;

pub(super) struct Pointer {
    pub(super) route: Route,
    pub(super) focus: FocusHandle,
    /// The setting and the mod agree: a selection is copied when it is made.
    pub(super) copies: bool,
}

/// One text view of the frame that takes events.
#[derive(Clone)]
struct Target {
    index: usize,
    document: Arc<Document>,
    layouts: Layouts,
    route: Route,
}

impl Pointer {
    pub(super) fn attach(self, element: Stateful<Div>, drawing: &Drawing<'_>) -> Stateful<Div> {
        let target = Target {
            index: drawing.index,
            document: drawing.document().clone(),
            layouts: drawing.layouts.clone(),
            route: self.route.clone(),
        };
        let mut element = element;
        if target.document.has_links() {
            let target = target.clone();
            element = element.on_click(move |event, window, cx| {
                if let Some(url) = target.link(event) {
                    // The node around it takes no tap that opened a link.
                    cx.stop_propagation();
                    (target.route)(Hit::Link(url), window, cx);
                }
            });
        }
        if !drawing.view.selectable {
            return element;
        }
        let selection = drawing.selection;
        let dragging = selection.filter(|selection| selection.dragging);
        let origin = dragging.map(|selection| selection.origin());
        let holds = selection.is_some_and(|selection| !selection.is_empty());
        let shown = target.layouts.clone();
        let layer = canvas(
            move |_, window, _| {
                // Only what the scrolled view shows takes a press.
                let text = visible(&shown, window);
                window.insert_hitbox(text, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                target.press(&hitbox, window);
                target.long_press(hitbox, origin, window);
                if let Some(origin) = origin {
                    self.drag(&target, origin, holds, window);
                }
            },
        );
        element.child(layer.absolute().size_0())
    }

    /// The drag under way goes on wherever the pointer is.
    fn drag(self, target: &Target, origin: usize, holds: bool, window: &mut Window) {
        let (moved, released) = (target.clone(), target.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                // Its release was lost, for example to another app.
                moved.hit(TextHit::Cancel, window, cx);
            } else if let Some(spot) = moved.nearest(event.position, Some(origin)) {
                moved.hit(TextHit::Drag(spot), window, cx);
            }
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            if holds {
                // The end of a drag is no tap on the node around the text.
                cx.stop_propagation();
                // Command-C has to reach the region; a selection that is
                // copied already leaves the keys with the terminal.
                if !self.copies {
                    self.focus.focus(window, cx);
                }
            }
            released.hit(TextHit::Release, window, cx);
        });
    }
}

impl Target {
    fn hit(&self, hit: TextHit, window: &mut Window, cx: &mut App) {
        (self.route)(Hit::Text(self.index, hit), window, cx);
    }

    fn press(&self, hitbox: &Hitbox, window: &mut Window) {
        let (target, hitbox) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !hitbox.is_hovered(window)
            {
                return;
            }
            if let Some(spot) = target.nearest(event.position, None) {
                let hit = if event.click_count > 1 {
                    TextHit::Word(spot)
                } else {
                    TextHit::Press(spot)
                };
                target.hit(hit, window, cx);
            }
        });
    }

    /// A finger selects from a long press on: a plain drag scrolls.
    fn long_press(&self, hitbox: Hitbox, origin: Option<usize>, window: &mut Window) {
        let target = self.clone();
        window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            match event.phase {
                TouchPhase::Started => {
                    if window.default_prevented()
                        || !hitbox.is_hovered_at(event.start_position, window)
                    {
                        return;
                    }
                    let Some(spot) = target.nearest(event.start_position, None) else {
                        return;
                    };
                    window.prevent_default();
                    cx.stop_propagation();
                    target.hit(TextHit::Word(spot), window, cx);
                }
                TouchPhase::Moved => {
                    let spot =
                        origin.and_then(|origin| target.nearest(event.position, Some(origin)));
                    if let Some(spot) = spot {
                        target.hit(TextHit::Drag(spot), window, cx);
                    }
                }
                TouchPhase::Ended if origin.is_some() => {
                    target.hit(TextHit::Release, window, cx);
                }
                TouchPhase::Cancelled if origin.is_some() => {
                    target.hit(TextHit::Cancel, window, cx);
                }
                TouchPhase::Ended | TouchPhase::Cancelled => {}
            }
        });
    }

    /// The place in the text nearest to `at`; with `origin`, among what one
    /// selection from there may hold.
    fn nearest(&self, at: Point<Pixels>, origin: Option<usize>) -> Option<Spot> {
        let layouts = self.layouts.borrow();
        let within =
            |piece: usize| origin.is_none_or(|origin| self.document.together(origin, piece));
        let away = |bounds: Bounds<Pixels>| {
            let off = |at: Pixels, from: Pixels, to: Pixels| {
                f32::from((from - at).max(at - to).max(px(0.)))
            };
            // Lines first: beside a short line is that line.
            let down = off(at.y, bounds.top(), bounds.bottom());
            (down, off(at.x, bounds.left(), bounds.right()))
        };
        let (piece, layout) =
            layouts
                .iter()
                .filter(|(piece, _)| within(*piece))
                .min_by(|(_, a), (_, b)| {
                    let (a, b) = (away(a.bounds()), away(b.bounds()));
                    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
                })?;
        let text = &self.document.pieces.get(*piece)?.text;
        Some(Spot {
            piece: *piece,
            offset: offset(layout, text, at),
        })
    }

    /// The address under a tap or click.
    fn link(&self, event: &ClickEvent) -> Option<String> {
        let at = event.position();
        if let ClickEvent::Mouse(click) = event {
            let moved = click.up.position - click.down.position;
            if moved.x.abs() > px(TAP) || moved.y.abs() > px(TAP) {
                return None;
            }
        }
        if matches!(event, ClickEvent::Keyboard(_)) || event.is_right_click() {
            return None;
        }
        let layouts = self.layouts.borrow();
        let (piece, layout) = layouts
            .iter()
            .find(|(_, layout)| layout.bounds().contains(&at))?;
        let offset = layout.index_for_position(at).ok()?;
        let url = self.document.pieces.get(*piece)?.link_at(offset)?;
        Some(url.to_string())
    }
}

/// The part of the text that is on the screen.
fn visible(layouts: &Layouts, window: &Window) -> Bounds<Pixels> {
    let layouts = layouts.borrow();
    let bounds = layouts.iter().map(|(_, layout)| layout.bounds());
    let text = bounds
        .reduce(|all, one| all.union(&one))
        .unwrap_or_default();
    window.content_mask().bounds.intersect(&text)
}

/// The boundary between characters of `text` nearest to `at`.
fn offset(layout: &TextLayout, text: &str, mut at: Point<Pixels>) -> usize {
    // GPUI reads the lower edge itself as a line that is not there.
    if at.y == layout.bounds().bottom() {
        at.y -= px(0.5);
    }
    let start = match layout.index_for_position(at) {
        Ok(start) => start,
        Err(edge) => return text.floor_char_boundary(edge),
    };
    let start = text.floor_char_boundary(start);
    let after = text.get(start..).and_then(|rest| rest.chars().next());
    let end = start + after.map_or(0, char::len_utf8);
    let (Some(from), Some(to)) = (
        layout.position_for_index(start),
        layout.position_for_index(end),
    ) else {
        return start;
    };
    // At the end of a wrapped line the next place is on the line below.
    if from.y == to.y && at.x > from.x + (to.x - from.x) / 2. {
        end
    } else {
        start
    }
}
