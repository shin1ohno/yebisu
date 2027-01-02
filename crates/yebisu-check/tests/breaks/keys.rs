//! The hand on a hardware keyboard.
use crate::support::{Table, Tape, Want::*, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, KeyPhase, Origin, Outcome, Received};

/// The same keys as if the software keyboard or a test had sent them.
fn from(origin: Origin, mut tape: Tape) -> Tape {
    for event in &mut tape.events {
        if let Event::Key { origin: at, .. } = &mut event.event {
            *at = origin;
        }
    }
    tape
}

/// Option with the key next to Backspace on a Japanese keyboard.
fn option(tape: Tape, types: Option<&str>) -> Tape {
    let tape = tape
        .wait(100)
        .key_event("alt-¥", KeyPhase::Down, Outcome::InputMethod);
    let tape = match types {
        Some(text) => tape.commit(text, false, true).got_text(text),
        None => tape,
    };
    tape.up("alt-¥")
}

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    let received = |event: &Event| matches!(event, Event::Received { .. });
    // The app and the host both see it.
    let release = |event: &Event| {
        matches!(
            event,
            Event::Key {
                phase: KeyPhase::Up,
                ..
            } | Event::Received {
                what: Received::Key {
                    phase: KeyPhase::Up,
                    ..
                },
                ..
            }
        )
    };
    let key_in = |phase| move |event: &Event| matches!(event, Event::Received { what: Received::Key { phase: at, .. }, .. } if *at == phase);
    vec![
        table(
            json!({"check":"each_press_once", "min":4}),
            vec![
                ("each once", Pass, start().types("Ab, c")),
                (
                    "a mistyped letter and its Backspace",
                    Pass,
                    start()
                        .types("abx")
                        .presses("backspace")
                        .types("c")
                        .presses("enter"),
                ),
                (
                    "an emoji from the picker in between",
                    Pass,
                    start()
                        .types("ab")
                        .commit("🍊", false, true)
                        .got_text("🍊")
                        .types("cd"),
                ),
                (
                    "a letter held until iPadOS repeats it",
                    Pass,
                    start()
                        .types("abc")
                        .letter_down('d')
                        .got_text("d")
                        .wait(500)
                        .commit("d", false, true)
                        .got_text("d")
                        .commit("d", false, true)
                        .got_text("d")
                        .up("d"),
                ),
                (
                    "Option with a letter types another character",
                    Pass,
                    start()
                        .types("ab")
                        .key_event("alt-p", KeyPhase::Down, Outcome::InputMethod)
                        .commit("π", false, true)
                        .got_text("π")
                        .up("alt-p")
                        .types("cd"),
                ),
                ("a key of another layout", Pass, start().types("ab¥cd")),
                (
                    "a backslash of a Japanese keyboard",
                    Pass,
                    option(start().types("ab"), Some("\\")).types("cd"),
                ),
                (
                    "a key of another layout that types a backslash",
                    Pass,
                    start()
                        .types("abcd")
                        .key_event("¥", KeyPhase::Down, Outcome::InputMethod)
                        .got_text("\\")
                        .up("¥"),
                ),
                (
                    "a shortcut of yebisu in between",
                    Pass,
                    start()
                        .types("ab")
                        .key_event("cmd-b", KeyPhase::Down, Outcome::Command("board".into()))
                        .up("cmd-b")
                        .types("cd"),
                ),
                (
                    "a dead key types nothing by itself",
                    Pass,
                    option(start().types("ab"), None).types("cd"),
                ),
                (
                    "Option gives its character twice",
                    Fail,
                    option(start().types("abcd"), Some("\\")).got_text("\\"),
                ),
                (
                    "Option with a letter that ran nothing of ours",
                    Pass,
                    start().types("abcd").key_event(
                        "alt-p",
                        KeyPhase::Down,
                        Outcome::Command("zoom".into()),
                    ),
                ),
                (
                    "only characters of another layout",
                    Pending,
                    (0..5).fold(start(), |tape, _| option(tape, Some("\\"))),
                ),
                (
                    "a shifted symbol named by its key",
                    Pass,
                    start()
                        .types("abc")
                        .key_event("shift-2", KeyPhase::Down, Outcome::InputMethod)
                        .got_text("\"")
                        .up("shift-2"),
                ),
                (
                    "an arrow held in between",
                    Pass,
                    start().holds("left", 5).types("abc"),
                ),
                (
                    "a shifted symbol key that gives a letter",
                    Fail,
                    start()
                        .types("abc")
                        .key_event("shift-2", KeyPhase::Down, Outcome::InputMethod)
                        .got_text("w"),
                ),
                (
                    "a shifted arrow that gives a symbol",
                    Fail,
                    start().types("abc").down("shift-up").got_text("!"),
                ),
                (
                    "a press that arrives as a repeat",
                    Fail,
                    start()
                        .types("abc")
                        .down("left")
                        .got_key("left", KeyPhase::Repeat),
                ),
                (
                    "the letters come as keys",
                    Pass,
                    start()
                        .presses("a")
                        .presses("shift-b")
                        .presses("space")
                        .presses("left"),
                ),
                (
                    "a letter twice for one press",
                    Fail,
                    start().types("abc").letter_down('d').got_text("dd"),
                ),
                (
                    "a letter twice, the second while the key is still held",
                    Fail,
                    start()
                        .types("abc")
                        .letter_down('d')
                        .got_text("d")
                        .wait(500)
                        .got_text("d")
                        .up("d"),
                ),
                (
                    "a letter twice, the second after its release",
                    Fail,
                    start().types("abcd").wait(400).got_text("d"),
                ),
                (
                    "an arrow twice for one press",
                    Fail,
                    start()
                        .types("abcd")
                        .presses("left")
                        .got_key("left", KeyPhase::Down),
                ),
                (
                    "a letter lost in the middle",
                    Fail,
                    start().types("ab").letter_down('c').up("c").types("de"),
                ),
                (
                    "the last letter lost",
                    Fail,
                    start().types("abcd").letter_down('e').up("e").wait(2000),
                ),
                (
                    "the last letter lost and typed again",
                    Fail,
                    start()
                        .types("abcd")
                        .letter_down('e')
                        .up("e")
                        .wait(2000)
                        .types("e"),
                ),
                (
                    "a key the app refused",
                    Fail,
                    start().types("abcd").key_event(
                        "ctrl-c",
                        KeyPhase::Down,
                        Outcome::Dropped("held-for-tap".into()),
                    ),
                ),
                (
                    "a letter that ran a command, typed again",
                    Fail,
                    start()
                        .types("abc")
                        .key_event("d", KeyPhase::Down, Outcome::Command("zoom".into()))
                        .types("d"),
                ),
                (
                    "a letter that went into a field, typed again",
                    Fail,
                    start()
                        .types("abc")
                        .key_event("d", KeyPhase::Down, Outcome::Field)
                        .types("d"),
                ),
                (
                    "a letter that was swallowed, typed again",
                    Fail,
                    start()
                        .types("abc")
                        .key_event("d", KeyPhase::Down, Outcome::Swallowed)
                        .wait(1600)
                        .types("d"),
                ),
                (
                    "two letters in the wrong order",
                    Fail,
                    start()
                        .types("abc")
                        .letter_down('d')
                        .letter_down('e')
                        .got_text("e")
                        .got_text("d"),
                ),
                (
                    "the last letter is on its way",
                    Pending,
                    start().types("abcd").letter_down('e'),
                ),
                ("too few", Pending, start().types("abc")),
                (
                    "not a hardware keyboard",
                    Pending,
                    start().commit("abcd", false, true).wait(100),
                ),
                (
                    "a composition",
                    Pending,
                    start().reading("かなかな").confirm("かなかな"),
                ),
            ],
        ),
        table(
            json!({"check":"repeats_until_release", "chord":"up", "min":10}),
            vec![
                ("held two seconds", Pass, start().holds("up", 45)),
                (
                    "the last repeat arrives just after the release",
                    Pass,
                    start()
                        .holds("up", 20)
                        .without(release)
                        .repeat("up")
                        .up("up")
                        .got_key("up", KeyPhase::Repeat)
                        .got_key("up", KeyPhase::Up),
                ),
                (
                    "a program that did not ask for releases",
                    Pass,
                    start().holds("up", 20).without(key_in(KeyPhase::Up)),
                ),
                (
                    "the repeats stop while the key is held",
                    Fail,
                    start()
                        .holds("up", 20)
                        .without(release)
                        .wait(900)
                        .up("up")
                        .got_key("up", KeyPhase::Up),
                ),
                (
                    "the repeats pause while the key is held",
                    Fail,
                    start()
                        .holds("up", 20)
                        .without(release)
                        .wait(900)
                        .repeat("up")
                        .got_key("up", KeyPhase::Repeat)
                        .up("up")
                        .got_key("up", KeyPhase::Up),
                ),
                (
                    "held, and it never repeats",
                    Fail,
                    start()
                        .down("up")
                        .got_key("up", KeyPhase::Down)
                        .wait(2000)
                        .up("up")
                        .got_key("up", KeyPhase::Up),
                ),
                (
                    "released twice",
                    Fail,
                    start().holds("up", 45).got_key("up", KeyPhase::Up),
                ),
                (
                    "released while it is held",
                    Fail,
                    start()
                        .down("up")
                        .got_key("up", KeyPhase::Down)
                        .wait(100)
                        .got_key("up", KeyPhase::Up),
                ),
                (
                    "repeats after the release",
                    Fail,
                    start().holds("up", 45).repeat("up"),
                ),
                (
                    "the host goes on after the release",
                    Fail,
                    start()
                        .holds("up", 45)
                        .wait(600)
                        .got_key("up", KeyPhase::Repeat),
                ),
                (
                    "an extra press",
                    Fail,
                    start()
                        .down("up")
                        .got_key("up", KeyPhase::Down)
                        .got_key("up", KeyPhase::Down),
                ),
                (
                    "the host got it before anybody pressed",
                    Fail,
                    start()
                        .got_key("up", KeyPhase::Down)
                        .wait(500)
                        .holds("up", 45),
                ),
                (
                    "a repeat arrives twice",
                    Fail,
                    start().holds("up", 20).got_key("up", KeyPhase::Repeat),
                ),
                (
                    "only the app saw the repeats",
                    Fail,
                    start()
                        .holds("up", 45)
                        .without(key_in(KeyPhase::Repeat))
                        .wait(2000),
                ),
                (
                    "the host got nothing",
                    Fail,
                    start().holds("up", 45).without(received).wait(2000),
                ),
                (
                    "held again, and that one is on its way",
                    Pending,
                    start().holds("up", 45).wait(500).down("up").up("up"),
                ),
                ("a short press", Pending, start().presses("up")),
                (
                    "still held",
                    Pending,
                    start().holds("up", 45).without(release),
                ),
                ("another key", Pending, start().holds("down", 45)),
                (
                    "a test held it",
                    Pending,
                    from(Origin::Synthetic, start().holds("up", 45)).without(received),
                ),
            ],
        ),
        table(
            json!({"check":"repeats_until_release", "chord":"ctrl-g", "min":5}),
            vec![
                (
                    "Control let go first",
                    Pass,
                    start()
                        .down("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Down)
                        .wait(500)
                        .repeat("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Repeat)
                        .repeat("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Repeat)
                        .repeat("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Repeat)
                        .repeat("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Repeat)
                        .repeat("ctrl-g")
                        .got_key("ctrl-g", KeyPhase::Repeat)
                        .modifiers(false)
                        .up("g")
                        .got_key("g", KeyPhase::Up),
                ),
                (
                    "stuck after the release",
                    Fail,
                    start().holds("ctrl-g", 9).repeat("ctrl-g"),
                ),
                ("nothing was held", Pending, start().types("g")),
            ],
        ),
        table(
            json!({"check":"hardware_typing", "min":3}),
            vec![
                ("while composing", Pass, start().reading("かなえ")),
                ("two keys", Pending, start().types("ab")),
                (
                    "the software keyboard",
                    Pending,
                    from(Origin::Software, start().types("abc")),
                ),
                (
                    "a test",
                    Pending,
                    from(Origin::Synthetic, start().types("abc")),
                ),
            ],
        ),
        table(
            json!({"check":"modifier_first", "chord":"ctrl-g"}),
            vec![
                (
                    "Control, then G",
                    Pass,
                    start()
                        .modifiers(true)
                        .down("ctrl-g")
                        .modifiers(false)
                        .up("ctrl-g"),
                ),
                (
                    "the release has no Control any more",
                    Pass,
                    start().down("ctrl-g").up("g"),
                ),
                (
                    "G, then Control",
                    Pending,
                    start()
                        .modifiers(true)
                        .down("ctrl-g")
                        .up("ctrl-g")
                        .modifiers(false),
                ),
                (
                    "another modifier changed",
                    Pending,
                    start().down("ctrl-g").modifiers(true).up("ctrl-g"),
                ),
                ("no Control at all", Pending, start().types("g")),
                (
                    "still held",
                    Pending,
                    start().modifiers(true).down("ctrl-g").modifiers(false),
                ),
            ],
        ),
    ]
}
