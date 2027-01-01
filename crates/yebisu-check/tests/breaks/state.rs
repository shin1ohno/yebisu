//! How often, in which order and around what something happened.
use crate::support::{Table, Want::*, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, KeyPhase, LinkState, Outcome, Phase, Placement};

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    let command = |chord: &str, name: &str| {
        let (chord, name) = (chord.to_owned(), name.to_owned());
        move |tape: crate::support::Tape| {
            tape.key_event(&chord, KeyPhase::Down, Outcome::Command(name.clone()))
        }
    };
    let new_tab = command("cmd-t", "new_tab");
    let request = |tape: crate::support::Tape, method: &str| {
        tape.add(Event::Request {
            host: "h1".into(),
            method: method.into(),
            target: None,
            args: serde_json::Map::new(),
        })
    };
    // The window as it was before the gesture.
    let window = || tape().window(1032.0, 1376.0, 60).begin();
    let floating = json!({"is":"keyboard", "placement":"floating"});
    let docked = json!({"is":"keyboard", "placement":"docked"});
    vec![
        table(
            json!({"check":"seen", "what":{"is":"request","method":"tab.create"}, "times":{"exactly":1}}),
            vec![
                ("once", Pass, request(start(), "tab.create")),
                (
                    "twice",
                    Fail,
                    request(request(start(), "tab.create").wait(400), "tab.create"),
                ),
                ("another request", Pending, request(start(), "pane.split")),
            ],
        ),
        table(
            json!({"check":"seen", "what":{"is":"any_key","origin":"hardware","phase":"up"}, "times":{"at_least":3}}),
            vec![
                (
                    "three releases while composing",
                    Pass,
                    start().reading("かなえ"),
                ),
                ("two", Pending, start().reading("かな")),
                (
                    "letters without a press",
                    Pending,
                    start().commit("abc", false, true),
                ),
            ],
        ),
        table(
            json!({"check":"seen", "times":{"exactly":1}, "what":{"is":"after",
                "first":{"is":"host","did":"focus_pane p2"},
                "then":{"is":"after",
                    "first":{"is":"touched","pointer":"finger"}, "then":{"is":"committed"}}}}),
            vec![
                (
                    "switched, tapped, confirmed",
                    Pass,
                    start()
                        .host("focus_pane p2")
                        .tap()
                        .mark("新", (0, 1))
                        .confirm("新"),
                ),
                (
                    "confirmed twice after the tap",
                    Fail,
                    start()
                        .host("focus_pane p2")
                        .tap()
                        .mark("新", (0, 1))
                        .confirm("新")
                        .mark("文", (0, 1))
                        .confirm("文"),
                ),
                (
                    "confirmed before the tap",
                    Pending,
                    start()
                        .host("focus_pane p2")
                        .mark("新", (0, 1))
                        .confirm("新")
                        .tap(),
                ),
                (
                    "tapped before the switch",
                    Pending,
                    start()
                        .tap()
                        .host("focus_pane p2")
                        .mark("新", (0, 1))
                        .confirm("新"),
                ),
            ],
        ),
        table(
            json!({"check":"seen", "times":{"exactly":1},
                "what":{"is":"key","chord":"ctrl-c","phase":"up"}}),
            vec![
                ("Control let go first", Pass, start().down("ctrl-c").up("c")),
                ("twice", Fail, start().presses("ctrl-c").presses("ctrl-c")),
                ("still held", Pending, start().down("ctrl-c")),
            ],
        ),
        table(
            json!({"check":"never", "what":{"is":"key","chord":"ctrl-c"},
                "given":{"is":"any_key","origin":"hardware"}}),
            vec![
                ("a plain C is another key", Pass, start().types("ac")),
                ("the chord", Fail, start().types("a").presses("ctrl-c")),
                ("no key", Pending, start().wait(500)),
            ],
        ),
        // Asking for nothing is no question, so it is never answered.
        table(
            json!({"check":"seen", "what":{"is":"any_request"}, "times":{"at_least":0}}),
            vec![("anything", Pending, request(start(), "tab.create"))],
        ),
        table(
            json!({"check":"never", "what":{"is":"any_request"},
                "given":{"is":"key","chord":"ctrl-b"}}),
            vec![
                ("nothing asked", Pass, start().presses("ctrl-b")),
                (
                    "asked after it",
                    Fail,
                    request(start().presses("ctrl-b").wait(700), "tab.create"),
                ),
                ("no key", Pending, start()),
                (
                    "asked before it only",
                    Pass,
                    request(start(), "tab.create").presses("ctrl-b"),
                ),
            ],
        ),
        table(
            json!({"check":"never", "what":{"is":"key_received","phase":"up"},
                "given":{"is":"any_key","origin":"hardware"}}),
            vec![
                (
                    "no release without key reports",
                    Pass,
                    start().types("ab").presses("left"),
                ),
                (
                    "a release",
                    Fail,
                    start().presses("left").got_key("left", KeyPhase::Up),
                ),
                ("no key", Pending, start().wait(500)),
            ],
        ),
        table(
            json!({"check":"follows", "ms":500,
                "first":{"is":"key","chord":"cmd-t","command":"new_tab"},
                "then":{"is":"request","method":"tab.create"}}),
            vec![
                ("at once", Pass, request(new_tab(start()), "tab.create")),
                (
                    "each its own",
                    Pass,
                    request(
                        new_tab(request(new_tab(start()), "tab.create").wait(900)),
                        "tab.create",
                    ),
                ),
                (
                    "one answer for two presses",
                    Fail,
                    request(new_tab(new_tab(start())), "tab.create").wait(900),
                ),
                (
                    "too late",
                    Fail,
                    request(new_tab(start()).wait(600), "tab.create"),
                ),
                ("never", Fail, new_tab(start()).wait(900)),
                ("not yet", Pending, new_tab(start())),
                ("nobody pressed", Pending, request(start(), "tab.create")),
            ],
        ),
        table(
            json!({"check":"kept", "fact":"rows", "across":floating}),
            vec![
                (
                    "the same rows",
                    Pass,
                    window()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 60),
                ),
                (
                    "fewer rows",
                    Fail,
                    window()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 40),
                ),
                (
                    "fewer rows for a moment",
                    Fail,
                    window()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 40)
                        .window(1032.0, 1376.0, 60),
                ),
                (
                    "kept the first time, not the second",
                    Fail,
                    window()
                        .keyboard(Placement::Floating)
                        .keyboard(Placement::Hidden)
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 40),
                ),
                (
                    "nobody floated it",
                    Pending,
                    window().window(1032.0, 1376.0, 40),
                ),
                (
                    "the rows before are unknown",
                    Pending,
                    start()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 40),
                ),
            ],
        ),
        table(
            json!({"check":"kept", "fact":"rows", "across":floating, "until":docked}),
            vec![
                (
                    "docking may take rows",
                    Pass,
                    window()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 60)
                        .keyboard(Placement::Docked)
                        .window(1032.0, 1376.0, 40)
                        .keyboard(Placement::Floating)
                        .keyboard(Placement::Docked),
                ),
                (
                    "floating may not",
                    Fail,
                    window()
                        .keyboard(Placement::Floating)
                        .window(1032.0, 1376.0, 40)
                        .keyboard(Placement::Docked),
                ),
                (
                    "not docked yet",
                    Pending,
                    window().keyboard(Placement::Floating),
                ),
            ],
        ),
        table(
            json!({"check":"changed", "fact":{"generation":"h1"},
                "across":{"is":"link","state":"disconnected"}}),
            vec![
                (
                    "a new connection",
                    Pass,
                    start()
                        .link(LinkState::Connected, 4)
                        .link(LinkState::Disconnected, 4)
                        .link(LinkState::Connected, 5),
                ),
                (
                    "the old one came back",
                    Pending,
                    start()
                        .link(LinkState::Connected, 4)
                        .link(LinkState::Disconnected, 4)
                        .link(LinkState::Connected, 4),
                ),
                (
                    "the connection before is unknown",
                    Pending,
                    start()
                        .link(LinkState::Disconnected, 4)
                        .link(LinkState::Connected, 5),
                ),
                (
                    "never broken",
                    Pending,
                    start().link(LinkState::Connected, 5),
                ),
            ],
        ),
        table(
            json!({"check":"is", "fact":{"screen":"select"}, "value":false,
                "given":{"is":"key","chord":"ctrl-a"}}),
            vec![
                (
                    "off after the key",
                    Pass,
                    start()
                        .screen("select", json!(true))
                        .presses("ctrl-a")
                        .screen("select", json!(false)),
                ),
                (
                    "still on",
                    Pending,
                    start().screen("select", json!(true)).presses("ctrl-a"),
                ),
                (
                    "on again at the end",
                    Pending,
                    start()
                        .presses("ctrl-a")
                        .screen("select", json!(false))
                        .screen("select", json!(true)),
                ),
                (
                    "off without the key",
                    Pending,
                    start().screen("select", json!(false)),
                ),
            ],
        ),
        table(
            json!({"check":"moved", "fact":"rows", "fewer":true, "across":docked}),
            vec![
                (
                    "fewer rows",
                    Pass,
                    window()
                        .keyboard(Placement::Docked)
                        .window(1032.0, 1376.0, 40),
                ),
                (
                    "more rows",
                    Fail,
                    window()
                        .keyboard(Placement::Docked)
                        .window(1032.0, 1376.0, 70),
                ),
                (
                    "the same rows",
                    Pending,
                    window()
                        .keyboard(Placement::Docked)
                        .window(1032.0, 1376.0, 60),
                ),
                (
                    "the rows before are unknown",
                    Pending,
                    start()
                        .keyboard(Placement::Docked)
                        .window(1032.0, 1376.0, 40),
                ),
                ("not docked", Pending, window().window(1032.0, 1376.0, 40)),
            ],
        ),
        table(
            json!({"check":"answer", "question":"where", "is":["clause"], "unsure":["unseen"]}),
            vec![
                ("the right place", Pass, start().answer("where", "clause")),
                (
                    "changed their mind",
                    Fail,
                    start().answer("where", "clause").answer("where", "end"),
                ),
                ("another place", Fail, start().answer("where", "end")),
                ("did not look", Pending, start().answer("where", "unseen")),
                (
                    "another question",
                    Pending,
                    start().answer("lines", "clause"),
                ),
            ],
        ),
        table(
            json!({"check":"auto", "name":"keychain"}),
            vec![
                ("passed", Pass, start().auto("keychain", true)),
                ("failed", Fail, start().auto("keychain", false)),
                (
                    "failed the second time",
                    Fail,
                    start().auto("keychain", true).auto("keychain", false),
                ),
                ("another one", Pending, start().auto("model", true)),
            ],
        ),
        table(
            json!({"check":"no_stall", "ms":100, "given":{"is":"lifecycle","phase":"active"}}),
            vec![
                (
                    "short frames",
                    Pass,
                    start()
                        .lifecycle(Phase::Active)
                        .add(Event::Stall { ms: 60 }),
                ),
                (
                    "a long frame",
                    Fail,
                    start()
                        .lifecycle(Phase::Active)
                        .add(Event::Stall { ms: 400 }),
                ),
                ("before it", Pending, start().add(Event::Stall { ms: 400 })),
            ],
        ),
    ]
}
