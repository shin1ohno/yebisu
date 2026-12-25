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
        owners: (above..lines.len()).collect(),
    }
}

fn lines(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|n| format!("line {n}")).collect()
}

fn before(since: u64) -> Before {
    Before {
        cause: GapCause::RecorderDown,
        since: Moment(since),
        again: true,
    }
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

/// Takes a look, and keeps what it found.
fn look_when(pane: &mut Pane, lines: &[String], when: When) -> Vec<Event> {
    let step = pane
        .look(&snapshot(lines), when)
        .unwrap_or_else(|_| panic!("the whole history was given"));
    pane.keep(step.next);
    step.events
}

fn look(pane: &mut Pane, lines: &[String], at: u64) -> Vec<Event> {
    look_when(pane, lines, when(at))
}

fn rest(pane: &mut Pane) -> Vec<Event> {
    let Some(step) = pane.rest() else {
        return Vec::new();
    };
    pane.keep(step.next);
    step.events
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
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 300, 501, None)]);
    // After hours behind the other screen, only its ends are in doubt.
    look(&mut pane, &editor, 9_000);
    look(&mut pane, &editor, 90_000);
    let events = look(&mut pane, &lines(0, 30), 99_000);
    let old = gap(GapCause::FellBehind, 500, 9_001, None);
    let new = gap(GapCause::FellBehind, 90_000, 99_001, None);
    assert_eq!(gaps(&events), [old, new]);
}

/// Until it is known what the start of a full-screen program cost, nothing after
/// it can be vouched for; so before long that is said, once.
#[test]
fn a_full_screen_program_that_goes_on_does_not_hold_the_word_back() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 1_000);
    assert_eq!(pane.heard(), Some(Moment(1_000)));
    let editor: Vec<String> = (0..8).map(|n| format!("editor {n}")).collect();
    look(&mut pane, &editor, 2_000);
    look(&mut pane, &editor, 500_000);
    assert_eq!(
        pane.heard(),
        Some(Moment(1_000)),
        "lines may have run through"
    );
    assert!(pane.say_aside(Moment(500_000)).is_none());
    let step = pane.say_aside(Moment(700_000));
    let step = step.unwrap_or_else(|| panic!("it was not said"));
    let lost = gap(GapCause::FellBehind, 1_000, 2_001, None);
    assert_eq!(gaps(&step.events), [lost]);
    pane.keep(step.next);
    assert_eq!(pane.heard(), Some(Moment(500_000)));
    assert!(pane.say_aside(Moment(900_000)).is_none());
    // Neither its end nor another history says it again.
    let events = look(&mut pane, &lines(900, 930), 900_000);
    let new = gap(GapCause::FellBehind, 500_000, 900_001, None);
    assert_eq!(gaps(&events), [new]);
}

#[test]
fn a_cleared_history_is_told_when_the_program_rests() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let prompt = snapshot(&["$ ".to_owned()]);
    assert!(pane.wonders(&prompt));
    let ordinary = When {
        ordinary: true,
        ..when(200)
    };
    let step = pane
        .look(&prompt, ordinary)
        .unwrap_or_else(|_| panic!("whole"));
    pane.keep(step.next);
    assert_eq!(gaps(&step.events), [], "it may be drawn again");
    assert!(!pane.wonders(&prompt), "it is known now");
    let events = rest(&mut pane);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    assert!(matches!(events.last(), Some(Event::Output(_))));
    let mut after = vec!["$ seq 50 90".to_owned()];
    after.extend(lines(50, 90));
    assert_eq!(gaps(&look(&mut pane, &after, 300)), []);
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
    assert_eq!(pane.heard(), Some(Moment(100)), "that gap says all of it");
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
    let told = pane.close(GapCause::FellBehind, Moment(200));
    assert_eq!(told, [gap(GapCause::FellBehind, 150, 200, None)]);
    // During a full-screen program the end of the history was not read either.
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &lines(0, 30), 100);
    let editor: Vec<String> = (0..8).map(|n| format!("editor {n}")).collect();
    look(&mut pane, &editor, 200);
    let told = pane.close(GapCause::FellBehind, Moment(300));
    assert_eq!(told.len(), 2);
    // Never looked at: all of it.
    let told = Pane::new(Moment(20)).close(GapCause::FellBehind, Moment(300));
    assert_eq!(told, [gap(GapCause::FellBehind, 20, 300, None)]);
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
    let refused = pane.look(&snapshot(&lines(0, 50)), when(200));
    assert!(refused.is_ok());
    pane.interrupted(GapCause::StorageFull);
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
fn a_first_look_that_was_not_kept_leaves_a_gap_from_the_start() {
    let mut pane = Pane::new(Moment(20));
    assert!(pane.look(&snapshot(&lines(0, 5)), when(100)).is_ok());
    pane.never_kept();
    // Herdr dropped the first lines before the next look.
    let events = look(&mut pane, &lines(900, 990), 300);
    assert_eq!(gaps(&events), [gap(GapCause::StorageFull, 20, 301, None)]);
}

