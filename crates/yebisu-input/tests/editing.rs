//! Editing keys of a field and keys without a press of their own.
use yebisu_input::{
    Core, Dest, Document, Effect, Field, FieldId, Item, Layer, LayerId, Mods, NoKeys, Phase,
    Stroke, World,
};

const FIELD: FieldId = FieldId(1);

fn terminal() -> Core<u8> {
    let mut core = Core::default();
    core.sync(
        World {
            dest: Dest::Live(7),
            ..World::default()
        },
        &mut NoKeys,
    );
    core
}

fn field(text: &str) -> Core<u8> {
    let mut core = Core::default();
    core.sync(
        World {
            layers: vec![Layer::with_field(LayerId(1), Field::line(FIELD, 64))],
            ..World::default()
        },
        &mut NoKeys,
    );
    core.set_text(FIELD, text);
    core
}

fn sent(effects: Vec<Effect<u8, ()>>) -> Vec<Item> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send(7, item) => Some(item),
            _ => None,
        })
        .collect()
}

fn selected(core: &Core<u8>) -> Option<(std::ops::Range<usize>, bool)> {
    let document = core.field(FIELD)?;
    Some((document.selected(), document.reversed()))
}

#[test]
fn a_band_key_that_may_be_an_accent_types_its_character() {
    let mut core = terminal();
    let effects = core.tap(&Stroke::typing("~", "~"), &mut NoKeys);
    assert_eq!(sent(effects), [Item::Text("~".into())]);
    assert!(core.is_idle(), "nothing waits for UIKit");
}

#[test]
fn alt_latched_on_the_band_is_alt_for_a_key_of_a_keyboard() {
    let mut core = terminal();
    core.toggle_latch(Mods::ALT);
    let (_, effects) = core.key_down(&Stroke::typing("x", "x"), false, &mut NoKeys);
    let stroke = Stroke {
        mods: Mods::ALT,
        ..Stroke::typing("x", "x")
    };
    assert_eq!(sent(effects), [Item::Key(stroke, Phase::Press)]);
    let (_, effects) = core.key_down(&Stroke::typing("y", "y"), false, &mut NoKeys);
    assert_eq!(sent(effects), [Item::Text("y".into())], "one key only");
}

#[test]
fn shift_and_the_arrows_grow_and_shrink_a_selection_from_where_it_began() {
    let mut core = field("abcd");
    let mut press = |key: &str, mods: Mods| {
        core.key_down(&Stroke::new(key, mods), false, &mut NoKeys);
        core.key_up::<()>(key);
        selected(&core)
    };
    press("left", Mods::NONE);
    assert_eq!(press("left", Mods::SHIFT), Some((2..3, true)));
    assert_eq!(press("left", Mods::SHIFT), Some((1..3, true)));
    assert_eq!(press("right", Mods::SHIFT), Some((2..3, true)));
    assert_eq!(press("right", Mods::SHIFT), Some((3..3, false)));
    assert_eq!(press("right", Mods::SHIFT), Some((3..4, false)));
}

#[test]
fn a_word_is_found_around_the_caret() {
    let document = Document::with_text("ls かな  x");
    assert_eq!(document.word_at(1), 0..2);
    assert_eq!(document.word_at(4), 3..5);
    assert_eq!(document.word_at(6), 6..7, "a blank alone");
    assert_eq!(document.word_at(8), 7..8);
}

#[test]
fn a_paste_is_held_until_it_is_ready_or_given_up() {
    let mut core = terminal();
    let (taken, _) = core.paste::<()>(3, false);
    assert!(taken && core.holds_paste(3));
    assert_eq!(sent(core.paste_ready(3)), [Item::Paste(3)]);
    assert!(!core.holds_paste(3));
}
