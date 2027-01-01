//! Checks on a part of a gesture, and what is only written down.
use crate::support::{Table, Tape, Want::*, table, tape};
use serde_json::{Value, json};
use yebisu_check::event::{Event, KeyPhase, LinkState, Outcome};

/// One chord that opens a tab: pressed, asked for once, let go.
fn chord(tape: Tape) -> Tape {
    request(press(tape)).up("cmd-t")
}

fn press(tape: Tape) -> Tape {
    tape.wait(500)
        .key_event("cmd-t", KeyPhase::Down, Outcome::Command("new_tab".into()))
}

fn request(tape: Tape) -> Tape {
    tape.request("tab.create", json!({}))
}

fn once_a_chord(times: Value) -> Value {
    json!({"check":"during", "each":true, "times":times,
        "from":{"is":"key","chord":"cmd-t","phase":"down","origin":"hardware"},
        "checks":[{"check":"seen","what":{"is":"request","method":"tab.create"},"times":{"exactly":1}}]})
}

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    let hold = json!({"check":"during",
        "from":{"is":"key","chord":"up","phase":"down","origin":"hardware"},
        "until":{"is":"key","chord":"up","phase":"up","origin":"hardware"},
        "checks":[{"check":"never","what":{"is":"key_received","phase":"up"},
            "given":{"is":"key","chord":"up","phase":"down"}},
            {"check":"seen","what":{"is":"key_received","chord":"up","phase":"down"},"times":{"exactly":1}}]});
    let reconnect = json!({"check":"during",
        "from":{"is":"host","did":"drop"},
        "until":{"is":"link","state":"connected"},
        "checks":[{"check":"receives_nothing","given":{"is":"host","did":"drop"}}]});
    let last_state = json!({"check":"during", "each":true, "times":{"exactly":2},
        "from":{"is":"host","did":"focus_pane p2"},
        "checks":[{"check":"changed","fact":{"screen":"pane"},"across":{"is":"host","did":"focus_pane p2"}}]});
    vec![
        table(
            once_a_chord(json!({"exactly":3})),
            vec![
                ("each of three", Pass, chord(chord(chord(start())))),
                // Over the whole gesture three chords gave three tabs.
                (
                    "the first does nothing and the second acts twice",
                    Fail,
                    chord(request(press(press(start()).up("cmd-t")))),
                ),
                (
                    "the first one is answered in the time of the second",
                    Fail,
                    chord(press(start()).up("cmd-t").wait(2000)).request("tab.create", json!({})),
                ),
                ("only two", Pending, chord(chord(start()))),
                (
                    "the last one is still waited for",
                    Pending,
                    press(chord(chord(start()))),
                ),
                // `from` is the hand's: a fourth chord is no fault of yebisu.
                (
                    "four, which nobody asked for",
                    Pending,
                    chord(chord(chord(chord(start())))),
                ),
                (
                    "four, and one of them did nothing",
                    Fail,
                    chord(chord(press(chord(start())).up("cmd-t"))),
                ),
                (
                    "a request noted a moment before its chord",
                    Pass,
                    [(); 3].iter().fold(start(), |tape, ()| {
                        let tape = request(tape.wait(500));
                        tape.key_event("cmd-t", KeyPhase::Down, Outcome::Command("new_tab".into()))
                            .up("cmd-t")
                    }),
                ),
            ],
        ),
        table(
            hold,
            vec![
                ("down, held, up", Pass, start().holds("up", 5)),
                (
                    "a release that came while it was held",
                    Fail,
                    start()
                        .down("up")
                        .got_key("up", KeyPhase::Down)
                        .wait(300)
                        .got_key("up", KeyPhase::Up)
                        .wait(300)
                        .up("up"),
                ),
                (
                    "nothing until it was let go",
                    Fail,
                    start()
                        .down("up")
                        .wait(600)
                        .up("up")
                        .got_key("up", KeyPhase::Down),
                ),
                (
                    "still held",
                    Pending,
                    start().down("up").got_key("up", KeyPhase::Down),
                ),
            ],
        ),
        table(
            reconnect,
            vec![
                (
                    "quiet until the new link",
                    Pass,
                    start()
                        .host("drop")
                        .wait(900)
                        .link(LinkState::Connected, 2)
                        .wait(200)
                        .got_text("x"),
                ),
                (
                    "typed into the old one",
                    Fail,
                    start()
                        .host("drop")
                        .got_text("x")
                        .link(LinkState::Connected, 2),
                ),
                (
                    "no link yet, and wrong already",
                    Fail,
                    start().host("drop").got_text("x").wait(500),
                ),
                ("no link yet", Pending, start().host("drop").wait(9000)),
                (
                    "no drop",
                    Pending,
                    start().link(LinkState::Connected, 2).got_text("x"),
                ),
            ],
        ),
        // For a part its own beginning is the start.
        table(
            json!({"check":"during",
                "from":{"is":"host","did":"popup"}, "until":{"is":"host","did":"popup off"},
                "checks":[{"check":"is","fact":"focus","value":["terminal",true],"given":{"is":"start"}},
                    {"check":"never","what":{"is":"any_input"},"given":{"is":"start"}}]}),
            vec![
                ("the focus stayed where it was", Pass, popup(true, false)),
                ("it was not there", Fail, popup(false, false)),
                ("something was typed", Fail, popup(true, true)),
                ("no popup", Pending, start().types("a")),
            ],
        ),
        table(
            last_state,
            vec![
                (
                    "the state of each part begins with the one before",
                    Pass,
                    start()
                        .screen("pane", json!("p1"))
                        .host("focus_pane p2")
                        .screen("pane", json!("p2"))
                        .wait(900)
                        .host("focus_pane p2")
                        .screen("pane", json!("p3")),
                ),
                (
                    "the first switch changed nothing",
                    Fail,
                    start()
                        .screen("pane", json!("p1"))
                        .host("focus_pane p2")
                        .wait(900)
                        .host("focus_pane p2")
                        .screen("pane", json!("p2")),
                ),
                (
                    "nobody knows what was there before",
                    Pending,
                    start()
                        .host("focus_pane p2")
                        .screen("pane", json!("p2"))
                        .wait(900)
                        .host("focus_pane p2"),
                ),
            ],
        ),
        table(
            json!({"check":"noted", "name":"first key", "what":"received",
                "given":{"is":"key","chord":"d","origin":"hardware"}}),
            vec![
                ("it arrived", Pass, start().types("d").wait(1000)),
                (
                    "it did not, which is a record too",
                    Pass,
                    start().letter_down('d').up("d").wait(1000),
                ),
                (
                    "too early to say",
                    Pending,
                    start().letter_down('d').up("d"),
                ),
                ("nobody pressed it", Pending, start().types("e").wait(1000)),
            ],
        ),
        table(
            json!({"check":"noted", "name":"option key", "what":{"question":"keep"},
                "given":{"is":"start"}, "unsure":["later"]}),
            vec![
                ("any choice", Pass, start().answer("keep", "native")),
                (
                    "cannot decide yet",
                    Pending,
                    start().answer("keep", "later"),
                ),
                ("no answer", Pending, start().wait(5000)),
            ],
        ),
    ]
}

fn popup(takes_text: bool, typed: bool) -> Tape {
    let focus = Event::Focus {
        field: yebisu_check::event::Field::Terminal,
        takes_text,
        responder: None,
        client: None,
    };
    let tape = tape().add(focus).begin().wait(300).types("a").host("popup");
    let tape = if typed { tape.types("b") } else { tape };
    tape.wait(500).host("popup off")
}

/// Parts of a whole are numbered in the reason, so the owner sees which one.
#[test]
fn a_failed_part_is_named() {
    let check = crate::support::check(once_a_chord(json!({"exactly":2})));
    let verdict = chord(press(start_of_two()).up("cmd-t")).judge(&check);
    let why = format!("{verdict:?}");
    assert!(why.contains("part 1 of 2"), "{why}");
    assert!(why.contains("tab.create"), "{why}");
}

fn start_of_two() -> Tape {
    tape().wait(300).add(Event::Stall { ms: 40 })
}
