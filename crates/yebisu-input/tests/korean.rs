//! Korean at a terminal, with the calls UIKit was recorded to make
//! (docs/uikit-facts.md F14, F49, F50).
use yebisu_input::{
    Answer, Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys, Stroke,
    World,
};

type Effects = Vec<Effect<&'static str, ()>>;

fn core() -> Core<&'static str> {
    let mut core = Core::default();
    core.sync(
        World {
            dest: Dest::Live("a"),
            reach: vec!["b"],
            ..World::default()
        },
        &mut NoKeys,
    );
    core.observe::<()>(Native {
        responder: true,
        keys_down: 0,
    });
    core
}

/// What a line editor shows for `effects`, typed behind `line`.
fn edit(line: &mut String, effects: Effects) {
    for effect in effects {
        match effect {
            Effect::Send(_, Item::Text(text)) => line.push_str(&text),
            Effect::Send(_, Item::Key(stroke, _)) if stroke.key == "backspace" => {
                line.pop();
            }
            Effect::Send(_, Item::Key(stroke, _)) if stroke.key == "enter" => line.push('\n'),
            _ => {}
        }
    }
}

/// `한` inserts; `<2` selects two characters before the caret and deletes
/// them.
fn uikit(core: &mut Core<&'static str>, line: &mut String, calls: &[&str]) {
    for call in calls {
        let effects = if let Some(count) = call.strip_prefix('<') {
            let count: usize = count.parse().unwrap_or(1);
            let caret = core.document().map_or(0, |text| text.selected().start);
            let range = caret.saturating_sub(count)..caret;
            core.select(range.clone());
            core.insert(Some(range), "", &mut NoKeys)
        } else {
            core.insert(None, call, &mut NoKeys)
        };
        edit(line, effects);
    }
}

fn press(core: &mut Core<&'static str>, line: &mut String, key: &str) -> Answer {
    core.observe::<()>(Native {
        responder: true,
        keys_down: 1,
    });
    let (answer, effects) = core.key_down(&Stroke::new(key, Mods::NONE), false, &mut NoKeys);
    edit(line, effects);
    answer
}

/// Return ends the word: the app makes UIKit deliver, and then it is quiet.
fn enter(core: &mut Core<&'static str>, line: &mut String) {
    press(core, line, "enter");
    assert!(core.drains());
    edit(line, core.quiet(&mut NoKeys));
    assert!(!core.composing());
}

#[test]
fn a_word_reaches_the_program_syllable_by_syllable() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["ㅎ", "<1", "하", "<1", "한"]);
    assert_eq!((line.as_str(), core.waiting()), ("", ("한", 0)));
    // The next consonant waits, and a vowel takes both back and gives two.
    uikit(&mut core, &mut line, &["ㄱ"]);
    assert_eq!((line.as_str(), core.waiting()), ("한", ("ㄱ", 1)));
    uikit(&mut core, &mut line, &["<2", "한", "그", "<1", "글"]);
    assert_eq!((line.as_str(), core.waiting()), ("한", ("글", 1)));
    enter(&mut core, &mut line);
    assert_eq!(line, "한글\n");
}

#[test]
fn a_consonant_that_moves_on_is_not_given_twice() {
    let (mut core, mut line) = (core(), String::new());
    // 간 and ㅏ make 가나.
    uikit(&mut core, &mut line, &["간", "<1", "가", "나"]);
    enter(&mut core, &mut line);
    assert_eq!(line, "가나\n");
}

#[test]
fn delete_reaches_back_into_what_the_program_has() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["안", "녕", "하", "세", "요"]);
    assert_eq!(line, "안녕하세");
    assert_eq!(press(&mut core, &mut line, "backspace"), Answer::Pass);
    // F50: UIKit takes the open syllable, then the one before.
    uikit(&mut core, &mut line, &["<1", "<1", "셍"]);
    assert_eq!((line.as_str(), core.waiting()), ("안녕하", ("셍", 3)));
    enter(&mut core, &mut line);
    assert_eq!(line, "안녕하셍\n");
}

#[test]
fn delete_without_a_waiting_syllable_is_the_programs() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["하", "세", "<1"]);
    assert_eq!((line.as_str(), core.waiting()), ("하", ("", 1)));
    assert_eq!(press(&mut core, &mut line, "backspace"), Answer::Taken);
    core.drains();
    edit(&mut line, core.quiet(&mut NoKeys));
    assert_eq!(line, "");
}

#[test]
fn a_space_ends_the_word() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["값", "이", " "]);
    assert_eq!((line.as_str(), core.composing()), ("값이 ", false));
}

