//! The place is read when a key goes down, never again when it is sent.
use yebisu_input::{Core, Dest, Effect, Item, NoKeys, World};

use super::replay::arrives;

#[test]
fn f01_a_waiting_key_goes_to_the_terminal_it_was_typed_for() {
    arrives("F01", 0, &["A:k"]);
}

/// The lab's input sources only replace the whole marked text. UIKit also
/// deletes and replaces inside it.
#[test]
fn f01_a_partial_edit_keeps_the_rest_composing() {
    let mut core = Core::default();
    core.sync(
        World {
            dest: Dest::Live(1),
            ..World::default()
        },
        &mut NoKeys,
    );
    core.mark(None, "かな😀変換", Some(2..4), &mut NoKeys);
    let out = core.insert(Some(2..4), "", &mut NoKeys);
    assert!(
        !out.iter().any(|effect| matches!(effect, Effect::Send(..))),
        "{out:?}"
    );
    assert_eq!(core.composition().marked_text(), "かな変換");
    let sent: Vec<_> = core
        .insert(None, "かな変換", &mut NoKeys)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send(to, item) => Some((to, item)),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [(1, Item::Text("かな変換".into()))]);
}

#[test]
fn f02_typing_during_a_switch_waits_for_its_terminal() {
    arrives("F02", 0, &["B:k"]);
}
