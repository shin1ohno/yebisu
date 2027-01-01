//! Picking a pane up by the top edge of its frame, where its name is, and
//! putting it to a side of another pane (herdr-app #2059). While it is held
//! the pane is dimmed and the half it would take is marked. A drop outside
//! every other pane, Esc, and a drag the system takes away leave everything
//! as it was. Moving is the worker's (`Command::Move`): nothing ends.
use crate::{
    app::Smoke,
    core::{Command, Moved, Side},
};
use gpui::{
    Bounds, Context, DispatchPhase, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, TouchDragEvent, TouchPhase, Window, canvas, point, prelude::*, px,
    size,
};

/// The grip runs along the frame's top edge: over the gap and the frame's
/// padding, never over the terminal's text.
const ABOVE: f32 = 10.;
const BELOW: f32 = 11.;
/// A press that moves less is a tap.
const SLOP: f32 = 8.;

/// A pane held by its grip.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grip {
    pub(crate) pane: String,
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// It moved far enough to be a drag; it stays one until it ends.
    pub(crate) moving: bool,
    /// Which press of a double tap it was.
    clicks: usize,
}

/// Where a held pane would go: a side of another pane, and that half.
pub(crate) struct Landing {
    pub(crate) beside: String,
    pub(crate) side: Side,
    pub(crate) half: Bounds<Pixels>,
}

/// The side of `outline` nearest to `at`, and that half of it.
fn landing(outline: Bounds<Pixels>, at: Point<Pixels>) -> (Side, Bounds<Pixels>) {
    let across = (at.x - outline.left()) / outline.size.width;
    let down = (at.y - outline.top()) / outline.size.height;
    let sides = [
        (across, Side::Left),
        (1. - across, Side::Right),
        (down, Side::Up),
        (1. - down, Side::Down),
    ];
    let nearest = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
    let side = nearest.map_or(Side::Right, |(_, side)| side);
    let (width, height) = (outline.size.width / 2., outline.size.height / 2.);
    let half = match side {
        Side::Left => Bounds::new(outline.origin, size(width, outline.size.height)),
        Side::Right => Bounds::new(
            outline.origin + point(width, px(0.)),
            size(width, outline.size.height),
        ),
        Side::Up => Bounds::new(outline.origin, size(outline.size.width, height)),
        Side::Down => Bounds::new(
            outline.origin + point(px(0.), height),
            size(outline.size.width, height),
        ),
    };
    (side, half)
}

impl Smoke {
    /// The frame of each drawn pane of a split the iPad may change.
    fn gripped_frames(&self) -> Vec<(String, Bounds<Pixels>)> {
        let editable = self.terminal.core_mode
            && self
                .core_tabs()
                .iter()
                .any(|tab| tab.active && !tab.protected && !tab.zoomed);
        let Some((_, surface)) = self.terminal.coherent_frame().filter(|_| editable) else {
            return Vec::new();
        };
        let placed = self.terminal.geometry.framed_panes(&surface);
        let frames = placed.iter();
        frames
            .map(|placed| (placed.pane.pane_id.clone(), placed.outline))
            .collect()
    }

    /// Takes the pane whose grip is at `at`.
    pub(crate) fn grip_press(&mut self, at: Point<Pixels>, clicks: usize) -> bool {
        if self.shell.panes.resize.is_some() || self.input_modal() {
            return false;
        }
        let grip = |outline: &Bounds<Pixels>| {
            let top = outline.top();
            at.x >= outline.left()
                && at.x <= outline.right()
                && at.y >= top - px(ABOVE)
                && at.y < top + px(BELOW)
        };
        let found = self.gripped_frames().into_iter().find(|(_, o)| grip(o));
        self.shell.panes.grip = found.map(|(pane, _)| Grip {
            pane,
            from: at,
            at,
            moving: false,
            clicks,
        });
        self.shell.panes.grip.is_some()
    }

    pub(crate) fn grip_move(&mut self, at: Point<Pixels>) {
        if let Some(grip) = &mut self.shell.panes.grip {
            grip.at = at;
            grip.moving |= (at - grip.from).magnitude() >= f64::from(SLOP);
        }
    }

    /// Where the held pane would go now.
    pub(crate) fn grip_landing(&self) -> Option<Landing> {
        let grip = self.shell.panes.grip.as_ref().filter(|grip| grip.moving)?;
        let frames = self.gripped_frames();
        // The pane itself is gone: nothing is held any more.
        frames.iter().find(|(pane, _)| *pane == grip.pane)?;
        let mut others = frames.into_iter().filter(|(pane, _)| *pane != grip.pane);
        let (beside, outline) = others.find(|(_, outline)| outline.contains(&grip.at))?;
        let (side, half) = landing(outline, grip.at);
        Some(Landing { beside, side, half })
    }

