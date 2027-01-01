//! The app puts another text into a field while something is composed there: a
//! picked name, or what a job found. UIKit still works on the old text.
use yebisu_input::{
    Core, Document, Effect, Field, FieldId, Layer, LayerId, Mods, Native, NoKeys, Stroke, World,
};

type Effects = Vec<Effect<u8, ()>>;

const FIELD: FieldId = FieldId(1);

fn world() -> World<u8> {
    World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FIELD, 64))],
        ..World::default()
    }
}

fn down(core: &mut Core<u8>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

/// A letter for the input source, whose text is still to come.
fn typed(core: &mut Core<u8>) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>("k");
    down(core, 0);
}

/// にほ is composed in place of "old", with a keyboard.
fn composing() -> Core<u8> {
    let mut core = Core::default();
    core.sync(world(), &mut NoKeys);
    down(&mut core, 0);
    core.set_text(FIELD, "old");
    core.select(0..3);
    typed(&mut core);
    core.mark(None, "に", None, &mut NoKeys);
    typed(&mut core);
    core.mark(None, "にほ", None, &mut NoKeys);
    core
}

/// As the app does it. It asks for the block.
fn replace(core: &mut Core<u8>, text: &str) {
    core.set_text(FIELD, text);
    assert_eq!(core.sync(world(), &mut NoKeys), [Effect::AskQuiet]);
}

fn text(core: &Core<u8>) -> &str {
    core.field(FIELD).map_or("", Document::text)
}

/// What UIKit can say of the word until it knows of the new text.
fn says(core: &mut Core<u8>, what: usize) -> Effects {
    let keys = &mut NoKeys;
    match what {
        0 => Effects::new(),
        // One more letter was on its way.
        1 => core.mark(None, "にほん", None, keys),
        // It is accepted, as it is or converted.
        2 => core.unmark(keys),
        3 => core.insert(None, "にほ", keys),
        4 => core.insert(Some(0..2), "日本", keys),
        // It is marked as it is to be, and accepted.
        5 => {
            let mut out = core.mark(None, "日本", None, keys);
            out.extend(core.insert(None, "日本", keys));
            out
        }
        // It is taken back.
        _ => core.insert(Some(0..2), "", keys),
    }
}

#[test]
fn nothing_of_the_old_word_gets_into_the_new_text() {
    for what in 0..7 {
        let mut core = composing();
        replace(&mut core, "box");
        assert_eq!(text(&core), "box");
        assert!(!core.composing(), "the word is gone with the old text");
        assert!(core.drains(), "UIKit says what it has, and is told");
        let out = says(&mut core, what);
        assert_eq!(out, [], "{what}");
        assert_eq!(text(&core), "box", "{what}");
        assert_eq!(core.quiet(&mut NoKeys), []);
        assert!(core.tells(), "UIKit begins anew with the new text");
        assert_eq!((text(&core), core.composing()), ("box", false), "{what}");
        // What is typed from now on is there, behind the new text.
        typed(&mut core);
        core.mark(None, "か", None, &mut NoKeys);
        assert_eq!(text(&core), "boxか", "{what}");
        core.unmark(&mut NoKeys);
        assert_eq!(text(&core), "boxか", "{what}");
    }
}

/// UIKit can mark a word once more after it was told, as its candidates come
/// late (docs/uikit-facts.md F78).
#[test]
fn the_old_word_does_not_come_back_with_its_candidates() {
    for what in [0, 1] {
        let mut core = composing();
        replace(&mut core, "box");
        core.drains();
        says(&mut core, what);
        core.quiet(&mut NoKeys);
        core.tells();
        let word = if what == 0 { "にほ" } else { "にほん" };
        let out = core.mark(None, word, None, &mut NoKeys);
        assert_eq!(text(&core), "box", "{what}");
        assert_eq!(out, [Effect::AskQuiet], "UIKit has to be told again");
        core.drains();
        core.quiet(&mut NoKeys);
        core.tells();
        // The same word typed again is a word.
        typed(&mut core);
        core.mark(None, word, None, &mut NoKeys);
        assert_eq!(text(&core), format!("box{word}"));
    }
}

/// The word outlived a block, so nothing says any more that UIKit has text.
#[test]
fn a_word_that_was_open_for_long_is_replaced_as_well() {
    let mut core = Core::default();
    core.sync(world(), &mut NoKeys);
    down(&mut core, 0);
    // A Delete behind a Space that UIKit lost (F86): it delivers all it has,
    // and that is a letter.
    typed(&mut core);
    typed(&mut core);
    core.mark(None, "n", None, &mut NoKeys);
    down(&mut core, 1);
    core.key_down(&Stroke::new("backspace", Mods::NONE), false, &mut NoKeys);
    core.key_up::<()>("backspace");
    down(&mut core, 0);
    core.insert(Some(0..1), "", &mut NoKeys);
    assert!(core.drains());
    core.mark(None, "h", None, &mut NoKeys);
    core.quiet(&mut NoKeys);
    core.tells();
    assert_eq!((text(&core), core.composing()), ("h", true));

    replace(&mut core, "box");
    assert!(core.drains());
    core.mark(None, "ha", None, &mut NoKeys);
    core.quiet(&mut NoKeys);
    assert!(core.tells());
    assert_eq!((text(&core), core.composing()), ("box", false));
}

/// Korean is never marked. UIKit selects the open syllable, takes it back and
/// inserts a longer one, all of it in the old text.
#[test]
fn a_syllable_of_the_old_text_changes_nothing_in_the_new_one() {
    let mut core = Core::default();
    core.sync(world(), &mut NoKeys);
    down(&mut core, 0);
    core.insert(None, "하", &mut NoKeys);
    typed(&mut core);
    replace(&mut core, "box");
    assert!(core.drains());
    core.select(0..1);
    assert_eq!(core.insert(Some(0..1), "", &mut NoKeys), []);
    assert_eq!(core.insert(None, "한", &mut NoKeys), []);
    core.quiet(&mut NoKeys);
    assert!(core.tells());
    core.insert(None, "그", &mut NoKeys);
    assert_eq!(text(&core), "box그", "the caret is where the app put it");
}
