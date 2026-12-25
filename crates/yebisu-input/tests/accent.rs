//! Dead keys on an iPad, as recorded (docs/uikit-facts.md F55 to F71): the
//! dead key has no text, UIKit marks its accent, and the text of the next key
//! has the accent on it.
use yebisu_input::{
    Answer, Core, Dest, Effect, Field, FieldId, Item, Layer, LayerId, Mods, Native, NoKeys, Phase,
    Quiet, Stroke, World,
};

const FIND: FieldId = FieldId(1);

fn terminal() -> World<&'static str> {
    World {
        dest: Dest::Live("a"),
        ..World::default()
    }
}

fn find() -> World<&'static str> {
    World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FIND, 64))],
        ..terminal()
    }
}

struct Pad {
    core: Core<&'static str>,
    /// What the program got, keys by name.
    line: Vec<String>,
}

impl Pad {
    fn new() -> Self {
        let mut core = Core::default();
        core.sync(terminal(), &mut NoKeys);
        let line = Vec::new();
        Self { core, line }
    }

    fn take(&mut self, effects: Vec<Effect<&'static str, ()>>) {
        for effect in effects {
            match effect {
                Effect::Send(_, Item::Text(text)) => self.line.push(text),
                Effect::Send(_, Item::Key(stroke, Phase::Press)) => self.line.push(stroke.key),
                _ => {}
            }
        }
    }

    fn press(&mut self, key: &str, text: Option<&str>) -> Answer {
        let down = |keys_down| Native {
            responder: true,
            keys_down,
        };
        self.core.observe::<()>(down(0));
        self.core.observe::<()>(down(1));
        let mut stroke = Stroke::new(key, Mods::NONE);
        stroke.text = text.map(Into::into);
        let (answer, effects) = self.core.key_down(&stroke, false, &mut NoKeys);
        self.take(effects);
        let effects = self.core.key_up(key);
        self.take(effects);
        answer
    }

    /// UIKit gets the dead key and marks its accent inside the press.
    fn dead(&mut self) {
        assert_eq!(self.press("^", None), Answer::Pass);
        self.mark();
    }

    fn mark(&mut self) {
        let effects = self.core.mark(None, "^", None, &mut NoKeys);
        self.take(effects);
    }

    fn quiet(&mut self) {
        while self.core.accent_waits() || !self.core.is_idle() {
            assert!(self.core.drains());
            let effects = self.core.quiet(Quiet::Delivered, &mut NoKeys);
            if effects.is_empty() {
                break;
            }
            self.take(effects);
        }
    }
}

#[test]
fn the_accent_waits_and_the_letter_is_typed_from_its_press() {
    let mut pad = Pad::new();
    pad.dead();
    assert_eq!(pad.core.accent(), Some("^"));
    let marked = pad.core.document().and_then(|document| document.marked());
    assert_eq!(marked, None, "UIKit is told that nothing is marked");
    assert_eq!(pad.press("e", Some("\u{ea}")), Answer::Taken);
    assert_eq!(pad.core.accent(), None);
    pad.press("x", Some("x"));
    pad.quiet();
    assert_eq!(pad.line, ["\u{ea}", "x"]);
}

#[test]
fn any_other_key_finds_the_accent_typed() {
    for key in ["escape", "left", "enter", "tab"] {
        let mut pad = Pad::new();
        pad.dead();
        assert_eq!(pad.press(key, None), Answer::Taken);
        pad.quiet();
        assert_eq!(pad.line, ["^", key]);
    }
}

#[test]
fn a_delete_takes_the_accent_and_nothing_else() {
    let mut pad = Pad::new();
    pad.dead();
    pad.press("backspace", None);
    pad.quiet();
    assert_eq!(pad.line, Vec::<String>::new());
    pad.press("backspace", None);
    pad.quiet();
    assert_eq!(pad.line, ["backspace"]);
}

#[test]
fn the_dead_key_twice_types_one_accent_and_keeps_one() {
    let mut pad = Pad::new();
    pad.dead();
    pad.press("^", Some("^"));
    assert_eq!(pad.core.accent(), Some("^"));
    pad.press("e", Some("\u{ea}"));
    pad.quiet();
    assert_eq!(pad.line, ["^", "\u{ea}"]);
}

/// A tap opens Find: the first letter there has the accent on it (F70), so
/// the terminal does not get it as well.
#[test]
fn the_accent_goes_with_the_person_to_another_place() {
    let mut pad = Pad::new();
    pad.dead();
    let effects = pad.core.sync(find(), &mut NoKeys);
    pad.take(effects);
    pad.quiet();
    pad.press("e", Some("\u{ea}"));
    pad.quiet();
    assert_eq!(pad.line, Vec::<String>::new());
    let query = pad.core.field(FIND).map(|document| document.text());
    assert_eq!(query, Some("\u{ea}"));
}

/// After a stall the letter comes before UIKit marked the accent (F67).
#[test]
fn a_letter_before_the_mark_is_typed_once() {
    let mut pad = Pad::new();
    assert_eq!(pad.press("^", None), Answer::Pass);
    pad.press("e", Some("\u{ea}"));
    pad.mark();
    pad.quiet();
    assert_eq!(pad.line, ["\u{ea}"]);
    assert_eq!(pad.core.accent(), None);
}
