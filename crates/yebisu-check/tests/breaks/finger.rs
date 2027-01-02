//! What a finger selects and how it scrolls.
use crate::support::{AREA, Table, Tape, Want::*, rect, table, tape};
use serde_json::json;
use yebisu_check::event::{
    At, By, Cells, Event, Pointer, Spot,
    TouchPhase::{self, Began, Cancelled, Ended, Moved},
};

/// A path that a pane of 10 columns wraps once, a line with wide characters and
/// a short one.
const BLOCK: &str = "/tmp/very-long\n日本語 ABC\nend";

/// The block stands at row 5 of a pane that begins at column 20.
fn printed() -> Tape {
    let mut tape = tape();
    tape = tape.add(Event::Host {
        host: "h1".into(),
        did: "block".into(),
        spot: Some(Spot {
            pane: "p1".into(),
            row: 5,
            column: 20,
            columns: 10,
            text: None,
        }),
    });
    tape.begin().wait(300)
}

fn drag(tape: Tape, from: (u16, u16), to: (u16, u16)) -> Tape {
    drag_with(tape, Pointer::Finger, from, to)
}

fn drag_with(tape: Tape, pointer: Pointer, from: (u16, u16), to: (u16, u16)) -> Tape {
    tape.on_cell(pointer, Began, from.0, from.1)
        .on_cell(pointer, Moved, to.0, to.1)
        .on_cell(pointer, Ended, to.0, to.1)
}

fn selected(tape: Tape, text: &str, cells: &[(u16, u16, u16)]) -> Tape {
    tape.add(Event::Selection {
        text: Some(text.into()),
        range: true,
    })
    .add(Event::Drawn {
        part: "highlight".into(),
        field: None,
        text: None,
        on: None,
        rect: Some(rect(0.0, 0.0, 8.0, 20.0)),
        whole: true,
        covered: false,
        cells: cells
            .iter()
            .map(|(row, a, b)| Cells(*row, *a, *b))
            .collect(),
    })
    .wait(300)
}

fn copied(tape: Tape, text: Option<&str>, own: bool) -> Tape {
    tape.add(Event::Clipboard {
        change: 9,
        text: text.map(str::to_owned),
        types: vec!["public.utf8-plain-text".into()],
        own: Some(own),
        put: None,
    })
    .wait(300)
}

