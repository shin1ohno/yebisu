//! The same text marked again, as recorded (docs/uikit-facts.md F16, F87): new
//! candidates do it once, a Space that changes nothing three times.
use yebisu_input::{Answer, Core, Dest, Effect, Item, Mods, Native, NoKeys, Stroke, World};

fn down(core: &mut Core<&'static str>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

/// A letter or Space, without what UIKit makes of it.
fn typed(core: &mut Core<&'static str>) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>("k");
    down(core, 0);
}

fn mark(core: &mut Core<&'static str>, text: &str) {
    let range = core.document().and_then(|text| text.marked());
    core.mark(range, text, None, &mut NoKeys);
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
    mark(&mut core, "日本");
    core
}

/// Whether UIKit gets this Return: it has delivered all that was typed.
fn uikit_gets_return(core: &mut Core<&'static str>) -> bool {
    down(core, 1);
    let enter = Stroke::new("enter", Mods::NONE);
    core.key_down(&enter, false, &mut NoKeys).0 == Answer::Pass
}

#[test]
fn new_candidates_are_not_the_text_of_a_letter() {
    let mut core = composing();
    mark(&mut core, "日本");
    assert!(uikit_gets_return(&mut core), "nothing is on its way");
    for _ in 0..2 {
        let mut core = composing();
        typed(&mut core);
        mark(&mut core, "日本");
        assert!(!uikit_gets_return(&mut core), "UIKit would lose the letter");
    }
}

#[test]
fn a_space_that_changes_nothing_is_over_after_three_marks() {
    let mut core = composing();
    typed(&mut core);
    (0..3).for_each(|_| mark(&mut core, "日本"));
    assert!(uikit_gets_return(&mut core));
}

#[test]
fn a_letter_behind_such_a_space_is_still_on_its_way() {
    let mut core = composing();
    typed(&mut core);
    typed(&mut core);
    (0..3).for_each(|_| mark(&mut core, "日本"));
    assert!(!uikit_gets_return(&mut core));
}

/// Return and Escape that wait for text end the composition in the core.
fn ended_by(key: &str, marks: &[&str]) -> Vec<Effect<&'static str, ()>> {
    let mut core = composing();
    mark(&mut core, "");
    marks.iter().for_each(|_| typed(&mut core));
    down(&mut core, 1);
    let key = Stroke::new(key, Mods::NONE);
    let (answer, _) = core.key_down(&key, false, &mut NoKeys);
    assert_eq!(answer, Answer::Taken, "text is on its way");
    assert!(core.drains());
    marks.iter().for_each(|text| mark(&mut core, text));
    let mut effects = core.quiet(&mut NoKeys);
    effects.retain(|effect| matches!(effect, Effect::Send(..)));
    effects
}

/// Escape commits in Zhuyin, and there alone (F20).
#[test]
fn escape_commits_what_a_space_made_of_zhuyin() {
    let sent = |text: &str| vec![Effect::Send("a", Item::Text(text.into()))];
    assert_eq!(ended_by("escape", &["ㄋ", "你"]), sent("你"));
    assert_eq!(ended_by("escape", &["に", "日"]), []);
    assert_eq!(ended_by("enter", &["に", "日"]), sent("日"));
}

/// A letter taken back on glass and typed again is a new one, and no rest of a
/// word that UIKit accepted in parts.
#[test]
fn a_latch_takes_the_letter_that_a_delete_took_back() {
    let mut core = composing();
    mark(&mut core, "にh");
    mark(&mut core, "に");
    core.toggle_latch::<()>(Mods::CONTROL);
    assert!(core.drains());
    core.quiet(&mut NoKeys);
    core.tells();
    let effects = core.mark(None, "h", None, &mut NoKeys);
    let is_key = |effect: &Effect<_, _>| match effect {
        Effect::Send("a", Item::Key(stroke, _)) => stroke.mods.only(Mods::CONTROL),
        _ => false,
    };
    assert!(effects.iter().any(is_key), "{effects:?}");
}
