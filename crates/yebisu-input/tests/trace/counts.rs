//! How often something happened that a device is to report.
use yebisu_input::{
    Dest, Field, FieldId, Layer, LayerId, Mods, Native, NoKeys, Recorder, Stroke, Why, World,
    trace::{Counted, Counts},
};

type Core = Recorder<&'static str>;

fn core() -> Core {
    let mut core = Core::default();
    core.sync(at(Dest::Live("a")), &mut NoKeys);
    core
}
fn at(dest: Dest<&'static str>) -> World<&'static str> {
    World {
        dest,
        reach: vec!["a", "b"],
        ..World::default()
    }
}
fn find() -> World<&'static str> {
    World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FieldId(1), 64))],
        ..at(Dest::Live("a"))
    }
}
fn see(core: &mut Core, responder: bool, keys_down: usize) {
    core.observe::<()>(Native {
        responder,
        keys_down,
    });
}
/// The block of `Effect::AskQuiet`. UIKit says nothing in it.
fn delivered(core: &mut Core) {
    core.drains();
    core.quiet(&mut NoKeys);
    core.tells();
}

/// A composition of one letter, begun by a key and ended by UIKit.
fn compose(core: &mut Core) {
    see(core, true, 1);
    core.ime_press(false, &mut NoKeys);
    core.mark(None, "に", None, &mut NoKeys);
    let marked = core.composition().marked();
    core.insert(marked, "に", &mut NoKeys);
    see(core, true, 0);
}

/// The same, and it goes on.
fn compose_on(core: &mut Core) {
    see(core, true, 1);
    core.ime_press(false, &mut NoKeys);
    core.mark(None, "に", None, &mut NoKeys);
    see(core, true, 0);
}

/// Everything counted, but for nothing.
fn counted(core: &Core) -> Vec<(&'static str, u32)> {
    let counts = core.counts().iter();
    counts
        .filter(|(_, count)| *count > 0)
        .map(|(what, count)| (what.code(), count))
        .collect()
}

#[test]
fn plain_typing_counts_nothing() {
    let mut core = core();
    for _ in 0..3 {
        see(&mut core, true, 1);
        core.key_down(&Stroke::typing("k", "k"), false, &mut NoKeys);
        core.key_up::<()>("k");
        see(&mut core, true, 0);
        // It waited behind the composition before it.
        delivered(&mut core);
        compose(&mut core);
    }
    assert_eq!(counted(&core), []);
}

#[test]
fn refusals_are_counted_by_their_code() {
    let mut core = core();
    core.sync(at(Dest::Gone), &mut NoKeys);
    for _ in 0..2 {
        core.key_down(&Stroke::typing("k", "k"), false, &mut NoKeys);
    }
    assert_eq!(counted(&core), [(Why::NoCursor.code(), 2)]);
}

#[test]
fn text_after_uikit_was_told_is_counted() {
    let mut core = core();
    see(&mut core, true, 1);
    core.ime_press(false, &mut NoKeys);
    core.sync(find(), &mut NoKeys);
    // It is told, says nothing, and the text of the press comes after that.
    delivered(&mut core);
    core.mark(None, "に", None, &mut NoKeys);
    let codes = counted(&core);
    assert!(codes.contains(&("input_text_after_told", 1)), "{codes:?}");
}

/// An arrow in a composition is UIKit's, and nobody hears of it again. That it
/// brought no text says nothing about what comes later.
#[test]
fn a_key_that_the_input_source_keeps_is_not_waited_for() {
    let mut core = core();
    compose_on(&mut core);
    assert!(core.holds_press());
    see(&mut core, true, 1);
    see(&mut core, true, 0);
    core.sync(find(), &mut NoKeys);
    delivered(&mut core);
    core.insert(None, "k", &mut NoKeys);
    assert_eq!(counted(&core), [("input_text_unasked", 1)]);
}

/// The core has forgotten the composition by then, and types it again.
#[test]
fn a_composition_said_again_after_uikit_was_told_is_counted() {
    let mut core = core();
    see(&mut core, true, 1);
    core.ime_press(false, &mut NoKeys);
    core.mark(None, "にほ", None, &mut NoKeys);
    core.sync(find(), &mut NoKeys);
    delivered(&mut core);
    assert_eq!(counted(&core), []);
    core.mark(None, "にほん", None, &mut NoKeys);
    let codes = counted(&core);
    assert!(codes.contains(&("input_text_after_told", 1)), "{codes:?}");
    assert!(
        codes.contains(&("input_composition_came_back", 1)),
        "{codes:?}"
    );
    let text = core.trace().record().to_string();
    assert!(text.contains("mark:-:o2+1kana"), "{text}");
}

#[test]
fn a_key_before_the_block_is_counted() {
    let mut core = core();
    see(&mut core, true, 1);
    core.ime_press(false, &mut NoKeys);
    let asked = core.sync(find(), &mut NoKeys);
    assert!(!asked.is_empty());
    see(&mut core, true, 2);
    core.key_down(&Stroke::typing("k", "k"), false, &mut NoKeys);
    assert_eq!(counted(&core), [("input_key_before_block", 1)]);
}

/// Until the block UIKit goes on where it was.
#[test]
fn a_composition_that_was_never_over_does_not_come_back() {
    let mut core = core();
    see(&mut core, true, 1);
    core.ime_press(false, &mut NoKeys);
    core.mark(None, "にほ", None, &mut NoKeys);
    core.sync(find(), &mut NoKeys);
    core.mark(None, "にほ", None, &mut NoKeys);
    assert_eq!(counted(&core), []);
}

#[test]
fn a_lost_first_responder_is_counted_once_and_only_where_text_goes() {
    let mut core = core();
    for responder in [false, false, true, false] {
        see(&mut core, responder, 0);
    }
    assert_eq!(counted(&core), [("input_responder_asked_back", 2)]);
    let mut core = Core::default();
    see(&mut core, false, 0);
    assert_eq!(counted(&core), []);
}

#[test]
fn text_nobody_waited_for_and_text_that_is_dropped_are_counted() {
    let mut core = core();
    core.insert(None, "k", &mut NoKeys);
    assert_eq!(counted(&core), [("input_text_unasked", 1)]);
    // A latch took the letter, and UIKit ends its composition with it.
    core.toggle_latch::<()>(Mods::CONTROL);
    core.mark(None, "c", None, &mut NoKeys);
    core.insert(None, "c", &mut NoKeys);
    let codes = counted(&core);
    assert!(codes.contains(&("input_text_dropped", 1)), "{codes:?}");
}

#[test]
fn a_shortcut_of_the_app_is_not_dropped_text() {
    let mut core = core();
    core.toggle_latch::<()>(Mods::CONTROL);
    core.insert(None, "k", &mut NoKeys);
    assert_eq!(counted(&core), [("input_text_unasked", 1)]);
}

#[test]
fn a_count_stops_at_its_largest_value() {
    let mut counts = Counts::default();
    counts.add(Counted::Dropped, u32::MAX - 1);
    counts.add(Counted::Dropped, 7);
    assert_eq!(counts.get(Counted::Dropped), u32::MAX);
    assert_eq!(counts.get(Counted::CameBack), 0);
}

#[test]
fn codes_are_different_and_fit_the_diagnostics_file() {
    let mut codes: Vec<_> = Counted::ALL.iter().map(|one| one.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), Counted::ALL.len());
    let plain = |code: &&str| {
        code.bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    };
    assert!(codes.iter().all(plain), "{codes:?}");
}
