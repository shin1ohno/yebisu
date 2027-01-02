//! Dead keys on an iPad, as recorded (docs/uikit-facts.md F31, F67 to F71):
//! the dead key has no text, and the text of the next key has the accent on
//! it, wherever the cursor is then.
use yebisu_input::{
    Answer, Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys,
    Options, Phase, Stroke, Why, World,
};

const FIND: FieldId = FieldId(1);

fn terminal(name: &'static str) -> World<&'static str> {
    World {
        dest: Dest::Live(name),
        reach: vec!["a", "b"],
        ..World::default()
    }
}

fn find() -> World<&'static str> {
    World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FIND, 64))],
        ..terminal("a")
    }
}

struct Pad {
    core: Core<&'static str>,
    /// What the programs got, keys by name.
    line: Vec<String>,
    refused: Vec<Why>,
}

impl Pad {
    fn new() -> Self {
        Self::on(terminal("a"))
    }

    fn on(world: World<&'static str>) -> Self {
        let mut core = Core::default();
        core.sync(world, &mut NoKeys);
        Self {
            core,
            line: Vec::new(),
            refused: Vec::new(),
        }
    }

    fn take(&mut self, effects: Vec<Effect<&'static str, ()>>) {
        for effect in effects {
            let at = |name| {
                if name == "a" {
                    String::new()
                } else {
                    format!("{name}:")
                }
            };
            match effect {
                Effect::Send(to, Item::Text(text)) => self.line.push(at(to) + &text),
                Effect::Send(to, Item::Key(stroke, Phase::Press)) => {
                    self.line.push(at(to) + &stroke.key);
                }
                Effect::Send(to, Item::Paste(_)) => self.line.push(at(to) + "<paste>"),
                Effect::Refused(why) => self.refused.push(why),
                _ => {}
            }
        }
    }

    fn go(&mut self, world: World<&'static str>) {
        let effects = self.core.sync(world, &mut NoKeys);
        self.take(effects);
        self.quiet();
    }

    fn down(&mut self, stroke: &Stroke) {
        let down = |keys_down| Native {
            responder: true,
            keys_down,
        };
        self.core.observe::<()>(down(0));
        self.core.observe::<()>(down(1));
        let (answer, effects) = self.core.key_down(stroke, false, &mut NoKeys);
        assert_eq!(answer, Answer::Taken, "UIKit never sees {stroke:?}");
        self.take(effects);
    }

    fn press(&mut self, key: &str, text: Option<&str>) {
        let mut stroke = Stroke::new(key, Mods::NONE);
        stroke.text = text.map(Into::into);
        self.down(&stroke);
        let effects = self.core.key_up(key);
        self.take(effects);
    }

    fn dead(&mut self) {
        self.press("^", None);
    }

    fn quiet(&mut self) {
        while !self.core.is_idle() {
            self.core.drains();
            let effects = self.core.quiet(&mut NoKeys);
            self.take(effects);
            self.core.tells();
        }
    }

    fn query(&self) -> Option<&str> {
        self.core.field(FIND).map(|document| document.text())
    }
}

#[test]
fn the_accent_waits_and_the_letter_is_typed_from_its_press() {
    let mut pad = Pad::new();
    pad.dead();
    assert_eq!(pad.core.accent(), Some("^"));
    pad.press("e", Some("\u{ea}"));
    assert_eq!(pad.core.accent(), None);
    pad.press("x", Some("x"));
    assert_eq!(pad.line, ["\u{ea}", "x"]);
}

#[test]
fn any_other_key_finds_the_accent_typed() {
    for key in ["escape", "left", "enter", "tab"] {
        let mut pad = Pad::new();
        pad.dead();
        pad.press(key, None);
        assert_eq!(pad.line, ["^", key]);
    }
}

