//! The key row: modifiers that latch, keys that are held, the keyboard by hand,
//! and typing without a text field.

use std::time::{Duration, Instant};

use yebisu_scene_client::{KeyWindow, Keys, Latch, Modifier, RowKey};
use yebisu_scene_wire::{ClientControl, Mods};

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
    function: false,
};
const CTRL: Mods = Mods { ctrl: true, ..NONE };
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};

fn window(connection: u64, win: u32, accepts_text: bool) -> Option<KeyWindow> {
    Some(KeyWindow {
        connection,
        win,
        accepts_text,
    })
}

/// Window 1 of connection 1, without a text field.
const PLAIN: Option<KeyWindow> = Some(KeyWindow {
    connection: 1,
    win: 1,
    accepts_text: false,
});
/// The same with one that has the keyboard.
const FIELD: Option<KeyWindow> = Some(KeyWindow {
    connection: 1,
    win: 1,
    accepts_text: true,
});

fn keys() -> Keys {
    let mut keys = Keys::default();
    assert_eq!(keys.set_window(PLAIN), []);
    keys
}

fn modifiers(mods: Mods) -> ClientControl {
    ClientControl::Modifiers { win: 1, mods }
}

fn down(key: &str, text: Option<&str>, mods: Mods) -> ClientControl {
    ClientControl::KeyDown {
        win: 1,
        key: key.to_owned(),
        text: text.map(str::to_owned),
        repeat: false,
        mods,
    }
}

fn again(key: &str) -> ClientControl {
    ClientControl::KeyDown {
        win: 1,
        key: key.to_owned(),
        text: None,
        repeat: true,
        mods: NONE,
    }
}

fn up(key: &str, mods: Mods) -> ClientControl {
    ClientControl::KeyUp {
        win: 1,
        key: key.to_owned(),
        mods,
    }
}

#[test]
fn a_modifier_is_armed_locked_and_released() {
    let mut keys = keys();
    assert_eq!(keys.tap_modifier(Modifier::Ctrl), Some(modifiers(CTRL)));
    assert_eq!(keys.latch(Modifier::Ctrl), Latch::Armed);
    // The tap has it for press and release; then it is off.
    assert_eq!(keys.mods(), CTRL);
    assert_eq!(keys.used(), Some(modifiers(NONE)));
    assert_eq!(keys.latch(Modifier::Ctrl), Latch::Off);
    assert_eq!(keys.used(), None);

    assert_eq!(keys.tap_modifier(Modifier::Ctrl), Some(modifiers(CTRL)));
    assert_eq!(keys.tap_modifier(Modifier::Ctrl), None, "the host knows");
    assert_eq!(keys.latch(Modifier::Ctrl), Latch::Locked);
    for _ in 0..3 {
        assert_eq!(keys.used(), None);
        assert_eq!(keys.mods(), CTRL);
    }
    assert_eq!(keys.tap_modifier(Modifier::Ctrl), Some(modifiers(NONE)));
    assert_eq!(keys.mods(), NONE);
}

#[test]
fn several_modifiers_add_up_with_a_hardware_keyboard() {
    let mut keys = keys();
    assert!(keys.tap_modifier(Modifier::Cmd).is_some());
    assert!(keys.tap_modifier(Modifier::Alt).is_some());
    let all = Mods {
        cmd: true,
        alt: true,
        shift: true,
        function: true,
        ..NONE
    };
    let hardware = Mods {
        shift: true,
        function: true,
        ..NONE
    };
    assert_eq!(keys.set_hardware(hardware), Some(modifiers(all)));
    assert_eq!(keys.mods(), all);
    // What the row already says is no news, and letting go of it neither.
    let shift = keys.tap_modifier(Modifier::Shift);
    assert_eq!(shift, None);
    assert_eq!(keys.used(), Some(modifiers(hardware)), "the finger's go");
    assert_eq!(keys.set_hardware(NONE), Some(modifiers(NONE)));
}

#[test]
fn a_held_key_repeats_until_it_is_lifted() {
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    let mut keys = keys();
    assert_eq!(keys.due(), None);
    assert_eq!(
        keys.press(RowKey::Left, start),
        Some(down("left", None, NONE))
    );
    assert_eq!(keys.press(RowKey::Left, start), None, "it is down already");
    assert_eq!(keys.due(), Some(after(400)));
    assert_eq!(keys.repeat(after(399)), None);
    assert_eq!(keys.repeat(after(400)), Some(again("left")));
    assert_eq!(keys.repeat(after(401)), None);
    assert_eq!(keys.repeat(after(460)), Some(again("left")));
    // A UI that was busy for two seconds does not send thirty at once.
    assert_eq!(keys.repeat(after(2500)), Some(again("left")));
    assert_eq!(keys.repeat(after(2501)), None);
    assert_eq!(keys.lift(RowKey::Left), [up("left", NONE)]);
    assert_eq!((keys.due(), keys.repeat(after(9999))), (None, None));
    assert_eq!(keys.lift(RowKey::Left), [], "once");
}

