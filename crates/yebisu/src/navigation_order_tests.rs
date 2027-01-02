//! Moves on Herdr 1 with the answer, the snapshot and the surface in every
//! order the host can send them (R4 step 2, R5 steps 2 and 3). Painted rows
//! are clicked, letters go through the window's key and text callbacks, and
//! what arrived is read on the receiving side.
pub(crate) mod peer;

use gpui::TestAppContext;
use peer::{Bench, P1, P2, P3, Say, bench, marker, space};
use sheprd_commands::Command;

/// One schedule of a move: every slice of `writes` arrives in one write and is
/// polled once. A letter is typed after the tap and after every poll but the
/// last; it belongs to the time before the pane is shown.
struct Move {
    /// The items and their situation, named in every failure.
    name: &'static str,
    tap: &'static str,
    writes: &'static [&'static [Say]],
    /// The pane that is shown and typed into in the end.
    ends: &'static str,
    revision: u64,
    /// The host refused, so the terminal is tapped before typing.
    refused: bool,
}

const EARLY: [&str; 4] = ["q", "r", "s", "t"];

fn agent_row(pane: &str) -> &'static str {
    match pane {
        P1 => "sidebar-agent-sandbox-w1:p1",
        P2 => "sidebar-agent-sandbox-w2:p2",
        _ => "sidebar-agent-sandbox-w3:p3",
    }
}

fn space_row(pane: &str) -> &'static str {
    match pane {
        P1 => "sidebar-space-sandbox-w1",
        P2 => "sidebar-space-sandbox-w2",
        _ => "sidebar-space-sandbox-w3",
    }
}

/// Writes the schedule, typing early letters between its parts.
fn play(bench: &mut Bench, writes: &[&[Say]]) {
    bench.type_key(EARLY[0]);
    for (index, write) in writes.iter().enumerate() {
        bench.say(write);
        bench.poll();
        let shown = |say: &Say| matches!(say, Say::Snapshot(..) | Say::Surface(..));
        let only_answered = !writes[..=index].concat().iter().any(shown);
        if only_answered && index + 1 < writes.len() {
            // Only the answer is here: the app has it, and still shows p1.
            let answered = bench.with(|this, _, _| this.terminal.live.completed_request.is_some());
            assert!(answered, "dc-r5r6/r5-2.8: the answer did not arrive");
            assert_eq!(bench.board(), (P1.to_owned(), 7, true), "dc-r5r6/r5-2.8");
        }
        if index + 1 < writes.len() {
            bench.type_key(EARLY[index + 1]);
        }
    }
}

/// `pane` is painted from a snapshot and a surface of `revision`, its row is
/// the current one, and typed text goes to it.
fn assert_shown(bench: &mut Bench, pane: &str, revision: u64, name: &str) {
    assert_step(bench, pane, revision, name, name);
}

/// The same with a name of its own for what is shown and for where text goes.
fn assert_step(bench: &mut Bench, pane: &str, revision: u64, shown: &str, typed: &str) {
    let (surface, input, painted) = bench.painted();
    assert_eq!(
        (surface.as_str(), painted),
        (marker(pane), revision),
        "{shown}: the painted surface and its revision"
    );
    assert_eq!(
        bench.current_spaces(),
        [space(pane)],
        "{shown}: the painted current row"
    );
    assert_eq!(
        (input.as_str(), bench.typing_goes_to().as_deref()),
        (pane, Some(pane)),
        "{typed}: typing did not resume at {pane}"
    );
}

/// What `follow` checks one after the other, by the item each step is about:
/// the pane that is shown, a letter typed there, and another move.
struct Items {
    shown: &'static str,
    typed: &'static str,
    moved_on: &'static str,
}

/// The items stand in the names of the rows.
const BY_ROW: Items = Items {
    shown: "",
    typed: "",
    moved_on: "",
};

