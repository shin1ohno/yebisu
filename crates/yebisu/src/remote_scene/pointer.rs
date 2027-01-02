//! Fingers, a trackpad and a mouse on the picture. What a finger means is
//! decided in `yebisu-scene-client` from the regions of the picture; here GPUI's
//! gestures become messages.
use super::{RemoteSurface, keys, sent};
use gpui::{
    Context, CursorStyle, DispatchPhase, Entity, Hitbox, LongPressEvent, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent,
    ScrollSource, TouchDragEvent, TouchPhase, Window, px,
};
use std::time::{Duration, Instant};
use yebisu_scene_client::{Pan, Placement, Point, Uplink, pan, tap};
use yebisu_scene_wire::{Button, ClientControl, Kinds, Notes, Phase};

/// GPUI's own numbers for a tap (`GestureTuning`), for the touches that the
/// surface claims at their start.
const SLOP: f32 = 8.0;
const REST: Duration = Duration::from_millis(500);
const AGAIN: Duration = Duration::from_millis(400);
const AGAIN_NEAR: f32 = 16.0;
/// A wheel that counts lines.
const LINE: Pixels = px(20.0);

/// The window that a gesture belongs to until it ends, wherever it goes.
#[derive(Clone, Debug)]
struct Target {
    win: u32,
    uplink: Uplink,
    place: Placement,
    /// The host's device pixels per point.
    scale: f32,
}

impl Target {
    fn send(&self, control: ClientControl) {
        sent(self.uplink.send(control));
    }
}

/// A finger that the surface has claimed.
#[derive(Clone, Debug)]
struct Finger {
    target: Target,
    /// On the glass.
    start: Point,
    since: Instant,
    /// Where the button goes down once the finger moves.
    from: Point,
    pressed: bool,
}

/// A button that is down.
#[derive(Clone, Debug)]
struct Held {
    target: Target,
    button: Button,
    clicks: u8,
    /// Where the host saw it last.
    at: Point,
    /// A tap lifts where it went down: the place was corrected.
    tap: bool,
}

#[derive(Clone, Debug)]
struct Scroll {
    target: Target,
    at: Point,
    /// It had a start, so it will have an end. A wheel has neither.
    phased: bool,
    /// The finger is gone; what still comes is momentum.
    lifted: bool,
    /// The host found nothing left to move.
    edge: bool,
}

#[derive(Debug, Default)]
pub(super) struct Pointer {
    finger: Option<Finger>,
    held: Option<Held>,
    scroll: Option<Scroll>,
    /// The window a mouse is over.
    hover: Option<Target>,
    /// The last tap on something that drags: when, where and how often.
    last_tap: Option<(Instant, Point, u8)>,
}

fn point(at: gpui::Point<Pixels>) -> Point {
    Point {
        x: at.x.into(),
        y: at.y.into(),
    }
}

fn apart(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// Whether what a tap there hits takes the keyboard: a text field, a terminal.
fn takes_keyboard(notes: &Notes, scale: f32, at: Point) -> bool {
    let (x, y) = (at.x * scale, at.y * scale);
    let hit = notes.regions.iter().rev().find(|region| {
        let area = region.area.rect();
        let [left, top] = [area.x, area.y].map(|side| side as f32);
        let inside = x >= left && y >= top;
        inside && x < area.right() as f32 && y < area.bottom() as f32
    });
    hit.is_some_and(|region| region.kinds.has_any(Kinds::FOCUS))
}

fn button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Right => Some(Button::Right),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Navigate(_) => None,
    }
}

/// GPUI's cursor by the name the host's GPUI gives it.
pub(super) fn cursor(name: Option<&str>) -> CursorStyle {
    match name.unwrap_or_default() {
        "IBeam" => CursorStyle::IBeam,
        "Crosshair" => CursorStyle::Crosshair,
        "ClosedHand" => CursorStyle::ClosedHand,
        "OpenHand" => CursorStyle::OpenHand,
        "PointingHand" => CursorStyle::PointingHand,
        "ResizeLeft" => CursorStyle::ResizeLeft,
        "ResizeRight" => CursorStyle::ResizeRight,
        "ResizeLeftRight" => CursorStyle::ResizeLeftRight,
        "ResizeUp" => CursorStyle::ResizeUp,
        "ResizeDown" => CursorStyle::ResizeDown,
        "ResizeUpDown" => CursorStyle::ResizeUpDown,
        "ResizeUpLeftDownRight" => CursorStyle::ResizeUpLeftDownRight,
        "ResizeUpRightDownLeft" => CursorStyle::ResizeUpRightDownLeft,
        "ResizeColumn" => CursorStyle::ResizeColumn,
        "ResizeRow" => CursorStyle::ResizeRow,
        "IBeamCursorForVerticalLayout" => CursorStyle::IBeamCursorForVerticalLayout,
        "OperationNotAllowed" => CursorStyle::OperationNotAllowed,
        "DragLink" => CursorStyle::DragLink,
        "DragCopy" => CursorStyle::DragCopy,
        "ContextualMenu" => CursorStyle::ContextualMenu,
        _ => CursorStyle::Arrow,
    }
}

