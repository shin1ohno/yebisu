//! The keys at the end of the status bar while the software keyboard is down
//! (issue 1168): Escape, Tab, the arrow key and Enter, so that an agent's
//! question is answered with one touch and no row of the terminal is covered.
//! Which keys show is `yebisu_parity::key_rows::quick_keys`; a touch on the
//! arrow key is `Flick` (issue 2082), as over the software keyboard.
use super::bar::Surface;
use crate::{
    app::Smoke,
    shell::{
        style::{color, metric, radius, text, tint},
        text_size::TextPoints as _,
    },
    terminal_input::Destination,
};
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Div, HitboxBehavior, MouseButton, Pixels, Point,
    Role, Stateful, Task, TouchDragEvent, TouchPhase, Window, canvas, div, point, prelude::*, px,
    rgb,
};
use std::time::Duration;
use yebisu_parity::key_rows::{
    Arrow, Entry, Flick, Quick, Reach, Timer, catalog, quick_keys, quick_width,
};

/// The drawn key; its touch area has the status bar's full height.
const FACE_HEIGHT: f32 = 36.0;
/// The arrow key's columns: left, up over down, and right.
const ARROW_COLUMN: f32 = 24.0;

/// A finger on the arrow key.
#[derive(Debug, Default)]
pub(crate) struct QuickState {
    flick: Flick,
    /// `None` between two touches, and for the rest of a touch that lost its
    /// key or its terminal.
    finger: Option<Finger>,
    timer: Option<Task<()>>,
}

#[derive(Clone, Debug)]
struct Finger {
    /// Where it landed in the window, which names the touch.
    start: Point<Pixels>,
    /// The key as it was then: the finger keeps its arrow when the keys move.
    key: Bounds<Pixels>,
    /// Where the finger is on the key.
    at: (f32, f32),
    /// The terminal that it presses for: the first one there since the
    /// finger landed (none between two frames).
    destination: Option<Destination>,
    /// It is on the terminal (`swipe.rs`), not on the drawn key.
    swipes: bool,
}

impl QuickState {
    /// Where in the window the finger is that swipes over the terminal.
    pub(super) fn swiped(&self) -> Option<Point<Pixels>> {
        let finger = self.finger.as_ref().filter(|finger| finger.swipes)?;
        Some(finger.key.origin + point(px(finger.at.0), px(finger.at.1)))
    }
}

impl Finger {
    /// The key's size.
    fn size(&self) -> (f32, f32) {
        let size = self.key.size;
        (f32::from(size.width), f32::from(size.height))
    }
}

impl Smoke {
    /// The keys that fit in `room` points of the status bar now. `row` has
    /// the keys of a compact window's own row, just below it.
    pub(in crate::shell) fn quick_keys_now(
        &self,
        room: f32,
        row: &[Entry],
        window: &Window,
    ) -> Vec<Quick> {
        let reach = Reach {
            software_keyboard: self.key_surface_now(window) != Surface::None,
            hardware_keyboard: self.hardware_keyboard_attached(),
            touched: window.last_input_was_touch(),
        };
        if self.quick_keys_usable() && reach.shows_quick_keys() {
            quick_keys(room, row)
        } else {
            Vec::new()
        }
    }

    /// A press can reach the terminal: it is connected, and no search, find
    /// or rename field has the keyboard.
    pub(super) fn quick_keys_usable(&self) -> bool {
        self.terminal.open
            && self.terminal.live.connected
            && self.shell.fit.too_small.is_none()
            && !self.native_field_open()
            && self.find.is_none()
            && !self.find_handoff.paused
    }

    pub(in crate::shell) fn render_quick_keys(
        &mut self,
        keys: &[Quick],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !keys.contains(&Quick::Arrows) && self.shell.frame.quick.swiped().is_none() {
            // The key went from under the finger, and so did the lift.
            self.shell.frame.quick = QuickState::default();
        }
        if keys.is_empty() {
            return None;
        }
        let width = quick_width(keys);
        Some(
            div()
                .id("shell-status-keys")
                .debug_selector(|| "shell-status-keys".into())
                .flex()
                .flex_none()
                .h_full()
                .w(px(width))
                .items_center()
                .justify_between()
                .children(keys.iter().map(|key| match key.id() {
                    Some(id) => self.quick_key(*key, id, cx),
                    None => self.quick_arrows(cx),
                }))
                .into_any_element(),
        )
    }

