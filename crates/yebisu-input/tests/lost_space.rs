//! A Space that UIKit loses in Pinyin, because letters were on their way as it
//! was pressed (docs/uikit-facts.md F86). Nobody tells the app.
use yebisu_input::{Answer, Core, Dest, Effect, Item, Mods, Native, NoKeys, Stroke, World};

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

fn at_terminal() -> Core<&'static str> {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync::<NoKeys>(world, &mut NoKeys);
    down(&mut core, 0);
    core
}

/// A key that types goes down and up. What UIKit makes of it comes later, or
/// never. The core does not know which key it is.
fn typed(core: &mut Core<&'static str>, key: &str) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>(key);
    down(core, 0);
}

fn press(core: &mut Core<&'static str>, key: &str) -> (Answer, Vec<String>) {
    down(core, 1);
    let (answer, mut out) = core.key_down(&Stroke::new(key, Mods::NONE), false, &mut NoKeys);
    out.extend(core.key_up(key));
    down(core, 0);
    (answer, sent(out))
}

/// UIKit puts `text` in place of what is marked.
fn ends(core: &mut Core<&'static str>, text: &str) -> Vec<String> {
    let marked = core.document().and_then(|document| document.marked());
    assert!(marked.is_some());
    sent(core.insert(marked, text, &mut NoKeys))
}

fn block(core: &mut Core<&'static str>) -> Vec<String> {
    core.drains();
    let effects = core.quiet(&mut NoKeys);
    core.tells();
    sent(effects)
}

/// A letter and a Space that is lost, both before anything was marked.
fn behind_a_letter() -> Core<&'static str> {
    let mut core = at_terminal();
    typed(&mut core, "n");
    typed(&mut core, "space");
    core
}

#[test]
fn a_delete_behind_it_is_no_key_for_the_program() {
    let mut core = behind_a_letter();
    let (answer, mut all) = press(&mut core, "backspace");
    assert_eq!(answer, Answer::Pass);
    all.extend(sent(core.mark(None, "n", None, &mut NoKeys)));
    all.extend(ends(&mut core, ""));
    all.extend(block(&mut core));
    assert_eq!(all, Vec::<String>::new());
}

/// The word was dropped by a touch, so the Delete finds nothing and comes back.
#[test]
fn a_delete_that_comes_back_behind_it_is_one_key() {
    let mut core = behind_a_letter();
    core.mark(None, "n", None, &mut NoKeys);
    ends(&mut core, "");
    let (answer, mut all) = press(&mut core, "backspace");
    assert_eq!(answer, Answer::Pass);
    let delete = Stroke::new("backspace", Mods::NONE);
    all.extend(sent(core.key_down(&delete, false, &mut NoKeys).1));
    all.extend(sent(core.key_up("backspace")));
    all.extend(block(&mut core));
    assert_eq!(all, ["backspace"]);
}

/// Types `words` words that a touch accepts, with a lost Space in each.
fn after(words: usize) -> Core<&'static str> {
    let mut core = at_terminal();
    for _ in 0..words {
        typed(&mut core, "n");
        typed(&mut core, "space");
        core.mark(None, "n", None, &mut NoKeys);
        assert_eq!(ends(&mut core, "你"), ["你"]);
    }
    core
}

#[test]
fn what_is_on_its_way_does_not_grow_with_every_one() {
    assert_eq!(after(100), after(1000));
}

#[test]
fn it_keeps_one_return_from_uikit_and_not_the_next() {
    let mut core = after(3);
    let mut answers = Vec::new();
    for _ in 0..2 {
        typed(&mut core, "h");
        core.mark(None, "h", None, &mut NoKeys);
        let (answer, _) = press(&mut core, "enter");
        answers.push(answer);
        if answer == Answer::Pass {
            assert_eq!(ends(&mut core, "h"), ["h"]);
        } else {
            assert_eq!(block(&mut core), ["h"]);
        }
    }
    assert_eq!(answers, [Answer::Taken, Answer::Pass]);
}

/// A Delete did its work in front of the lost Space, so that is over. UIKit
/// delivers what it has, and nothing is taken for on its way any more.
#[test]
fn after_a_delete_the_count_begins_anew() {
    let mut core = behind_a_letter();
    core.mark(None, "n", None, &mut NoKeys);
    let (answer, _) = press(&mut core, "backspace");
    assert_eq!(answer, Answer::Pass);
    let range = core.document().and_then(|text| text.marked());
    let out = core.mark(range, "", None, &mut NoKeys);
    assert!(out.contains(&Effect::AskQuiet), "{out:?}");
    assert!(core.drains(), "UIKit has to deliver");
    core.quiet::<NoKeys>(&mut NoKeys);
    core.tells();
    typed(&mut core, "h");
    core.mark(None, "h", None, &mut NoKeys);
    let (answer, _) = press(&mut core, "enter");
    assert_eq!(answer, Answer::Pass, "Return is for the composition");
}
