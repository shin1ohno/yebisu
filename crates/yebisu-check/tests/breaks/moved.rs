//! How a contact moves, which modifiers are held, how the keyboard lies, and what a
//! border that is moved does to the panes.
use crate::support::{Table, Tape, Want::*, rect, table, tape};
use serde_json::{Value, json};
use yebisu_check::event::{Event, Origin, Placement, Pointer, Rect, Size, TouchPhase};

const FINGER: Pointer = Pointer::Finger;

/// A finger that goes through these places, one every `pause` ms.
fn path(tape: Tape, pause: u64, places: &[(f32, f32)]) -> Tape {
    let last = places.len() - 1;
    places
        .iter()
        .enumerate()
        .fold(tape, |tape, (index, (x, y))| {
            let phase = match index {
                0 => TouchPhase::Began,
                index if index == last => TouchPhase::Ended,
                _ => TouchPhase::Moved,
            };
            tape.wait(pause).touch(FINGER, phase, *x, *y)
        })
}

fn taps(tape: Tape, pause: u64, places: &[(f32, f32)]) -> Tape {
    places.iter().fold(tape, |tape, place| {
        path(tape.wait(pause), 10, &[*place, *place])
    })
}

fn seen(what: Value) -> Value {
    json!({"check":"seen","times":{"exactly":1},"what":what})
}

fn touches() -> Vec<Table> {
    let start = || tape().window(1376.0, 1032.0, 42).wait(300);
    let tremble = json!({"is":"dragged","pointer":"finger","at_least":1.0,"at_most":8.0});
    let quick =
        json!({"is":"dragged","pointer":"finger","on":"terminal","at_least":8.0,"within":300});
    let tap = json!({"is":"touched","pointer":"finger","phase":"began"});
    let double = json!({"is":"twice","of":tap});
    let outside = json!({"is":"touched","on":"terminal","ended_off":"terminal"});
    let third = json!({"is":"nth","n":3,"of":{"is":"touched","phase":"began"}});
    let to = |x: f32| path(start(), 60, &[(500.0, 300.0), (x, 300.0), (x, 301.0)]);
    vec![
        table(
            seen(tremble),
            vec![
                ("it trembles", Pass, to(505.0)),
                (
                    "it lies still",
                    Pending,
                    path(start(), 60, &[(500.0, 300.0), (500.5, 300.0)]),
                ),
                ("it goes too far", Pending, to(520.0)),
                (
                    "twice",
                    Fail,
                    path(
                        to(505.0),
                        60,
                        &[(500.0, 300.0), (503.0, 300.0), (500.0, 300.0)],
                    ),
                ),
                ("still down", Pending, {
                    start()
                        .touch(FINGER, TouchPhase::Began, 500.0, 300.0)
                        .touch(FINGER, TouchPhase::Moved, 504.0, 300.0)
                }),
            ],
        ),
        table(
            seen(quick),
            vec![
                ("at once", Pass, to(600.0)),
                (
                    "after a hold",
                    Pending,
                    path(
                        start(),
                        700,
                        &[(500.0, 300.0), (600.0, 300.0), (600.0, 300.0)],
                    ),
                ),
                ("not far", Pending, to(505.0)),
                (
                    "beside the terminal",
                    Pending,
                    path(
                        start(),
                        60,
                        &[(20.0, 300.0), (100.0, 300.0), (100.0, 300.0)],
                    ),
                ),
                (
                    "again",
                    Fail,
                    path(
                        to(600.0),
                        60,
                        &[(500.0, 300.0), (600.0, 300.0), (600.0, 300.0)],
                    ),
                ),
            ],
        ),
        table(
            seen(double),
            vec![
                (
                    "a double tap",
                    Pass,
                    taps(start(), 100, &[(500.0, 300.0), (505.0, 304.0)]),
                ),
                ("one tap", Pending, taps(start(), 100, &[(500.0, 300.0)])),
                (
                    "too slow",
                    Pending,
                    taps(start(), 600, &[(500.0, 300.0), (505.0, 304.0)]),
                ),
                (
                    "somewhere else",
                    Pending,
                    taps(start(), 100, &[(500.0, 300.0), (700.0, 304.0)]),
                ),
                (
                    "three are one",
                    Pass,
                    taps(start(), 100, &[(500.0, 300.0); 3]),
                ),
                (
                    "four are two",
                    Fail,
                    taps(start(), 100, &[(500.0, 300.0); 4]),
                ),
            ],
        ),
        table(
            seen(outside),
            vec![
                (
                    "let go over the tabs",
                    Pass,
                    path(start(), 60, &[(500.0, 300.0), (500.0, 20.0)]),
                ),
                (
                    "let go in the terminal",
                    Pending,
                    path(start(), 60, &[(500.0, 300.0), (500.0, 90.0)]),
                ),
                (
                    "begun outside",
                    Pending,
                    path(start(), 60, &[(500.0, 20.0), (500.0, 20.0)]),
                ),
                (
                    "twice",
                    Fail,
                    path(
                        path(start(), 60, &[(500.0, 300.0), (500.0, 20.0)]),
                        60,
                        &[(500.0, 300.0), (500.0, 20.0)],
                    ),
                ),
            ],
        ),
        table(
            json!({"check":"follows","first":third,"then":{"is":"copied"}}),
            vec![
                (
                    "after the third",
                    Pass,
                    taps(start(), 600, &[(500.0, 300.0); 3]).clipboard(2, "a"),
                ),
                (
                    "after the second",
                    Pending,
                    taps(
                        taps(start(), 600, &[(500.0, 300.0); 2]).clipboard(2, "a"),
                        600,
                        &[(500.0, 300.0)],
                    ),
                ),
                (
                    "only two",
                    Pending,
                    taps(start(), 600, &[(500.0, 300.0); 2]).clipboard(2, "a"),
                ),
            ],
        ),
    ]
}