/// The move, a fresh letter in the pane it ends at without another click, a
/// second move by another row, and a letter there.
fn follow(
    cx: &mut TestAppContext,
    row: &Move,
    items: &Items,
    item: fn(&str) -> &'static str,
    method: &str,
) {
    let name = row.name;
    let mut bench = bench(cx, &[]);
    assert_shown(&mut bench, P1, 7, "dc-r5r6/r5-2.1");
    bench.type_key("a");
    bench.click(item(row.tap));
    bench.requested(1);
    let target = |pane: &str| {
        let id = if method == "pane.focus" {
            pane.to_owned()
        } else {
            space(pane).to_owned()
        };
        format!("{method} {id}")
    };
    assert_eq!(
        bench.requests,
        [target(row.tap)],
        "{name}: the tap's request"
    );
    play(&mut bench, row.writes);
    if row.refused {
        bench.click("terminal-input");
    }
    let shown = format!("{} {name}", items.shown);
    let typed = format!("{} {name}", items.typed);
    assert_step(&mut bench, row.ends, row.revision, &shown, &typed);
    bench.type_key("b");
    assert_eq!(
        bench.received(),
        [format!("{P1} a"), format!("{} b", row.ends)],
        "{typed}: `b` once at the shown pane, no letter typed before it was shown"
    );
    let name = format!("{} {name}", items.moved_on);
    let next = if row.ends == P1 { P3 } else { P1 };
    bench.click(item(next));
    bench.wait(
        &format!("{name}: another row sends one more request"),
        |bench| bench.requests.len() == 2,
    );
    assert_eq!(
        bench.requests,
        [target(row.tap), target(next)],
        "{name}: the request of another row"
    );
    bench.say(&[Say::Snapshot(next, 20), Say::Surface(next, 20), Say::Answer]);
    bench.poll();
    assert_shown(&mut bench, next, 20, &name);
    bench.type_key("c");
    assert_eq!(
        bench.received(),
        [
            format!("{P1} a"),
            format!("{} b", row.ends),
            format!("{next} c")
        ],
        "{name}: typing after the second move"
    );
}

#[gpui::test]
fn a_move_ends_where_the_host_ends_and_typing_goes_only_there(cx: &mut TestAppContext) {
    for row in [
        Move {
            name: "dc-r5r6/r5-2.4 answer, snapshot, surface",
            tap: P2,
            writes: &[
                &[Say::Answer],
                &[Say::Snapshot(P2, 8)],
                &[Say::Surface(P2, 8)],
            ],
            ends: P2,
            revision: 8,
            refused: false,
        },
        Move {
            name: "dc-r5r6/r5-2.5 r5-2.6 r5-2.7 answer, surface, snapshot",
            tap: P2,
            writes: &[
                &[Say::Answer],
                &[Say::Surface(P2, 8)],
                &[Say::Snapshot(P2, 8)],
            ],
            ends: P2,
            revision: 8,
            refused: false,
        },
        Move {
            name: "dc-r5r6/r5-3.1 r5-3.2 p2, answer and p3 before one poll",
            tap: P2,
            writes: &[&[
                Say::Snapshot(P2, 8),
                Say::Answer,
                Say::Snapshot(P3, 9),
                Say::Surface(P3, 9),
            ]],
            ends: P3,
            revision: 9,
            refused: false,
        },
        Move {
            name: "dc-r5r6/r5-3.1 r5-3.2 answer, p2 and p3 before one poll",
            tap: P2,
            writes: &[&[
                Say::Answer,
                Say::Snapshot(P2, 8),
                Say::Snapshot(P3, 9),
                Say::Surface(P3, 9),
            ]],
            ends: P3,
            revision: 9,
            refused: false,
        },
        Move {
            name: "dc-r5r6/r5-3.3 a no-op answer for the focused pane",
            tap: P1,
            writes: &[&[Say::Answer]],
            ends: P1,
            revision: 7,
            refused: false,
        },
        Move {
            name: "dc-r5r6/r5-3.5 an error answer",
            tap: P2,
            writes: &[&[Say::Error]],
            ends: P1,
            revision: 7,
            refused: true,
        },
    ] {
        follow(cx, &row, &BY_ROW, agent_row, "pane.focus");
    }
}