#[test]
fn two_fingers_hold_two_keys() {
    let start = Instant::now();
    let later = start + Duration::from_secs(1);
    let mut keys = keys();
    assert!(keys.press(RowKey::Up, start).is_some());
    assert!(keys.press(RowKey::Right, start).is_some());
    assert_eq!(keys.repeat(later), Some(again("right")), "the last one");
    // The first one lifts, and the last goes on.
    assert_eq!(keys.lift(RowKey::Up), [up("up", NONE)]);
    let later = later + Duration::from_secs(1);
    assert_eq!(keys.repeat(later), Some(again("right")));
    assert!(keys.press(RowKey::Down, later).is_some());
    assert_eq!(keys.lift(RowKey::Down), [up("down", NONE)]);
    // The one before stays down without repeating, as on a keyboard.
    assert_eq!(keys.repeat(later + Duration::from_secs(9)), None);
    assert_eq!(keys.lift(RowKey::Right), [up("right", NONE)]);
}

#[test]
fn an_armed_modifier_is_for_one_key() {
    let now = Instant::now();
    let mut keys = keys();
    assert!(keys.tap_modifier(Modifier::Shift).is_some());
    assert_eq!(keys.press(RowKey::Tab, now), Some(down("tab", None, SHIFT)));
    assert_eq!(keys.lift(RowKey::Tab), [up("tab", SHIFT), modifiers(NONE)]);
    assert_eq!(keys.press(RowKey::Tab, now), Some(down("tab", None, NONE)));
}

#[test]
fn leaving_the_window_lets_go_of_everything() {
    let now = Instant::now();
    let filled = || {
        let mut keys = keys();
        assert!(keys.tap_modifier(Modifier::Ctrl).is_some());
        assert!(keys.tap_modifier(Modifier::Ctrl).is_none());
        assert!(keys.press(RowKey::Up, now).is_some());
        assert!(keys.press(RowKey::Left, now).is_some());
        keys.tap_keyboard();
        keys
    };
    let let_go = |keys: &Keys| {
        assert_eq!((keys.mods(), keys.due()), (NONE, None));
        assert_eq!(keys.latch(Modifier::Ctrl), Latch::Off);
        assert!(!keys.wants_keyboard());
    };
    let goodbye = [up("up", CTRL), up("left", CTRL), modifiers(NONE)];
    // Another window of the same host, or none: the old one hears it.
    for next in [window(1, 2, false), None] {
        let mut keys = filled();
        assert_eq!(keys.set_window(PLAIN), [], "nothing changed");
        assert_eq!(keys.set_window(FIELD), [], "nor does a text field");
        assert_eq!(keys.set_window(PLAIN), []);
        assert_eq!(keys.mods(), CTRL);
        assert_eq!(keys.set_window(next), goodbye);
        let_go(&keys);
        assert_eq!(keys.lift(RowKey::Up), []);
    }
    // A new connection must not hear what was meant for the old one.
    let mut keys = filled();
    assert_eq!(keys.set_window(window(2, 1, false)), []);
    let_go(&keys);
    // Without a window nothing is said, and nothing is kept for the next one.
    let mut keys = Keys::default();
    assert_eq!(keys.press(RowKey::Up, now), None);
    assert_eq!(keys.tap_modifier(Modifier::Alt), None);
    keys.tap_keyboard();
    assert!(!keys.wants_keyboard());
    assert_eq!(keys.typed("a"), Some(vec![]));
    assert_eq!(keys.set_window(PLAIN), []);
    assert_eq!(
        (keys.lift(RowKey::Up), keys.wants_keyboard()),
        (vec![], false)
    );
    let_go(&keys);
}

#[test]
fn a_real_modifier_stays_down_in_the_next_window() {
    let to = |win, mods| ClientControl::Modifiers { win, mods };
    let mut keys = keys();
    assert!(keys.tap_modifier(Modifier::Ctrl).is_some());
    assert!(keys.set_hardware(SHIFT).is_some());
    let popup = window(1, 2, false);
    assert_eq!(keys.set_window(popup), [to(1, NONE), to(2, SHIFT)]);
    assert_eq!(keys.mods(), SHIFT, "the finger's Control is gone");
    // The new host has heard of nothing, the old one is no longer there.
    let restarted = window(2, 1, false);
    assert_eq!(keys.set_window(restarted), [to(1, SHIFT)]);
    // Nobody hears of it while no picture is live.
    assert_eq!(keys.set_window(None), [to(1, NONE)]);
    assert_eq!(keys.set_hardware(NONE), None);
    assert_eq!(keys.set_window(restarted), []);
}