/// F69. herdr-uikit names Space and gives it its own text, whatever UIKit says.
#[test]
fn a_space_types_the_accent_alone() {
    for text in [" ", "^"] {
        let mut pad = Pad::new();
        pad.dead();
        pad.press("space", Some(text));
        pad.press("x", Some("x"));
        assert_eq!(pad.line, ["^", "x"]);
        let mut pad = Pad::on(find());
        pad.dead();
        pad.press("space", Some(text));
        assert_eq!(pad.query(), Some("^"));
    }
}

#[test]
fn a_delete_takes_the_accent_and_nothing_else() {
    let mut pad = Pad::new();
    pad.dead();
    pad.press("backspace", None);
    assert_eq!(pad.line, Vec::<String>::new());
    pad.press("backspace", None);
    assert_eq!(pad.line, ["backspace"]);
}

/// UIKit knows nothing of the accent that is shown behind the text. Its Delete
/// is for the character before it, and that stays. Untold, UIKit takes it for
/// gone, and the next Delete for the character before that one.
#[test]
fn a_delete_on_the_glass_takes_the_accent_and_uikit_is_told() {
    let mut pad = Pad::on(find());
    pad.core.set_text(FIND, "ab");
    pad.dead();
    assert_eq!(pad.core.accent(), Some("^"));
    let delete = |pad: &mut Pad, range: std::ops::Range<usize>| {
        pad.core.select(range.clone());
        pad.core.insert(Some(range), "", &mut NoKeys)
    };
    assert_eq!(delete(&mut pad, 1..2), [Effect::AskQuiet]);
    assert_eq!((pad.query(), pad.core.accent()), (Some("ab"), None));
    let selected = pad.core.field(FIND).map(|document| document.selected());
    assert_eq!(selected, Some(2..2), "nothing stays selected");
    assert!(pad.core.drains());
    assert_eq!(pad.core.quiet(&mut NoKeys), []);
    assert!(pad.core.tells(), "UIKit reads the text again");
    delete(&mut pad, 1..2);
    assert_eq!(pad.query(), Some("a"), "the next one is for the text");
    pad.quiet();
    // The keyboard still has the accent, and nobody wants it.
    pad.press("e", Some("\u{ea}"));
    pad.quiet();
    assert_eq!(pad.query(), Some("ae"));
}

/// A menu or a button pastes. The accent was typed first, and the next letter
/// has none.
#[test]
fn a_paste_goes_behind_the_accent_that_waits() {
    let mut pad = Pad::on(find());
    pad.dead();
    let effects = pad.core.paste_text(FIND, "box");
    pad.take(effects);
    assert_eq!((pad.query(), pad.core.accent()), (Some("^box"), None));
    pad.press("e", Some("\u{ea}"));
    assert_eq!(pad.query(), Some("^boxe"));

    let mut pad = Pad::new();
    pad.dead();
    let (_, effects) = pad.core.paste(1, true);
    pad.take(effects);
    pad.press("e", Some("\u{ea}"));
    assert_eq!(pad.line, ["^", "<paste>", "e"]);
}

#[test]
fn the_dead_key_twice_types_one_accent_and_keeps_one() {
    let mut pad = Pad::new();
    pad.dead();
    pad.press("^", Some("^"));
    assert_eq!(pad.core.accent(), Some("^"));
    pad.press("e", Some("\u{ea}"));
    assert_eq!(pad.line, ["^", "\u{ea}"]);
}

/// The next letter has the accent on it wherever it is typed (F70). It belongs
/// to the place its key was pressed in all the same.
#[test]
fn an_accent_never_goes_to_another_place() {
    for (key, text, plain) in [("e", "\u{ea}", "e"), ("t", "^t", "t"), ("e", "\u{ca}", "E")] {
        let mut pad = Pad::new();
        pad.dead();
        pad.go(find());
        assert_eq!(pad.core.accent(), None, "it is not drawn here");
        pad.press(key, Some(text));
        assert_eq!(
            (pad.line.as_slice(), pad.query()),
            (&["^".to_owned()][..], Some(plain))
        );

        let mut pad = Pad::new();
        pad.dead();
        pad.go(terminal("b"));
        pad.press(key, Some(text));
        assert_eq!(pad.line, ["^".to_owned(), format!("b:{plain}")]);
    }
}

