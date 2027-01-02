//! Which entries stay, and what a trace begins with.
use yebisu_input::{
    Dest, Field, FieldId, Layer, LayerId, Mods, Native, NoKeys, Place, Recorder, Stroke, World,
    trace::{
        Record,
        word::{ENTRIES, Word},
    },
};

type Core = Recorder<&'static str>;

const FIND: FieldId = FieldId(1);

fn live(target: &'static str) -> World<&'static str> {
    World {
        dest: Dest::Live(target),
        reach: vec!["a", "b", "never seen"],
        ..World::default()
    }
}
fn see(core: &mut Core, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}
fn press(core: &mut Core, text: &str) {
    see(core, 1);
    core.key_down(&Stroke::typing(text, text), false, &mut NoKeys);
    core.key_up::<()>(text);
    see(core, 0);
}
fn words(words: &[Word]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}
fn entries(record: &Record) -> Vec<String> {
    record
        .entries
        .iter()
        .map(|one| one.word.to_string())
        .collect()
}

#[test]
fn a_frame_that_shows_nothing_new_leaves_no_entry() {
    let mut core = Core::default();
    core.sync(live("a"), &mut NoKeys);
    let before = core.trace().record();
    for _ in 0..1000 {
        // As with every frame.
        core.sync(live("a"), &mut NoKeys);
        let known = yebisu_input::Core::clone(&core);
        see(&mut core, 0);
        assert!(known == *core, "a look without an entry changed the core");
    }
    assert_eq!(core.trace().record(), before);
}

/// The same while text is on its way, when a look can matter: whatever is
/// left out has changed nothing and asked for nothing.
#[test]
fn a_look_that_is_left_out_did_nothing() {
    let mut core = Core::default();
    let (mut looks, mut kept) = (0, 0);
    let mut look = |core: &mut Core, responder: bool, keys_down: usize| {
        for _ in 0..4 {
            let count = core.trace().record().entries.len();
            let known = yebisu_input::Core::clone(core);
            let out = core.observe::<()>(Native {
                responder,
                keys_down,
            });
            looks += 1;
            if core.trace().record().entries.len() > count {
                kept += 1;
            } else {
                assert!(out.is_empty() && known == **core, "{known:?}");
            }
        }
    };
    let find = || World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FIND, 64))],
        ..live("a")
    };
    core.sync(live("a"), &mut NoKeys);
    for round in 0..4 {
        look(&mut core, true, 1);
        core.ime_press(false, &mut NoKeys);
        look(&mut core, true, 1);
        core.mark(None, "に", None, &mut NoKeys);
        look(&mut core, true, 1);
        core.sync(find(), &mut NoKeys);
        look(&mut core, true, round);
        core.mark(None, "にほ", None, &mut NoKeys);
        look(&mut core, true, 0);
        core.drains();
        core.quiet(&mut NoKeys);
        core.tells();
        look(&mut core, round % 2 == 0, 0);
        core.insert(None, "한", &mut NoKeys);
        look(&mut core, false, 0);
        core.sync(live("b"), &mut NoKeys);
        core.insert(None, "한", &mut NoKeys);
        look(&mut core, true, 2);
        look(&mut core, false, 0);
        core.drains();
        core.quiet(&mut NoKeys);
        core.tells();
    }
    assert!(kept > 10 && kept < looks / 2, "{kept} of {looks}");
}

#[test]
fn places_are_numbered_as_they_appear() {
    let mut core = Core::default();
    core.sync(live("a"), &mut NoKeys);
    core.sync(live("b"), &mut NoKeys);
    core.sync(live("a"), &mut NoKeys);
    let shown = [
        "live:t1", "reach:t1", "shown", "live:t2", "reach:t2", "shown", "live:t1", "shown",
    ];
    assert_eq!(entries(&core.trace().record()), shown);
}

#[test]
fn a_long_trace_loses_its_oldest_entries_and_begins_at_rest() {
    let mut core = Core::default();
    core.sync(
        World {
            layers: vec![Layer {
                id: LayerId(7),
                fields: vec![Field::line(FieldId(3), 64), Field::line(FIND, 64)],
                start: Some(FieldId(3)),
            }],
            ..live("a")
        },
        &mut NoKeys,
    );
    core.focus(FIND, &mut NoKeys);
    core.set_text(FIND, "abc");
    for _ in 0..1000 {
        press(&mut core, "k");
        press(&mut core, "backspace");
    }
    let record = core.trace().record();
    assert!(record.entries.len() <= ENTRIES);
    assert!(
        record.entries.len() > ENTRIES / 2,
        "{}",
        record.entries.len()
    );
    assert!(!entries(&record).iter().any(|word| word.starts_with("lost")));
    let start = words(&record.start);
    let shown = [
        "live:t1",
        "reach:t1",
        "surfaces:0",
        "surface:s1:f1",
        "field:f1",
        "field:f2",
        "shown",
        "focus:f2",
    ];
    assert_eq!(start[..shown.len()], shown);
    assert!(start[shown.len()].starts_with("fill:f2:"), "{start:?}");
    assert!(start.last().is_some_and(|word| word.starts_with("see:")));
}

