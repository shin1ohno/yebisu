//! What the app reads off UIKit's text view (recordings F1 to F21).
use super::support::{Desk, terminal};
use crate::{
    app::Smoke,
    input_port::native::{KeysDown, Ledger, View},
};
use gpui::{EntityInputHandler as _, Modifiers, TestAppContext};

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

/// herdr-uikit asks for the marked text to route a press, once and before all
/// else (`view_class.rs` `pressesBegan`, `keys.rs` `route_press`), and is told
/// that there is none: the core hears of every key. UIKit's callbacks ask for
/// it as well and get the document's, also for a press nobody was told of.
#[gpui::test]
fn a_press_is_routed_as_if_nothing_were_marked(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    let ledger = |this: &mut Smoke, keyed| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
    };
    let down = |key: &'static str| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}")),
        is_held: false,
        prefer_character_input: false,
    };
    desk.mark("か");
    desk.update(|this, window, cx| {
        let marked = Some(0..1);
        // Two letters in one call, for the composing source.
        ledger(this, 2);
        for press in ["the first", "the second"] {
            assert_eq!(this.marked_text_range(window, cx), None, "{press}");
            assert!(this.input_ime_press(window, cx), "{press}");
        }
        assert_eq!(this.marked_text_range(window, cx), marked, "a callback");
        // An arrow is offered to the core, which passes it on.
        ledger(this, 3);
        assert_eq!(this.marked_text_range(window, cx), None);
        this.input_key_down(&down("left"), window, cx);
        assert_eq!(
            this.marked_text_range(window, cx),
            marked,
            "inside its press"
        );
        // Shift in the same call as its letter, or not known to be down.
        ledger(this, 4);
        this.input_modifiers_changed(&gpui::ModifiersChangedEvent::default(), window, cx);
        assert_eq!(this.marked_text_range(window, cx), None, "with a modifier");
        // Control-Space and the keys that have no name go to UIKit unasked. It
        // asks for the selection before it asks for what is marked, or has
        // marked something.
        ledger(this, 5);
        assert!(this.selected_text_range(false, window, cx).is_some());
        assert_eq!(this.marked_text_range(window, cx), marked, "a snapshot");
        ledger(this, 6);
        this.replace_and_mark_text_in_range(None, "か", None, window, cx);
        assert_eq!(this.marked_text_range(window, cx), marked, "a commit");
        // The place changes, and the block has not run: UIKit goes on with
        // the document it has.
        this.open_hosts(cx);
        this.sync_input(None, cx);
        assert_eq!(this.marked_text_range(window, cx), marked, "its callback");
        ledger(this, 7);
        assert_eq!(this.marked_text_range(window, cx), None, "a new press");
    });
}

/// A chord is offered to the app without the question. The letter that comes
/// in the same call is still routed.
#[gpui::test]
fn a_letter_beside_a_chord_is_routed(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    desk.mark("か");
    desk.update(|this, window, cx| {
        this.input_port.view = Some(View {
            responder: true,
            keyed: 2,
            complete: true,
        });
        let chord = gpui::Keystroke::parse("ctrl-b").unwrap_or_else(|e| panic!("{e}"));
        let chord = gpui::KeyDownEvent {
            keystroke: chord,
            is_held: false,
            prefer_character_input: false,
        };
        this.input_key_down(&chord, window, cx);
        assert_eq!(this.marked_text_range(window, cx), None, "the letter");
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "a callback");
    });
}

/// A Command-click on an address brings another app to the front, and Command
/// goes up there: its press stays in the ledger, and GPUI has the modifier
/// until the next key says otherwise. One key too many was down from then on,
/// and Escape in a composition did not reach the input source.
#[test]
fn a_modifier_released_in_another_app_is_no_key() {
    let mut keys = KeysDown::default();
    let mut count = |active, keyed, command| {
        keys.count(Ledger {
            keyed,
            modifiers: if command {
                Modifiers::command()
            } else {
                Modifiers::none()
            },
            active,
            known: true,
        })
    };
    assert_eq!(count(true, 0, false), 0);
    assert_eq!(count(true, 1, true), 0, "Command goes down");
    assert_eq!(count(false, 1, true), 0);
    assert_eq!(count(true, 1, true), 0, "back, and nobody said it is up");
    assert_eq!(count(true, 2, false), 1, "the first key says so");
    assert_eq!(count(true, 1, false), 0, "that is up");
    // The same Command key again, and up for good.
    assert_eq!(count(true, 1, true), 0);
    assert_eq!(count(true, 0, false), 0);
    assert_eq!(count(true, 1, false), 1);
    // Command was down before, and its press is not in the ledger.
    for active in [false, true] {
        assert_eq!(count(active, 0, true), 0);
    }
    assert_eq!(count(true, 1, true), 1, "a key beside it");
}