fn modifiers() -> Vec<Table> {
    let start = || tape().wait(300);
    let click = json!({"is":"touched","phase":"began"});
    let held = json!({"check":"was","fact":"modifiers","value":{"cmd":true},"moment":click});
    let free = json!({"check":"was","fact":"modifiers","value":{"cmd":false},"moment":click});
    let synthetic = |tape: Tape| {
        tape.add(Event::Modifiers {
            ctrl: false,
            alt: false,
            shift: false,
            cmd: true,
            origin: Some(Origin::Synthetic),
        })
    };
    let let_go = json!({"is":"after","first":{"is":"modifiers","cmd":true},
        "then":{"is":"modifiers","cmd":false}});
    vec![
        table(
            held,
            vec![
                ("held", Pass, start().command(true).tap().command(false)),
                (
                    "let go before",
                    Fail,
                    start().command(true).command(false).tap(),
                ),
                ("no click", Pending, start().command(true)),
                ("nobody held anything", Pending, start().tap()),
                ("not by a hand", Pending, synthetic(start()).tap()),
                (
                    "held since the gesture before",
                    Pass,
                    tape().command(true).begin().tap(),
                ),
            ],
        ),
        table(
            free,
            vec![
                ("free", Pass, start().command(true).command(false).tap()),
                ("it sticks", Fail, start().command(true).tap()),
                ("no click", Pending, start().command(true).command(false)),
            ],
        ),
        table(
            seen(let_go),
            vec![
                (
                    "down and up",
                    Pass,
                    start().command(true).wait(900).command(false),
                ),
                ("still down", Pending, start().command(true).wait(900)),
                ("only up", Pending, start().command(false)),
                (
                    "twice",
                    Fail,
                    start()
                        .command(true)
                        .command(false)
                        .command(true)
                        .command(false),
                ),
            ],
        ),
    ]
}

/// The keyboard of an iPad mini in portrait, `raised` points above the edge.
fn keyboard(tape: Tape, x: f32, width: f32, raised: f32) -> Tape {
    tape.wait(200).add(Event::Keyboard {
        placement: Placement::Split,
        frame: rect(x, 1133.0 - raised - 336.0, width, 336.0),
        hardware: false,
        language: None,
    })
}

