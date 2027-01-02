//! What each pattern of the catalog matches, and the nearest thing it does not.
mod support;

use serde_json::{Value, json};
use support::{Tape, Want, check, kind, tape};
use yebisu_check::event::{
    Event, Field, KeyPhase, LinkState, Origin, Outcome, Phase, Placement, Pointer, Received,
    TouchPhase,
};

/// The records before the gesture: a portrait window and a running app.
fn start() -> Tape {
    tape()
        .add(Event::Launch { pid: 1 })
        .window(800.0, 1000.0, 50)
        .begin()
}

fn request(tape: Tape, method: &str, target: Option<&str>) -> Tape {
    tape.add(Event::Request {
        host: "h1".into(),
        method: method.into(),
        target: target.map(str::to_owned),
        args: serde_json::Map::new(),
    })
}

fn focus(tape: Tape, field: Field) -> Tape {
    tape.add(Event::Focus {
        field,
        takes_text: true,
        client: None,
        responder: None,
    })
}

/// Another app put something of these types on the pasteboard.
fn holds(types: &[&str]) -> Tape {
    start().add(Event::Clipboard {
        change: 4,
        text: None,
        types: types.iter().map(|name| (*name).to_owned()).collect(),
        own: Some(false),
        put: None,
    })
}

fn selection(tape: Tape, text: Option<&str>, range: bool) -> Tape {
    tape.add(Event::Selection {
        text: text.map(str::to_owned),
        range,
    })
}

fn clipboard(tape: Tape, text: Option<&str>) -> Tape {
    tape.add(Event::Clipboard {
        change: 1,
        text: text.map(str::to_owned),
        own: None,
        put: None,
        types: Vec::new(),
    })
}

fn menu(tape: Tape, name: &str, items: &[&str]) -> Tape {
    tape.add(Event::Menu {
        name: name.into(),
        items: items.iter().map(|item| (*item).to_owned()).collect(),
        ended: None,
        id: None,
        picked: None,
    })
}

fn touch(tape: Tape, pointer: Pointer, phase: TouchPhase) -> Tape {
    tape.add(Event::Touch {
        phase,
        pointer,
        x: 1.0,
        y: 1.0,
        button: None,
        cell: None,
        on: None,
    })
}

fn marked(field: Field, text: &str, accepted: bool) -> Tape {
    start().add(Event::Mark {
        field,
        text: text.into(),
        selected: None,
        accepted,
        at: None,
        client: None,
        retired: false,
    })
}

fn committed(field: Field, text: &str, composing: bool, accepted: bool) -> Tape {
    start().add(Event::Commit {
        field,
        text: text.into(),
        composing,
        accepted,
        client: None,
        retired: false,
        via: None,
    })
}

type Row = (Value, Vec<Tape>, Vec<Tape>);

fn text_rows() -> Vec<Row> {
    let key = |chord: &str, phase, origin, outcome| {
        start().add(Event::Key {
            phase,
            chord: chord.into(),
            origin,
            outcome,
            characters: None,
            usage: None,
        })
    };
    use KeyPhase::{Down, Repeat, Up};
    use Origin::{Hardware, KeyBar};
    let ran = |name: &str| Outcome::Command(name.into());
    vec![
        (
            json!({"is":"marked", "field":"find", "contains":"日本"}),
            vec![marked(Field::Find, "は日本語", true)],
            vec![
                marked(Field::Terminal, "は日本語", true),
                marked(Field::Find, "にほん", true),
                marked(Field::Find, "は日本語", false),
            ],
        ),
        (
            json!({"is":"marked"}),
            vec![marked(Field::Rename, "に", true)],
            vec![
                marked(Field::Rename, "", true),
                start().commit("に", true, true),
            ],
        ),
        (
            json!({"is":"committed", "field":"terminal"}),
            vec![committed(Field::Terminal, "日", true, true)],
            vec![
                committed(Field::Find, "日", true, true),
                committed(Field::Terminal, "", true, true),
                committed(Field::Terminal, "a", false, true),
                committed(Field::Terminal, "日", true, false),
            ],
        ),
        (
            json!({"is":"discarded", "field":"terminal"}),
            vec![start().discard()],
            vec![start().add(Event::Discard {
                field: Field::Find,
                why: String::new(),
            })],
        ),
        (
            json!({"is":"key", "chord":"cmd-t", "phase":"down", "origin":"hardware",
                "command":"new_tab"}),
            vec![key("cmd-t", Down, Hardware, ran("new_tab"))],
            vec![
                key("cmd-d", Down, Hardware, ran("new_tab")),
                key("cmd-t", Repeat, Hardware, ran("new_tab")),
                key("cmd-t", Down, KeyBar, ran("new_tab")),
                key("cmd-t", Down, Hardware, ran("split")),
                key("cmd-t", Down, Hardware, Outcome::Terminal),
            ],
        ),
        (
            json!({"is":"any_key", "origin":"key_bar"}),
            vec![key("up", Down, KeyBar, Outcome::Terminal)],
            vec![
                key("up", Down, Hardware, Outcome::Terminal),
                key("up", Up, KeyBar, Outcome::Terminal),
            ],
        ),
        (
            json!({"is":"any_input"}),
            vec![start().got_text("a"), start().got_key("up", Down)],
            vec![start().commit("a", false, true)],
        ),
        (
            json!({"is":"key_received", "chord":"escape", "phase":"up"}),
            vec![start().got_key("esc", Up)],
            vec![
                start().got_key("escape", Down),
                start().got_key("enter", Up),
                start().up("escape"),
            ],
        ),
        (
            json!({"is":"pasted", "text":"abc"}),
            vec![start().got(Received::Paste("abc".into()))],
            vec![
                start().got(Received::Paste("abcd".into())),
                start().got_text("abc"),
            ],
        ),
        (
            json!({"is":"image_pasted"}),
            vec![start().got(Received::Image {
                bytes: 1,
                width: 1,
                height: 1,
            })],
            vec![start().got(Received::Paste("abc".into()))],
        ),
    ]
}

