//! Keys with a meaning beside the text: Option while an input source composes,
//! and Herdr's prefix where a popup has the keys.
use super::{
    past::open,
    support::{Desk, keys_down, popup, press_keys, terminal},
};
use crate::{
    input_port::{
        Surface,
        handler::RootInputHandler,
        native::{KeysDown, Ledger},
    },
    shell::key_band::{Action, tests::float_keyboard},
};
use gpui::{
    Bounds, EntityInputHandler as _, InputHandler as _, KeyDownEvent, KeyUpEvent, Keystroke,
    Modifiers, PlatformInput, TestAppContext,
};

/// Option goes down and then `p`, which types `π` with it. herdr-uikit counts
/// both and asks whether the input source gets the letter first.
fn option_p(desk: &mut Desk<'_>) -> bool {
    let view = desk.view.clone();
    keys_down(&view, desk.cx, 1);
    desk.cx.simulate_modifiers_change(Modifiers::alt());
    let down = desk.update(|this, window, _| this.native_state(window).map(|n| n.keys_down));
    assert_eq!(down, Some(0), "Option is no key");
    keys_down(&view, desk.cx, 2);
    let keystroke = Keystroke {
        key: "p".into(),
        key_char: Some("π".into()),
        modifiers: Modifiers::alt(),
    };
    let first = desk.cx.update(|window, cx| {
        let mut handler = RootInputHandler::new(Bounds::default(), view.clone());
        let first = handler.prefers_ime_for_printable_keys(window, cx);
        if !first {
            let event = PlatformInput::KeyDown(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            let result = window.dispatch_event(event, cx);
            assert!(!result.propagate, "the app keeps it and UIKit has it");
        }
        first
    });
    if first {
        desk.insert("π"); // the input source types it
    }
    keys_down(&view, desk.cx, 1);
    desk.cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx)
    });
    keys_down(&view, desk.cx, 0);
    desk.cx.simulate_modifiers_change(Modifiers::none());
    first
}

/// With "Option: Alt" a letter with Option is a key of the program, also while
/// a Japanese or Chinese source is on. Else it is a character, and the source
/// has it first, as every other letter.
#[gpui::test]
fn an_input_source_gets_option_letters_only_where_option_types(cx: &mut TestAppContext) {
    for option_alt in [false, true] {
        let mut desk = terminal(cx);
        desk.update(|this, _, _| this.terminal.input.options.option_alt = option_alt);
        for place in ["w1:p1", "popup-1"] {
            desk.both(|live| popup(live, (place == "popup-1").then_some(place)));
            assert_eq!(option_p(&mut desk), !option_alt, "{place}");
            // Without Option the source has the letter again.
            keys_down(&desk.view.clone(), desk.cx, 1);
            desk.press_for_uikit();
            desk.insert("あ");
            keys_down(&desk.view.clone(), desk.cx, 0);
            let option = if option_alt { "alt-p" } else { "π" };
            assert_eq!(
                desk.received(),
                [option, "あ"].map(|event| format!("{place}:{event}"))
            );
        }
        desk.both(|live| popup(live, None));
        // No field knows an Alt key.
        open(&mut desk, Surface::Search);
        assert!(option_p(&mut desk), "a field");
        let typed = desk.update(|this, _, _| this.sidebar_filter().to_owned());
        assert_eq!(typed, "π");
        assert_eq!(desk.received(), [""; 0]);
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// Option is held while the composition is open, to type a sign with it. It is
/// in herdr-uikit's count as a letter is. Taken for one it was a letter on its
/// way, and Return, which is the input source's, waited in the app for it.
#[gpui::test]
fn option_beside_a_composition_is_no_letter_on_its_way(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let view = desk.view.clone();
    keys_down(&view, desk.cx, 0);
    desk.mark("か");
    keys_down(&view, desk.cx, 1);
    desk.cx.simulate_modifiers_change(Modifiers::alt());
    // UIKit moves the caret in it, and the app looks at the count.
    desk.update(|this, window, cx| this.set_selected_text_range(0..0, window, cx));
    keys_down(&view, desk.cx, 0);
    desk.cx.simulate_modifiers_change(Modifiers::none());
    desk.frames();
    keys_down(&view, desk.cx, 1);
    let uikits = desk.cx.update(|window, cx| {
        let event = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse("enter").unwrap_or_else(|e| panic!("{e}")),
            is_held: false,
            prefer_character_input: false,
        });
        window.dispatch_event(event, cx).propagate
    });
    assert!(uikits, "Return ends the composition");
}