/// Listens on the picture for as long as this frame is on the screen. Starts
/// count only on the picture; what follows them counts anywhere.
pub(super) fn listen(surface: &Entity<RemoteSurface>, hitbox: &Hitbox, window: &mut Window) {
    macro_rules! on {
        ($event:ty, $method:ident) => {{
            let (surface, hitbox) = (surface.downgrade(), hitbox.clone());
            window.on_mouse_event(move |event: &$event, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    let _closed = surface.update(cx, |this, cx| {
                        this.$method(event, &hitbox, window, cx);
                    });
                }
            });
        }};
    }
    on!(TouchDragEvent, touch_drag);
    on!(LongPressEvent, long_press);
    on!(MouseDownEvent, mouse_down);
    on!(MouseMoveEvent, mouse_move);
    on!(MouseUpEvent, mouse_up);
    on!(MouseExitEvent, mouse_exit);
    on!(ScrollEvent, scrolled);
}

impl RemoteSurface {
    /// The window under a point of the glass, and the point as it counts.
    fn target(&self, at: Point) -> Option<(Target, Point)> {
        let fit = self.fit.as_ref().filter(|_| !self.gate.is_open())?;
        let (shown, there) = self.screen.hit(fit, at)?;
        let target = Target {
            win: shown.window(),
            uplink: shown.uplink().clone(),
            place: Placement::new(fit, shown.scene()),
            scale: shown.scene().scale,
        };
        Some((target, there))
    }

    /// The regions of the picture there.
    fn notes_at(&self, at: Point) -> Option<&Notes> {
        let (shown, _) = self.screen.hit(self.fit.as_ref()?, at)?;
        Some(shown.notes())
    }

    /// A gesture's point, also after the window has moved or the finger has left it.
    fn follow(&self, target: &Target, at: Point) -> Point {
        let place = self.place_of(target.win).unwrap_or(target.place);
        place.to_host_anywhere(at)
    }

    fn press(&mut self, target: &Target, button: Button, at: Point, clicks: u8, tap: bool) {
        self.notice.is_pick_answered = false;
        let Point { x, y } = at;
        target.send(ClientControl::Press {
            win: target.win,
            x,
            y,
            button,
            clicks,
            mods: self.keys.mods(),
        });
        self.pointer.held = Some(Held {
            target: target.clone(),
            button,
            clicks,
            at,
            tap,
        });
    }

    /// Lets go of the button that is down, `at` a point of the window or where
    /// it was last.
    fn release(&mut self, at: Option<Point>) {
        let Some(held) = self.pointer.held.take() else {
            return;
        };
        let Point { x, y } = at.unwrap_or(held.at);
        held.target.send(ClientControl::Release {
            win: held.target.win,
            x,
            y,
            button: held.button,
            clicks: held.clicks,
            mods: self.keys.mods(),
        });
        let used = self.keys.used();
        self.say(used);
    }

    /// Takes the button that is down away from the window: the person has not let
    /// go of it, so nothing may be clicked or dropped. The host lets go of it
    /// outside the window.
    fn abandon(&mut self) {
        let Some(held) = self.pointer.held.take() else {
            return;
        };
        held.target.send(ClientControl::Leave {
            win: held.target.win,
        });
        let used = self.keys.used();
        self.say(used);
    }

    fn drag_to(&mut self, at: Point) {
        let mods = self.keys.mods();
        let Some(held) = &mut self.pointer.held else {
            return;
        };
        if held.at == at {
            return;
        }
        held.at = at;
        held.target.send(ClientControl::Move {
            win: held.target.win,
            x: at.x,
            y: at.y,
            button: Some(held.button),
            mods,
        });
    }

    /// Everything a gesture holds is let go of: the end of it will not be heard.
    pub(super) fn release_pointer(&mut self) {
        self.pointer.finger = None;
        self.abandon();
        if let Some(scroll) = self.pointer.scroll.take()
            && !scroll.lifted
        {
            self.scroll_by(&scroll, [0.0; 2], Phase::Ended);
        }
        self.leave();
    }