#[test]
fn the_keyboard_follows_the_field_unless_the_person_says_otherwise() {
    let mut keys = keys();
    let mut shown = |change: &dyn Fn(&mut Keys)| {
        change(&mut keys);
        keys.wants_keyboard()
    };
    let plain = |keys: &mut Keys| assert_eq!(keys.set_window(PLAIN), []);
    let field = |keys: &mut Keys| assert_eq!(keys.set_window(FIELD), []);
    let tap = Keys::tap_keyboard;
    assert!(!shown(&plain));
    assert!(shown(&field));
    assert!(!shown(&plain));
    // Put up by hand it stays, also past a text field.
    assert!(shown(&tap));
    assert!(shown(&plain));
    assert!(shown(&field));
    assert!(shown(&plain));
    assert!(!shown(&tap));
    // Put away while a field has it, it stays away until the next field.
    assert!(shown(&field));
    assert!(!shown(&tap));
    assert!(!shown(&field));
    assert!(!shown(&plain));
    assert!(shown(&field));
    // Tapping again is enough, too, and then it follows the field.
    assert!(!shown(&tap));
    assert!(shown(&tap));
    assert!(!shown(&plain));
    // Put away for a field that is gone, it can be put up by hand.
    assert!(shown(&field));
    assert!(!shown(&tap));
    assert!(!shown(&plain));
    assert!(shown(&tap));
    // The keyboard's own key does the same, once.
    assert!(!shown(&Keys::keyboard_dismissed));
    assert!(!shown(&Keys::keyboard_dismissed));
    assert!(shown(&field));
    assert!(!shown(&Keys::keyboard_dismissed));
    assert!(!shown(&field));
}

#[test]
fn text_goes_to_a_field_and_keys_go_where_there_is_none() {
    let mut keys = keys();
    assert_eq!(keys.set_window(FIELD), []);
    assert_eq!(keys.typed("a"), None, "a field takes text");
    assert_eq!(keys.typed("hello"), None);
    assert_eq!(keys.typed(""), None);
    assert_eq!(keys.set_window(PLAIN), []);
    assert_eq!(
        keys.typed("a"),
        Some(vec![down("a", Some("a"), NONE), up("a", NONE)])
    );
    let typed = keys.typed("Q ?\n\t\u{8}\u{3042}");
    let expected = vec![
        down("q", Some("Q"), SHIFT),
        up("q", SHIFT),
        down("space", Some(" "), NONE),
        up("space", NONE),
        down("?", Some("?"), NONE),
        up("?", NONE),
        down("enter", None, NONE),
        up("enter", NONE),
        down("tab", None, NONE),
        up("tab", NONE),
        down("backspace", None, NONE),
        up("backspace", NONE),
        down("\u{3042}", Some("\u{3042}"), NONE),
        up("\u{3042}", NONE),
    ];
    assert_eq!(typed, Some(expected));
    // A pasted page is no typing.
    assert_eq!(keys.typed(&"a".repeat(49)), None);
}

#[test]
fn a_latched_modifier_turns_a_character_into_a_shortcut() {
    let mut keys = keys();
    assert_eq!(keys.set_window(FIELD), []);
    assert!(keys.tap_modifier(Modifier::Ctrl).is_some());
    // In a terminal, which takes text.
    assert_eq!(
        keys.typed("c"),
        Some(vec![down("c", None, CTRL), up("c", CTRL), modifiers(NONE)])
    );
    assert_eq!(keys.typed("c"), None, "only the one");
    assert!(keys.tap_modifier(Modifier::Shift).is_some());
    assert_eq!(
        keys.typed("a"),
        Some(vec![
            down("a", Some("A"), SHIFT),
            up("a", SHIFT),
            modifiers(NONE)
        ])
    );
    // A held Shift of a hardware keyboard is part of the character already.
    assert!(keys.set_hardware(SHIFT).is_some());
    assert_eq!(keys.typed("A"), None);
    assert!(keys.set_hardware(NONE).is_some());
    // A word from the input method is no shortcut; the modifier still waits.
    assert!(keys.tap_modifier(Modifier::Ctrl).is_some());
    assert_eq!(keys.typed("word"), None);
    assert_eq!(keys.latch(Modifier::Ctrl), Latch::Armed);
}