#[test]
fn a_first_look_at_a_history_that_may_have_lost_its_start_is_a_gap() {
    let mut pane = Pane::new(Moment(20));
    let events = look(&mut pane, &lines(5_000, 30_000), 100);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 20, 101, None)]);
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
    let events = look_when(&mut pane, &screen(70), several);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    // A program that fills the ordinary screen leaves the prompt above it.
    let mut other = Pane::new(Moment(20));
    look(&mut other, &["$ ".to_owned()], 100);
    let mut filled = lines(0, 7);
    filled.insert(0, "$ make".to_owned());
    let events = look_when(&mut other, &filled, several);
    assert_eq!(gaps(&events), []);
    // It ran to the end, too, so its last lines may be missing.
    look(&mut pane, &screen(72), 9_300);
    let events = look(&mut pane, &lines(0, 32), 9_400);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::FellBehind, 9_300, 9_401, None)]
    );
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
    let step = pane
        .glance(&screen, when(200))
        .unwrap_or_else(|| panic!("one row"));
    assert_eq!(step.events.len(), 1);
    assert!(written(&step.events).contains("2s"));
    pane.keep(step.next);
    // A row as long as the screen is wide may go on in the next one.
    screen[7] = Row::plain(&"x".repeat(40), false);
    assert!(pane.glance(&screen, when(300)).is_none());
    // Rows that moved up mean that some scrolled out.
    let moved = snapshot(&lines(2, 30)).screen;
    assert!(pane.glance(&moved, when(300)).is_none());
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
        let glance = pane.can_glance(view, cols);
        let step = pane.look(&snapshot, when).ok();
        let step = step.or_else(|| {
            let screen = parse(&screen, view.rows.into());
            glance.then(|| pane.glance(&screen, when)).flatten()
        });
        if let Some(step) = step.filter(|_| random(8) > 0) {
            pane.keep(step.next);
        }
        match random(60) {
            0 => pane.interrupted(GapCause::LinkLost),
            1 => pane.never_kept(),
            2 => drop(pane.part()),
            3 => pane.exclude(),
            4 => drop(rest(&mut pane)),
            5 => pane.take_up(before(at), lines(0, random(90))),
            _ => {}
        }
    }
}

/// A transcript that a program draws whole: some lines that change, then more
/// than a look reads again.
fn transcript(change: &[String]) -> Vec<String> {
    let same = (0..150).map(|n| format!("same {n}"));
    let head = (0..10).map(|n| format!("head {n}"));
    head.chain(change.iter().cloned()).chain(same).collect()
}

fn numbered(name: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{name} {n}")).collect()
}

fn count(events: &[Event], name: &str) -> usize {
    let text = written(events);
    text.matches(&format!("{name} ")).count()
}

#[test]
fn a_history_drawn_again_gives_its_new_lines_once() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &transcript(&numbered("first", 60)), 100);
    // The same height and the same end: the screen alone says nothing.
    let next = transcript(&numbered("second", 60));
    let screen = snapshot(&next).screen;
    let step = pane
        .glance(&screen, when(200))
        .unwrap_or_else(|| panic!("the screen is the same"));
    assert_eq!(step.events, []);
    pane.keep(step.next);
    assert!(pane.is_in_doubt());
    pane.unchanged(Moment(250));
    let events = look(&mut pane, &next, 300);
    // Another version may have come and gone since the last proof.
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 301, None)]);
    assert_eq!((count(&events, "second"), count(&events, "head")), (60, 0));
    assert!(!pane.is_in_doubt());
    // A quiet time is no part of the next loss.
    pane.unchanged(Moment(9_000));
    let third = transcript(&numbered("third", 60));
    let events = look(&mut pane, &third, 9_200);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::FellBehind, 9_000, 9_201, None)]
    );
    look(&mut pane, &next, 9_300);
    rest(&mut pane);
    // Lines inserted above the known end move it.
    let mut longer = numbered("second", 60);
    longer.extend(numbered("inserted", 40));
    let events = look(&mut pane, &transcript(&longer), 9_400);
    assert_eq!(count(&events, "inserted"), 40);
    assert_eq!(count(&events, "second"), 0);
    assert_eq!(gaps(&events).len(), 1);
}