fn screen_rows() -> Vec<Row> {
    vec![
        (
            json!({"is":"request", "method":"pane.focus", "target":"p2"}),
            vec![request(start(), "pane.focus", Some("p2"))],
            vec![
                request(start(), "pane.focus", Some("p1")),
                request(start(), "pane.focus", None),
                request(start(), "pane.split", Some("p2")),
            ],
        ),
        (
            json!({"is":"request", "method":"pane.focus"}),
            vec![
                request(start(), "pane.focus", Some("p2")),
                request(start(), "pane.focus", None),
            ],
            vec![request(start(), "tab.create", None)],
        ),
        (
            json!({"is":"host", "did":"popup"}),
            vec![start().host("popup")],
            vec![start().host("focus_pane p2")],
        ),
        (
            json!({"is":"focus", "field":"find"}),
            vec![focus(start(), Field::Find)],
            vec![focus(start(), Field::Terminal)],
        ),
        (
            json!({"is":"screen", "key":"select", "value":true}),
            vec![start().screen("select", json!(true))],
            vec![
                start().screen("select", json!(false)),
                start().screen("zoomed", json!(true)),
            ],
        ),
        (
            json!({"is":"keyboard", "placement":"docked", "hardware":false}),
            vec![start().keyboard(Placement::Docked)],
            vec![start().keyboard(Placement::Floating)],
        ),
        (
            json!({"is":"rotated"}),
            vec![
                start().window(1000.0, 800.0, 40),
                start().window(1000.0, 800.0, 40).window(800.0, 1000.0, 50),
            ],
            vec![
                start(),
                start().window(700.0, 1000.0, 50),
                start().window(800.0, 1000.0, 40),
                // The first window ever seen turned from nothing.
                tape().window(1000.0, 800.0, 40),
            ],
        ),
        (
            json!({"is":"turned", "to":"landscape"}),
            vec![start().window(1000.0, 800.0, 40)],
            vec![
                start().window(700.0, 1000.0, 50),
                start().begin().window(800.0, 1000.0, 50),
                tape()
                    .window(1000.0, 800.0, 40)
                    .begin()
                    .window(800.0, 1000.0, 50),
                tape()
                    .window(1000.0, 800.0, 40)
                    .begin()
                    .window(1200.0, 800.0, 40),
            ],
        ),
        (
            json!({"is":"resized"}),
            vec![
                start().window(700.0, 1000.0, 50),
                start().window(800.0, 900.0, 50),
            ],
            vec![start().window(800.0, 1000.0, 40)],
        ),
        (
            json!({"is":"narrower_than", "points":600.0}),
            vec![
                start().window(599.0, 1000.0, 50),
                tape()
                    .window(600.0, 900.0, 40)
                    .begin()
                    .window(400.0, 900.0, 40),
            ],
            vec![
                start().window(600.0, 1000.0, 50),
                tape()
                    .window(500.0, 900.0, 40)
                    .begin()
                    .window(400.0, 900.0, 40),
                tape()
                    .window(500.0, 900.0, 40)
                    .begin()
                    .window(700.0, 900.0, 40),
            ],
        ),
        (
            json!({"is":"lifecycle", "phase":"background"}),
            vec![start().lifecycle(Phase::Background)],
            vec![start().lifecycle(Phase::Inactive)],
        ),
        (
            json!({"is":"link", "state":"connected", "host":"h1"}),
            vec![start().link(LinkState::Connected, 2)],
            vec![
                start().link(LinkState::Connecting, 2),
                start().add(Event::Link {
                    host: "h2".into(),
                    state: LinkState::Connected,
                    generation: 1,
                }),
            ],
        ),
        (
            json!({"is":"relaunched"}),
            vec![start().add(Event::Launch { pid: 2 })],
            vec![start(), tape().add(Event::Launch { pid: 1 })],
        ),
        (
            json!({"is":"selected"}),
            vec![selection(start(), Some("ab"), true)],
            vec![
                selection(start(), Some("a"), false),
                selection(start(), None, true),
            ],
        ),
        (
            json!({"is":"deselected"}),
            vec![selection(start(), None, false)],
            vec![selection(start(), Some("a"), false)],
        ),
        (
            json!({"is":"copied", "text":"abc"}),
            vec![clipboard(start(), Some("abc"))],
            vec![clipboard(start(), Some("ab")), clipboard(start(), None)],
        ),
        (
            json!({"is":"copied"}),
            vec![clipboard(start(), Some("abc")), clipboard(start(), None)],
            vec![selection(start(), Some("abc"), true)],
        ),
        (
            json!({"is":"copied", "own":false, "image_only":true}),
            vec![
                holds(&["public.png"]),
                holds(&["other", "public.jpeg"]),
                holds(&["public.heic"]),
            ],
            vec![
                holds(&["public.png", "public.utf8-plain-text"]),
                holds(&["public.jpeg", "public.url"]),
                holds(&["public.utf8-plain-text"]),
                holds(&["other"]),
                holds(&[]),
            ],
        ),
        (
            json!({"is":"menu", "name":"edit"}),
            vec![menu(start(), "edit", &["Paste"])],
            vec![menu(start(), "edit", &[]), menu(start(), "link", &["Open"])],
        ),
        (
            json!({"is":"touched", "pointer":"finger", "phase":"ended"}),
            vec![touch(start(), Pointer::Finger, TouchPhase::Ended)],
            vec![
                touch(start(), Pointer::Pencil, TouchPhase::Ended),
                touch(start(), Pointer::Finger, TouchPhase::Cancelled),
            ],
        ),
        (
            json!({"is":"answered", "question":"q"}),
            vec![start().answer("q", "a")],
            vec![start().answer("r", "a")],
        ),
        (
            json!({"is":"any_of", "of":[{"is":"deselected"}, {"is":"copied"}]}),
            vec![selection(start(), None, false), clipboard(start(), None)],
            vec![selection(start(), Some("a"), true)],
        ),
    ]
}