#[test]
fn an_accent_for_a_connection_that_is_gone_is_refused_aloud() {
    let mut pad = Pad::new();
    pad.dead();
    pad.go(World {
        reach: Vec::new(),
        ..terminal("b")
    });
    assert_eq!(pad.refused, [Why::TerminalGone]);
    pad.press("t", Some("^t"));
    assert_eq!(pad.line, ["b:t"]);
}

#[test]
fn an_accent_in_a_closed_field_does_not_come_back_with_it() {
    let mut pad = Pad::on(find());
    pad.dead();
    pad.go(terminal("a"));
    pad.go(find());
    pad.press("left", None);
    assert_eq!((pad.query(), pad.line.len()), (Some(""), 0));
}

#[test]
fn a_dead_key_used_as_alt_leaves_no_accent_behind() {
    let world = World {
        options: Options {
            option_is_alt: true,
            ..Options::default()
        },
        ..terminal("a")
    };
    let mut pad = Pad::on(world);
    pad.down(&Stroke::new("u", Mods::ALT));
    pad.press("x", Some("\u{a8}x"));
    pad.down(&Stroke::new("u", Mods::ALT));
    pad.press("u", Some("\u{fc}"));
    assert_eq!(pad.line, ["u", "x", "u", "u"]);
}

#[test]
fn a_letter_held_after_a_dead_key_repeats_without_the_accent() {
    let mut pad = Pad::new();
    pad.dead();
    pad.press("t", Some("^t"));
    let letter = Stroke::typing("t", "^t");
    pad.dead();
    pad.down(&letter);
    let (_, effects) = pad.core.key_down(&letter, true, &mut NoKeys);
    pad.take(effects);
    assert_eq!(pad.line, ["^t", "^t", "t"]);
}

/// Return waits for a Japanese letter that is on its way, and so does what is
/// pressed behind it.
#[test]
fn an_accent_does_not_overtake_what_waits() {
    let mut pad = Pad::new();
    assert!(pad.core.ime_press(false, &mut NoKeys).0);
    pad.core.key_up::<()>("k");
    pad.press("enter", None);
    pad.dead();
    pad.press("left", None);
    assert_eq!(pad.line, Vec::<String>::new());
    assert!(pad.core.drains());
    let effects = pad.core.insert(None, "k", &mut NoKeys);
    pad.take(effects);
    pad.quiet();
    assert_eq!(pad.line, ["k", "enter", "^", "left"]);
}

/// Types ㄱ, as the Korean input source does. The word waits at the terminal.
fn korean(pad: &mut Pad) {
    let down = |keys_down| Native {
        responder: true,
        keys_down,
    };
    pad.core.observe::<()>(down(0));
    assert!(pad.core.ime_press(false, &mut NoKeys).0);
    pad.core.observe::<()>(down(1));
    let effects = pad.core.insert(None, "ㄱ", &mut NoKeys);
    pad.take(effects);
    pad.core.key_up::<()>("r");
    pad.core.observe::<()>(down(0));
    assert_eq!(pad.line, NOTHING);
}

const NOTHING: [&str; 0] = [];

/// The input source was changed in between, and nobody told the app.
#[test]
fn a_dead_key_ends_a_korean_word() {
    let mut pad = Pad::new();
    korean(&mut pad);
    pad.dead();
    assert_eq!(pad.line, ["ㄱ"]);
    // Told behind the next letter, UIKit would end that one's syllable.
    assert!(pad.core.drains(), "UIKit hears of it before the next key");
    pad.quiet();
    pad.press("enter", None);
    assert_eq!(pad.line, ["ㄱ", "^", "enter"]);
}

#[test]
fn return_on_glass_does_not_pass_an_accent_behind_a_korean_word() {
    let mut pad = Pad::new();
    korean(&mut pad);
    pad.dead();
    // UIKit makes it, so it is no press.
    let enter = Stroke::new("enter", Mods::NONE);
    let (_, effects) = pad.core.key_down(&enter, false, &mut NoKeys);
    pad.take(effects);
    pad.quiet();
    assert_eq!(pad.line, ["ㄱ", "^", "enter"]);
}