#[test]
fn a_part_of_the_history_is_not_taken_for_the_whole() {
    let mut pane = Pane::new(Moment(20));
    let first = transcript(&numbered("first", 60));
    look(&mut pane, &first, 100);
    let mut next = first.clone();
    next.splice(10..10, numbered("inserted", 40));
    // Read from where the known end stood.
    let from = pane
        .start(260, COLS)
        .unwrap_or_else(|| panic!("a part is enough"));
    let mut part = snapshot(&next);
    let skipped = usize::try_from(from).unwrap_or(0);
    part.lines.drain(..skipped);
    part.above -= skipped;
    part.whole = false;
    part.owners.iter_mut().for_each(|line| *line -= skipped);
    assert!(matches!(pane.look(&part, when(200)), Err(Moved)));
}

#[test]
fn enough_output_for_a_new_history_is_a_doubt() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &transcript(&[]), 100);
    assert_eq!(pane.doubt(0).0, Doubt::None);
    assert_eq!(pane.doubt(1).0, Doubt::Likely, "a read holds it all");
    let long: Vec<String> = (0..30_000)
        .map(|n| format!("line {n} with some more words"))
        .collect();
    look(&mut pane, &long, 200);
    assert_eq!(pane.doubt(1).0, Doubt::None, "not even its line breaks fit");
    assert_eq!(pane.doubt(10).0, Doubt::Possible);
    assert_eq!(pane.doubt(200).0, Doubt::Likely);
}

#[test]
fn a_program_seen_while_it_draws_again_costs_nothing() {
    let mut pane = Pane::new(Moment(20));
    let all = transcript(&numbered("first", 60));
    look(&mut pane, &all, 100);
    // Half of it is there again.
    let events = look(&mut pane, &all[..90], 200);
    assert_eq!((gaps(&events), count(&events, "head")), (vec![], 0));
    // Only its first screen.
    let events = look(&mut pane, &all[..6], 300);
    assert_eq!(gaps(&events), []);
    let mut more = all.clone();
    more.extend(numbered("more", 20));
    let events = look(&mut pane, &more, 400);
    assert_eq!(gaps(&events), []);
    assert_eq!((count(&events, "more"), count(&events, "head")), (20, 0));
    // When it stops there, the rest is gone.
    look(&mut pane, &all[..90], 500);
    let events = rest(&mut pane);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 400, 501, None)]);
    let events = look(&mut pane, &all[..120], 600);
    // The first eight of the rest are on the screen already.
    assert_eq!(count(&events, "same"), 30, "{}", written(&events));
}

#[test]
fn a_first_history_that_does_not_begin_with_the_screen_is_a_gap() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &["$ ".to_owned()], 100);
    let events = look(&mut pane, &numbered("kept", 100), 200);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 100, 201, None)]);
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &["$ ".to_owned()], 100);
    let mut lines = vec!["$ seq 100".to_owned()];
    lines.extend(numbered("kept", 100));
    assert_eq!(gaps(&look(&mut pane, &lines, 200)), []);
}

#[test]
fn a_lone_prompt_after_much_output_is_a_gap() {
    let mut pane = Pane::new(Moment(20));
    let prompt = ["$ ".to_owned()];
    look(&mut pane, &prompt, 100);
    assert_eq!(look(&mut pane, &prompt, 200), [], "its echo is one read");
    let several = When {
        reads: 15,
        ..when(300)
    };
    let events = look_when(&mut pane, &prompt, several);
    assert_eq!(gaps(&events), [gap(GapCause::FellBehind, 200, 301, None)]);
    assert!(
        matches!(events.last(), Some(Event::Output(_))),
        "it is saved"
    );
}

#[test]
fn a_window_that_rolls_under_a_history_is_one_stretch() {
    let mut pane = Pane::new(Moment(20));
    let screen = |from: usize| -> Vec<String> {
        let mut all = lines(0, 30);
        all.extend((from..from + 6).map(|n| format!("roll {n}")));
        all
    };
    look(&mut pane, &screen(0), 1_000);
    let mut told = Vec::new();
    for turn in 1..=60 {
        let several = When {
            reads: 10,
            ..when(1_000 + turn * 250)
        };
        let step = pane.look(&snapshot(&screen(turn as usize * 50)), several);
        let step = step.unwrap_or_else(|_| panic!("whole"));
        pane.keep(step.next);
        told.extend(gaps(&step.events));
    }
    told.extend(gaps(&rest(&mut pane)));
    assert_eq!(told.len(), 3, "{told:?}");
    assert_eq!((told[0].from, told[2].to), (Moment(1_000), Moment(16_001)));
    assert!(told.windows(2).all(|two| two[1].from <= two[0].to));
}

