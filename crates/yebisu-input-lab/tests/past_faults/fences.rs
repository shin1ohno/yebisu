//! Text of a composition that is over is recognised, and nothing else is
//! taken for it.
use yebisu_input::{Core, Dest, Effect, Mods, NoKeys, Stroke, World};

use super::replay::arrives;

#[test]
fn f06_text_typed_after_a_paste_arrives() {
    arrives("F06", 0, &["A:k", "A:<paste>", "A:k"]);
}

#[test]
fn f07_a_paste_ends_the_composition_and_keeps_its_text() {
    arrives("F07", 1, &["A:k", "A:<paste>", "A:a"]);
}

#[test]
fn f15_a_key_does_not_let_old_text_through() {
    arrives("F15", 0, &["A:k", "B:<ctrl-e>"]);
}

#[test]
fn f15_a_change_without_a_composition_drops_nothing() {
    arrives("F15", 1, &["B:a"]);
}

#[test]
fn f15_old_text_stays_out_of_a_new_connection() {
    arrives("F15", 2, &["A:a"]);
}

#[test]
fn f26_a_composition_ended_under_a_held_key_is_told() {
    arrives("F26", 0, &["A:k"]);
}

/// The lab has no selection. Whatever is typed asks the app to end it, or a
/// selection would keep the text.
#[test]
fn f27_every_way_of_typing_ends_a_selection() {
    arrives("F27", 0, &["A:k", "B:a"]);
    let start = || {
        let mut core = Core::default();
        core.sync(
            World {
                dest: Dest::Live(1),
                ..World::default()
            },
            &mut NoKeys,
        );
        core
    };
    let ways: [(&str, Vec<Effect<i32, ()>>); 5] = [
        (
            "letter",
            start()
                .key_down(&Stroke::typing("a", "a"), false, &mut NoKeys)
                .1,
        ),
        (
            "key",
            start()
                .key_down(&Stroke::new("a", Mods::CONTROL), false, &mut NoKeys)
                .1,
        ),
        ("text", start().insert(None, "a", &mut NoKeys)),
        ("composition", start().mark(None, "a", None, &mut NoKeys)),
        ("paste", start().paste(1, true).1),
    ];
    for (way, out) in ways {
        assert_eq!(out.first(), Some(&Effect::EndSelection), "{way}: {out:?}");
    }
}

#[test]
fn f31_a_fresh_key_does_not_wait_for_old_text() {
    arrives("F31", 0, &["A:k", "B:<enter>"]);
}

#[test]
fn f31_the_first_letter_after_settings_arrives() {
    arrives("F31", 1, &["A:a"]);
}

#[test]
fn f60_control_c_ends_a_composition_and_arrives() {
    arrives("F60", 0, &["A:<ctrl-c>", "A:a"]);
}

#[test]
fn f60_a_dropped_composition_does_not_come_back() {
    arrives("F60", 1, &["A:<ctrl-c>"]);
}