#[gpui::test]
fn a_focus_change_by_another_client_right_after_the_tap_wins(cx: &mut TestAppContext) {
    let items = Items {
        shown: "dc-r3r4/r4-2.2",
        typed: "dc-r3r4/r4-2.3",
        moved_on: "dc-r3r4/r4-2.4",
    };
    for row in [
        Move {
            name: "p2 was published",
            tap: P2,
            writes: &[&[
                Say::Snapshot(P2, 8),
                Say::Answer,
                Say::Snapshot(P3, 9),
                Say::Surface(P3, 9),
            ]],
            ends: P3,
            revision: 9,
            refused: false,
        },
        // The host merged both changes into one snapshot (d02).
        Move {
            name: "only p3 was published",
            tap: P2,
            writes: &[
                &[Say::Answer],
                &[Say::Snapshot(P3, 9)],
                &[Say::Surface(P3, 9)],
            ],
            ends: P3,
            revision: 9,
            refused: false,
        },
        // d02: the merged frame is sent before the answer.
        Move {
            name: "only p3 was published, before the answer",
            tap: P2,
            writes: &[&[Say::Snapshot(P3, 9), Say::Surface(P3, 9)], &[Say::Answer]],
            ends: P3,
            revision: 9,
            refused: false,
        },
        Move {
            name: "the answer between p3's snapshot and surface",
            tap: P2,
            writes: &[
                &[Say::Snapshot(P3, 9)],
                &[Say::Answer],
                &[Say::Surface(P3, 9)],
            ],
            ends: P3,
            revision: 9,
            refused: false,
        },
        Move {
            name: "p3 and the answer before one poll",
            tap: P2,
            writes: &[&[Say::Surface(P3, 9), Say::Snapshot(P3, 9), Say::Answer]],
            ends: P3,
            revision: 9,
            refused: false,
        },
        Move {
            name: "d02 the host refused after p3's frame",
            tap: P2,
            writes: &[&[Say::Snapshot(P3, 9), Say::Surface(P3, 9)], &[Say::Error]],
            ends: P3,
            revision: 9,
            refused: true,
        },
        // A frame of p1 before the answer can be older than the move.
        Move {
            name: "d02 p1 was published again before the answer",
            tap: P2,
            writes: &[
                &[Say::Snapshot(P1, 8), Say::Surface(P1, 8)],
                &[Say::Answer],
                &[Say::Snapshot(P2, 9), Say::Surface(P2, 9)],
            ],
            ends: P2,
            revision: 9,
            refused: false,
        },
        Move {
            name: "d02 the other client went back to p1",
            tap: P2,
            writes: &[
                &[Say::Answer],
                &[Say::Snapshot(P1, 9)],
                &[Say::Surface(P1, 9)],
            ],
            ends: P1,
            revision: 9,
            refused: false,
        },
    ] {
        // p2 is tapped in both of its rows: its space and its agent.
        follow(cx, &row, &items, space_row, "workspace.focus");
        follow(cx, &row, &items, agent_row, "pane.focus");
    }
}

/// d02: another client moved to p3 before the host came to the tap, and p3 is
/// shown when the answer arrives. Nothing tells that from a merged frame, so
/// the move ends there: a letter goes to the pane on the screen, and p2 takes
/// over with its own frame.
#[gpui::test]
fn a_move_answered_over_another_clients_pane_still_ends_at_its_target(cx: &mut TestAppContext) {
    let mut bench = bench(cx, &[]);
    bench.click(agent_row(P2));
    bench.requested(1);
    bench.say(&[Say::Snapshot(P3, 8), Say::Surface(P3, 8)]);
    bench.poll();
    bench.type_key("a");
    bench.say(&[Say::Answer]);
    bench.poll();
    assert_shown(&mut bench, P3, 8, "d02 p3 before the move");
    bench.type_key("b");
    bench.say(&[Say::Snapshot(P2, 9), Say::Surface(P2, 9)]);
    bench.poll();
    assert_shown(&mut bench, P2, 9, "d02 the move");
    bench.type_key("c");
    assert_eq!(bench.received(), [format!("{P3} b"), format!("{P2} c")]);
}

