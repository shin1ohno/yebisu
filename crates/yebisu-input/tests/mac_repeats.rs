//! A key on a Mac whose place was left while it is held. UIKit types a key
//! that may be a dead one, and works on a Delete in a composition, and goes on
//! doing so for as long as the key is down.
use yebisu_input::{
    Answer, Arrival, Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native,
    NoKeys, Options, Phase, Stroke, World,
};

type Effects = Vec<Effect<&'static str, ()>>;

fn terminal(name: &'static str) -> World<&'static str> {
    World {
        dest: Dest::Live(name),
        reach: vec!["a", "b"],
        options: Options {
            arrival: Arrival::NextTurn,
            ..Options::default()
        },
        ..World::default()
    }
}

/// What the programs got, with the terminal's name in front.
fn sent(effects: Effects) -> Vec<String> {
    let name = |item| match item {
        Item::Text(text) => Some(text),
        Item::Key(stroke, Phase::Press | Phase::Repeat) => Some(stroke.key),
        _ => None,
    };
    let sent = effects.into_iter().filter_map(|effect| match effect {
        Effect::Send(to, item) => name(item).map(|item| format!("{to}:{item}")),
        _ => None,
    });
    sent.collect()
}

struct Mac(Core<&'static str>);

impl Mac {
    fn new() -> Self {
        let mut core = Core::default();
        core.sync::<NoKeys>(terminal("a"), &mut NoKeys);
        let mut mac = Self(core);
        mac.keys(0);
        mac
    }

    fn keys(&mut self, keys_down: usize) {
        self.0.observe::<()>(Native {
            responder: true,
            keys_down,
        });
    }

    fn go(&mut self, name: &'static str) -> Vec<String> {
        sent(self.0.sync(terminal(name), &mut NoKeys))
    }

    /// The only key goes down, and UIKit gets it.
    fn press(&mut self, key: &str, text: Option<&str>) {
        self.keys(1);
        let mut stroke = Stroke::new(key, Mods::NONE);
        stroke.text = text.map(Into::into);
        let (answer, out) = self.0.key_down(&stroke, false, &mut NoKeys);
        assert_eq!((answer, sent(out)), (Answer::Pass, Vec::new()));
    }

    fn insert(&mut self, text: &str) -> Vec<String> {
        sent(self.0.insert(None, text, &mut NoKeys))
    }

    /// UIKit gives a Delete back that finds nothing.
    fn finds_nothing(&mut self) -> Vec<String> {
        let delete = Stroke::new("backspace", Mods::NONE);
        let mut out = self.0.key_down(&delete, false, &mut NoKeys).1;
        out.extend(self.0.key_up("backspace"));
        sent(out)
    }

    fn block(&mut self) -> Vec<String> {
        self.0.drains();
        let out = self.0.quiet(&mut NoKeys);
        self.0.tells();
        sent(out)
    }
}

const NOTHING: [&str; 0] = [];

#[test]
fn a_quote_goes_on_nowhere_else() {
    let mut mac = Mac::new();
    mac.press("'", Some("'"));
    assert_eq!(mac.go("b"), NOTHING);
    assert_eq!(mac.insert("'"), ["a:'"], "it was typed there");
    assert_eq!(mac.insert("'"), NOTHING, "it repeats");
}

/// UIKit marks it by now, as the input source was changed, and takes the next
/// key for that unless it is told.
#[test]
fn what_it_marks_there_is_over_for_uikit_as_well() {
    let mut mac = Mac::new();
    mac.press("'", Some("'"));
    mac.go("b");
    assert_eq!(mac.insert("'"), ["a:'"]);
    mac.block();
    let effects = mac.0.mark(None, "'", None, &mut NoKeys);
    assert!(effects.contains(&Effect::AskQuiet), "{effects:?}");
    assert!(mac.0.drains() | mac.0.tells());
}

#[test]
fn a_held_delete_takes_nothing_in_the_next_place() {
    let mut mac = Mac::new();
    assert!(mac.0.ime_press(false, &mut NoKeys).0);
    mac.keys(1);
    mac.0.mark(None, "か", None, &mut NoKeys);
    mac.0.key_up::<()>("k");
    mac.keys(0);
    mac.press("backspace", None);
    let marked = mac.0.document().and_then(|text| text.marked());
    assert_eq!(sent(mac.0.insert(marked, "", &mut NoKeys)), NOTHING);
    assert_eq!(mac.finds_nothing(), NOTHING);
    assert_eq!(mac.block(), ["a:backspace"], "it repeats here");
    mac.go("b");
    assert_eq!(mac.finds_nothing(), NOTHING);
    assert_eq!(mac.block(), NOTHING);
}

/// A letter behind a dead key is no word of the input source, and the one that
/// was typed before it is over.
#[test]
fn a_letter_behind_a_dead_key_repeats_once_the_source_composes() {
    let mut mac = Mac::new();
    assert!(mac.0.ime_press(false, &mut NoKeys).0);
    mac.keys(1);
    mac.0.mark(None, "k", None, &mut NoKeys);
    mac.0.key_up::<()>("k");
    mac.keys(0);
    assert_eq!(mac.go("b"), NOTHING);
    assert_eq!(mac.block(), ["a:k"]);
    mac.press("^", None);
    mac.keys(2);
    let letter = Stroke::typing("k", "k");
    assert_eq!(mac.0.key_down(&letter, false, &mut NoKeys).0, Answer::Pass);
    assert_eq!(mac.insert("^k"), ["b:^k"]);
    mac.0.mark(None, "k", None, &mut NoKeys);
    assert!(mac.0.composing(), "UIKit repeats it as a word");
}

/// A letter is still held that was typed in a field that closed by now. The
/// next key ends its repeats, so what UIKit does then is for the field here.
#[test]
fn a_delete_works_where_the_place_of_a_held_korean_letter_was_left() {
    let find = Layer::with_field(LayerId(1), Field::line(FieldId(1), 64));
    let name = Layer::with_field(LayerId(2), Field::line(FieldId(2), 64));
    let world = |layers| World {
        layers,
        ..terminal("a")
    };
    let mut mac = Mac::new();
    mac.0.sync(world(vec![find.clone()]), &mut NoKeys);
    mac.block();
    assert!(mac.0.ime_press(false, &mut NoKeys).0);
    mac.keys(1);
    mac.insert("ㄱ");
    mac.0.key_up::<()>("r");
    mac.keys(0);
    mac.0.sync(world(vec![find.clone(), name]), &mut NoKeys);
    mac.block();
    assert!(mac.0.ime_press(false, &mut NoKeys).0);
    mac.keys(1);
    mac.insert("ㄴ");
    mac.0.sync(world(vec![find]), &mut NoKeys);
    mac.block();
    mac.keys(2);
    let delete = Stroke::new("backspace", Mods::NONE);
    let (answer, _) = mac.0.key_down(&delete, false, &mut NoKeys);
    if answer == Answer::Pass {
        mac.0.insert(Some(0..1), "", &mut NoKeys);
    }
    let text = mac.0.field(FieldId(1)).map(|document| document.text());
    assert_eq!(text, Some(""));
}
