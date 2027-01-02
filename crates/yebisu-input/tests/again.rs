//! A word that UIKit marks once more after it was committed, as recorded
//! (docs/uikit-facts.md F78): its candidates come late.
use yebisu_input::{
    Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys, Stroke, World,
};

const FIND: FieldId = FieldId(1);

fn world(find: bool) -> World<&'static str> {
    let field = Layer::with_field(LayerId(1), Field::line(FIND, 64));
    World {
        layers: find.then_some(field).into_iter().collect(),
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    }
}

fn sent(effects: Vec<Effect<&'static str, ()>>) -> Vec<String> {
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

/// Types `text` as one key of an input source.
fn compose(core: &mut Core<&'static str>, text: &str) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.mark(None, text, None, &mut NoKeys);
    core.key_up::<()>("s");
    down(core, 0);
}

fn block(core: &mut Core<&'static str>) -> Vec<String> {
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    core.tells();
    sent(effects)
}

#[test]
fn it_does_not_come_back_in_another_place() {
    let mut core = Core::default();
    core.sync(world(false), &mut NoKeys);
    compose(&mut core, "さし");
    core.sync(world(true), &mut NoKeys);
    assert_eq!(block(&mut core), ["さし"]);
    let effects = core.mark(None, "さし", None, &mut NoKeys);
    assert_eq!(effects, [Effect::AskQuiet], "UIKit has to be told again");
    assert!(core.drains());
    core.quiet::<NoKeys>(&mut NoKeys);
    assert!(core.tells());
    assert_eq!(core.field(FIND).map(|query| query.text()), Some(""));
    // The same word typed again is a word.
    compose(&mut core, "さし");
    assert_eq!(core.field(FIND).map(|query| query.text()), Some("さし"));
}

#[test]
fn a_word_that_return_accepted_is_not_there_twice() {
    let mut core = Core::default();
    core.sync(world(false), &mut NoKeys);
    compose(&mut core, "さし");
    let enter = Stroke::new("enter", Mods::NONE);
    down(&mut core, 1);
    core.key_down(&enter, false, &mut NoKeys);
    let marked = core.document().and_then(|text| text.marked());
    let effects = core.insert(marked, "さし", &mut NoKeys);
    assert_eq!(sent(effects), ["さし"]);
    core.mark(None, "さし", None, &mut NoKeys);
    assert!(!core.composing());
    assert_eq!(block(&mut core), Vec::<String>::new());
}

/// On a software keyboard one touch can type a whole word again.
#[test]
fn a_word_typed_twice_by_touch_is_there_twice() {
    let mut core = Core::default();
    core.sync(world(false), &mut NoKeys);
    for _ in 0..2 {
        core.mark(None, "さ", None, &mut NoKeys);
        let marked = core.document().and_then(|text| text.marked());
        let effects = core.insert(marked, "さ", &mut NoKeys);
        assert_eq!(sent(effects), ["さ"]);
    }
}

/// A field whose text a job reads keeps what is marked there, or refuses what
/// comes later. UIKit marks that once more when the field listens again.
#[test]
fn a_word_that_a_job_ended_does_not_come_back() {
    for late in [false, true] {
        let mut core = Core::default();
        let show = |core: &mut Core<&'static str>, enabled| {
            let mut world = world(true);
            world.layers[0].fields[0].enabled = enabled;
            core.sync::<NoKeys>(world, &mut NoKeys)
        };
        show(&mut core, true);
        assert!(core.ime_press(false, &mut NoKeys).0);
        down(&mut core, 1);
        if late {
            show(&mut core, false);
        }
        core.mark(None, "さ", None, &mut NoKeys);
        core.key_up::<()>("s");
        down(&mut core, 0);
        show(&mut core, false);
        block(&mut core);
        show(&mut core, true);
        block(&mut core);
        let shown = |core: &Core<&'static str>| core.field(FIND).map(|one| one.text().to_owned());
        let before = shown(&core);
        assert_eq!(before.as_deref(), Some(if late { "" } else { "さ" }));
        core.mark(None, "さ", None, &mut NoKeys);
        assert_eq!(shown(&core), before, "late: {late}");
    }
}

#[test]
fn the_rest_of_a_word_is_not_an_earlier_word() {
    let mut core = Core::default();
    core.sync(world(true), &mut NoKeys);
    compose(&mut core, "か");
    // The field closes, so UIKit can mark its word once more.
    core.sync(world(false), &mut NoKeys);
    block(&mut core);
    assert_eq!(core.last_word(), "か");
    // A touch begins the next word, and a key goes on with it.
    core.mark(None, "さ", None, &mut NoKeys);
    down(&mut core, 1);
    core.key_down(&Stroke::typing("k", "k"), false, &mut NoKeys);
    let marked = core.document().and_then(|text| text.marked());
    core.mark(marked, "さか", None, &mut NoKeys);
    assert_eq!(core.last_word(), "", "a key came since");
    // UIKit accepts a part: it inserts that, and marks the rest again (F21).
    core.insert(None, "さ", &mut NoKeys);
    core.mark(None, "か", None, &mut NoKeys);
    let shown = core.document().map(|text| text.marked_text());
    assert_eq!(shown, Some("か"));
}
