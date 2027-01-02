//! Editing keys of a field and keys without a press of their own.
use yebisu_input::{
    Accept, Core, Dest, Document, Effect, Field, FieldEvent, FieldId, Item, Layer, LayerId, Mods,
    Native, NoKeys, Phase, Stroke, Why, World,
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
    core.toggle_latch::<()>(Mods::ALT);
    let (_, effects) = core.key_down(&Stroke::typing("x", "x"), false, &mut NoKeys);
    let stroke = Stroke {
        mods: Mods::ALT,
        ..Stroke::typing("x", "x")
    };
    assert_eq!(sent(effects), [Item::Key(stroke, Phase::Press)]);
    let (_, effects) = core.key_down(&Stroke::typing("y", "y"), false, &mut NoKeys);
    assert_eq!(sent(effects), [Item::Text("y".into())], "one key only");
}

/// Control-Space sets the mark in an editor. The key has a name, which the
/// program is sent, and no press of a keyboard says it.
#[test]
fn a_modifier_of_the_band_is_for_the_space_of_the_software_keyboard() {
    for mods in [Mods::CONTROL, Mods::ALT, Mods::CONTROL.with(Mods::SHIFT)] {
        let mut core = terminal();
        core.toggle_latch::<()>(mods);
        let effects = core.insert(None, " ", &mut NoKeys);
        let stroke = Stroke {
            mods,
            ..Stroke::typing("space", " ")
        };
        assert_eq!(sent(effects), [Item::Key(stroke, Phase::Press)]);
        assert_eq!(core.latch(), Mods::NONE, "one key only");
        let effects = core.insert(None, " ", &mut NoKeys);
        assert_eq!(sent(effects), [Item::Text(" ".into())]);
    }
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

/// A port typed with a Japanese input source on: the key types the digit, and
/// one the software keyboard composed becomes a plain digit.
#[test]
fn a_field_for_digits_composes_nothing() {
    let port = Field {
        accept: Accept::Digits,
        ..Field::line(FIELD, 5)
    };
    let mut core = Core::<u8>::default();
    core.sync(
        World {
            layers: vec![Layer::with_field(LayerId(1), port)],
            ..World::default()
        },
        &mut NoKeys,
    );
    core.observe::<()>(Native {
        responder: true,
        keys_down: 0,
    });
    assert!(!core.ime_press(false, &mut NoKeys).0);
    core.mark(None, "\u{ff18}\u{ff10}", None, &mut NoKeys);
    core.unmark(&mut NoKeys);
    let wide = core.insert(None, "\u{ff18}0", &mut NoKeys);
    assert!(wide.contains(&Effect::Field(FIELD, FieldEvent::Changed)));
    assert!(!wide.contains(&Effect::Refused(Why::FieldRefused)));
    assert_eq!(core.field(FIELD).map(Document::text), Some("8080"));
    let refused = core.insert(None, "\u{3042}", &mut NoKeys);
    assert!(refused.contains(&Effect::Refused(Why::FieldRefused)));
}

/// The app took the change for typing: a finished scan was void, and a name
/// nobody typed counted as the person's.
#[test]
fn tab_into_a_field_is_no_change_of_its_text() {
    let next = FieldId(FIELD.0 + 1);
    let mut layer = Layer::with_field(LayerId(1), Field::line(FIELD, 64));
    layer.fields.push(Field::line(next, 64));
    let mut core = Core::<u8>::default();
    core.sync(
        World {
            layers: vec![layer],
            ..World::default()
        },
        &mut NoKeys,
    );
    core.set_text(next, "name");
    for mods in [Mods::NONE, Mods::SHIFT] {
        let tab = Stroke::new("tab", mods);
        let (_, effects) = core.key_down(&tab, false, &mut NoKeys);
        core.key_up::<()>("tab");
        let told = |effect: &Effect<u8, ()>| matches!(effect, Effect::Field(..));
        assert!(!effects.iter().any(told), "{effects:?}");
        core.drains();
        core.quiet(&mut NoKeys);
        core.tells();
    }
    assert_eq!(core.place(), &yebisu_input::Place::Field(FIELD));
}
