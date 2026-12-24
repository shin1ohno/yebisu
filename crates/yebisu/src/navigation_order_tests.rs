//! Moves on Herdr 1 with the answer, the snapshot and the surface in every
//! order the host can send them (R4 step 2, R5 steps 2 and 3). Painted rows
//! are clicked, letters go through the window's key and text callbacks, and
//! what arrived is read on the receiving side.
pub(crate) mod peer;

use gpui::TestAppContext;
use peer::{Bench, P1, P2, P3, Say, bench, marker, space};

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
        if *write == [Say::Answer] && index + 1 < writes.len() {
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
    assert_eq!(
        bench.typing_goes_to().as_deref(),
        Some(pane),
        "{name}: typing did not resume at {pane}"
    );
    assert_eq!(
        bench.painted(),
        (marker(pane).to_owned(), pane.to_owned(), revision),
        "{name}: the painted surface, its input pane and its revision"
    );
    assert_eq!(
        bench.current_spaces(),
        [space(pane)],
        "{name}: the painted current row"
    );
}

/// The move, a fresh letter in the pane it ends at without another click, a
/// second move by another row, and a letter there.
fn follow(cx: &mut TestAppContext, row: &Move, item: fn(&str) -> &'static str, method: &str) {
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
    assert_shown(&mut bench, row.ends, row.revision, name);
    bench.type_key("b");
    assert_eq!(
        bench.received(),
        [format!("{P1} a"), format!("{} b", row.ends)],
        "{name}: `b` once at the shown pane, no letter typed before it was shown"
    );
    let next = if row.ends == P1 { P3 } else { P1 };
    bench.click(item(next));
    bench.requested(2);
    assert_eq!(
        bench.requests,
        [target(row.tap), target(next)],
        "{name}: another row sends one more request"
    );
    bench.say(&[Say::Snapshot(next, 20), Say::Surface(next, 20), Say::Answer]);
    bench.poll();
    assert_shown(&mut bench, next, 20, name);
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
        follow(cx, &row, agent_row, "pane.focus");
    }
}

#[gpui::test]
fn a_focus_change_by_another_client_right_after_the_tap_wins(cx: &mut TestAppContext) {
    for row in [
        Move {
            name: "dc-r3r4/r4-2.2 r4-2.3 r4-2.4 p2 was published",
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
            name: "dc-r3r4/r4-2.2 r4-2.3 r4-2.4 only p3 was published",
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
        follow(cx, &row, space_row, "workspace.focus");
    }
}