#[test]
fn a_pattern_matches_its_event_and_not_the_next_one() {
    for (pattern, hits, misses) in text_rows().into_iter().chain(screen_rows()) {
        let seen = check(json!({"check":"seen", "what":pattern, "times":{"at_least":1}}));
        for (index, tape) in hits.iter().enumerate() {
            assert_eq!(
                kind(&tape.judge(&seen)),
                Want::Pass,
                "{pattern}: hit {index}"
            );
        }
        for (index, tape) in misses.iter().enumerate() {
            assert_eq!(
                kind(&tape.judge(&seen)),
                Want::Pending,
                "{pattern}: miss {index}"
            );
        }
    }
}

/// The edit bar stays open behind Copy, and closes with the selection.
#[test]
fn a_bar_tells_of_a_pick_while_it_stays_open() {
    let bar = |items: &[&str], picked: Option<&str>, ended: Option<&str>| Event::Menu {
        name: "edit_bar".into(),
        items: items.iter().map(|item| (*item).to_owned()).collect(),
        id: Some(1),
        picked: picked.map(str::to_owned),
        ended: ended.map(str::to_owned),
    };
    let tape = tape()
        .add(bar(&["Copy", "Paste"], None, None))
        .add(bar(&["Copy", "Paste"], Some("Copy"), None))
        .add(bar(&[], None, Some("closed")));
    let menu = |more: Value| {
        let mut what = json!({"is": "menu", "name": "edit_bar"});
        for (name, value) in more.as_object().into_iter().flatten() {
            what[name] = value.clone();
        }
        json!({"check": "seen", "what": what, "times": {"exactly": 1}})
    };
    for (more, want) in [
        (json!({}), Want::Pass),
        (json!({"picked": "Copy"}), Want::Pass),
        (json!({"picked": "Paste"}), Want::Pending),
        (json!({"ended": "closed"}), Want::Pass),
    ] {
        let verdict = tape.clone().wait(5000).judge(&check(menu(more.clone())));
        assert_eq!(kind(&verdict), want, "{more}: {verdict:?}");
    }
    let open = json!({"check": "is", "fact": {"menu": "edit_bar"}, "value": null,
        "given": {"is": "menu", "name": "edit_bar", "picked": "Copy"}});
    assert_eq!(kind(&tape.judge(&check(open))), Want::Pass);
}
