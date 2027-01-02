//! Text of a composition that is over is recognised, and nothing else is
//! taken for it.
//!
//! UIKit says old text again when a key was on its way as the composition
//! ended here: it lives on, and 0.4 s later UIKit marks it once more in the
//! new place (docs/uikit-facts.md F9). So the app tells UIKit until nothing
//! comes with that, and takes no key before, unless a stall brings several
//! keys at once.
use yebisu_input::{Core, Dest, Effect, Item, Mods, NoKeys, Stroke, World};

use yebisu_input_lab::app::Surface;

use super::replay::arrives;

fn at_terminal() -> Core<i32> {
    let mut core = Core::default();
    core.sync(
        World {
            dest: Dest::Live(1),
            ..World::default()
        },
        &mut NoKeys,
    );
    core
}

#[test]
fn f06_text_typed_after_a_paste_arrives() {
    arrives("F06", 0, &["A:k", "A:<paste>", "A:k"]);
}

/// The lab pastes with Command-V, which ends the composition by itself. The
/// Edit menu's Paste comes while it is open.
#[test]
fn f07_a_paste_ends_the_composition_and_keeps_its_text() {
    arrives("F07", 1, &["A:k", "A:<paste>", "A:a"]);
    let mut core = at_terminal();
    core.mark(None, "か", None, &mut NoKeys);
    // It waits for the block in which UIKit gives what it still has.
    let (_, mut out) = core.paste::<()>(1, true);
    core.drains();
    out.extend(core.quiet(&mut NoKeys));
    let sent: Vec<_> = out
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send(_, item) => Some(item),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [Item::Text("か".into()), Item::Paste(1)]);
}

#[test]
fn f15_old_text_stays_in_the_place_that_was_left() {
    let run = arrives("F15", 0, &["A:k"]);
    assert_eq!(run.field(Surface::Find, 0), "");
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
    let run = arrives("F26", 0, &["A:k"]);
    // Without another key: that would ask again.
    assert!(run.sim.app.is_open(Surface::Find));
}

/// The lab has no selection. Whatever is typed asks the app to end it, or a
/// selection would keep the text.
#[test]
fn f27_every_way_of_typing_ends_a_selection() {
    arrives("F27", 0, &["A:k", "B:a"]);
    let ways: [(&str, Vec<Effect<i32, ()>>); 5] = [
        (
            "letter",
            at_terminal()
                .key_down(&Stroke::typing("a", "a"), false, &mut NoKeys)
                .1,
        ),
        (
            "key",
            at_terminal()
                .key_down(&Stroke::new("a", Mods::CONTROL), false, &mut NoKeys)
                .1,
        ),
        ("text", at_terminal().insert(None, "a", &mut NoKeys)),
        (
            "composition",
            at_terminal().mark(None, "a", None, &mut NoKeys),
        ),
        ("paste", at_terminal().paste(1, true).1),
    ];
    for (way, out) in ways {
        assert_eq!(out.first(), Some(&Effect::EndSelection), "{way}: {out:?}");
    }
}

#[test]
fn f31_a_fresh_key_does_not_wait_for_old_text() {
    arrives("F31", 0, &["A:ki", "A:<backspace>"]);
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