#[test]
fn the_syllable_stays_with_the_terminal_it_was_typed_in() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["한", "글"]);
    let next = World {
        dest: Dest::Live("b"),
        reach: vec!["a"],
        ..World::default()
    };
    let effects = core.sync(next, &mut NoKeys);
    let to_b = |effects: &Effects| {
        let mut sends = effects.iter();
        sends.any(|effect| matches!(effect, Effect::Send("b", _)))
    };
    assert!(!to_b(&effects));
    edit(&mut line, effects);
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    assert!(!to_b(&effects));
    edit(&mut line, effects);
    assert_eq!(line, "한글");
}

#[test]
fn what_uikit_takes_back_for_good_is_deleted_with_the_next_key() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["한", "글", "<2"]);
    enter(&mut core, &mut line);
    assert_eq!(line, "\n");
}

#[test]
fn a_delete_in_what_the_program_has_does_not_wait_for_a_key() {
    let (mut core, mut line) = (core(), String::new());
    uikit(&mut core, &mut line, &["한", "글", "<1", "<1"]);
    assert_eq!(line, "한");
    assert!(!core.drains());
    edit(&mut line, core.quiet(&mut NoKeys));
    assert_eq!(line, "");
}

/// Told with the text unchanged UIKit goes on with the syllable (F10), so it
/// has to hear of the next place as well.
#[test]
fn a_syllable_that_outlived_a_tell_does_not_go_along_to_the_next_place() {
    let (mut core, mut line) = (core(), String::new());
    let field = |enabled| Field {
        enabled,
        ..Field::line(FieldId(1), 64)
    };
    let world = |field: Option<Field>| World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        layers: field
            .map(|field| Layer::with_field(LayerId(1), field))
            .into_iter()
            .collect(),
        ..World::default()
    };
    core.sync(world(Some(field(true))), &mut NoKeys);
    uikit(&mut core, &mut line, &["ㄱ"]);
    // A job holds the field, and refuses a paste. UIKit is told, for nothing.
    core.sync(world(Some(field(false))), &mut NoKeys);
    core.paste_text::<()>(FieldId(1), "x");
    let block = |core: &mut Core<&'static str>| {
        let drains = core.drains();
        core.quiet(&mut NoKeys);
        drains | core.tells()
    };
    assert!(block(&mut core));
    core.sync(world(None), &mut NoKeys);
    assert!(block(&mut core), "or it writes the syllable again");
}

/// Escape on the key band closes the field, and the window has no room for a
/// terminal beside the keyboard: no place follows.
#[test]
fn uikit_hears_of_a_field_that_closed_with_nothing_behind_it() {
    let (mut core, mut line) = (Core::default(), String::new());
    let world = |open: bool| World::<&'static str> {
        layers: open
            .then(|| Layer::with_field(LayerId(1), Field::line(FieldId(1), 64)))
            .into_iter()
            .collect(),
        ..World::default()
    };
    core.sync(world(true), &mut NoKeys);
    uikit(&mut core, &mut line, &["ㄱ"]);
    core.tap(&Stroke::new("escape", Mods::NONE), &mut NoKeys);
    core.drains();
    core.quiet(&mut NoKeys);
    core.sync(world(false), &mut NoKeys);
    assert!(core.tells(), "or a Delete writes what is left of it");
}

/// On a Mac a letter can still come once the text view gave up first
/// responder. UIKit begins a word with it, for nobody.
#[test]
fn a_syllable_that_came_after_the_view_resigned_is_not_forgotten() {
    let (mut core, mut line) = (core(), String::new());
    let world = |dest| World {
        dest,
        reach: vec!["a", "b"],
        ..World::default()
    };
    let see = |core: &mut Core<&'static str>, responder, keys_down| {
        core.observe::<()>(Native {
            responder,
            keys_down,
        });
    };
    core.sync(world(Dest::Gone), &mut NoKeys);
    see(&mut core, false, 0);
    uikit(&mut core, &mut line, &["ㄱ"]);
    // The next key is refused behind it, and then nothing is left to come.
    see(&mut core, false, 1);
    core.key_down(&Stroke::typing("x", "x"), false, &mut NoKeys);
    core.key_up::<()>("x");
    see(&mut core, false, 0);
    core.drains();
    core.quiet(&mut NoKeys);
    core.tells();
    see(&mut core, true, 0);
    core.sync(world(Dest::Live("b")), &mut NoKeys);
    core.drains();
    core.quiet(&mut NoKeys);
    assert!(core.tells(), "or it goes on with the letter at b");
}
