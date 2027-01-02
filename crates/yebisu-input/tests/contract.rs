//! docs/input-core.md, one test per rule. The orders of events are searched
//! by yebisu-input-lab.
use yebisu_input::{
    Answer, Arrival, Core, Dest, Effect, Field, FieldEvent, FieldId, Item, Layer, LayerId, Mods,
    Native, NoKeys, Phase, Place, Slot, Stroke, Why, World,
};

type Effects = Vec<Effect<&'static str, ()>>;

const FIND: FieldId = FieldId(1);

fn at(dest: Dest<&'static str>) -> World<&'static str> {
    World {
        dest,
        reach: vec!["a", "b"],
        ..World::default()
    }
}
fn core(dest: Dest<&'static str>) -> Core<&'static str> {
    let mut core = Core::default();
    core.sync(at(dest), &mut NoKeys);
    core
}
fn with_find(mut world: World<&'static str>) -> World<&'static str> {
    world
        .layers
        .push(Layer::with_field(LayerId(1), Field::line(FIND, 64)));
    world
}
fn press(core: &mut Core<&'static str>, stroke: &Stroke) -> (Answer, Effects) {
    // The app reads this off the text view before each key.
    let down = |keys_down| Native {
        responder: true,
        keys_down,
    };
    core.observe::<()>(down(0));
    core.observe::<()>(down(1));
    core.key_down(stroke, false, &mut NoKeys)
}
/// The app made UIKit deliver what it held.
fn quiet(core: &mut Core<&'static str>) -> Effects {
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    core.tells();
    effects
}
fn letter(text: &str) -> Stroke {
    Stroke::typing(text, text)
}
fn sent(effects: &Effects) -> Vec<(&'static str, Item)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send(target, item) => Some((*target, item.clone())),
            _ => None,
        })
        .collect()
}
fn text(target: &'static str, text: &str) -> (&'static str, Item) {
    (target, Item::Text(text.into()))
}

#[test]
fn a_plain_letter_is_sent_from_its_press() {
    let mut core = core(Dest::Live("a"));
    let (answer, effects) = press(&mut core, &letter("k"));
    assert_eq!(answer, Answer::Taken);
    assert_eq!(sent(&effects), [text("a", "k")]);
}

#[test]
fn what_is_typed_during_a_switch_goes_where_it_leads() {
    let mut core = core(Dest::Live("a"));
    core.sync(at(Dest::Expected(7)), &mut NoKeys);
    assert_eq!(sent(&press(&mut core, &letter("l")).1), []);
    let answered = World {
        answers: vec![(7, "b")],
        ..at(Dest::Live("b"))
    };
    let effects = core.sync(answered, &mut NoKeys);
    assert_eq!(sent(&effects), [text("b", "l")]);
}

#[test]
fn a_failed_switch_refuses_aloud_and_sends_nothing_back() {
    let mut core = core(Dest::Live("a"));
    core.sync(at(Dest::Expected(7)), &mut NoKeys);
    press(&mut core, &letter("l"));
    let effects = core.sync(at(Dest::Live("a")), &mut NoKeys);
    assert_eq!(effects, [Effect::Refused(Why::SwitchFailed)]);
}

#[test]
fn nothing_typed_for_a_dead_connection_reaches_the_next() {
    let mut core = core(Dest::Pending("a"));
    press(&mut core, &letter("k"));
    let next = World {
        reach: Vec::new(),
        ..at(Dest::Live("other"))
    };
    let effects = core.sync(next, &mut NoKeys);
    assert_eq!(effects, [Effect::Refused(Why::TerminalGone)]);
}

#[test]
fn a_composition_stays_with_the_place_it_was_made_in() {
    let mut core = core(Dest::Live("a"));
    core.mark(None, "に", None, &mut NoKeys);
    // UIKit can still have letters for it.
    let effects = core.sync(with_find(at(Dest::Live("a"))), &mut NoKeys);
    assert_eq!(effects, [Effect::AskQuiet]);
    assert!(core.drains());
    core.mark(None, "にほ", None, &mut NoKeys);
    assert_eq!(sent(&core.quiet(&mut NoKeys)), [text("a", "にほ")]);
    // UIKit has seen the terminal's text until now, and is told to start anew.
    assert!(core.tells());
    assert_eq!(core.document().map(|field| field.text()), Some(""));
    core.mark(None, "は", None, &mut NoKeys);
    assert_eq!(core.field(FIND).map(|field| field.text()), Some("は"));
}

#[test]
fn a_held_key_is_let_go_where_it_was_pressed_and_repeats_nowhere_else() {
    let mut core = Core::default();
    let mut world = at(Dest::Live("a"));
    world.options.report_all = true;
    core.sync(world.clone(), &mut NoKeys);
    let left = Stroke::new("left", Mods::NONE);
    press(&mut core, &left);
    world.dest = Dest::Live("b");
    let effects = core.sync(world, &mut NoKeys);
    assert_eq!(
        sent(&effects),
        [("a", Item::Key(left.clone(), Phase::Release))]
    );
    let (_, effects) = core.key_down(&left, true, &mut NoKeys);
    assert_eq!(sent(&effects), []);
    // A new press counts, although no release was seen.
    let (_, effects) = press(&mut core, &left);
    assert_eq!(sent(&effects), [("b", Item::Key(left, Phase::Press))]);
}

#[test]
fn a_paste_keeps_its_turn_and_only_it_is_lost_when_it_fails() {
    let mut core = core(Dest::Live("a"));
    let (taken, _) = core.paste::<()>(1, false);
    assert!(taken);
    assert_eq!(sent(&press(&mut core, &letter("k")).1), []);
    assert_eq!(sent(&core.paste_failed(1)), [text("a", "k")]);
}

/// Control-D ends the input. The program is not to get a word before it that
/// nobody accepted.
#[test]
fn control_c_and_control_d_stop_a_composition_and_the_program() {
    for key in ["c", "d"] {
        for arrival in [Arrival::AnyTime, Arrival::NextTurn] {
            let mut world = at(Dest::Live("a"));
            world.options.arrival = arrival;
            let mut core = Core::default();
            core.sync(world, &mut NoKeys);
            core.mark(None, "か", None, &mut NoKeys);
            let stop = Stroke::new(key, Mods::CONTROL);
            let (answer, mut effects) = press(&mut core, &stop);
            assert_eq!(answer, Answer::Taken, "no edit for UIKit: {key}");
            if arrival == Arrival::AnyTime {
                // It stops the letters that are on their way as well.
                assert_eq!(effects, [Effect::AskQuiet], "{key}");
            }
            effects.extend(quiet(&mut core));
            assert_eq!(sent(&effects), [("a", Item::Key(stop, Phase::Press))]);
            assert!(!core.composing(), "{key} {arrival:?}");
        }
    }
}

/// Every other Control key edits the composition, and so do those two in a
/// field, where there is no program to stop.
#[test]
fn a_control_key_is_for_the_composition_where_it_stops_nothing() {
    for (find, key) in [(false, "e"), (true, "c"), (true, "d")] {
        let mut core = core(Dest::Live("a"));
        if find {
            core.sync(with_find(at(Dest::Live("a"))), &mut NoKeys);
        }
        core.mark(None, "か", None, &mut NoKeys);
        let (answer, effects) = press(&mut core, &Stroke::new(key, Mods::CONTROL));
        assert_eq!((answer, effects), (Answer::Pass, Vec::new()), "{key}");
        assert!(core.composing(), "{key}");
    }
}

#[test]
fn a_closing_escape_belongs_to_the_field_until_it_is_up() {
    let mut core = core(Dest::Live("a"));
    core.sync(with_find(at(Dest::Live("a"))), &mut NoKeys);
    let escape = Stroke::new("escape", Mods::NONE);
    let (_, effects) = press(&mut core, &escape);
    assert_eq!(effects, [Effect::Field(FIND, FieldEvent::Cancel)]);
    core.sync(at(Dest::Live("a")), &mut NoKeys);
    let (_, effects) = core.key_down(&escape, true, &mut NoKeys);
    assert_eq!(sent(&effects), []);
    assert_eq!(sent(&core.key_up::<()>("escape")), []);
}

#[test]
fn with_no_cursor_typing_is_refused_aloud() {
    let mut core = core(Dest::Gone);
    let (_, effects) = press(&mut core, &letter("k"));
    assert_eq!(effects, [Effect::Refused(Why::NoCursor)]);
    assert_eq!(*core.place(), Place::Nowhere);
    // And it works again as soon as there is one, without a tap.
    core.sync(at(Dest::Live("a")), &mut NoKeys);
    assert_eq!(*core.place(), Place::Terminal(Slot::Known("a")));
}

#[test]
fn a_lost_release_shows_in_the_native_view_and_is_made_up_for() {
    let mut core = Core::default();
    let mut world = at(Dest::Live("a"));
    world.options.report_all = true;
    core.sync(world, &mut NoKeys);
    let escape = Stroke::new("escape", Mods::NONE);
    press(&mut core, &escape);
    let effects: Effects = core.observe(Native {
        responder: true,
        keys_down: 0,
    });
    assert_eq!(sent(&effects), [("a", Item::Key(escape, Phase::Release))]);
}