fn place() -> Vec<Table> {
    let mini = || tape().window(744.0, 1133.0, 40).wait(300);
    let low = json!({"is":"keyboard","wide":true,"raised_up_to":120.0});
    let high = json!({"is":"keyboard","wide":true,"raised_over":120.0});
    let small = json!({"is":"keyboard","wide":false});
    let tall = json!({"is":"keyboard","high":330.0});
    // A cell is 20 points high and the terminal begins at 50.
    let painted = |tape: Tape, rows: u16| {
        tape.add(Event::Frame {
            host: "h1".into(),
            generation: 1,
            columns: 90,
            rows,
            kept: false,
            marks: Vec::new(),
        })
    };
    let given = json!({"is":"keyboard"});
    let placed = |part: &str, how: &str, other: &str| json!({"check":"placed","part":part,how:other,"given":given,"always":true});
    let row = |tape: Tape, rect: Rect| tape.part("key_row", "", rect);
    let bar = |tape: Tape, x: f32| {
        tape.part("highlight", "", rect(300.0, 200.0, 100.0, 20.0))
            .part("edit_bar", "", rect(x, 150.0, 300.0, 44.0))
    };
    let centred = json!({"check":"placed","part":"edit_bar","centred_on":"highlight","off":8.0,
        "given":{"is":"selected"},"always":true});
    let selected = |tape: Tape| {
        tape.add(Event::Selection {
            text: Some("a".into()),
            range: true,
        })
        .wait(300)
    };
    let chip = |x: f32| {
        let tape = mini().part("status.shortcuts", "", rect(600.0, 0.0, 90.0, 20.0));
        keyboard(
            tape.part("hardware_keyboard", "", rect(x, 0.0, 100.0, 20.0)),
            0.0,
            744.0,
            0.0,
        )
        .wait(300)
    };
    vec![
        table(
            seen(low),
            vec![
                ("at the bottom", Pass, keyboard(mini(), 0.0, 744.0, 50.0)),
                ("raised", Pending, keyboard(mini(), 0.0, 744.0, 300.0)),
                ("small", Pending, keyboard(mini(), 40.0, 320.0, 50.0)),
                (
                    "twice",
                    Fail,
                    keyboard(keyboard(mini(), 0.0, 744.0, 50.0), 0.0, 744.0, 60.0),
                ),
            ],
        ),
        table(
            seen(high),
            vec![
                ("raised", Pass, keyboard(mini(), 0.0, 744.0, 300.0)),
                ("at the bottom", Pending, keyboard(mini(), 0.0, 744.0, 50.0)),
                (
                    "no window is known",
                    Pending,
                    keyboard(tape(), 0.0, 744.0, 300.0),
                ),
            ],
        ),
        table(
            seen(small),
            vec![
                ("small", Pass, keyboard(mini(), 40.0, 320.0, 50.0)),
                ("whole", Pending, keyboard(mini(), 0.0, 744.0, 50.0)),
            ],
        ),
        table(
            seen(tall),
            vec![
                ("with its letters", Pass, keyboard(mini(), 0.0, 744.0, 50.0)),
                (
                    "only its bar",
                    Pending,
                    mini().add(Event::Keyboard {
                        placement: Placement::Docked,
                        frame: rect(0.0, 1078.0, 744.0, 55.0),
                        hardware: true,
                        language: None,
                    }),
                ),
            ],
        ),
        table(
            placed("last_row", "above", "keyboard"),
            vec![
                (
                    "it ends above the keyboard",
                    Pass,
                    keyboard(painted(mini(), 30), 0.0, 744.0, 50.0).wait(300),
                ),
                (
                    "it lies under the keyboard",
                    Fail,
                    keyboard(painted(mini(), 40), 0.0, 744.0, 50.0).wait(300),
                ),
                ("no keyboard", Pending, painted(mini(), 40)),
                (
                    "nothing was painted",
                    Pending,
                    keyboard(mini(), 0.0, 744.0, 50.0).wait(300),
                ),
            ],
        ),
        table(
            placed("last_row", "below", "keyboard"),
            vec![
                (
                    "below the raised keyboard",
                    Pass,
                    keyboard(painted(mini(), 50), 0.0, 744.0, 300.0).wait(300),
                ),
                (
                    "under it",
                    Fail,
                    keyboard(painted(mini(), 30), 0.0, 744.0, 300.0).wait(300),
                ),
                ("no keyboard", Pending, painted(mini(), 50)),
            ],
        ),
        table(
            placed("key_row", "spans", "window"),
            vec![
                (
                    "from edge to edge",
                    Pass,
                    keyboard(row(mini(), rect(0.0, 700.0, 744.0, 44.0)), 0.0, 744.0, 50.0)
                        .wait(300),
                ),
                (
                    "narrower",
                    Fail,
                    keyboard(row(mini(), rect(0.0, 700.0, 700.0, 44.0)), 0.0, 744.0, 50.0)
                        .wait(300),
                ),
                (
                    "not painted",
                    Fail,
                    keyboard(mini(), 0.0, 744.0, 50.0).wait(300),
                ),
                (
                    "no keyboard",
                    Pending,
                    row(mini(), rect(0.0, 700.0, 744.0, 44.0)),
                ),
            ],
        ),
        table(
            centred,
            vec![
                ("over the text", Pass, selected(bar(mini(), 204.0))),
                ("to one side", Fail, selected(bar(mini(), 260.0))),
                ("nothing selected", Pending, bar(mini(), 204.0)),
            ],
        ),
        table(
            placed("hardware_keyboard", "left_of", "status.shortcuts"),
            vec![
                ("left of it", Pass, chip(500.0)),
                ("over it", Fail, chip(540.0)),
                ("right of it", Fail, chip(690.0)),
                ("no keyboard", Pending, mini()),
            ],
        ),
    ]
}

