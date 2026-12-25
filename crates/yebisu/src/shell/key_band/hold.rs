//! A held arrow key of the compact row repeats, with the times of
//! herdr-uikit's arrow key on the accessory row and the bar: once after half
//! a second, then ten times a second until the press ends.
//!
//! A pointer's press arrives as a mouse down and up. A finger's arrives as a
//! long press while it rests, and as a tap (a down and an up at once) only
//! when it lifts early, so both are listened for.
use super::{Action, Destination};
use crate::app::Smoke;
use gpui::{
    App, Context, DispatchPhase, Entity, HitboxBehavior, IntoElement, LongPressEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Styled as _, Task, TouchPhase, WeakEntity,
    Window, canvas,
};
use std::time::Duration;

const DELAY: Duration = Duration::from_millis(500);
const EVERY: Duration = Duration::from_millis(100);

/// One key's press. It lives as long as the key is drawn, so a row that goes
/// away ends its repeat.
#[derive(Default)]
struct Hold {
    task: Option<Task<()>>,
    /// The press sent keys, so its release sends none.
    repeated: bool,
}

pub(super) fn repeats(action: Action) -> bool {
    matches!(action, Action::Key("left" | "up" | "down" | "right"))
}

/// Covers a key and repeats `action` while the key is held.
pub(super) fn layer(action: Action, cx: &mut Context<Smoke>) -> impl IntoElement + use<> {
    let app = cx.entity().downgrade();
    canvas(
        |bounds, window, cx| {
            let hold = window.use_keyed_state("key-band-hold", cx, |_, _| Hold::default());
            (window.insert_hitbox(bounds, HitboxBehavior::Normal), hold)
        },
        move |_, (hitbox, hold), window, _| {
            window.on_mouse_event({
                let (app, hold, hitbox) = (app.clone(), hold.clone(), hitbox.clone());
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        start(&app, &hold, action, DELAY, window, cx);
                    }
                }
            });
            window.on_mouse_event({
                let (hold, hitbox) = (hold.clone(), hitbox.clone());
                move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && !hitbox.is_hovered(window) {
                        stop(&hold, cx);
                    }
                }
            });
            window.on_mouse_event({
                let (hold, hitbox) = (hold.clone(), hitbox.clone());
                move |_: &MouseUpEvent, phase, window, cx| match phase {
                    DispatchPhase::Capture => stop(&hold, cx),
                    // Before the key's own click listener, which is below.
                    DispatchPhase::Bubble => {
                        if hold.read(cx).repeated && hitbox.is_hovered(window) {
                            cx.stop_propagation();
                        }
                    }
                }
            });
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                match (event.phase, phase) {
                    // GPUI offers it after its own half second.
                    (TouchPhase::Started, DispatchPhase::Bubble)
                        if !window.default_prevented()
                            && hitbox.is_hovered_at(event.start_position, window) =>
                    {
                        start(&app, &hold, action, Duration::ZERO, window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    (TouchPhase::Moved, DispatchPhase::Capture)
                        if !hitbox.is_hovered_at(event.position, window) =>
                    {
                        stop(&hold, cx);
                    }
                    (TouchPhase::Ended | TouchPhase::Cancelled, DispatchPhase::Capture) => {
                        stop(&hold, cx);
                    }
                    _ => {}
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn stop(hold: &Entity<Hold>, cx: &mut App) {
    hold.update(cx, |hold, _| hold.task = None);
}

/// Presses the key after `wait` and then every `EVERY`, for as long as the
/// input goes where it went when the press began.
fn start(
    app: &WeakEntity<Smoke>,
    hold: &Entity<Hold>,
    action: Action,
    mut wait: Duration,
    window: &mut Window,
    cx: &mut App,
) {
    let destination = app
        .read_with(cx, |app, _| app.terminal.input.destination.clone())
        .ok()
        .flatten();
    let task = destination.map(|destination| {
        let (app, held) = (app.clone(), hold.downgrade());
        window.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(wait).await;
                wait = EVERY;
                let pressed = cx
                    .update(|window, cx| press(&app, action, &destination, window, cx))
                    .unwrap_or(false);
                if !pressed || held.update(cx, |hold, _| hold.repeated = true).is_err() {
                    break;
                }
            }
        })
    });
    hold.update(cx, |hold, _| {
        *hold = Hold {
            task,
            repeated: false,
        }
    });
}

/// Whether the key was pressed: not once the input goes elsewhere.
fn press(
    app: &WeakEntity<Smoke>,
    action: Action,
    destination: &Destination,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    app.update(cx, |app, cx| {
        let same = app.terminal.input.destination.as_ref() == Some(destination);
        if same {
            app.press_compact_key(action, window, cx);
        }
        same
    })
    .unwrap_or(false)
}
