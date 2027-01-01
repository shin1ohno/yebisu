//! The same text marked again, as recorded (docs/uikit-facts.md F16, F87): new
//! candidates do it once, a Space that changes nothing three times.
use yebisu_input::{Answer, Core, Dest, Mods, Native, NoKeys, Stroke, World};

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