fn selects() -> Vec<Table> {
    // 日 is at 20 and 21, 本 at 22 and 23, 語 at 24 and 25, A at 27.
    let word = || drag(printed(), (7, 23), (7, 24));
    let right = [(7, 22, 25)];
    // The path fills its first row: `/tmp/very-` and `long`.
    let path = || drag(printed(), (5, 21), (7, 20));
    let rows = [(5, 21, 29), (6, 20, 29), (7, 20, 21)];
    vec![
        table(
            json!({"check":"selects", "pointer":"finger", "block":BLOCK}),
            vec![
                (
                    "two halves of wide characters make both whole",
                    Pass,
                    selected(word(), "本語", &right),
                ),
                (
                    "backwards",
                    Pass,
                    selected(drag(printed(), (7, 24), (7, 23)), "本語", &right),
                ),
                (
                    "half of a wide character is highlighted",
                    Fail,
                    selected(word(), "本語", &[(7, 23, 25)]),
                ),
                (
                    "one cell too many at the end",
                    Fail,
                    selected(word(), "本語", &[(7, 22, 26)]),
                ),
                (
                    "the highlight is right, the text is not",
                    Fail,
                    selected(word(), "本", &right),
                ),
                (
                    "three rows, each to the edge of the pane",
                    Pass,
                    selected(path(), "tmp/very-\nlong\n日", &rows),
                ),
                (
                    "blanks behind the line may stay dark",
                    Pass,
                    selected(
                        path(),
                        "tmp/very-\nlong      \n日",
                        &[(5, 21, 29), (6, 20, 23), (7, 20, 21)],
                    ),
                ),
                (
                    "it runs into the neighbour pane",
                    Fail,
                    selected(
                        path(),
                        "tmp/very-\nlong\n日",
                        &[(5, 21, 40), (6, 20, 29), (7, 20, 21)],
                    ),
                ),
                (
                    "a row in the middle is missing",
                    Fail,
                    selected(path(), "tmp/very-\nlong\n日", &[(5, 21, 29), (7, 20, 21)]),
                ),
                (
                    "a row below is highlighted too",
                    Fail,
                    selected(word(), "本語", &[(7, 22, 25), (8, 20, 20)]),
                ),
                (
                    "a tap after it",
                    Pass,
                    selected(word(), "本語", &right)
                        .on_cell(Pointer::Finger, Began, 8, 20)
                        .on_cell(Pointer::Finger, Ended, 8, 20),
                ),
                ("nothing was selected", Pending, word()),
                (
                    "with the trackpad",
                    Pending,
                    selected(
                        drag_with(printed(), Pointer::Trackpad, (7, 23), (7, 24)),
                        "本語",
                        &right,
                    ),
                ),
                (
                    "beside the block",
                    Pending,
                    selected(drag(printed(), (2, 23), (2, 24)), "xx", &[(2, 23, 24)]),
                ),
                (
                    "nobody knows where the block is",
                    Pending,
                    selected(drag(tape().wait(300), (7, 23), (7, 24)), "本語", &right),
                ),
            ],
        ),
        table(
            json!({"check":"selects", "pointer":"finger", "block":BLOCK, "clipboard":"one_line"}),
            vec![
                (
                    "the wrapped path is one line, the next one is not",
                    Pass,
                    copied(
                        selected(path(), "tmp/very-\nlong\n日", &rows),
                        Some("tmp/very-long\n日"),
                        true,
                    ),
                ),
                (
                    "a line break inside the path",
                    Fail,
                    copied(
                        selected(path(), "tmp/very-\nlong\n日", &rows),
                        Some("tmp/very-\nlong\n日"),
                        true,
                    ),
                ),
                (
                    "a text yebisu copied and nobody knows",
                    Fail,
                    copied(selected(path(), "tmp/very-\nlong\n日", &rows), None, true),
                ),
                (
                    "another app copied",
                    Pending,
                    copied(
                        selected(path(), "tmp/very-\nlong\n日", &rows),
                        Some("elsewhere"),
                        false,
                    ),
                ),
                (
                    "nothing was copied",
                    Pending,
                    selected(path(), "tmp/very-\nlong\n日", &rows),
                ),
            ],
        ),
        table(
            json!({"check":"selects", "pointer":"finger", "block":"a👩‍💻b🇯🇵c", "clipboard":"lines"}),
            vec![
                (
                    "an emoji of several characters is one",
                    Pass,
                    copied(
                        // a at 20, the emoji at 21 with two columns for each
                        // part, b at 25, the flag at 26.
                        selected(drag(printed(), (5, 22), (5, 26)), "👩‍💻b🇯🇵", &[(5, 21, 27)]),
                        Some("👩‍💻b🇯🇵"),
                        true,
                    ),
                ),
                (
                    "the emoji is cut",
                    Fail,
                    selected(drag(printed(), (5, 22), (5, 26)), "💻b🇯🇵", &[(5, 21, 27)]),
                ),
                ("no drag", Pending, printed()),
            ],
        ),
    ]
}

/// A window whose cells are 20 points high, and a finger at row 30.
fn window() -> Tape {
    tape().window(1032.0, 1376.0, 60).begin().wait(300)
}

fn host_scrolls(tape: Tape, lines: f64) -> Tape {
    tape.add(scrolled(By::Host, Some(lines), None))
}

fn scrolled(by: By, lines: Option<f64>, top: Option<f64>) -> Event {
    Event::Scrolled {
        at: At {
            host: "h1".into(),
            pane: "p1".into(),
        },
        by,
        lines,
        top,
    }
}

fn finger(tape: Tape, phase: TouchPhase, y: f32) -> Tape {
    tape.touch(Pointer::Finger, phase, AREA.x + 50.0, y)
}

/// A slow pan down by `rows`, a tenth a step; each step scrolls as `step` does.
fn pan(rows: f32, step: impl Fn(Tape, f64) -> Tape) -> Tape {
    let mut tape = finger(window(), Began, 200.0);
    for part in 1..=10 {
        let y = 200.0 + rows * 2.0 * part as f32;
        tape = step(finger(tape.wait(90), Moved, y), f64::from(rows) / 10.0);
    }
    finger(tape.wait(200), Ended, 200.0 + rows * 20.0).wait(2000)
}

