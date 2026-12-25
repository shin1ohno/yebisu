use super::*;
use crate::herdr1::snapshot::height;

const COLS: u16 = 40;
const ROWS: u16 = 8;

/// A pane whose last eight lines are its screen.
fn snapshot(lines: &[String]) -> Snapshot {
    let above = lines.len().saturating_sub(ROWS.into());
    let mut screen: Vec<Row> = lines[above..]
        .iter()
        .map(|line| Row::plain(line, false))
        .collect();
    screen.resize(ROWS.into(), Row::default());
    Snapshot {
        base: lines[..above].iter().map(|line| height(line, COLS)).sum(),
        cols: COLS,
        rows: ROWS,
        lines: lines.to_vec(),
        above,
        open: 0,
        cut: false,
        whole: true,
        depth: above as u64,
        screen,
    }
}

fn lines(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("line {n}")).collect()
}

/// A look one read after the one before.
fn when(at: u64) -> When {
    When {
        asked: Moment(at),
        at: Moment(at + 1),
        reads: 1,
        ordinary: false,
    }
}

fn look(pane: &mut Pane, lines: &[String], at: u64) -> Vec<Event> {
    pane.look(&snapshot(lines), when(at))
        .unwrap_or_else(|_| panic!("the whole history was given"))
}

fn gaps(events: &[Event]) -> Vec<Gap> {
    let gaps = events.iter().filter_map(|event| match event {
        Event::Gap(gap) => Some(*gap),
        _ => None,
    });
    gaps.collect()
}

fn written(events: &[Event]) -> String {
    let bytes = events.iter().flat_map(|event| match event {
        Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.clone(),
        _ => Vec::new(),
    });
    String::from_utf8_lossy(&bytes.collect::<Vec<u8>>()).into_owned()
}

fn gap(cause: GapCause, from: u64, to: u64, lines: Option<u64>) -> Gap {
    Gap {
        cause,
        from: Moment(from),
        to: Moment(to),
        lines,
    }
}

#[test]
fn a_new_pane_starts_with_its_size_and_a_paint() {
    let mut pane = Pane::new(Moment(20));
    let events = look(&mut pane, &lines(0, 3), 100);
    assert_eq!(
        events[0],
        Event::Size {
            cols: COLS,
            rows: ROWS
        }
    );
    assert!(matches!(
        events[1],
        Event::Paint {
            reason: PaintReason::Attached,
            ..
        }
    ));
    assert_eq!(gaps(&events), []);
    assert_eq!(look(&mut pane, &lines(0, 3), 200), [], "nothing changed");
}

#[test]
fn an_old_pane_starts_with_a_gap() {
    let before = Before {
        cause: GapCause::BeforeRecording,
        since: Moment(50),
        again: false,
    };
    let mut pane = Pane::found(before, Vec::new());
    let events = look(&mut pane, &lines(0, 30), 100);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::BeforeRecording, 50, 101, None)]
    );
    assert!(written(&events).contains("line 0"));
}

#[test]
fn history_goes_in_once_and_a_lost_end_is_a_gap() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 20), 100);
    let events = look(&mut pane, &lines(0, 40), 200);
    assert_eq!(gaps(&events), []);
    let text = written(&events);
    assert!(text.contains("line 39") && !text.contains("line 19"));
    // Herdr dropped everything that was known.
    let events = look(&mut pane, &lines(400, 500), 300);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 200, 301, None)]);
    assert!(written(&events).contains("line 400"));
}

#[test]
fn a_full_screen_program_hides_the_history_and_gives_it_back() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let editor: Vec<String> = (0..8).map(|n| format!("editor {n}")).collect();
    let events = look(&mut pane, &editor, 200);
    assert_eq!(gaps(&events), [], "nobody can tell yet");
    let events = look(&mut pane, &lines(0, 32), 300);
    assert_eq!(gaps(&events), [], "it is all there again");
    assert!(!written(&events).contains("line 10"));

    // Cleared instead: other lines come, and the old ones never do.
    look(&mut pane, &editor, 400);
    let events = look(&mut pane, &lines(900, 930), 500);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 300, 401, None)]);
}