    fn leave(&mut self) {
        if let Some(target) = self.pointer.hover.take() {
            target.send(ClientControl::Leave { win: target.win });
        }
    }

    // Fingers.

    /// GPUI offers every touch at its start. The surface takes those that would
    /// drag something; the others become taps, scrolls and long presses.
    fn touch_drag(
        &mut self,
        event: &TouchDragEvent,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.phase == TouchPhase::Started {
            self.leave();
            if window.default_prevented() || !hitbox.is_hovered_at(event.start_position, window) {
                return;
            }
            let start = point(event.start_position);
            let Some((target, there)) = self.target(start) else {
                return;
            };
            let notes = self.notes_at(start);
            let Some(Pan::Drag { from }) = notes.map(|notes| pan(notes, target.scale, there))
            else {
                return;
            };
            self.claim(target, start, from, window, cx);
            return;
        }
        self.finger_moved(event.phase, point(event.position), window, cx);
    }

    /// A finger that rested. If it moves now it drags, wherever it is.
    fn long_press(
        &mut self,
        event: &LongPressEvent,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.phase == TouchPhase::Started {
            if window.default_prevented() || !hitbox.is_hovered_at(event.start_position, window) {
                return;
            }
            let start = point(event.start_position);
            if let Some((target, there)) = self.target(start) {
                self.claim(target, start, there, window, cx);
                if let Some(finger) = &mut self.pointer.finger {
                    let now = cx.background_executor().now();
                    finger.since = now.checked_sub(REST).unwrap_or(now);
                }
            }
            return;
        }
        self.finger_moved(event.phase, point(event.position), window, cx);
    }

    fn claim(
        &mut self,
        target: Target,
        start: Point,
        from: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.prevent_default();
        cx.stop_propagation();
        self.pointer.finger = Some(Finger {
            target,
            start,
            since: cx.background_executor().now(),
            from,
            pressed: false,
        });
    }