/// The panes `1 | 2 over 3 | 4`, with the border behind the first at `x`.
fn panes(tape: Tape, x: u16) -> Tape {
    let pane = |id: &str, x: u16, y: u16, w: u16, h: u16| json!({"id":id,"rect":{"x":x,"y":y,"w":w,"h":h}});
    tape.screen(
        "layout.panes",
        json!([
            pane("p1", 0, 0, x, 40),
            pane("p2", x + 1, 0, 60 - x, 20),
            pane("p3", x + 1, 21, 60 - x, 19),
            pane("p4", 62, 0, 30, 40)
        ]),
    )
}

fn borders() -> Vec<Table> {
    let drag = json!({"is":"touched","phase":"ended"});
    let moved = json!({"check":"panes_resized","across":drag});
    let closed = json!({"check":"panes_resized","across":drag,"gone":"p3"});
    let start = || panes(tape(), 30).begin();
    let others = |value: Value| start().tap().screen("layout.panes", value).wait(1500);
    let pane = |id: &str, x: u16, y: u16, w: u16, h: u16| json!({"id":id,"rect":{"x":x,"y":y,"w":w,"h":h}});
    let after = |second: u16| {
        others(json!([
            pane("p1", 0, 0, 30, 40),
            pane("p2", 31, 0, 30, second),
            pane("p4", 62, 0, 30, 40)
        ]))
    };
    vec![
        table(
            moved,
            vec![
                ("the border moved", Pass, panes(start().tap(), 36)),
                ("and back", Pass, panes(panes(start().tap(), 36), 33)),
                ("nothing moved", Fail, panes(start().tap(), 30).wait(1500)),
                (
                    "a pane that is not beside it changed",
                    Fail,
                    others(json!([
                        pane("p1", 0, 0, 36, 40),
                        pane("p2", 37, 0, 24, 20),
                        pane("p3", 37, 21, 24, 19),
                        pane("p4", 60, 0, 32, 40)
                    ])),
                ),
                (
                    "one side grew by more",
                    Fail,
                    others(json!([
                        pane("p1", 0, 0, 36, 40),
                        pane("p2", 37, 0, 20, 20),
                        pane("p3", 37, 21, 20, 19),
                        pane("p4", 62, 0, 30, 40)
                    ])),
                ),
                ("a pane is gone", Fail, after(40)),
                ("no drag", Pending, panes(start(), 36)),
            ],
        ),
        table(
            closed,
            vec![
                ("its neighbour has the room", Pass, after(40)),
                ("nobody has it", Pending, start().tap()),
                (
                    "another one is gone",
                    Fail,
                    others(json!([
                        pane("p1", 0, 0, 30, 40),
                        pane("p3", 31, 0, 30, 40),
                        pane("p4", 62, 0, 30, 40)
                    ])),
                ),
                ("its neighbour shrank", Fail, after(10)),
                ("no tap", Pending, panes(tape().begin(), 30)),
            ],
        ),
    ]
}

/// The screen of the iPad and a picture of it.
fn pictures() -> Vec<Table> {
    let screen = || {
        tape()
            .add(Event::Geometry {
                width: 1376.0,
                height: 1032.0,
                columns: 100,
                rows: 42,
                terminal: rect(0.0, 0.0, 1376.0, 1000.0),
                screen: Some(Size {
                    w: 1376.0,
                    h: 1032.0,
                }),
                cell: None,
            })
            .begin()
    };
    let image = |tape: Tape, width: u32, height: u32| {
        tape.wait(300).got(yebisu_check::event::Received::Image {
            bytes: 1000,
            width,
            height,
        })
    };
    vec![table(
        json!({"check":"image_of_the_screen"}),
        vec![
            ("whole", Pass, image(screen(), 2752, 2064)),
            ("scaled down", Pass, image(screen(), 2000, 1500)),
            ("taken upright", Pass, image(screen(), 2064, 2752)),
            ("a part of it", Fail, image(screen(), 2752, 1900)),
            (
                "another picture",
                Fail,
                image(image(screen(), 2752, 2064), 40, 40),
            ),
            ("none", Pending, screen()),
            ("no screen is known", Pending, image(tape(), 2752, 2064)),
        ],
    )]
}

