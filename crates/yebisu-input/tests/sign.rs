//! A comma in Pinyin ends the word and types its sign, in several calls, while
//! more keys are on their way.
use yebisu_input::{Core, Dest, Effect, Item, Mods, Native, NoKeys, Stroke, World};

type Effects = Vec<Effect<&'static str, ()>>;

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

/// A letter or a sign, without what UIKit makes of it.
fn typed(core: &mut Core<&'static str>) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>("k");
    down(core, 0);
}

fn delete(core: &mut Core<&'static str>) -> Effects {
    down(core, 1);
    let (_, out) = core.key_down(&Stroke::new("backspace", Mods::NONE), false, &mut NoKeys);
    core.key_up::<()>("backspace");
    down(core, 0);
    out
}

/// UIKit found nothing to delete, and herdr-uikit hands the key back
/// (docs/herdr-uikit-hook.md).
fn comes_back(core: &mut Core<&'static str>) -> Vec<String> {
    let delete = Stroke::new("backspace", Mods::NONE);
    let mut all = sent(core.key_down(&delete, false, &mut NoKeys).1);
    all.extend(sent(core.key_up("backspace")));
    all
}

fn composing() -> Core<&'static str> {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync::<NoKeys>(world, &mut NoKeys);
    down(&mut core, 0);
    typed(&mut core);
    core.mark(None, "ni\u{2006}hao", None, &mut NoKeys);
    core
}

/// The word is marked as it is to be, inserted, and `sign` behind it.
fn ends(core: &mut Core<&'static str>, sign: &str) -> Vec<String> {
    let marked = |core: &Core<&'static str>| core.document().and_then(|text| text.marked());
    let range = marked(core);
    let mut out = core.mark(range, "你好", None, &mut NoKeys);
    out.extend(core.insert(marked(core), "你好", &mut NoKeys));
    if !sign.is_empty() {
        out.extend(core.insert(None, sign, &mut NoKeys));
    }
    sent(out)
}

fn block(core: &mut Core<&'static str>) -> Vec<String> {
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    core.tells();
    sent(effects)
}

#[test]
fn a_delete_behind_the_comma_takes_the_comma() {
    let mut core = composing();
    typed(&mut core);
    assert_eq!(sent(delete(&mut core)), Vec::<String>::new());
    assert_eq!(ends(&mut core, "，"), ["你好", "，"]);
    assert_eq!(comes_back(&mut core), ["backspace"]);
    assert_eq!(block(&mut core), Vec::<String>::new(), "once");
}

#[test]
fn a_letter_behind_that_delete_changes_nothing() {
    let mut core = composing();
    typed(&mut core);
    delete(&mut core);
    typed(&mut core);
    assert_eq!(ends(&mut core, "，"), ["你好", "，"]);
    assert_eq!(comes_back(&mut core), ["backspace"]);
    let out = core.mark(None, "k", None, &mut NoKeys);
    assert_eq!(sent(out), Vec::<String>::new(), "once");
    assert_eq!(core.document().map(|text| text.marked_text()), Some("k"));
}

#[test]
fn a_space_types_nothing_of_its_own() {
    let mut core = composing();
    typed(&mut core);
    delete(&mut core);
    typed(&mut core);
    assert_eq!(ends(&mut core, ""), ["你好"]);
    assert_eq!(comes_back(&mut core), ["backspace"]);
    let out = core.insert(None, "x", &mut NoKeys);
    assert_eq!(sent(out), ["x"]);
}