    fn quick_key(&self, key: Quick, id: u32, cx: &mut Context<Self>) -> AnyElement {
        let Some(built_in) = catalog::by_id(id) else {
            return div().into_any_element();
        };
        press_target(format!("status-key-{}", built_in.name), id, cx)
            .aria_label(built_in.accessibility_label)
            .h_full()
            .w(px(key.width()))
            .flex()
            .items_center()
            .child(
                face()
                    .w_full()
                    .text_color(rgb(color::TEXT))
                    .child(built_in.label),
            )
            .when(key == Quick::Enter, |target| {
                target.relative().children(crate::qa_ax::mark(
                    crate::qa_ax::ids::STATUS_KEY_ENTER,
                    built_in.accessibility_label,
                ))
            })
            .into_any_element()
    }

    /// One key for the four arrows. A finger anywhere on it is the flick's;
    /// a pointer and VoiceOver press the arrow under them.
    fn quick_arrows(&self, cx: &mut Context<Self>) -> AnyElement {
        let named = self.shell.frame.quick.flick.arrow();
        let arrow = |arrow: Arrow, cx: &mut Context<Self>| {
            let id = arrow.id();
            let key = catalog::by_id(id);
            let label = key.map_or("", |key| key.label);
            press_target(
                format!("status-key-{}", key.map_or("", |key| key.name)),
                id,
                cx,
            )
            .aria_label(key.map_or("", |key| key.accessibility_label))
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(if named == Some(arrow) {
                color::ACCENT
            } else {
                color::TEXT
            }))
            .child(label)
        };
        let owner = cx.entity().downgrade();
        div()
            .id("status-key-arrows")
            .debug_selector(|| "status-key-arrows".into())
            .relative()
            .h_full()
            .w(px(Quick::Arrows.width()))
            .flex()
            .items_center()
            .child(
                face()
                    .w_full()
                    .child(column().child(arrow(Arrow::Left, cx)))
                    .child(
                        column()
                            .child(arrow(Arrow::Up, cx))
                            .child(arrow(Arrow::Down, cx)),
                    )
                    .child(column().child(arrow(Arrow::Right, cx))),
            )
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || window.default_prevented() {
                                return;
                            }
                            // The rest of a touch belongs to the key that it
                            // landed on, wherever the key is by then: without
                            // its lift a held arrow would repeat for ever.
                            let mine = if event.phase == TouchPhase::Started {
                                hitbox.is_hovered_at(event.start_position, window)
                            } else {
                                owner
                                    .read_with(cx, |this, _| this.holds_flick(event))
                                    .unwrap_or_default()
                            };
                            if !mine {
                                return;
                            }
                            // Claimed at the touch: nothing under it scrolls.
                            window.prevent_default();
                            cx.stop_propagation();
                            let _ = owner.update(cx, |this, cx| {
                                this.flick_touch(event, bounds, false, window, cx);
                            });
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }

    /// A touch on the arrow key at `bounds`, or on the terminal as one.
    pub(super) fn flick_touch(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        swipes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.quick_destination();
        if event.phase == TouchPhase::Started {
            self.shell.frame.quick = QuickState::default();
            self.shell.frame.quick.finger = Some(Finger {
                start: event.start_position,
                key: bounds,
                at: (0.0, 0.0),
                destination: now.clone(),
                swipes,
            });
        }
        let aimed = event.phase != TouchPhase::Cancelled && self.still_aimed(&now);
        let quick = &mut self.shell.frame.quick;
        let Some(finger) = quick.finger.as_mut().filter(|_| aimed) else {
            *quick = QuickState::default();
            cx.notify();
            return;
        };
        let at = event.position - finger.key.origin;
        finger.at = (f32::from(at.x), f32::from(at.y));
        let (size, at) = (finger.size(), finger.at);
        if event.phase == TouchPhase::Ended {
            let arrow = quick.flick.release(size, at);
            *quick = QuickState::default();
            if let Some(arrow) = arrow {
                self.press_quick_key(arrow.id(), window, cx);
            }
        } else {
            let timer = quick.flick.touch(size, at);
            self.set_flick_timer(timer, window, cx);
        }
        cx.notify();
    }

    /// The app leaves the screen and the lift may never come: the arrow stops
    /// repeating (issue 2156).
    pub(crate) fn release_arrow_key(&mut self, cx: &mut Context<Self>) {
        if self.shell.frame.quick.finger.is_some() {
            self.shell.frame.quick = QuickState::default();
            cx.notify();
        }
    }

    /// Whether `event` is of the touch that the arrow key has now.
    fn holds_flick(&self, event: &TouchDragEvent) -> bool {
        let finger = self.shell.frame.quick.finger.as_ref();
        finger.is_some_and(|finger| !finger.swipes && finger.start == event.start_position)
    }

    fn quick_destination(&mut self) -> Option<Destination> {
        self.input_transition(|app| {
            app.refresh_terminal_input();
            app.terminal.input.destination.clone()
        })
    }

    /// Whether a finger is on the arrow key and `now` is the terminal that it
    /// began to press for: a held arrow must not move the choice in a
    /// question that came up under the finger.
    fn still_aimed(&mut self, now: &Option<Destination>) -> bool {
        let Some(finger) = &mut self.shell.frame.quick.finger else {
            return false;
        };
        if finger.destination.is_none() {
            finger.destination.clone_from(now);
            return true;
        }
        now.is_none() || *now == finger.destination
    }

    fn set_flick_timer(&mut self, timer: Timer, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.frame.quick.timer = match timer {
            Timer::Keep => return,
            Timer::Stop => None,
            Timer::After(ms) => Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(ms))
                    .await;
                let _ = this.update_in(cx, |app, window, cx| app.repeat_flick(window, cx));
            })),
        };
    }

    fn repeat_flick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.quick_destination();
        if !self.quick_keys_usable() || !self.still_aimed(&now) {
            self.shell.frame.quick = QuickState::default();
            return;
        }
        let quick = &mut self.shell.frame.quick;
        let Some(finger) = &quick.finger else {
            return;
        };
        let (arrow, timer) = quick.flick.fire(finger.size(), finger.at);
        if let Some(arrow) = arrow {
            self.press_quick_key(arrow.id(), window, cx);
        }
        self.set_flick_timer(timer, window, cx);
    }

    /// Presses the built-in key `id` in the terminal, which often has no
    /// focus then: a tap beside it took that. It does not get the focus back
    /// here, because UIKit raises the keyboard for a terminal that gains it.
    fn press_quick_key(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = catalog::by_id(id) else {
            return;
        };
        let reaches = self.quick_keys_usable();
        self.press_key(key.action, reaches, window, cx);
    }
}

fn face() -> Div {
    div()
        .h(px(FACE_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::of(radius::CONTROL))
        .bg(rgb(color::RAISED))
        .text_points(text::SECONDARY)
}

fn column() -> Div {
    div()
        .w(px(ARROW_COLUMN))
        .h_full()
        .flex()
        .flex_col()
        .line_height(px(metric::SIDE))
}

fn press_target(selector: String, id: u32, cx: &mut Context<Smoke>) -> Stateful<Div> {
    div()
        .id(gpui::SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            // The press is not a focus change of the terminal.
            window.prevent_default();
            cx.stop_propagation();
        })
        .active(|target| target.bg(gpui::Rgba::from(tint::SELECTED)))
        .on_click(cx.listener(move |app, _, window, cx| {
            cx.stop_propagation();
            app.press_quick_key(id, window, cx);
        }))
}
