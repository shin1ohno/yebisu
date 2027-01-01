//! The app's shortcuts while their key is held: the text grows step by step
//! with Command-=, and Find opens once with Command-F.
use yebisu_input::{
    Answer, Core, Dest, Effect, Field, FieldId, Keymap, Layer, LayerId, Mods, Native, Route,
    Stroke, Where, World,
};

const FIELD: FieldId = FieldId(1);

/// Command with any key is a shortcut, and that of `=` repeats.
struct Keys;

impl Keymap for Keys {
    type Command = String;
    fn route(&mut self, _: Where, stroke: &Stroke) -> Route<String> {
        if stroke.mods.only(Mods::COMMAND) {
            Route::Run(stroke.key.clone())
        } else {
            Route::Type
        }
    }
    fn repeats(&self, stroke: &Stroke) -> bool {
        stroke.key == "="
    }
}

fn world(find: bool) -> World<u8> {
    let field = Layer::with_field(LayerId(1), Field::line(FIELD, 64));
    World {
        layers: find.then_some(field).into_iter().collect(),
        dest: Dest::Live(7),
        ..World::default()
    }
}

fn down(core: &mut Core<u8>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

/// Presses `name` with Command, or says that it is held: what runs.
fn command(core: &mut Core<u8>, name: &str, repeat: bool) -> Vec<String> {
    down(core, 1);
    let stroke = Stroke::new(name, Mods::COMMAND);
    let (answer, out) = core.key_down(&stroke, repeat, &mut Keys);
    assert_eq!(answer, Answer::Taken);
    runs(out)
}

fn runs(out: Vec<Effect<u8, String>>) -> Vec<String> {
    out.into_iter()
        .filter_map(|effect| match effect {
            Effect::Run(command, _) => Some(command),
            Effect::AskQuiet => None,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_held_key_repeats_the_shortcut_that_may_repeat_and_no_other() {
    for find in [false, true] {
        for (name, again) in [("=", true), ("f", false)] {
            let mut core = Core::default();
            core.sync(world(find), &mut Keys);
            assert_eq!(command(&mut core, name, false), [name]);
            for _ in 0..3 {
                let ran = command(&mut core, name, true);
                assert_eq!(!ran.is_empty(), again, "{name} in a field: {find}");
                assert!(ran.len() <= 1, "one step for each repeat");
            }
            // A repeat that comes late, after the key is up.
            core.key_up::<()>(name);
            assert_eq!(command(&mut core, name, true), Vec::<String>::new());
            // And the next press counts.
            core.key_up::<()>(name);
            down(&mut core, 0);
            assert_eq!(command(&mut core, name, false), [name]);
        }
    }
}

/// The key that waited for the end of a word repeated meanwhile.
#[test]
fn a_shortcut_that_waited_repeats_as_well() {
    for (name, again) in [("=", true), ("f", false)] {
        let mut core = Core::default();
        core.sync(world(false), &mut Keys);
        core.mark(None, "か", None, &mut Keys);
        assert_eq!(command(&mut core, name, false), Vec::<String>::new());
        assert_eq!(command(&mut core, name, true), Vec::<String>::new());
        assert!(core.drains());
        let out = core.quiet(&mut Keys);
        core.tells();
        let ran = out
            .iter()
            .filter(|one| matches!(one, Effect::Run(..)))
            .count();
        assert_eq!(ran, 1 + usize::from(again), "{name}");
        // It is still down.
        let more = command(&mut core, name, true);
        assert_eq!(more.len(), usize::from(again), "{name}");
    }
}

/// It opened something. What is there now has not seen this key go down.
#[test]
fn a_shortcut_repeats_only_where_it_was_pressed() {
    let mut core = Core::default();
    core.sync(world(false), &mut Keys);
    assert_eq!(command(&mut core, "=", false), ["="]);
    core.sync(world(true), &mut Keys);
    assert_eq!(command(&mut core, "=", true), Vec::<String>::new());
}
