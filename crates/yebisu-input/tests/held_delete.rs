//! A Delete that is held down goes on, and UIKit tells the app nothing of the
//! repeats. What they did is not what the next Delete did.
use yebisu_input::{Answer, Core, Dest, Effect, Mods, Native, NoKeys, Stroke, World};

fn down(core: &mut Core<&'static str>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

fn letter(core: &mut Core<&'static str>) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>("k");
    down(core, 0);
}

fn press(core: &mut Core<&'static str>, key: &str) -> Answer {
    down(core, 1);
    let (answer, _) = core.key_down(&Stroke::new(key, Mods::NONE), false, &mut NoKeys);
    core.key_up::<()>(key);
    down(core, 0);
    answer
}

fn mark(core: &mut Core<&'static str>, text: &str) {
    let range = core.document().and_then(|text| text.marked());
    core.mark(range, text, None, &mut NoKeys);
}

#[test]
fn its_repeat_takes_no_letter_from_the_count() {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync::<NoKeys>(world, &mut NoKeys);
    down(&mut core, 0);
    letter(&mut core);
    letter(&mut core);
    mark(&mut core, "k");
    mark(&mut core, "ka");
    assert_eq!(press(&mut core, "backspace"), Answer::Pass);
    mark(&mut core, "k");
    // It repeats once more, behind it come a letter, a Delete and a letter.
    letter(&mut core);
    assert_eq!(press(&mut core, "backspace"), Answer::Pass);
    letter(&mut core);
    mark(&mut core, "");
    mark(&mut core, "s");
    // One letter is still on its way, and UIKit would lose it (F74).
    down(&mut core, 1);
    let enter = Stroke::new("enter", Mods::NONE);
    let (answer, _) = core.key_down(&enter, false, &mut NoKeys);
    assert_eq!(answer, Answer::Taken, "Return waits for it");
}

/// A Korean letter takes its syllable back to write it anew. That is no Delete
/// that came too early: UIKit is not to be told, which would end the syllable.
#[test]
fn a_korean_letter_does_not_make_uikit_deliver() {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync::<NoKeys>(world, &mut NoKeys);
    down(&mut core, 0);
    letter(&mut core);
    core.insert(None, "ㄱ", &mut NoKeys);
    letter(&mut core);
    let mut out = core.insert(Some(0..1), "", &mut NoKeys);
    out.extend(core.insert(None, "가", &mut NoKeys));
    assert!(!out.contains(&Effect::AskQuiet), "{out:?}");
    core.drains();
    core.quiet::<NoKeys>(&mut NoKeys);
    assert!(!core.tells(), "the next letter belongs to the syllable");
}
