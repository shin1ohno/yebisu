//! Presses and drags on a text view, as places in its text, and the links
//! under them. A tap on a link is a tap on the node around it, as on any
//! other word: the words can name another address than the link has.
use super::{
    Hit, LinkAt, LinkPress, Route,
    document::{Drawing, Layouts},
};
use crate::{
    edit_menu_gestures::secondary_press,
    mod_view::{
        markdown::Document,
        selection::{Spot, TextHit},
    },
};
use gpui::{
    App, Bounds, DispatchPhase, Div, FocusHandle, Hitbox, HitboxBehavior, LongPressEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Stateful, TextLayout,
    TouchPhase, Window, canvas, prelude::*, px,
};
use std::sync::Arc;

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
        let selectable = drawing.view.selectable;
        let links = target.document.has_links();
        if !(selectable || links) {
            return element;
        }
        let selection = drawing.selection;
        let dragging = selection.filter(|selection| selection.dragging);
        let origin = dragging.map(|selection| selection.origin());
        let holds = selection.is_some_and(|selection| !selection.is_empty());
        let shown = target.layouts.clone();
        let layer = canvas(
            move |view, window, _| {
                // Only what the scrolled view shows takes a press. A wide
                // table goes on unseen beside the view, over other nodes.
                let mut text = visible(&shown, window);
                let right = text.right().min(view.right());
                text.origin.x = text.left().max(view.left());
                text.size.width = (right - text.left()).max(px(0.));
                window.insert_hitbox(text, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                if selectable {
                    target.press(&hitbox, window);
                }
                if links {
                    // After the text's own, so it is asked first.
                    target.link_press(&hitbox, window);
                }
                target.long_press(hitbox, origin, selectable, window);
                if let Some(origin) = origin {
                    self.drag(&target, origin, holds, window);
                }
            },
        );
        element.child(layer.absolute().inset_0())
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

    /// Tells the owner of a press on a link, and of a pointer over one.
    fn link_press(&self, hitbox: &Hitbox, window: &mut Window) {
        let (target, pressed) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !pressed.is_hovered(window) {
                return;
            }
            let press = if secondary_press(event.button, &event.modifiers) {
                LinkPress::Secondary
            } else if event.button == MouseButton::Left {
                LinkPress::Click(event.modifiers.platform)
            } else {
                return;
            };
            if let Some(link) = target.link(event.position) {
                (target.route)(Hit::Link(link, press), window, cx);
            }
        });
        let (target, hitbox) = (self.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && event.pressed_button.is_none()
                && hitbox.is_hovered(window)
                && let Some(link) = target.link(event.position)
            {
                (target.route)(Hit::Link(link, LinkPress::Over), window, cx);
            }
        });
    }

    /// A finger selects from a long press on: a plain drag scrolls. On a link
    /// the press is the link's.
    fn long_press(
        &self,
        hitbox: Hitbox,
        origin: Option<usize>,
        selectable: bool,
        window: &mut Window,
    ) {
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
                    let at = event.start_position;
                    let spot = selectable.then(|| target.nearest(at, None)).flatten();
                    if let Some(mut link) = target.link(at) {
                        link.select = spot.map(|spot| (target.index, spot));
                        (target.route)(Hit::Link(link, LinkPress::Hold), window, cx);
                        return;
                    }
                    let Some(spot) = spot else {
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

    /// The link whose words are at `at`.
    fn link(&self, at: Point<Pixels>) -> Option<LinkAt> {
        let layouts = self.layouts.borrow();
        let (piece, layout) = layouts
            .iter()
            .find(|(_, layout)| layout.bounds().contains(&at))?;
        let offset = layout.index_for_position(at).ok()?;
        let (url, words) = self.document.pieces.get(*piece)?.link_at(offset)?;
        Some(LinkAt {
            url: url.to_string(),
            words,
            at,
            line: layout.line_height(),
            select: None,
        })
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