#[test]
fn a_cleared_history_is_told_at_once_when_the_screen_is_the_ordinary_one() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let prompt = snapshot(&["$ ".to_owned()]);
    assert!(pane.wonders(&prompt));
    let ordinary = When {
        ordinary: true,
        ..when(200)
    };
    let events = pane
        .look(&prompt, ordinary)
        .unwrap_or_else(|_| panic!("whole"));
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    assert!(!pane.wonders(&prompt), "it is known now");
    assert_eq!(gaps(&look(&mut pane, &lines(50, 90), 300)), []);
}

#[test]
fn a_history_behind_a_full_screen_program_survives_a_new_start() {
    let editor: Vec<String> = (0..8).map(|n| format!("editor {n}")).collect();
    let mut kept: Vec<String> = (0..30).map(|n| format!("a longer line {n}")).collect();
    let history = kept.clone();
    kept.extend(editor.clone());
    let before = Before {
        cause: GapCause::RecorderDown,
        since: Moment(50),
        again: true,
    };
    let mut pane = Pane::found(before, kept);
    let events = look(&mut pane, &editor[..7], 100);
    assert_eq!(gaps(&events), [gap(GapCause::RecorderDown, 50, 101, None)]);
    // The program ends: only what follows the recorded lines is new.
    let mut now = history;
    now.extend(lines(500, 520));
    let text = written(&look(&mut pane, &now, 200));
    assert!(
        text.contains("line 510") && !text.contains("a longer line 9"),
        "{text}"
    );
}

#[test]
fn a_pane_that_ends_says_what_nobody_read() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    pane.unchanged(Moment(150));
    let events = pane.close(GapCause::FellBehind, Moment(200));
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 150, 200, None)]);
    // During a full-screen program the end of the history was not read either.
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let editor: Vec<String> = (0..8).map(|n| format!("editor {n}")).collect();
    look(&mut pane, &editor, 200);
    let events = pane.close(GapCause::FellBehind, Moment(300));
    assert_eq!(gaps(&events).len(), 2);
    // Never looked at: all of it.
    let events = Pane::new(Moment(20)).close(GapCause::FellBehind, Moment(300));
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 20, 300, None)]);
}

#[test]
fn an_interruption_is_proven_or_not() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    pane.interrupted(GapCause::CoreRestarted);
    let events = look(&mut pane, &lines(10, 60), 900);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::CoreRestarted, 100, 901, Some(0))]
    );
    assert!(events.iter().any(|event| {
        matches!(
            event,
            Event::Paint {
                reason: PaintReason::AttachedAgain,
                ..
            }
        )
    }));
    assert!(!written(&events).contains("line 15"));
    pane.interrupted(GapCause::CoreRestarted);
    let events = look(&mut pane, &lines(700, 760), 1900);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::CoreRestarted, 900, 1901, None)]
    );
}

#[test]
fn a_look_that_was_not_kept_is_taken_again() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    look(&mut pane, &lines(0, 50), 200);
    pane.refused();
    let events = look(&mut pane, &lines(0, 70), 300);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::StorageFull, 100, 301, Some(0))]
    );
    let text = written(&events);
    assert!(
        text.contains("line 35") && text.contains("line 69"),
        "{text}"
    );
}

#[test]
fn a_screen_without_history_that_was_replaced_is_a_gap() {
    let screen = |from: usize| -> Vec<String> {
        let rows = (from..from + 7).map(|n| format!("row {n}"));
        rows.chain(["> prompt".to_owned()]).collect()
    };
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &screen(0), 100);
    assert_eq!(
        gaps(&look(&mut pane, &screen(3), 200)),
        [],
        "it scrolled by three"
    );
    let events = look(&mut pane, &screen(40), 300);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 200, 301, None)]);
}

