//! A key whose release nobody heard of is pressed again, with the keyboard
//! still attached (limit L11 of docs/input-core.md). herdr-uikit keeps a press
//! until it hears of its end, one for each key: the count of keys that are
//! down need not rise with the second press.
use yebisu_input::{Core, Dest, Effect, Item, Mods, Native, NoKeys, Options, Phase, Stroke, World};

fn terminal(report_all: bool) -> Core<&'static str> {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        options: Options {
            report_all,
            ..Options::default()
        },
        ..World::default()
    };
    core.sync(world, &mut NoKeys);
    down(&mut core, 0);
    core
}

fn down(core: &mut Core<&'static str>, keys_down: usize) -> Vec<(String, Phase)> {
    sent(core.observe(Native {
        responder: true,
        keys_down,
    }))
}

fn sent(effects: Vec<Effect<&'static str, ()>>) -> Vec<(String, Phase)> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send("a", Item::Key(stroke, phase)) => Some((stroke.key, phase)),
            _ => None,
        })
        .collect()
}

/// `count`: the keys that are down as the second press comes.
fn twice(report_all: bool, stroke: &Stroke, count: usize) -> Vec<Phase> {
    let mut core = terminal(report_all);
    let mut all = down(&mut core, 1);
    all.extend(sent(core.key_down(stroke, false, &mut NoKeys).1));
    all.extend(down(&mut core, count));
    all.extend(sent(core.key_down(stroke, false, &mut NoKeys).1));
    all.extend(sent(core.key_down(stroke, true, &mut NoKeys).1));
    all.extend(sent(core.key_up(&stroke.key)));
    all.extend(down(&mut core, count - 1));
    assert!(all.iter().all(|(key, _)| *key == stroke.key), "{all:?}");
    all.into_iter().map(|(_, phase)| phase).collect()
}

fn keys() -> [Stroke; 4] {
    [
        Stroke::new("left", Mods::NONE),
        Stroke::new("escape", Mods::NONE),
        Stroke::new("left", Mods::SHIFT),
        Stroke::new("e", Mods::CONTROL),
    ]
}

/// Else the program takes the key for held down, or for one that it never saw
/// go up.
#[test]
fn a_program_that_asks_for_releases_gets_the_lost_one_first() {
    for stroke in keys() {
        for count in [1, 2] {
            assert_eq!(
                twice(true, &stroke, count),
                [
                    Phase::Press,
                    Phase::Release,
                    Phase::Press,
                    Phase::Repeat,
                    Phase::Release,
                ],
                "{stroke:?} with {count} keys down"
            );
        }
    }
}

#[test]
fn any_other_program_gets_both_presses_and_no_release() {
    for stroke in keys() {
        for count in [1, 2] {
            assert_eq!(
                twice(false, &stroke, count),
                [Phase::Press, Phase::Press, Phase::Repeat],
                "{stroke:?} with {count} keys down"
            );
        }
    }
}
