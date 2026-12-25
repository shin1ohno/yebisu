use super::*;

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
    function: false,
};

fn key(name: &str, types: Option<&str>, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        key: name.to_owned(),
        key_char: types.map(str::to_owned),
        modifiers,
    }
}

fn plain(name: &str, types: Option<&str>) -> Keystroke {
    key(name, types, Modifiers::default())
}

#[test]
fn only_characters_are_typed() {
    let a = plain("a", Some("a"));
    assert_eq!(typed(&a, NONE).as_deref(), Some("a"));
    for (name, types) in [
        ("enter", Some("\n")),
        ("tab", Some("\t")),
        ("escape", Some("\u{1b}")),
        ("left", None),
        ("a", Some("")),
    ] {
        assert_eq!(typed(&plain(name, types), NONE), None, "{name}");
    }
}

#[test]
fn a_shortcut_types_nothing() {
    let a = plain("a", Some("a"));
    let ctrl = Mods { ctrl: true, ..NONE };
    let cmd = Mods { cmd: true, ..NONE };
    assert_eq!(typed(&a, ctrl), None);
    assert_eq!(typed(&a, cmd), None);
    // Option makes other characters, which are typed.
    let alt = Mods { alt: true, ..NONE };
    let ring = plain("a", Some("å"));
    assert_eq!(typed(&ring, alt).as_deref(), Some("å"));
}

#[test]
fn shift_of_the_row_is_not_applied_twice() {
    let shift = Mods {
        shift: true,
        ..NONE
    };
    let row = plain("a", Some("a"));
    assert_eq!(typed(&row, shift).as_deref(), Some("A"));
    // The keyboard's own Shift has already chosen the character.
    let own = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for types in ["#", "a"] {
        // Small, because Caps Lock turns Shift around.
        let shifted = key("a", Some(types), own);
        assert_eq!(typed(&shifted, shift).as_deref(), Some(types));
    }
}

#[test]
fn only_command_v_alone_pastes() {
    let command = Modifiers {
        platform: true,
        ..Modifiers::default()
    };
    let with_shift = Modifiers {
        shift: true,
        ..command
    };
    assert!(is_paste(&key("v", None, command)));
    assert!(!is_paste(&key("v", None, with_shift)));
    assert!(!is_paste(&key("c", None, command)));
    assert!(!is_paste(&plain("v", Some("v"))));
}

#[test]
fn a_dead_key_waits_for_the_system() {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    assert!(is_unfinished(&plain("´", None)));
    assert!(!is_unfinished(&plain("e", Some("e"))));
    assert!(!is_unfinished(&plain("left", None)));
    assert!(!is_unfinished(&key("c", None, control)));
}