/// A form that opened while a job ran has no cursor, though it has a field to
/// start in since. A replay must not put one there.
#[test]
fn a_form_without_a_cursor_has_none_as_a_trace_begins() {
    let form = |start| World {
        layers: vec![Layer {
            id: LayerId(7),
            fields: vec![Field::line(FIND, 64)],
            start,
        }],
        ..live("a")
    };
    let mut core = Core::default();
    core.sync(form(None), &mut NoKeys);
    core.sync(form(Some(FIND)), &mut NoKeys);
    for _ in 0..1000 {
        press(&mut core, "k");
    }
    assert_eq!(*core.place(), Place::Nowhere);
    let mut start = words(&core.trace().record().start);
    start.retain(|word| !word.starts_with("see:"));
    let shown = [
        "live:t1",
        "reach:t1",
        "surfaces:0",
        "surface:s1",
        "field:f1",
        "shown",
    ];
    assert_eq!(start, shown);
}

/// A software keyboard types without a press, and nothing ever makes UIKit
/// deliver. The state says that it can have more.
#[test]
fn a_software_keyboard_that_types_on_and_on_is_at_rest_as_well() {
    let mut core = Core::default();
    core.sync(live("a"), &mut NoKeys);
    for _ in 0..1000 {
        core.insert(None, "k", &mut NoKeys);
        core.insert(None, "に", &mut NoKeys);
    }
    let record = core.trace().record();
    assert!(!entries(&record).iter().any(|word| word.starts_with("lost")));
    let start = words(&record.start);
    let shown = ["live:t1", "reach:t1", "shown", "see:0", "insert:-:0"];
    assert_eq!(start, shown);
    // A key pressed now has to wait, on the device and in a replay.
    see(&mut core, 1);
    core.key_down(&Stroke::new("up", Mods::NONE), false, &mut NoKeys);
    let last = core.trace().record().entries.pop();
    assert!(last.is_some_and(|entry| entry.outcome.asks), "{last:?}");
}

/// Typing is stuck: nothing at rest to begin with since. How it began is
/// worth more than what came of it.
#[test]
fn a_trace_that_never_comes_to_rest_keeps_how_it_began() {
    let mut core = Core::default();
    core.sync(live("a"), &mut NoKeys);
    core.ime_press(false, &mut NoKeys);
    core.sync(live("b"), &mut NoKeys);
    // The block it asked for never runs.
    for _ in 0..1000 {
        press(&mut core, "k");
    }
    let record = core.trace().record();
    let words = entries(&record);
    assert_eq!(words.len(), ENTRIES + 1);
    assert_eq!(words[..2], ["live:t1", "reach:t1"]);
    let lost: Vec<_> = words
        .iter()
        .filter(|word| word.starts_with("lost:"))
        .collect();
    assert_eq!(lost, ["lost:999"], "{:?}", words[ENTRIES / 2]);
    assert!(record.to_string().parse::<Record>().is_ok());
    // It runs at last, and from then on the oldest entries go again.
    core.drains();
    core.quiet(&mut NoKeys);
    core.tells();
    for _ in 0..1000 {
        press(&mut core, "k");
    }
    let words = entries(&core.trace().record());
    assert!(!words.iter().any(|word| word.starts_with("lost:")));
    assert!(words.len() <= ENTRIES);
}

#[test]
fn many_terminals_do_not_grow_the_recorder() {
    let mut core: Recorder<usize> = Recorder::default();
    for name in 0..5000 {
        let world = World {
            dest: Dest::Live(name),
            reach: (0..name).rev().take(100).collect(),
            ..World::default()
        };
        core.sync(world, &mut NoKeys);
    }
    let record = core.trace().record();
    assert!(record.entries.len() <= ENTRIES);
    assert!(record.start.len() < 200, "{}", record.start.len());
    assert!(record.to_string().parse::<Record>().is_ok());
}