/// A flick and its coast: a step every 50 ms until `steps` are over.
fn flick(steps: usize, rows: impl Fn(usize) -> f64) -> Tape {
    let tape = finger(window(), Began, 300.0);
    let tape = finger(tape.wait(40), Moved, 420.0);
    let tape = finger(tape.wait(60), Ended, 620.0);
    (0..steps).fold(tape, |tape, step| host_scrolls(tape.wait(45), rows(step)))
}

fn slowing(step: usize) -> f64 {
    8.0 / (1.0 + step as f64)
}

fn scrolls() -> Vec<Table> {
    let how = |how: &str| json!({"check":"scrolls", "how":how});
    let painted = |sign: f64| {
        move |tape: Tape, rows: f64| {
            let tops = tape
                .events
                .iter()
                .rev()
                .find_map(|event| match event.event {
                    Event::Scrolled { top, .. } => top,
                    _ => None,
                });
            let top = tops.unwrap_or(500.0) - sign * rows;
            tape.add(scrolled(By::App, None, Some(top)))
        }
    };
    let caught = || finger(flick(10, slowing).wait(30), Began, 400.0);
    vec![
        table(
            how("follows"),
            vec![
                ("ten rows", Pass, pan(10.0, host_scrolls)),
                ("upwards", Pass, pan(-10.0, host_scrolls)),
                (
                    "one row less",
                    Pass,
                    pan(10.0, |tape, rows| host_scrolls(tape, rows * 0.9)),
                ),
                ("lost", Fail, pan(10.0, |tape, _| tape)),
                (
                    "counted twice",
                    Fail,
                    pan(10.0, |tape, rows| host_scrolls(tape, rows * 2.0)),
                ),
                (
                    "the wrong way",
                    Fail,
                    pan(10.0, |tape, rows| host_scrolls(tape, -rows)),
                ),
                (
                    "a finger that hardly moved",
                    Pending,
                    pan(2.0, |tape, _| tape),
                ),
                (
                    "iPadOS took the finger away",
                    Pending,
                    finger(
                        finger(finger(window(), Began, 200.0), Moved, 400.0),
                        Cancelled,
                        400.0,
                    )
                    .wait(3000),
                ),
            ],
        ),
        table(
            how("follows"),
            vec![
                ("on the iPad, where the host is told nothing", Pass, {
                    // The first row was known before the gesture.
                    let mut tape = pan(10.0, painted(1.0));
                    tape.events.insert(0, {
                        let mut first = tape.events[0].clone();
                        first.event = scrolled(By::App, None, Some(501.0));
                        first
                    });
                    tape.start += 1;
                    tape
                }),
                ("the wrong way", Fail, pan(10.0, painted(-1.0))),
                ("nothing was touched", Pending, window().wait(3000)),
            ],
        ),
        table(
            how("coasts"),
            vec![
                ("and slows down", Pass, flick(12, slowing).wait(1000)),
                (
                    "it stops with the finger",
                    Fail,
                    flick(0, slowing).wait(3000),
                ),
                ("it never slows down", Fail, flick(12, |_| 3.0).wait(1000)),
                ("it is still going", Pending, flick(8, slowing)),
                (
                    "a slow pan need not coast",
                    Pending,
                    pan(10.0, host_scrolls),
                ),
            ],
        ),
        table(
            how("caught"),
            vec![
                (
                    "the touch stops it",
                    Pass,
                    finger(caught().wait(300), Ended, 400.0).wait(1500),
                ),
                (
                    "a last step on its way",
                    Pass,
                    finger(host_scrolls(caught().wait(40), 1.0).wait(300), Ended, 400.0).wait(1500),
                ),
                (
                    "it goes on under the finger",
                    Fail,
                    host_scrolls(caught().wait(200), 1.0),
                ),
                (
                    "it goes on after the lift",
                    Fail,
                    host_scrolls(finger(caught().wait(200), Ended, 400.0).wait(300), 1.0),
                ),
                (
                    "the finger lands after the coast had ended",
                    Pending,
                    finger(
                        finger(flick(10, slowing).wait(900), Began, 400.0).wait(200),
                        Ended,
                        400.0,
                    )
                    .wait(1500),
                ),
                (
                    "too early to say",
                    Pending,
                    finger(caught().wait(200), Ended, 400.0),
                ),
            ],
        ),
    ]
}

pub fn tables() -> Vec<Table> {
    selects().into_iter().chain(scrolls()).collect()
}