/// How a command is given: by its key or button, or by a tap on a tab.
enum Press {
    Run(Command),
    Tab(&'static str),
}
impl Press {
    fn run(&self, bench: &mut Bench, name: &str) {
        match *self {
            Self::Run(command) => bench.with(|this, _, _| {
                this.run_action(command)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
            }),
            Self::Tab(tab) => bench.click(tab),
        }
    }
}

/// d03, s156/d1-3.1, s156/hw-5.1: a tab or pane command whose answer comes
/// before the new frame, or after it. With the answer first the old pane is
/// still on screen, and nothing typed may reach it.
#[gpui::test]
fn a_command_answered_before_its_frame_sends_nothing_to_the_old_pane(cx: &mut TestAppContext) {
    const TAB: &str = "w1:p4";
    const SPLIT: &str = "w1:p5";
    let commands = [
        (
            "New tab",
            Press::Run(Command::Tab),
            None,
            "tab.create w1",
            TAB,
        ),
        (
            "Split right",
            Press::Run(Command::SplitRight),
            None,
            "pane.split w1:p1",
            SPLIT,
        ),
        (
            "Next pane",
            Press::Run(Command::NextPane),
            Some(SPLIT),
            "pane.focus w1:p5",
            SPLIT,
        ),
        (
            "Focus right",
            Press::Run(Command::FocusRight),
            Some(SPLIT),
            "pane.focus_direction w1:p1",
            SPLIT,
        ),
        (
            "Next tab",
            Press::Run(Command::NextTab),
            Some(TAB),
            "tab.focus w1:t4",
            TAB,
        ),
        (
            "a tap on the second tab",
            Press::Tab("shell-tab-1"),
            Some(TAB),
            "tab.focus w1:t4",
            TAB,
        ),
    ];
    for ((name, press, listed, request, ends), frame_first) in commands
        .iter()
        .flat_map(|command| [(command, false), (command, true)])
    {
        let mut bench = bench(cx, listed.as_slice());
        if *listed == Some(SPLIT) {
            bench.split([P1, SPLIT]);
        }
        bench.type_key("a");
        press.run(&mut bench, name);
        bench.requested(1);
        assert_eq!(bench.requests, [*request], "d03 {name}");
        if frame_first {
            // s156/mx-6.8: the new frame is shown, but the answer is still out.
            play(
                &mut bench,
                &[
                    &[Say::Snapshot(ends, 8), Say::Surface(ends, 8)],
                    &[Say::Answer],
                ],
            );
        } else {
            play(
                &mut bench,
                &[
                    &[Say::Answer],
                    &[Say::Snapshot(ends, 8)],
                    &[Say::Surface(ends, 8)],
                ],
            );
        }
        bench.type_key("b");
        assert_eq!(
            bench.received(),
            [format!("{P1} a"), format!("{ends} b")],
            "d03 s156/d1-3.1 s156/hw-5.1 {name}, frame first: {frame_first}: a letter typed \
             before the command was done arrived"
        );
    }
    // No frame follows these, so the answer alone gives the keys back.
    for (name, press) in [
        ("Zoom", Press::Run(Command::Zoom)),
        ("Focus left at the edge", Press::Run(Command::FocusLeft)),
        ("a tap on the shown tab", Press::Tab("shell-tab-0")),
    ] {
        let mut bench = bench(cx, &[SPLIT]);
        bench.split([P1, SPLIT]);
        press.run(&mut bench, name);
        bench.requested(1);
        play(&mut bench, &[&[Say::Answer]]);
        bench.type_key("b");
        assert_eq!(bench.received(), [format!("{P1} b")], "d03 {name}");
    }
}