/// Rows of the sidebar, 40 points high, and a finger on them.
fn rows() -> Vec<Table> {
    let board = || {
        ["h1/w1", "h1/w2", "h1/agent/p3"]
            .iter()
            .zip(0_u8..)
            .fold(tape(), |tape, (row, at)| {
                let top = 100.0 + 40.0 * f32::from(at);
                tape.part(&format!("row:{row}"), "", rect(0.0, top, 200.0, 40.0))
            })
            .begin()
            .wait(300)
    };
    let taps_at = |tape: Tape, y: f32| path(tape, 60, &[(100.0, y), (100.0, y)]);
    let asks = |tape: Tape, method: &str, target: &str| {
        tape.wait(20).add(Event::Request {
            host: "h1".into(),
            method: method.into(),
            target: Some(target.into()),
            args: serde_json::Map::new(),
        })
    };
    let space = json!({"check":"aims","on":"row:h1/w*","method":"space.focus"});
    let agent = json!({"check":"aims","on":"row:h1/agent/*","method":"pane.focus"});
    let middle = json!({"is":"touched","on":"row:h1/w2","within":15.0,"phase":"began"});
    let at = |x: f32, y: f32| path(board(), 60, &[(x, y), (x, y)]);
    vec![
        table(
            space,
            vec![
                (
                    "the row under the finger",
                    Pass,
                    asks(taps_at(board(), 160.0), "space.focus", "w2"),
                ),
                (
                    "the one above it",
                    Fail,
                    asks(taps_at(board(), 160.0), "space.focus", "w1"),
                ),
                (
                    "twice",
                    Fail,
                    asks(
                        asks(taps_at(board(), 160.0), "space.focus", "w2"),
                        "space.focus",
                        "w2",
                    ),
                ),
                (
                    "each of two",
                    Pass,
                    asks(
                        taps_at(asks(taps_at(board(), 110.0), "space.focus", "w1"), 160.0),
                        "space.focus",
                        "w2",
                    ),
                ),
                (
                    "the second gives nothing",
                    Pending,
                    taps_at(asks(taps_at(board(), 110.0), "space.focus", "w1"), 160.0),
                ),
                ("no finger", Pending, asks(board(), "space.focus", "w2")),
                (
                    "beside the rows",
                    Pending,
                    asks(taps_at(board(), 500.0), "space.focus", "w2"),
                ),
            ],
        ),
        table(
            agent,
            vec![
                (
                    "the pane of the agent",
                    Pass,
                    asks(taps_at(board(), 190.0), "pane.focus", "p3"),
                ),
                (
                    "another pane",
                    Fail,
                    asks(taps_at(board(), 190.0), "pane.focus", "p1"),
                ),
            ],
        ),
        table(
            seen(middle),
            vec![
                ("in the middle", Pass, at(110.0, 165.0)),
                ("at the edge", Pending, at(110.0, 178.0)),
                ("in the outer quarter", Pending, at(20.0, 160.0)),
                ("on another row", Pending, at(110.0, 120.0)),
                (
                    "twice",
                    Fail,
                    path(at(110.0, 165.0), 60, &[(100.0, 160.0), (100.0, 160.0)]),
                ),
            ],
        ),
    ]
}

/// The window against the screen of the iPad.
fn windows() -> Vec<Table> {
    let window = |tape: Tape, width: f32, height: f32| {
        tape.wait(200).add(Event::Geometry {
            width,
            height,
            columns: 60,
            rows: 30,
            terminal: rect(0.0, 0.0, width, height),
            screen: Some(Size {
                w: 1376.0,
                h: 1032.0,
            }),
            cell: None,
        })
    };
    let kind = |kind: &str| json!({"check":"is","fact":"window_kind","value":kind,"given":{"is":"resized"}});
    let from = || window(tape(), 1376.0, 1032.0).begin();
    vec![
        table(
            kind("free"),
            vec![
                ("smaller both ways", Pass, window(from(), 600.0, 700.0)),
                ("beside another app", Pending, window(from(), 600.0, 1032.0)),
                ("nobody changed it", Pending, from()),
            ],
        ),
        table(
            kind("beside"),
            vec![
                ("as high as the screen", Pass, window(from(), 600.0, 1032.0)),
                ("free", Pending, window(from(), 600.0, 700.0)),
            ],
        ),
        table(
            kind("full"),
            vec![
                (
                    "full again",
                    Pass,
                    window(window(from(), 600.0, 700.0), 1376.0, 1032.0),
                ),
                ("free", Pending, window(from(), 600.0, 700.0)),
            ],
        ),
    ]
}

pub fn tables() -> Vec<Table> {
    [
        touches(),
        modifiers(),
        place(),
        borders(),
        pictures(),
        rows(),
        windows(),
    ]
    .into_iter()
    .flatten()
    .collect()
}
