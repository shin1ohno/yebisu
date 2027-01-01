//! Tab that UIKit delivers as text: behind a sign in Pinyin (docs/uikit-facts.md
//! F90), or from a software keyboard that has the key.
use yebisu_input::{
    Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys, Stroke, World,
};

const NAME: FieldId = FieldId(1);
const PORT: FieldId = FieldId(2);

fn core(open: bool) -> Core<&'static str> {
    let mut form = Layer::with_field(LayerId(1), Field::line(NAME, 64));
    form.fields.push(Field::line(PORT, 64));
    let mut core = Core::default();
    core.sync::<NoKeys>(
        World {
            layers: open.then_some(form).into_iter().collect(),
            dest: Dest::Live("a"),
            reach: vec!["a"],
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

/// The word and its sign, and Tab right behind them.
fn a_word_a_sign_and_tab(core: &mut Core<&'static str>) -> Vec<Effect<&'static str, ()>> {
    core.mark(None, "你", None, &mut NoKeys);
    let mut out = core.unmark(&mut NoKeys);
    out.extend(core.insert(None, "，", &mut NoKeys));
    out.extend(core.insert(None, "\t", &mut NoKeys));
    out
}

#[test]
fn it_goes_to_the_next_field() {
    let mut core = core(true);
    let out = a_word_a_sign_and_tab(&mut core);
    assert!(!out.iter().any(|one| matches!(one, Effect::Refused(_))));
    assert_eq!(core.field(NAME).map(|text| text.text()), Some("你，"));
    core.drains();
    core.quiet::<NoKeys>(&mut NoKeys);
    core.tells();
    core.insert(None, "b", &mut NoKeys);
    assert_eq!(core.field(PORT).map(|text| text.text()), Some("b"));
}

#[test]
fn it_is_a_key_for_a_program() {
    let mut core = core(false);
    let out = a_word_a_sign_and_tab(&mut core);
    let sent: Vec<_> = out
        .into_iter()
        .filter_map(|one| match one {
            Effect::Send(_, item) => Some(item),
            _ => None,
        })
        .collect();
    let [Item::Text(word), Item::Text(sign), Item::Key(tab, _)] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!((word.as_str(), sign.as_str()), ("你", "，"));
    assert_eq!(*tab, Stroke::new("tab", Mods::NONE));
}
