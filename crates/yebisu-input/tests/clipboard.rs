//! Copy, Cut and Paste. A paste that a menu or a button asks for comes while
//! something is composed as well, and the core hears of it without a key.
use yebisu_input::{
    Core, Dest, Document, Effect, Field, FieldEvent, FieldId, Item, Layer, LayerId, Mods, Native,
    NoKeys, Stroke, World,
};

type Effects = Vec<Effect<&'static str, ()>>;

const FIELD: FieldId = FieldId(1);

fn down(core: &mut Core<&'static str>, keys_down: usize) {
    core.observe::<()>(Native {
        responder: true,
        keys_down,
    });
}

fn terminal() -> Core<&'static str> {
    let mut core = Core::default();
    let world = World {
        dest: Dest::Live("a"),
        reach: vec!["a"],
        ..World::default()
    };
    core.sync(world, &mut NoKeys);
    down(&mut core, 0);
    core
}

/// A field with `text` in it, which a job can hold.
fn field(text: &str, enabled: bool) -> Core<&'static str> {
    let mut core = Core::default();
    let field = Field {
        enabled,
        ..Field::line(FIELD, 64)
    };
    let world = World {
        layers: vec![Layer::with_field(LayerId(1), field)],
        ..World::default()
    };
    core.sync(world, &mut NoKeys);
    down(&mut core, 0);
    core.set_text(FIELD, text);
    core
}

fn text<'c>(core: &'c Core<&'static str>) -> &'c str {
    core.field(FIELD).map_or("", Document::text)
}
fn selected<'c>(core: &'c Core<&'static str>) -> Option<&'c str> {
    core.field(FIELD).and_then(Document::selected_text)
}

fn key(core: &mut Core<&'static str>, stroke: &Stroke) -> Effects {
    down(core, 1);
    let (_, mut out) = core.key_down(stroke, false, &mut NoKeys);
    out.extend(core.key_up(&stroke.key));
    down(core, 0);
    out
}
fn command(core: &mut Core<&'static str>, name: &str) -> Effects {
    key(core, &Stroke::new(name, Mods::COMMAND))
}

/// A letter for the input source, whose text is still to come.
fn typed(core: &mut Core<&'static str>) {
    assert!(core.ime_press(false, &mut NoKeys).0);
    down(core, 1);
    core.key_up::<()>("k");
    down(core, 0);
}

/// The app's block. Before it UIKit is told and does `delivers`.
fn block(
    core: &mut Core<&'static str>,
    delivers: impl FnOnce(&mut Core<&'static str>) -> Effects,
) -> Effects {
    let mut out = Effects::new();
    if core.drains() {
        out.extend(delivers(core));
    }
    out.extend(core.quiet(&mut NoKeys));
    core.tells();
    out
}
fn nothing(_: &mut Core<&'static str>) -> Effects {
    Effects::new()
}

/// What the program got: text, keys by name, and pastes.
fn sent(effects: Effects) -> Vec<String> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Send(_, Item::Text(text)) => Some(text),
            Effect::Send(_, Item::Key(stroke, _)) => Some(format!("<{}>", stroke.key)),
            Effect::Send(_, Item::Paste(id)) => Some(format!("<paste {id}>")),
            _ => None,
        })
        .collect()
}

#[test]
fn copy_leaves_the_text_and_its_selection() {
    for enabled in [true, false] {
        let mut core = field("box.example", enabled);
        core.select(4..11);
        let out = command(&mut core, "c");
        assert_eq!(out, [Effect::Copy("example".into())]);
        assert_eq!(text(&core), "box.example");
        assert_eq!(selected(&core), Some("example"), "to copy it again");
    }
}

#[test]
fn cut_takes_the_text_out_unless_a_job_reads_it() {
    for (enabled, left) in [(true, "box."), (false, "box.example")] {
        let mut core = field("box.example", enabled);
        core.select(4..11);
        let out = command(&mut core, "x");
        assert_eq!(out[0], Effect::Copy("example".into()));
        let changed = out.contains(&Effect::Field(FIELD, FieldEvent::Changed));
        assert_eq!((text(&core), changed), (left, enabled));
    }
}

/// The clipboard keeps what it has.
#[test]
fn copy_and_cut_without_a_selection_do_nothing() {
    for name in ["c", "x"] {
        let mut core = field("box.example", true);
        assert_eq!(command(&mut core, name), []);
        assert_eq!(text(&core), "box.example");
    }
}

