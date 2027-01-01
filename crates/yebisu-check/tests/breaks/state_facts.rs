//! Facts that are compared with each other, with a moment before, and the
//! connection that input came over.
use crate::support::{AREA, Table, Tape, Want::*, at, painted, rect, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, LinkState, Received, Size};

fn grid(tape: Tape, columns: u16, rows: u16) -> Tape {
    tape.wait(300).add(Event::Geometry {
        width: 1376.0,
        height: 1032.0,
        columns,
        rows,
        terminal: AREA,
        screen: Some(Size {
            w: 1376.0,
            h: 1032.0,
        }),
        cell: None,
    })
}

fn told(tape: Tape, columns: u16, rows: u16) -> Tape {
    tape.request("resize", json!({"columns": columns, "rows": rows}))
}

fn over(tape: Tape, link: u64, text: &str) -> Tape {
    tape.add(Event::Received {
        at: at("h1/p1"),
        what: Received::Text(text.into()),
        bytes: None,
        link: Some(link),
    })
}

pub fn tables() -> Vec<Table> {
    let start = || told(grid(tape(), 120, 40), 120, 40).begin().wait(300);
    let turned = || grid(start(), 80, 60);
    let layout = |tape: Tape, panes: serde_json::Value| tape.screen("layout.panes", panes);
    let four = json!([{"id":"p1"},{"id":"p2"},{"id":"p3"},{"id":"p4"}]);
    let zoom = json!({"is":"request","method":"pane.zoom"});
    let side = |tape: Tape, x: f32| {
        tape.add(painted(
            "sidebar",
            Some("full"),
            Some(rect(x, 0.0, 200.0, 900.0)),
        ))
    };
    let attached = || {
        tape()
            .request("attach", json!({"link": 1}))
            .begin()
            .wait(300)
    };
    let reconnected = || {
        attached()
            .host("drop")
            .wait(500)
            .request("attach", json!({"link": 2}))
            .link(LinkState::Connected, 2)
    };
    vec![
        table(
            json!({"check":"is", "fact":{"host_size":"h1"}, "same_as":"size", "given":{"is":"rotated"}}),
            vec![
                (
                    "the host was told the new size",
                    Pass,
                    told(tape_rotated(), 80, 60),
                ),
                ("the host still has the old one", Pending, tape_rotated()),
                ("no rotation", Pending, start()),
            ],
        ),
        table(
            json!({"check":"is", "fact":{"screen":"layout.panes"},
                "as_before":zoom, "given":{"is":"after","first":zoom,"then":zoom}}),
            vec![
                (
                    "the four panes are back",
                    Pass,
                    layout(
                        layout(
                            layout(start(), four.clone()).request("pane.zoom", json!({})),
                            json!([{"id":"p2"}]),
                        )
                        .request("pane.zoom", json!({})),
                        four.clone(),
                    ),
                ),
                (
                    "one of them is missing",
                    Pending,
                    layout(
                        layout(
                            layout(start(), four.clone()).request("pane.zoom", json!({})),
                            json!([{"id":"p2"}]),
                        )
                        .request("pane.zoom", json!({})),
                        json!([{"id":"p1"},{"id":"p2"},{"id":"p3"}]),
                    ),
                ),
                (
                    "nobody knows how it was",
                    Pending,
                    layout(
                        start()
                            .request("pane.zoom", json!({}))
                            .request("pane.zoom", json!({})),
                        four.clone(),
                    ),
                ),
            ],
        ),
        table(
            json!({"check":"is", "fact":{"drawn":"sidebar"}, "as_before":{"is":"rotated"},
                "slack":1.0, "given":{"is":"rotated"}}),
            vec![
                ("within a point", Pass, side(rotate(side(tall(), 0.0)), 0.8)),
                (
                    "two points off",
                    Pending,
                    side(rotate(side(tall(), 0.0)), 2.0),
                ),
                (
                    "gone",
                    Pending,
                    rotate(side(tall(), 0.0)).add(painted("sidebar", None, None)),
                ),
            ],
        ),
        table(
            json!({"check":"is", "fact":{"drawn":"sidebar"}, "value":{"text":"full"}, "given":{"is":"start"}}),
            vec![
                ("only the text is asked for", Pass, side(turned(), 7.0)),
                (
                    "another text",
                    Pending,
                    turned().part("sidebar", "rail", rect(0.0, 0.0, 9.0, 9.0)),
                ),
            ],
        ),
        // `null` asks for null and is no missing value.
        table(
            json!({"check":"is", "fact":{"menu":"edit"}, "value":null, "given":{"is":"menu","name":"edit"}}),
            vec![
                ("it closed", Pass, menu(menu(start(), &["copy"]), &[])),
                ("it is open", Pending, menu(start(), &["copy"])),
            ],
        ),
        table(
            json!({"check":"changed", "fact":"client", "across":{"is":"host","did":"drop"}}),
            vec![
                (
                    "the text client was replaced",
                    Pass,
                    client(client(start(), 1).host("drop"), 2),
                ),
                (
                    "it is still the old one",
                    Pending,
                    client(client(start(), 1).host("drop"), 1),
                ),
            ],
        ),
        table(
            json!({"check":"is", "fact":"responder", "value":"text", "given":{"is":"host","did":"drop"}}),
            vec![
                (
                    "the view that takes text",
                    Pass,
                    client(start().host("drop"), 1),
                ),
                ("nobody has the keys", Pending, start().host("drop")),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"ab", "over":"new"}),
            vec![
                (
                    "over the new connection",
                    Pass,
                    over(reconnected(), 2, "ab"),
                ),
                (
                    "over the old one",
                    Fail,
                    over(attached().host("drop"), 1, "ab"),
                ),
                (
                    "a host that does not count",
                    Pending,
                    reconnected().got_text("ab"),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"ab", "over":"same"}),
            vec![
                ("the link stayed", Pass, over(attached(), 1, "ab")),
                ("a new one", Fail, over(reconnected(), 2, "ab")),
                (
                    "nobody knows which one was there",
                    Pending,
                    over(tape().wait(300), 1, "ab"),
                ),
            ],
        ),
    ]
}

fn menu(tape: Tape, items: &[&str]) -> Tape {
    tape.add(Event::Menu {
        name: "edit".into(),
        items: items.iter().map(|item| (*item).to_owned()).collect(),
        id: Some(3),
        picked: None,
        ended: None,
    })
}

fn client(tape: Tape, client: u64) -> Tape {
    tape.add(Event::Focus {
        field: yebisu_check::event::Field::Terminal,
        takes_text: true,
        responder: Some("text".into()),
        client: Some(client),
    })
}

fn tall() -> Tape {
    tape().window(1032.0, 1376.0, 60).begin().wait(300)
}

fn rotate(tape: Tape) -> Tape {
    tape.landscape()
}

/// Turned to a grid of 80 by 60, from one the host knew.
fn tape_rotated() -> Tape {
    let tape = told(tall(), 100, 60);
    tape.wait(300).add(Event::Geometry {
        width: 1376.0,
        height: 1032.0,
        columns: 80,
        rows: 60,
        terminal: AREA,
        screen: None,
        cell: None,
    })
}