/// GPUI draws a window that waits for it before it hands on the event, as for
/// Caps Lock that the next key reports as off. The press is in the ledger by
/// then and the question where it goes still to come.
#[gpui::test]
fn a_frame_inside_a_press_leaves_its_question_open(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    desk.mark("か");
    let view = desk.view.clone();
    desk.cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.input_port.view = Some(View {
                responder: true,
                keyed: 1,
                complete: true,
            });
            cx.notify();
        });
        window.refresh();
        let event = gpui::ModifiersChangedEvent::default();
        window.dispatch_event(gpui::PlatformInput::ModifiersChanged(event), cx);
        view.update(cx, |this, cx| {
            assert_eq!(this.marked_text_range(window, cx), None, "the question");
            let key = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke {
                    key: "left".into(),
                    ..gpui::Keystroke::default()
                },
                is_held: false,
                prefer_character_input: false,
            };
            this.input_key_down(&key, window, cx);
            assert_eq!(this.marked_text_range(window, cx), Some(0..1), "a callback");
        });
    });
}

/// As above, with every frame that can come in between: the modifier that goes
/// down with the key asks for one of its own. What a frame counted was no news
/// any more as the key came, and the core took it for a key that UIKit has:
/// Return did not reach the input source, and a letter that has its accent
/// from the key translation got a second one.
#[gpui::test]
fn a_press_that_frames_counted_is_still_the_next_key(cx: &mut TestAppContext) {
    for frames in 1..=3 {
        let mut desk = terminal(cx);
        desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
        assert_eq!(keys_down(&mut desk, 0), 0);
        let press = |desk: &mut Desk<'_>, key: &str, text: Option<&str>| {
            let keystroke = gpui::Keystroke {
                key: key.into(),
                key_char: text.map(str::to_owned),
                ..gpui::Keystroke::default()
            };
            let set = |desk: &mut Desk<'_>, keyed| {
                desk.view.update(desk.cx, |this, _| {
                    this.input_port.view = Some(View {
                        responder: true,
                        keyed,
                        complete: true,
                    });
                });
            };
            set(desk, 1);
            for _ in 0..frames {
                desk.update(|_, window, _| window.refresh());
            }
            let uikits = desk.cx.update(|window, cx| {
                let event = gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                };
                window.dispatch_event(gpui::PlatformInput::KeyDown(event), cx)
            });
            set(desk, 0);
            desk.cx.update(|window, cx| {
                let event = gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke });
                window.dispatch_event(event, cx);
            });
            desk.cx.run_until_parked();
            uikits.propagate
        };
        desk.mark("か");
        assert!(press(&mut desk, "enter", None), "Return, {frames} frames");
        desk.insert("蚊"); // the input source ends it with that Return
        desk.dead_key("´");
        assert!(!press(&mut desk, "e", Some("é")));
        assert_eq!(desk.received(), ["w1:p1:蚊", "w1:p1:é"], "{frames} frames");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// A dead key is over once another input source or keyboard types (F70). Its
/// accent stays, and the Space behind it is no key for the accent any more.
#[gpui::test]
fn a_space_behind_a_change_of_the_source_is_typed(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.dead_key("^");
    desk.press_with_text("space", " ");
    assert_eq!(desk.received(), ["w1:p1:^"], "the accent alone");

    desk.dead_key("^");
    desk.update(|this, _, _| this.input_port.language = 1);
    desk.press_with_text("space", " ");
    assert_eq!(desk.received(), ["w1:p1:^", "w1:p1: "], "a source");

    // The app sees the keyboard go with the next frame.
    desk.dead_key("^");
    desk.update(|this, _, cx| {
        this.shell.fit.hardware_keyboard_attached = false;
        cx.notify();
    });
    desk.frames();
    assert_eq!(desk.received(), ["w1:p1:^"], "a keyboard");
    desk.press_with_text("space", " ");
    assert_eq!(desk.received(), ["w1:p1: "]);
}
