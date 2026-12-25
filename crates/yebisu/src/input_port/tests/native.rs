//! What the app reads off UIKit's text view (recordings F1 to F21).
use super::support::{Desk, terminal};
use crate::input_port::native::View;
use gpui::{Modifiers, TestAppContext};

fn keys_down(desk: &mut Desk<'_>, keyed: usize) -> usize {
    desk.update(|this, window, _| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
        this.native_state(window)
            .map_or(9, |native| native.keys_down)
    })
}

#[gpui::test]
fn only_keys_pressed_since_the_app_is_active_are_down(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 1), 0, "it was down before");
    assert_eq!(keys_down(&mut desk, 0), 0);
    assert_eq!(keys_down(&mut desk, 2), 2);
    desk.cx.simulate_modifiers_change(Modifiers::command());
    assert_eq!(keys_down(&mut desk, 2), 1, "Command is no key");
    desk.cx.simulate_modifiers_change(Modifiers::none());

    // Command-Tab away and back: a release the ledger missed.
    desk.cx.deactivate_window();
    assert_eq!(keys_down(&mut desk, 1), 0);
    desk.cx.update(|window, _| window.activate_window());
    assert_eq!(keys_down(&mut desk, 1), 0);
    assert_eq!(keys_down(&mut desk, 2), 1);

    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = false);
    assert_eq!(keys_down(&mut desk, 2), 0, "no keyboard, no keys");
}