/// Each modifier is a press in herdr-uikit's ledger, and none is a key.
#[test]
fn no_modifier_is_counted_as_a_key() {
    for (name, held) in [
        ("Control", Modifiers::control()),
        ("Option", Modifiers::alt()),
        ("Shift", Modifiers::shift()),
        ("Command", Modifiers::command()),
        ("Function", Modifiers::function()),
    ] {
        let mut keys = KeysDown::default();
        let mut count = |keyed, modifiers| {
            keys.count(Ledger {
                keyed,
                modifiers,
                active: true,
                known: true,
            })
        };
        assert_eq!(count(0, Modifiers::none()), 0);
        assert_eq!(count(1, held), 0, "{name}");
        assert_eq!(count(2, held), 1, "a key beside {name}");
        assert_eq!(count(1, Modifiers::none()), 1, "{name} is up");
    }
}

/// A terminal with Herdr's bindings on and a popup over it. `glass`: under a
/// software keyboard.
fn bound_popup(cx: &mut TestAppContext, glass: bool) -> Desk<'_> {
    let mut desk = terminal(cx);
    if glass {
        float_keyboard(&desk.view, desk.cx);
        desk.fit();
    }
    desk.update(|this, _, _| {
        this.actions.herdr_prefix = true;
        let config = "[keys]\nprefix = 'ctrl+b'\nclose_tab = 'ctrl+t'";
        let terminal = &this.terminal;
        this.actions.host_keys.set_test_config(terminal, config);
    });
    desk.both(|live| popup(live, Some("popup-1")));
    desk
}

/// A program in a popup (a menu, fzf) has the prefix key to itself: Herdr's
/// bindings are for the panes below. Whoever types it: a keyboard, the
/// software keyboard, or the key band.
#[gpui::test]
fn the_prefix_in_a_popup_is_typed(cx: &mut TestAppContext) {
    let typed = |keys: &[&str]| -> Vec<String> {
        keys.iter().map(|key| format!("popup-1:{key}")).collect()
    };
    let mut desk = bound_popup(cx, false);
    press_keys(&desk.view, desk.cx, "ctrl-b c ctrl-t");
    assert_eq!(desk.received(), typed(&["ctrl-b", "c", "ctrl-t"]));
    desk.view
        .update(desk.cx, |this, _| this.terminal.link.pause());

    let mut desk = bound_popup(cx, true);
    desk.insert("\u{2}");
    desk.insert("c");
    assert_eq!(desk.received(), typed(&["ctrl-b", "c"]));
    for key in [Action::Prefix, Action::Control] {
        desk.update(|this, window, cx| this.press_key_band(key, window, cx));
        desk.insert("b");
    }
    desk.insert("c");
    assert_eq!(desk.received(), typed(&["ctrl-b", "b", "ctrl-b", "c"]));
    assert!(!desk.update(|this, _, _| this.actions.host_keys.armed()));
    assert_eq!(desk.notice(), None);
}

/// The popup opens or closes between the prefix and its key. The key is for
/// the program that has the cursor by then, and no command.
#[gpui::test]
fn a_prefix_does_not_outlive_a_popup(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.actions.herdr_prefix = true);
    let armed = |desk: &mut Desk<'_>| desk.update(|this, _, _| this.actions.host_keys.armed());
    press_keys(&desk.view, desk.cx, "ctrl-b");
    assert!(armed(&mut desk), "no prefix in the pane");
    desk.both(|live| popup(live, Some("popup-1")));
    assert!(!armed(&mut desk), "it waits behind the popup");
    press_keys(&desk.view, desk.cx, "c ctrl-b");
    desk.both(|live| popup(live, None));
    press_keys(&desk.view, desk.cx, "c");
    assert_eq!(
        desk.received(),
        ["popup-1:c", "popup-1:ctrl-b", "w1:p1:c"],
        "the key behind the prefix"
    );
    // In the pane the pair is a command again.
    press_keys(&desk.view, desk.cx, "ctrl-b c");
    assert_eq!(desk.received(), [""; 0]);
}