#[test]
fn what_was_shown_while_the_pane_was_excluded_is_never_written() {
    let mut pane = Pane::new(Moment(20));
    let open = numbered("open", 30);
    look(&mut pane, &open, 100);
    pane.exclude();
    let mut all = open.clone();
    all.extend(numbered("private", 50));
    all.push("$ ".to_owned());
    let events = look(&mut pane, &all, 900);
    assert_eq!(gaps(&events), [gap(GapCause::Paused, 100, 901, None)]);
    assert_eq!(count(&events, "private"), 0, "{}", written(&events));
    // Neither when it scrolls out,
    let last = all.len() - 1;
    all[last] = "$ make".to_owned();
    all.extend(numbered("later", 5));
    let events = look(&mut pane, &all, 1_000);
    assert_eq!((count(&events, "private"), count(&events, "later")), (0, 5));
    assert_eq!(gaps(&events), []);
    // nor when all of it is drawn again, nor when the recorder starts again.
    let mut drawn = numbered("new", 7);
    drawn.extend(all.clone());
    let events = look(&mut pane, &drawn, 1_100);
    assert_eq!((count(&events, "private"), count(&events, "new")), (0, 7));
    pane.take_up(before(1_200), Vec::new());
    let events = look(&mut pane, &drawn, 1_300);
    assert_eq!(count(&events, "private"), 0, "{}", written(&events));
}

#[test]
fn a_pane_excluded_from_its_start_begins_with_its_later_lines() {
    let mut pane = Pane::new(Moment(20));
    pane.exclude();
    let mut all = numbered("private", 50);
    let events = look(&mut pane, &all, 900);
    assert_eq!(gaps(&events), [gap(GapCause::Paused, 20, 901, None)]);
    all.extend(numbered("later", 30));
    let events = look(&mut pane, &all, 1_000);
    assert_eq!(
        (count(&events, "private"), count(&events, "later")),
        (0, 30)
    );
}

#[test]
fn a_history_behind_a_full_screen_program_stays_excluded() {
    let mut pane = Pane::new(Moment(20));
    look(&mut pane, &numbered("open", 30), 100);
    pane.exclude();
    let editor = numbered("editor", 8);
    let events = look(&mut pane, &editor, 900);
    assert_eq!(count(&events, "editor"), 0);
    let mut all = numbered("open", 30);
    all.extend(numbered("private", 50));
    let events = look(&mut pane, &all, 1_000);
    assert_eq!(gaps(&events), [gap(GapCause::Paused, 900, 1_001, None)]);
    assert_eq!(count(&events, "private"), 0, "{}", written(&events));
    all.extend(numbered("later", 30));
    let events = look(&mut pane, &all, 1_100);
    assert_eq!(
        (count(&events, "private"), count(&events, "later")),
        (0, 30)
    );
}

#[test]
fn a_new_run_finds_the_hidden_lines_by_their_veil() {
    let veil = VEIL.to_owned();
    let mut all = numbered("open", 30);
    all.extend(numbered("private", 50));
    all.extend(numbered("a later line", 6));
    // Too little was recorded since to be found again.
    let mut rows = numbered("open", 30);
    rows.extend([veil.clone(), "a later line 0".to_owned()]);
    let mut pane = Pane::found(before(500), rows);
    let events = look(&mut pane, &all, 900);
    assert_eq!(gaps(&events), [gap(GapCause::RecorderDown, 500, 901, None)]);
    assert_eq!((count(&events, "private"), count(&events, "line")), (0, 0));
    // Enough: it goes on behind it.
    let mut rows = vec![veil];
    rows.extend(numbered("a later line", 6));
    let mut pane = Pane::found(before(500), rows);
    all.extend(numbered("new", 20));
    let events = look(&mut pane, &all, 900);
    assert_eq!(
        gaps(&events),
        [gap(GapCause::RecorderDown, 500, 901, Some(0))]
    );
    assert_eq!((count(&events, "private"), count(&events, "new")), (0, 20));
}

#[test]
fn a_fresh_drawing_keeps_the_veil() {
    let mut pane = Pane::new(Moment(20));
    pane.exclude();
    let mut all = numbered("private", 50);
    look(&mut pane, &all, 100);
    all.extend(numbered("later", 60));
    look(&mut pane, &all, 200);
    // Nearly all of the screen changes at once.
    let at = all.len() - 8;
    all.splice(at.., numbered("other", 8));
    let events = look(&mut pane, &all, 300);
    assert!(
        matches!(events.last(), Some(Event::Paint { .. })),
        "{events:?}"
    );
    assert!(written(&events).contains(VEIL));
}
