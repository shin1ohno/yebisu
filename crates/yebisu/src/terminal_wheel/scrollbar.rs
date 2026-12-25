//! Dragging a pane's scroll thumb through its history (issues 226 and 277).
//! A pointer drags it at once. A finger holds it first, as it does with
//! iPadOS's own scroll indicators, so a pan or a tap beside the edge stays
//! what it was. A press that never moves is a tap on the cell under it.
use crate::{app::Smoke, shell::style::metric, terminal::Scrollbar, terminal_input::Destination};
use gpui::{
    Bounds, Context, LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, TouchPhase, Window, point, px, size,
};
use sheprd_client::{Method, protocol::PaneSurfaceFrame};
use std::time::{Duration, Instant};

/// Rows are asked for no more often than this while the thumb moves; the
/// newest place is asked for then, and the last one after the release.
const FOLLOW: Duration = Duration::from_millis(33);

/// A press that moves less than this many points is a tap, as GPUI's clicks.
const STILL: f64 = 2.;

/// A thumb under a pointer or a held finger.
pub(crate) struct ThumbDrag {
    destination: Destination,
    pane: String,
    /// From the thumb's top to where it was taken.
    grip: f32,
    /// The offset last asked for, and the one the thumb is at.
    asked: u64,
    wanted: u64,
    asked_at: Option<Instant>,
    /// Not let go yet.
    held: bool,
    /// The press, until it moves: released there it was a tap.
    press: Option<MouseDownEvent>,
}

/// Each pane's id, its scrollbar, and where that is drawn from.
type Bar<'a> = (&'a str, Scrollbar, Point<Pixels>);

