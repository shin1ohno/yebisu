//! A Delete that UIKit was given for a composition and that finds nothing to
//! delete by then: herdr-uikit gives it back as a key (docs/herdr-uikit-hook.md).
use yebisu_input::{
    Answer, Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys, Stroke,
    World,
};

type Effects = Vec<Effect<&'static str, ()>>;
const FIND: FieldId = FieldId(1);

fn sent(effects: Effects) -> Vec<String> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send(_, Item::Text(text)) => Some(text),
            Effect::Send(_, Item::Key(stroke, _)) => Some(stroke.key),
            _ => None,
        })
        .collect()
}

fn down(core: &mut Core<&'static str>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

/// か is composed, at the terminal or in Find.
fn composing(find: bool) -> Core<&'static str> {
    let mut core = Core::default();
    let field = Layer::with_field(LayerId(1), Field::line(FIND, 64));
    let world = World {
        layers: find.then_some(field).into_iter().collect(),
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync::<NoKeys>(world, &mut NoKeys);
    down(&mut core, 0);
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(&mut core, 1);
    core.mark(None, "か", None, &mut NoKeys);
    core.key_up::<()>("k");
    down(&mut core, 0);
    core
}

fn backspace() -> Stroke {
    Stroke::new("backspace", Mods::NONE)
}

/// The key goes down and UIKit gets it.
fn press(core: &mut Core<&'static str>) -> Vec<String> {
    down(core, 1);
    let (answer, out) = core.key_down(&backspace(), false, &mut NoKeys);
    assert_eq!(answer, Answer::Pass);
    sent(out)
}

fn lift(core: &mut Core<&'static str>) -> Vec<String> {
    let out = core.key_up("backspace");
    down(core, 0);
    sent(out)
}

/// UIKit acts on a Delete.
fn delete(core: &mut Core<&'static str>) -> Vec<String> {
    let marked = core.document().and_then(|text| text.marked());
    if marked.is_some() {
        return sent(core.insert(marked, "", &mut NoKeys));
    }
    let mut out = core.key_down(&backspace(), false, &mut NoKeys).1;
    out.extend(core.key_up("backspace"));
    sent(out)
}

fn block(core: &mut Core<&'static str>) -> Vec<String> {
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    core.tells();
    sent(effects)
}

#[test]
fn the_second_of_two_deletes_is_a_key_once() {
    let mut core = composing(false);
    let mut all = press(&mut core);
    all.extend(lift(&mut core));
    all.extend(press(&mut core));
    all.extend(lift(&mut core));
    all.extend(delete(&mut core));
    all.extend(delete(&mut core));
    all.extend(block(&mut core));
    assert_eq!(all, ["backspace"]);
}

#[test]
fn a_held_delete_goes_on_behind_the_composition() {
    let mut core = composing(false);
    let mut all = press(&mut core);
    for _ in 0..4 {
        all.extend(delete(&mut core));
    }
    all.extend(lift(&mut core));
    all.extend(block(&mut core));
    assert_eq!(all, ["backspace"; 3]);
}

/// The field's own text before the composition is the core's to delete.
#[test]
fn in_a_field_it_deletes_what_is_there() {
    let mut core = composing(true);
    let text = |core: &Core<&'static str>| core.field(FIND).map(|one| one.text().to_owned());
    press(&mut core);
    assert_eq!(delete(&mut core), Vec::<String>::new());
    assert_eq!(text(&core).as_deref(), Some(""));
    assert_eq!(delete(&mut core), Vec::<String>::new());
    lift(&mut core);
    assert_eq!(block(&mut core), Vec::<String>::new());
    assert!(core.ime_press(false, &mut NoKeys).0);
    core.mark(None, "い", None, &mut NoKeys);
    assert_eq!(text(&core).as_deref(), Some("い"));
}