    fn finger_moved(
        &mut self,
        phase: TouchPhase,
        at: Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut finger) = self.pointer.finger.take() else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();
        if phase == TouchPhase::Cancelled {
            self.abandon();
            return;
        }
        if !finger.pressed && apart(finger.start, at) > SLOP {
            self.press(&finger.target, Button::Left, finger.from, 1, false);
            finger.pressed = true;
        }
        if finger.pressed {
            let there = self.follow(&finger.target, at);
            self.drag_to(there);
            if phase == TouchPhase::Ended {
                self.release(Some(there));
                return;
            }
        } else if phase == TouchPhase::Ended {
            self.finger_lifted(&finger, window, cx);
            return;
        }
        self.pointer.finger = Some(finger);
    }

    /// A claimed finger that did not move.
    fn finger_lifted(&mut self, finger: &Finger, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let there = self.follow(&finger.target, finger.start);
        if now.saturating_duration_since(finger.since) >= REST {
            finger.target.send(ClientControl::LongPress {
                win: finger.target.win,
                x: there.x,
                y: there.y,
            });
            let used = self.keys.used();
            self.say(used);
            return;
        }
        let clicks = match self.pointer.last_tap {
            Some((when, place, clicks))
                if now.saturating_duration_since(when) <= AGAIN
                    && apart(place, finger.start) <= AGAIN_NEAR =>
            {
                clicks.saturating_add(1)
            }
            _ => 1,
        };
        self.pointer.last_tap = Some((now, finger.start, clicks));
        self.tap_at(finger.start, clicks, window);
        self.release(None);
    }

    /// The button of a tap goes down where the finger most likely meant.
    fn tap_at(&mut self, at: Point, clicks: u8, window: &Window) {
        let Some((target, there)) = self.target(at) else {
            return;
        };
        let (meant, field) = self.notes_at(at).map_or((there, false), |notes| {
            let meant = tap(notes, target.scale, there).at;
            let field = notes.accepts_text && takes_keyboard(notes, target.scale, meant);
            (meant, field)
        });
        self.press(&target, Button::Left, meant, clicks, true);
        // The host has nothing new to say when a field that has the keyboard is
        // tapped again, or another one next to it. The person wants to type.
        if field && !self.keys.wants_keyboard() {
            self.keys.tap_keyboard();
            self.follow_keyboard(window);
        }
    }

    // A mouse or a trackpad, and the taps that GPUI makes of touches.

    fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hitbox.is_hovered(window) {
            return;
        }
        // The surface keeps the keyboard, whatever is pressed on it.
        window.prevent_default();
        cx.stop_propagation();
        self.focus.focus(window, cx);
        let clicks = u8::try_from(event.click_count.max(1)).unwrap_or(u8::MAX);
        let at = point(event.position);
        // Another button while one is down.
        self.abandon();
        if window.last_input_was_touch() {
            self.tap_at(at, clicks, window);
            return;
        }
        let said = self.keys.set_hardware(keys::mods(event.modifiers));
        self.say(said);
        if let (Some(button), Some((target, there))) = (button(event.button), self.target(at)) {
            self.press(&target, button, there, clicks, false);
        }
    }

    fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hitbox: &Hitbox,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        let at = point(event.position);
        if let Some(held) = self.pointer.held.as_ref().filter(|held| !held.tap) {
            let target = held.target.clone();
            let there = self.follow(&target, at);
            self.drag_to(there);
            return;
        }
        let under = self
            .target(at)
            .filter(|_| event.pressed_button.is_none() && hitbox.is_hovered(window));
        let Some((target, there)) = under else {
            self.leave();
            return;
        };
        let other = |hover: &Target| {
            (hover.win, hover.uplink.connection()) != (target.win, target.uplink.connection())
        };
        if self.pointer.hover.as_ref().is_some_and(other) {
            self.leave();
        }
        let said = self.keys.set_hardware(keys::mods(event.modifiers));
        self.say(said);
        target.send(ClientControl::Move {
            win: target.win,
            x: there.x,
            y: there.y,
            button: None,
            mods: self.keys.mods(),
        });
        self.pointer.hover = Some(target);
    }

    fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _: &Hitbox,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(held) = &self.pointer.held else {
            return;
        };
        if button(event.button) != Some(held.button) {
            return;
        }
        cx.stop_propagation();
        let there = (!held.tap).then(|| self.follow(&held.target, point(event.position)));
        self.release(there);
    }

    fn mouse_exit(
        &mut self,
        _: &MouseExitEvent,
        _: &Hitbox,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.leave();
    }

    // Scrolling.

    fn scrolled(
        &mut self,
        event: &ScrollEvent,
        hitbox: &Hitbox,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hitbox.should_handle_scroll(window) {
            return;
        }
        let at = point(event.position);
        let finger = event.source == ScrollSource::Touch;
        if event.touch_phase == TouchPhase::Started || self.pointer.scroll.is_none() {
            let Some((target, at)) = self.target(at) else {
                return;
            };
            self.pointer.scroll = Some(Scroll {
                target,
                at,
                phased: event.touch_phase == TouchPhase::Started,
                lifted: false,
                edge: false,
            });
        }
        let Some(mut scroll) = self.pointer.scroll.take() else {
            return;
        };
        if !finger {
            let said = self.keys.set_hardware(keys::mods(event.modifiers));
            self.say(said);
        }
        let ends = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if scroll.edge && scroll.lifted && !ends {
            // Nothing is left to move. The container behind the picture hears
            // the step now, cannot move either, and GPUI ends the fling: the
            // next tap would only have caught it.
            self.pointer.scroll = Some(scroll);
            return;
        }
        cx.stop_propagation();
        let delta = event.delta.pixel_delta(LINE);
        let steps =
            [delta.x, delta.y].map(|step| scroll.target.place.distance_to_host(f32::from(step)));
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Began,
            TouchPhase::Moved if scroll.lifted => Phase::Momentum,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended | TouchPhase::Cancelled => Phase::Ended,
        };
        let still = steps == [0.0; 2];
        if !(still && phase != Phase::Began && phase != Phase::Ended) {
            self.scroll_by(&scroll, steps, phase);
        }
        // After a finger's end there may be momentum, which has an end of its
        // own.
        let cancelled = event.touch_phase == TouchPhase::Cancelled;
        let over = !scroll.phased || (ends && (!finger || scroll.lifted || cancelled));
        scroll.lifted |= ends;
        self.pointer.scroll = (!over).then_some(scroll);
    }

    fn scroll_by(&self, scroll: &Scroll, [dx, dy]: [f32; 2], phase: Phase) {
        scroll.target.send(ClientControl::Scroll {
            win: scroll.target.win,
            x: scroll.at.x,
            y: scroll.at.y,
            dx,
            dy,
            phase,
            mods: self.keys.mods(),
        });
    }

    /// The host says that a step of the fling moved nothing.
    pub(super) fn scroll_edge(&mut self, win: u32) {
        if let Some(scroll) = &mut self.pointer.scroll
            && scroll.lifted
            && scroll.target.win == win
        {
            scroll.edge = true;
        }
    }
}
