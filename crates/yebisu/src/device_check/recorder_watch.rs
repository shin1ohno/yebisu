//! The recorder's own listeners: keys on their way in, touches, and the start
//! of every frame. They exist only while a tape runs.
use super::{keys, state, tap, with};
use crate::app::Smoke;
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, DispatchPhase, LongPressEvent,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollEvent, TouchDragEvent,
    TouchPhase as GpuiPhase, Window, canvas, div, prelude::*,
};
use std::time::{Duration, Instant};
use yebisu_check::event::{Event, Pointer, TouchPhase};

/// A moving finger is recorded this often.
const MOVES: Duration = Duration::from_millis(100);

/// A contact in progress.
#[derive(Default)]
pub(super) struct Contact {
    pointer: Option<Pointer>,
    at: Point<Pixels>,
    moved: Option<Instant>,
}

/// Marks an app whose keys are watched, and its windows whose size is; GPUI
/// keeps the watchers for good.
#[derive(Default)]
struct Watching(Vec<AnyWindowHandle>);
impl gpui::Global for Watching {}

/// The app is about to draw: records what the last frame left on the screen.
pub(crate) fn frame_begins(app: &Smoke, window: &mut Window, cx: &mut Context<Smoke>) {
    if tap::running().is_none() {
        return;
    }
    if !cx.has_global::<Watching>() {
        cx.set_global(Watching::default());
        let app: &mut App = cx;
        app.intercept_keystrokes(|event, window, cx| keys::intercepted(event, window, cx))
            .detach();
        app.observe_keystrokes(|event, _, _| keys::resolved(event))
            .detach();
    }
    let handle = window.window_handle();
    if !cx.global::<Watching>().0.contains(&handle) {
        cx.global_mut::<Watching>().0.push(handle);
        cx.observe_window_bounds(window, |_, _, _| {
            with(|state| state.resized = true);
        })
        .detach();
    }
    state::snapshot(app, window);
    state::next_frame();
    with(|state| state.card = None);
}

/// Wraps the app's root while a tape runs, so the recorder sees keys before
/// anything handles them and every contact with the screen.
pub(crate) fn watch(root: AnyElement) -> AnyElement {
    if tap::running().is_none() {
        return root;
    }
    div()
        .size_full()
        .capture_key_down(|event, _, _| keys::down(event))
        .capture_key_up(|event, window, cx| keys::up(event, window, cx))
        .on_modifiers_changed(|_, window, _| keys::modifiers(window))
        // Painted first, so its listeners hear a contact before any that ends
        // its journey.
        .child(
            canvas(|_, _, _| (), |_, (), window, _| contacts(window))
                .absolute()
                .size_0(),
        )
        .child(root)
        .into_any_element()
}

/// The session's card is drawn at `bounds`, over everything. A finger on it is
/// not one on the app: no gesture asks for it, and it must not pass for a tap on
/// the terminal.
pub(crate) fn card(bounds: Bounds<Pixels>) {
    with(|state| state.card = Some(bounds));
}

fn on_the_card(at: Point<Pixels>) -> bool {
    with(|state| state.card.is_some_and(|card| card.contains(&at))).unwrap_or(false)
}

/// GPUI turns UIKit's touches into gestures before a view sees them: a tap is
/// a press and a release at the lift, a pan is a scroll, and every contact is
/// first offered as a drag, at once. It does not say whether a finger or a
/// Pencil touched, so a Pencil is recorded as a finger here.
fn contacts(window: &mut Window) {
    use DispatchPhase::Capture;
    window.on_mouse_event(|event: &TouchDragEvent, phase, window, _| {
        if phase == Capture {
            if event.phase == GpuiPhase::Started {
                lost_contact();
            }
            contact(event.phase, event.position, window);
        }
    });
    window.on_mouse_event(|event: &LongPressEvent, phase, window, _| {
        if phase == Capture {
            contact(event.phase, event.position, window);
        }
    });
    window.on_mouse_event(|event: &MouseDownEvent, phase, window, _| {
        if phase == Capture {
            contact(GpuiPhase::Started, event.position, window);
        }
    });
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, _| {
        if phase == Capture && event.pressed_button.is_some() {
            contact(GpuiPhase::Moved, event.position, window);
        }
    });
    window.on_mouse_event(|event: &MouseUpEvent, phase, window, _| {
        if phase == Capture {
            contact(GpuiPhase::Ended, event.position, window);
        }
    });
    window.on_mouse_event(|event: &ScrollEvent, phase, window, _| {
        if phase == Capture {
            scrolled(event, window);
        }
    });
}