/// The word stays as it is shown and the paste is behind it, whether a key or
/// a menu asked for it.
#[test]
fn a_paste_into_a_field_ends_the_word_and_goes_behind_it() {
    for by_key in [false, true] {
        let mut core = field("to ", true);
        core.mark(None, "にほん", None, &mut NoKeys);
        let asked = if by_key {
            command(&mut core, "v")
        } else {
            core.paste_text(FIELD, "x.example")
        };
        assert_eq!(asked, [Effect::AskQuiet], "UIKit works on the word");
        assert_eq!(text(&core), "to にほん");
        assert!(core.drains());
        let out = core.quiet(&mut NoKeys);
        if by_key {
            assert!(out.contains(&Effect::Field(FIELD, FieldEvent::Paste)));
            core.paste_text::<()>(FIELD, "x.example");
        }
        assert!(core.tells(), "the word is over for UIKit as well");
        assert_eq!(text(&core), "to にほんx.example", "by key: {by_key}");
        assert!(!core.composing());
        // The next word begins behind it.
        core.mark(None, "か", None, &mut NoKeys);
        assert_eq!(text(&core), "to にほんx.exampleか");
    }
}

/// A letter of the word is on its way as the menu is tapped: the second one,
/// or the first, and then no word is shown yet.
#[test]
fn a_paste_into_a_field_waits_for_the_letters_before_it() {
    for shown in [true, false] {
        let mut core = field("to ", true);
        if shown {
            typed(&mut core);
            core.mark(None, "に", None, &mut NoKeys);
        }
        typed(&mut core);
        core.paste_text::<()>(FIELD, "x.example");
        let word = if shown { "にほ" } else { "ほ" };
        block(&mut core, |core| core.mark(None, word, None, &mut NoKeys));
        assert_eq!(text(&core), format!("to {word}x.example"));
    }
}

/// No text in the clipboard, or a picture that cannot be read. The app finds
/// that out at once, or while the next keys are typed.
#[test]
fn a_paste_that_fails_in_a_composition_holds_nothing_back() {
    let enter = Stroke::new("enter", Mods::NONE);
    // At once: the word goes on and is accepted.
    let mut core = terminal();
    core.mark(None, "にほ", None, &mut NoKeys);
    assert!(core.paste::<()>(1, false).0);
    assert!(core.holds_paste(1));
    core.paste_failed::<()>(1);
    assert!(!core.holds_paste(1), "the app can forget it");
    let mut out = block(&mut core, nothing);
    core.mark(None, "にほん", None, &mut NoKeys);
    out.extend(core.unmark(&mut NoKeys));
    out.extend(key(&mut core, &enter));
    out.extend(block(&mut core, nothing));
    assert_eq!(sent(out), ["にほん", "<enter>"]);

    // A key is pressed behind it, before or after the block.
    for late in [false, true] {
        let mut core = terminal();
        core.mark(None, "にほ", None, &mut NoKeys);
        let (_, mut out) = core.paste(1, false);
        if late {
            out.extend(block(&mut core, nothing));
        }
        out.extend(key(&mut core, &Stroke::typing("x", "x")));
        let before: &[&str] = if late { &["にほ"] } else { &[] };
        assert_eq!(sent(out), before, "the paste is not ready");
        let mut out = core.paste_failed(1);
        out.extend(block(&mut core, nothing));
        out.extend(key(&mut core, &enter));
        let mut all = sent(out);
        all.splice(0..0, before.iter().map(|text| (*text).to_owned()));
        assert_eq!(all, ["にほ", "x", "<enter>"], "late: {late}");
        assert!(core.is_idle());
    }
}

/// UIKit ended the word as the text view lost the keyboard, and it waited here
/// for the paste behind it. No key comes that would take it along.
#[test]
fn a_word_that_is_over_goes_out_when_the_paste_behind_it_fails() {
    // The app can see that the keyboard is lost before or after UIKit says so,
    // and the keyboard can be back.
    for looks in [[true, false], [false, false], [true, true]] {
        let mut core = terminal();
        core.mark(None, "にほ", None, &mut NoKeys);
        let (_, mut out) = core.paste(1, false);
        let [late, back] = looks;
        let look = |core: &mut Core<&'static str>, responder| {
            core.observe(Native {
                responder,
                keys_down: 0,
            })
        };
        out.extend(look(&mut core, late));
        let marked = core.document().and_then(Document::marked);
        out.extend(core.insert(marked, "にほ", &mut NoKeys));
        out.extend(look(&mut core, false));
        out.extend(look(&mut core, back));
        out.extend(core.paste_failed(1));
        out.extend(block(&mut core, nothing));
        assert_eq!(sent(out), ["にほ"], "late, back: {looks:?}");
        assert!(!core.composing() && core.is_idle());
    }
}

/// The app has the clipboard's text before the word is over.
#[test]
fn a_paste_that_is_ready_in_a_composition_goes_behind_the_word() {
    let mut core = terminal();
    core.mark(None, "にほ", None, &mut NoKeys);
    let (_, mut out) = core.paste(1, false);
    out.extend(core.paste_ready(1));
    out.extend(key(&mut core, &Stroke::new("enter", Mods::NONE)));
    assert_eq!(sent(out), Vec::<String>::new(), "UIKit works on the word");
    let out = block(&mut core, nothing);
    assert_eq!(sent(out), ["にほ", "<paste 1>", "<enter>"]);
}
