//! A press belongs to the place it was made in until its key is up, and to
//! nothing longer than that.
use yebisu_input::{
    Answer, Core, Dest, Effect, Item, Keymap, Mods, Native, NoKeys, Phase, Route, Stroke, Where,
    World,
};

use super::replay::arrives;

fn at_terminal<C: Clone>(keys: &mut impl Keymap<Command = C>) -> Core<u8> {
    let mut core = Core::default();
    core.sync(
        World {
            dest: Dest::Live(1),
            ..World::default()
        },
        keys,
    );
    core
}

#[test]
fn f03_the_escape_that_closed_the_palette_stays_spent() {
    arrives("F03", 0, &["A:<escape>"]);
}

#[test]
fn f04_a_lost_release_does_not_swallow_the_next_press() {
    arrives("F04", 0, &["A:<escape>"]);
}

#[test]
fn f14_a_key_pressed_in_a_sheet_stays_spent_after_it() {
    arrives("F14", 0, &["A:<enter>"]);
}

#[test]
fn f25_the_escape_that_closed_find_stays_spent() {
    arrives("F25", 0, &["A:<escape>"]);
}

/// The lab's list of held keys is never wrong. UIKit's reads empty for a
/// moment while it cancels presses.
#[test]
fn f30_a_moment_without_held_keys_frees_no_repeat() {
    let mut core = at_terminal(&mut NoKeys);
    let native = |keys_down| Native {
        responder: true,
        keys_down,
    };
    let escape = Stroke::new("escape", Mods::NONE);
    core.key_down(&escape, false, &mut NoKeys);
    core.observe::<()>(native(1));
    core.observe::<()>(native(0));
    core.observe::<()>(native(1));
    let (answer, out) = core.key_down(&escape, true, &mut NoKeys);
    assert_eq!((answer, out), (Answer::Taken, Vec::new()));
}

#[test]
fn f30_a_new_escape_after_a_lost_release_arrives() {
    arrives("F30", 1, &["A:<escape>"]);
}

#[test]
fn f47_return_uses_up_the_latched_control() {
    arrives("F47", 1, &["A:<ctrl-enter>", "A:a"]);
}

/// Control-A and then C opens a tab, as with Herdr's prefix key.
#[derive(Default)]
struct Chord {
    armed: bool,
}

impl Keymap for Chord {
    type Command = &'static str;
    fn route(&mut self, _: Where, stroke: &Stroke) -> Route<&'static str> {
        if std::mem::take(&mut self.armed) {
            return match stroke.key.as_str() {
                "c" => Route::Run("tab.create"),
                _ => Route::Swallow,
            };
        }
        if stroke.key == "a" && stroke.mods.only(Mods::CONTROL) {
            self.armed = true;
            return Route::Swallow;
        }
        Route::Type
    }
    fn armed(&self) -> bool {
        self.armed
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

fn only_the_command(out: Vec<Effect<u8, &'static str>>) {
    let out: Vec<_> = out
        .into_iter()
        .filter(|effect| !matches!(effect, Effect::AskQuiet))
        .collect();
    assert_eq!(out, [Effect::Run("tab.create", Where::Terminal)]);
}

/// The lab has no shortcut of two keys, so its order only shows the latch.
#[test]
fn f48_a_chord_works_from_every_keyboard() {
    // The record wants the command to run, and the program to get neither key.
    arrives("F48", 0, &[]);
    let control_a = Stroke::new("a", Mods::CONTROL);

    // The key band, then the software keyboard.
    let keys = &mut Chord::default();
    let mut core = at_terminal(keys);
    core.toggle_latch::<()>(Mods::CONTROL);
    let mut out = core.insert(None, "a", keys);
    out.extend(core.insert(None, "c", keys));
    only_the_command(out);

    // The hardware keyboard, then an input source that takes the letter.
    let mut core = at_terminal(keys);
    let (_, mut out) = core.key_down(&control_a, false, keys);
    out.extend(core.key_up("a"));
    let (first, _) = core.ime_press(false, keys);
    assert!(!first, "the second key is the app's");
    out.extend(core.mark(None, "c", None, keys));
    only_the_command(out);

    // A key no text comes from.
    let mut core = at_terminal(keys);
    let (_, mut out) = core.key_down(&control_a, false, keys);
    out.extend(core.key_down(&Stroke::typing("c", "c"), false, keys).1);
    only_the_command(out);
}

/// What the wire gets of a chord with a modifier (F59 is the SDK's half).
#[test]
fn f59_return_keeps_its_modifiers_in_the_core() {
    for mods in [Mods::SHIFT, Mods::ALT, Mods::CONTROL] {
        let mut core = at_terminal(&mut NoKeys);
        let stroke = Stroke::new("enter", mods);
        let (_, out) = core.key_down(&stroke, false, &mut NoKeys);
        assert!(
            out.contains(&Effect::Send(1, Item::Key(stroke, Phase::Press))),
            "{out:?}"
        );
    }
}