/// What touches the screen: UIKit sends a pointer's clicks as mouse events
/// and everything else as touches. Off a device a test does.
pub(super) fn pointer_of(uikit: bool, touch: bool) -> Pointer {
    match (uikit, touch) {
        (false, _) => Pointer::Synthetic,
        (true, true) => Pointer::Finger,
        (true, false) => Pointer::Trackpad,
    }
}

fn pointer(window: &Window) -> Pointer {
    let uikit = cfg!(target_os = "ios");
    #[cfg(test)]
    let uikit = uikit || keys::pretend::has_ipad();
    pointer_of(uikit, window.last_input_was_touch())
}

/// Every contact is offered as a drag once, when it begins. One still open
/// then had an end that never came: iPadOS took the touch for itself.
fn lost_contact() {
    with(|state| {
        let old = std::mem::take(&mut state.contact);
        if let Some(pointer) = old.pointer {
            state.touch(TouchPhase::Cancelled, pointer, old.at);
        }
    });
}

fn contact(phase: GpuiPhase, at: Point<Pixels>, window: &Window) {
    let pointer = pointer(window);
    with(|state| {
        let open = state.contact.pointer;
        let phase = match phase {
            // The offered drag turned out to be a tap or a hold.
            GpuiPhase::Started if open.is_some() => return,
            GpuiPhase::Started if state.card.is_some_and(|card| card.contains(&at)) => return,
            GpuiPhase::Started => {
                state.contact.pointer = Some(pointer);
                TouchPhase::Began
            }
            GpuiPhase::Moved => TouchPhase::Moved,
            GpuiPhase::Ended => TouchPhase::Ended,
            GpuiPhase::Cancelled => TouchPhase::Cancelled,
        };
        if open.is_none() && phase != TouchPhase::Began {
            return;
        }
        let moved = state.contact.moved;
        state.contact.at = at;
        match phase {
            TouchPhase::Moved => {
                if moved.is_some_and(|last| tap::now().duration_since(last) < MOVES) {
                    return;
                }
                state.contact.moved = Some(tap::now());
            }
            TouchPhase::Began => state.contact.moved = Some(tap::now()),
            TouchPhase::Ended | TouchPhase::Cancelled => state.contact = Contact::default(),
            // Not recorded yet, and no contact.
            TouchPhase::Hover => return,
        }
        state.touch(phase, pointer, at);
    });
}

/// A finger's pan goes on as a scroll, and coasts after it; a trackpad's
/// scroll has no contact to begin with.
fn scrolled(event: &ScrollEvent, window: &Window) {
    let pointer = pointer(window);
    let open = with(|state| state.contact.pointer.is_some()).unwrap_or(false);
    if open {
        contact(event.touch_phase, event.position, window);
    } else if !window.last_input_was_touch() && !on_the_card(event.position) {
        with(|state| {
            let last = state.contact.moved;
            if last.is_none_or(|last| tap::now().duration_since(last) >= MOVES) {
                state.contact.moved = Some(tap::now());
                state.touch(TouchPhase::Moved, pointer, event.position);
            }
        });
    }
}

impl super::State {
    fn touch(&mut self, phase: TouchPhase, pointer: Pointer, at: Point<Pixels>) {
        self.emit(Event::Touch {
            phase,
            pointer,
            x: f32::from(at.x) * self.scale,
            y: f32::from(at.y) * self.scale,
            button: None,
            cell: None,
            on: None,
        });
    }
}