impl Smoke {
    fn scrollbars<'a>(&self, surface: &'a PaneSurfaceFrame) -> Vec<Bar<'a>> {
        let geometry = self.terminal.geometry;
        let framed = geometry.framed_panes(surface);
        let panes = surface.panes.iter().filter_map(|pane| {
            let bar = Scrollbar::for_pane(pane, geometry.cell_width, geometry.cell_height)?;
            let origin = if framed.is_empty() {
                geometry.grid.origin
            } else {
                let mut placed = framed.iter();
                let place = placed.find(|place| place.pane.pane_id == pane.pane_id)?;
                place.frame_origin
            };
            Some((pane.pane_id.as_str(), bar, origin))
        });
        panes.collect()
    }

    /// Takes the thumb at `at`, unless its pane's history cannot be asked for
    /// or something in front of the terminal has the input.
    fn take_thumb(&mut self, at: Point<Pixels>, finger: bool) -> bool {
        self.handoff.thumb = None;
        if self.handoff.select_mode
            || self.find.is_some()
            || self.find_handoff.paused
            || self.input_modal()
            || self.terminal.navigating.is_some()
            || self.terminal.input.composition.marked.is_some()
        {
            return false;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        if !self.terminal.input.ready || self.terminal.input.holds_size() {
            return false;
        }
        let Some(destination) = self.terminal.input.destination.clone() else {
            return false;
        };
        let Some((_, surface)) = self.terminal.coherent_frame() else {
            return false;
        };
        if surface.popup.is_some() {
            return false;
        }
        let bars = self.scrollbars(&surface);
        let Some((pane, bar, origin)) = bars.into_iter().find(|(_, bar, origin)| {
            let thumb = Bounds::new(*origin + bar.thumb.origin, bar.thumb.size);
            let thumb = if finger { finger_sized(thumb) } else { thumb };
            thumb.contains(&at)
        }) else {
            return false;
        };
        let scrolled = surface
            .panes
            .iter()
            .find(|shown| shown.pane_id == pane && self.can_scroll(shown));
        let Some(scroll) = scrolled.and_then(|pane| pane.scroll) else {
            return false;
        };
        self.handoff.thumb = Some(ThumbDrag {
            destination,
            pane: pane.to_owned(),
            grip: f32::from(at.y - origin.y - bar.thumb.top()),
            asked: scroll.offset_from_bottom,
            wanted: scroll.offset_from_bottom,
            asked_at: None,
            held: true,
            press: None,
        });
        true
    }

    /// A pointer's press, before it can start a selection.
    pub(crate) fn thumb_down(&mut self, event: &MouseDownEvent) -> bool {
        let taken = event.click_count < 2 && self.take_thumb(event.position, false);
        if let Some(thumb) = &mut self.handoff.thumb {
            thumb.press = Some(event.clone());
        }
        taken
    }

    pub(crate) fn thumb_pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.handoff.thumb.as_ref().is_none_or(|drag| !drag.held) {
            return;
        }
        if event.pressed_button == Some(MouseButton::Left) {
            self.thumb_to(event.position, cx);
        } else {
            // Released where this window did not see it.
            self.thumb_released();
        }
    }

    /// Runs before the terminal's own release handler, which completes the
    /// tap a press that never moved turns out to be.
    pub(crate) fn thumb_pointer_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        if let Some(press) = self.thumb_released() {
            self.terminal_press(&press, window, cx);
        }
    }

    /// A finger held on the terminal: on a thumb it takes that, not the menu.
    pub(crate) fn thumb_held(&mut self, at: Point<Pixels>) -> bool {
        self.take_thumb(at, true)
    }

    /// The held finger moved or lifted.
    pub(crate) fn thumb_finger(&mut self, event: &LongPressEvent, cx: &mut Context<Self>) {
        match event.phase {
            TouchPhase::Moved => self.thumb_to(event.position, cx),
            TouchPhase::Started | TouchPhase::Ended | TouchPhase::Cancelled => {
                self.thumb_released();
            }
        }
    }

    /// The thumb went along with the pointer or finger to `at`.
    fn thumb_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &self.handoff.thumb else {
            return;
        };
        // A click on a trackpad is seldom quite still.
        let still = |press: &MouseDownEvent| (press.position - at).magnitude() < STILL;
        if drag.press.as_ref().is_some_and(still) {
            return;
        }
        let wanted = self.terminal.live.surface.as_ref().and_then(|surface| {
            let bars = self.scrollbars(surface);
            let (_, bar, origin) = bars.into_iter().find(|(pane, ..)| *pane == drag.pane)?;
            Some(bar.offset_at(f32::from(at.y - origin.y) - drag.grip))
        });
        if let (Some(drag), Some(wanted)) = (&mut self.handoff.thumb, wanted) {
            drag.press = None;
            drag.wanted = wanted;
            self.thumb_follow();
            cx.notify();
        }
    }

    /// Ends the drag, which stays until its last place was asked for. Returns
    /// the press of one that never moved.
    fn thumb_released(&mut self) -> Option<MouseDownEvent> {
        let drag = self.handoff.thumb.as_mut()?;
        drag.held = false;
        let press = drag.press.take();
        self.thumb_follow();
        press
    }

    /// Asks for the rows the thumb is at. Runs with each move, at the release
    /// and with the app's timer.
    pub(crate) fn thumb_follow(&mut self) {
        let Some(drag) = &self.handoff.thumb else {
            return;
        };
        if drag.asked == drag.wanted {
            if !drag.held {
                self.handoff.thumb = None;
            }
            return;
        }
        if drag.held && drag.asked_at.is_some_and(|at| at.elapsed() < FOLLOW) {
            return;
        }
        let (from, to) = (drag.asked, drag.wanted);
        let (pane, destination) = (drag.pane.clone(), drag.destination.clone());
        // Another host, pane layout or boot than the thumb was taken on.
        let current = self.terminal.input.destination.as_ref() == Some(&destination);
        let asks = self.terminal.core.is_none()
            && Method::PaneScroll.advertised_in(&self.terminal.live.methods);
        let sent = if !current {
            false
        } else if asks {
            if self.terminal.live.scroll_request.is_some() {
                return;
            }
            let inbox = self.terminal.link.inbox.clone();
            // Held over the request, so its answer finds what it answers.
            let Ok(mut live) = inbox.try_lock() else {
                return;
            };
            match self.request_scroll(&destination, &pane, to) {
                Ok(request) => {
                    live.scroll_request = Some(request.clone());
                    self.terminal.live.scroll_request = Some(request);
                    true
                }
                Err(error) => {
                    self.terminal.live.status = error.to_string();
                    false
                }
            }
        } else {
            self.scroll_pane(&pane, from, to)
        };
        match &mut self.handoff.thumb {
            Some(drag) if sent => {
                drag.asked = to;
                drag.asked_at = Some(Instant::now());
            }
            thumb => *thumb = None,
        }
    }
}

/// A thin thumb with room for a finger around it.
fn finger_sized(thumb: Bounds<Pixels>) -> Bounds<Pixels> {
    let wide = thumb.size.width.max(px(metric::TOUCH));
    let tall = thumb.size.height.max(px(metric::TOUCH));
    let center = thumb.center();
    Bounds::new(center - point(wide / 2., tall / 2.), size(wide, tall))
}