#[test]
fn a_full_screen_that_ran_before_the_first_look_at_it_is_a_gap() {
    let screen =
        |from: usize| -> Vec<String> { (from..from + 8).map(|n| format!("row {n}")).collect() };
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let several = When {
        reads: 5,
        ..when(200)
    };
    let events = pane
        .look(&snapshot(&screen(70)), several)
        .unwrap_or_else(|_| panic!("whole"));
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    // A program that fills the ordinary screen leaves the prompt above it.
    let mut other = Pane::new(Moment(20));
    look(&mut other, &["$ ".to_owned()], 100);
    let mut filled = lines(0, 7);
    filled.insert(0, "$ make".to_owned());
    let events = other
        .look(&snapshot(&filled), several)
        .unwrap_or_else(|_| panic!("whole"));
    assert_eq!(gaps(&events), []);
    // It ran to the end, too, so its last lines may be missing.
    look(&mut pane, &screen(72), 300);
    let events = look(&mut pane, &lines(0, 32), 400);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 300, 401, None)]);
}

#[test]
fn a_glance_is_enough_for_a_changed_row() {
    let mut pane = Pane::new(Moment(20));
    let mut now = lines(0, 28);
    now.push("⠋ working 1s".to_owned());
    look(&mut pane, &now, 100);
    let view = View {
        above: 21,
        rows: ROWS,
        scrolled: false,
    };
    assert!(pane.can_glance(view, COLS));
    assert!(!pane.can_glance(View { above: 22, ..view }, COLS));
    assert!(!pane.can_glance(
        View {
            scrolled: true,
            ..view
        },
        COLS
    ));
    let mut screen = snapshot(&now).screen;
    screen[7] = Row::plain("⠙ working 2s", false);
    let events = pane
        .glance(&screen, when(200))
        .unwrap_or_else(|| panic!("one row"));
    assert_eq!(events.len(), 1);
    assert!(written(&events).contains("2s"));
    // A row as long as the screen is wide may go on in the next one.
    screen[7] = Row::plain(&"x".repeat(40), false);
    assert_eq!(pane.glance(&screen, when(300)), None);
    // Rows that moved up mean that some scrolled out.
    let moved = snapshot(&lines(2, 30)).screen;
    assert_eq!(pane.glance(&moved, when(300)), None);
}

#[test]
fn a_history_that_filled_up_at_once_may_have_lost_its_start() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 3), 100);
    let flood = lines(5_000, 30_000);
    let events = look(&mut pane, &flood, 200);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    // It starts with what was on the screen: nothing was dropped.
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 3), 100);
    assert_eq!(gaps(&look(&mut pane, &lines(0, 25_000), 200)), []);
}

#[test]
fn any_answer_is_survived() {
    use crate::herdr1::{
        row::parse,
        snapshot::{Parts, Snapshot},
    };
    let mut seed = 99_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let words = [
        "a",
        "日本",
        "\n",
        "\r\n",
        "  ",
        "\x1b[31m",
        "\x1b[",
        "e\u{301}",
        "👨\u{200d}👩",
        "line 1",
        "\u{0}",
        "\u{85}",
        "ﾞ",
        "\n\n\n",
        "0123456789012345678901234567890123456789",
    ];
    let mut pane = Pane::new(Moment(0));
    for at in 0..5_000 {
        let mut text = |most: usize| -> String {
            (0..random(most))
                .map(|_| words[random(words.len())])
                .collect()
        };
        let (history, screen) = (text(60), text(20));
        let view = View {
            above: random(50) as u64,
            rows: (random(9) + 1) as u16,
            scrolled: false,
        };
        let cols = [1, 2, 10, 40][random(4)];
        let from = random(40) as u64;
        let whole = random(2) == 0;
        let parts = || Parts {
            text: if at % 3 == 0 { &screen } else { &history },
            from,
            whole,
            starts_line: from == 0,
            view,
            cols,
            screen: parse(&screen, view.rows.into()),
        };
        let snapshot = match Snapshot::join(parts()) {
            Some((snapshot, _)) => snapshot,
            None => Snapshot::of_text(parts(), pane.rows(), random(60) as u64),
        };
        assert_eq!(snapshot.screen.len(), usize::from(view.rows));
        let when = When {
            reads: random(4) as u64,
            ordinary: random(2) == 0,
            ..when(at)
        };
        let _ = pane.look(&snapshot, when);
        if pane.can_glance(view, cols) {
            let _ = pane.glance(&parse(&screen, view.rows.into()), when);
        }
        match random(40) {
            0 => pane.interrupted(GapCause::LinkLost),
            1 => pane.refused(),
            2 => drop(pane.settle()),
            _ => {}
        }
    }
}