    /// Lets the pane go where it is held.
    pub(crate) fn grip_release(&mut self, at: Point<Pixels>) {
        self.grip_move(at);
        let landing = self.grip_landing();
        let grip = self.shell.panes.grip.take();
        if let (Some(grip), Some(landing)) = (grip, landing) {
            self.core_command(Command::Move {
                what: Moved::Pane(grip.pane),
                beside: landing.beside,
                side: landing.side,
            });
        }
    }

    /// The press on the grip ended at `at`. The terminal never saw it, so one
    /// that did not move is given to it now.
    fn grip_let_go(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.grip_move(at);
        let grip = self.shell.panes.grip.as_ref();
        let tapped = grip.filter(|grip| !grip.moving);
        let tapped = tapped.map(|grip| (grip.from, grip.clicks));
        self.grip_release(at);
        if let Some((at, clicks)) = tapped {
            self.grip_tap(at, clicks, window, cx);
        }
        cx.notify();
    }

    /// A tap on the grip is one on the edge of its pane: it does what it does
    /// beside the grip, the keyboard, an open link card and all.
    fn grip_tap(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find.is_some() {
            return;
        }
        if self.url_card_outside_down(cx) {
            self.url_card_outside_up();
            return;
        }
        let down = MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..MouseDownEvent::default()
        };
        // The terminal takes the keys when a press reaches it; none did.
        self.terminal_focus.focus(window, cx);
        self.terminal_press(&down, window, cx);
        let up = MouseUpEvent {
            button: MouseButton::Left,
            position,
            click_count,
            ..MouseUpEvent::default()
        };
        if !self.tap_up(&up, window, cx) {
            self.selection_up(window, cx);
            self.second_press_released();
        }
        if !self.handoff.blocks_input() {
            window.request_virtual_keyboard();
        }
    }

    /// Esc puts a held pane back; true when it did.
    pub(crate) fn grip_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let held = key == "escape" && self.shell.panes.grip.take().is_some();
        if held {
            cx.notify();
        }
        held
    }

    /// Follows the pointer and the finger; it draws nothing itself. The
    /// press is taken before the terminal can start a selection or a scroll.
    pub(crate) fn pane_grip_layer(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        let front = self.front_layers.clone();
        canvas(
            |_, _, _| (),
            move |_, (), window: &mut Window, _| {
                let (press, layers) = (entity.clone(), front.clone());
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || event.button != MouseButton::Left
                        || event.modifiers.control
                        || layers.covers(event.position, window)
                    {
                        return;
                    }
                    let held = press.update(cx, |this, _| {
                        this.grip_press(event.position, event.click_count)
                    });
                    if matches!(held, Ok(true)) {
                        cx.stop_propagation();
                    }
                });
                let follow = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = follow.update(cx, |this, cx| {
                        if this.shell.panes.grip.is_some() {
                            this.grip_move(event.position);
                            cx.notify();
                        }
                    });
                });
                let drop = entity.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = drop.update(cx, |this, cx| {
                        if this.shell.panes.grip.is_some() {
                            this.grip_let_go(event.position, window, cx);
                        }
                    });
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let covered = front.covers(event.start_position, window);
                    let held = entity.update(cx, |this, cx| {
                        if event.phase == TouchPhase::Ended
                            && let Some(grip) = &this.shell.panes.grip
                        {
                            if !grip.moving {
                                crate::qa_ax::pressed(crate::qa_ax::ids::TERMINAL_INPUT);
                            }
                            this.grip_let_go(event.position, window, cx);
                            return true;
                        }
                        let held = this.grip_touch(event, covered);
                        if held {
                            cx.notify();
                        }
                        held
                    });
                    if matches!(held, Ok(true)) {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// A finger's drag; false when it holds no pane.
    pub(crate) fn grip_touch(&mut self, event: &TouchDragEvent, covered: bool) -> bool {
        match event.phase {
            TouchPhase::Started => {
                if covered || !self.grip_press(event.start_position, 1) {
                    return false;
                }
                self.grip_move(event.position);
            }
            _ if self.shell.panes.grip.is_none() => return false,
            TouchPhase::Moved => self.grip_move(event.position),
            TouchPhase::Ended => self.grip_release(event.position),
            TouchPhase::Cancelled => self.shell.panes.grip = None,
        }
        true
    }
}

#[cfg(test)]
#[path = "pane_grip_tests.rs"]
mod tests;