/// A Delete goes to UIKit while a Korean word is open.
fn delete(pad: &mut Pad) {
    let down = |keys_down| Native {
        responder: true,
        keys_down,
    };
    pad.core.observe::<()>(down(1));
    let delete = Stroke::new("backspace", Mods::NONE);
    let (answer, effects) = pad.core.key_down(&delete, false, &mut NoKeys);
    assert_eq!(answer, Answer::Pass);
    pad.take(effects);
    pad.core.key_up::<()>("backspace");
    pad.core.observe::<()>(down(0));
}

#[test]
fn a_dead_key_ends_a_korean_word_once_the_delete_before_it_has_come() {
    let mut pad = Pad::new();
    korean(&mut pad);
    let effects = pad.core.insert(None, "ㄴ", &mut NoKeys);
    pad.take(effects);
    delete(&mut pad);
    pad.dead();
    assert_eq!(pad.line, ["ㄱ"], "the second letter can still go");
    let effects = pad.core.insert(Some(1..2), "", &mut NoKeys);
    pad.take(effects);
    pad.quiet();
    pad.press("enter", None);
    assert_eq!(pad.line, ["ㄱ", "^", "enter"]);
}

/// UIKit gives a Delete back that found nothing.
#[test]
fn a_delete_before_a_dead_key_does_not_take_its_accent() {
    let mut pad = Pad::new();
    korean(&mut pad);
    delete(&mut pad);
    delete(&mut pad);
    let effects = pad.core.insert(Some(0..1), "", &mut NoKeys);
    pad.take(effects);
    pad.dead();
    let back = Stroke::new("backspace", Mods::NONE);
    let (_, effects) = pad.core.key_down(&back, false, &mut NoKeys);
    pad.take(effects);
    pad.quiet();
    pad.press("enter", None);
    assert_eq!(pad.line, ["backspace", "^", "enter"]);
}

#[test]
fn a_delete_on_glass_takes_the_accent_and_not_the_korean_word_before_it() {
    let mut pad = Pad::new();
    korean(&mut pad);
    pad.dead();
    // UIKit selects the character before the accent, which it does not know.
    let effects = pad.core.insert(Some(0..1), "", &mut NoKeys);
    pad.take(effects);
    pad.press("enter", None);
    pad.quiet();
    assert_eq!(pad.line, ["ㄱ", "enter"]);
}

/// A Delete on glass is no key of the keyboard, so it types an accent that
/// waits in another field, whether it finds something to delete or not.
#[test]
fn a_delete_on_glass_types_the_accent_of_another_field() {
    const NAME: FieldId = FieldId(2);
    let layer = Layer {
        id: LayerId(1),
        fields: vec![Field::line(FIND, 64), Field::line(NAME, 64)],
        start: Some(FIND),
    };
    let mut pad = Pad::on(World {
        layers: vec![layer],
        ..terminal("a")
    });
    pad.press("x", Some("x"));
    pad.core.focus(NAME, &mut NoKeys);
    pad.quiet();
    pad.dead();
    pad.core.focus(FIND, &mut NoKeys);
    pad.quiet();
    let effects = pad.core.insert(Some(0..1), "", &mut NoKeys);
    pad.take(effects);
    let name = pad.core.field(NAME).map(|document| document.text());
    assert_eq!((pad.query(), name), (Some(""), Some("^")));
}

/// The dead key is over then, and the accent stays as it was typed (F70). A
/// Space says nothing of that.
#[test]
fn a_change_of_the_source_ends_a_dead_key() {
    let mut pad = Pad::new();
    pad.dead();
    let effects = pad.core.source_changes();
    pad.take(effects);
    assert_eq!(pad.line, ["^"]);
    pad.press("space", Some(" "));
    pad.press("e", Some("e"));
    assert_eq!(pad.line, ["^", " ", "e"]);
}
