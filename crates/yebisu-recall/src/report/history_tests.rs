use super::*;
use crate::model::Record;

fn ink(chunks: &[&[u8]]) -> Vec<bool> {
    let mut ink = Ink::default();
    chunks.iter().map(|chunk| ink.draws(chunk)).collect()
}

#[test]
fn only_what_can_be_seen_counts_as_drawn() {
    assert_eq!(ink(&[b"hello"]), [true]);
    assert_eq!(ink(&[b"\x1b[2J\x1b[H \r\n\t"]), [false]);
    assert_eq!(
        ink(&[b"\x1b]7501;state=working\x1b\\", b"\x1b]2;title\x07"]),
        [false, false]
    );
    assert_eq!(ink(&["\u{2838}".as_bytes()]), [true]);
    // A sequence that goes on in the next chunk.
    assert_eq!(
        ink(&[b"\x1b]2;ti", b"tle", b"\x07", b"x"]),
        [false, false, false, true]
    );
    assert_eq!(ink(&[b"seen \x1b[3", b"1m", b"m"]), [true, false, true]);
    assert_eq!(ink(&[b"a\x1b]0;x\x07b\x1b[", b"0m"]), [true, false]);
}

#[test]
fn a_string_without_an_end_does_not_hide_the_night() {
    let mut ink = Ink::default();
    assert!(!ink.draws(b"\x1b]2;"));
    let long = vec![b'x'; 2 * LONGEST_STRING];
    assert!(ink.draws(&long));
}

fn history(entries: &[(u64, u64, Event)]) -> History {
    let known = Known {
        uid: TerminalUid([1; 16]),
        record: Record::default(),
        host: String::new(),
    };
    let mut reader = Reader::new(known, Standing::default(), Moment(1_000), Moment(1_000_000));
    for (at, seq, event) in entries {
        reader.take(&Entry {
            at: Moment(*at),
            seq: *seq,
            event: event.clone(),
        });
    }
    reader.finish()
}

fn text(text: &str) -> Event {
    Event::Output(text.as_bytes().to_vec())
}

#[test]
fn a_missing_number_is_a_gap() {
    let history = history(&[
        (2_000, 7, text("a")),
        (3_000, 8, text("b")),
        (9_000, 12, text("c")),
    ]);
    let gap = Gap {
        cause: GapCause::Unexplained,
        from: Moment(3_000),
        to: Moment(9_000),
        lines: None,
    };
    assert_eq!(history.gaps, [gap]);
}

#[test]
fn a_gap_that_the_history_covers_is_none() {
    let gap = |lines| {
        Event::Gap(Gap {
            cause: GapCause::LinkLost,
            from: Moment(500),
            to: Moment(5_000),
            lines,
        })
    };
    let history = history(&[(5_000, 1, gap(Some(0))), (6_000, 2, gap(None))]);
    assert_eq!(history.gaps.len(), 1);
    // It is cut to the night.
    assert_eq!(
        (history.gaps[0].from, history.gaps[0].to),
        (Moment(1_000), Moment(5_000))
    );
}

#[test]
fn moments_turn_back_into_places() {
    let history = history(&[
        (2_000, 1, text("a")),
        (2_010, 2, text("b")),
        (4_000, 3, Event::Turn(1)),
        (200_000, 4, text("c")),
    ]);
    let seq = |place: Option<Place>| place.map(|place| place.seq);
    assert_eq!(seq(history.place_at(Moment(1_999))), None);
    assert_eq!(seq(history.place_at(Moment(3_000))), Some(2));
    assert_eq!(seq(history.place_at(Moment(u64::MAX))), Some(4));
    assert_eq!(history.shown.len(), 2);
    assert_eq!(seq(history.shown_before(Moment(100_000))), Some(2));
    let turn = Place {
        uid: TerminalUid([1; 16]),
        at: Moment(2_000),
        seq: 1,
    };
    assert_eq!(history.settled(turn, None).seq, 3);
    assert_eq!(history.settled(turn, Some(Moment(3_000))).seq, 2);
}

#[test]
fn a_program_that_came_back_did_not_end() {
    let ended = Event::Ended {
        code: Some(0),
        signal: None,
        reason: "exited".to_owned(),
    };
    assert!(history(&[(2_000, 1, ended.clone())]).ended.is_some());
    let back = Event::Record(Box::default());
    assert!(
        history(&[(2_000, 1, ended), (3_000, 2, back)])
            .ended
            .is_none()
    );
}

fn status(state: &str, msg: String) -> Event {
    Event::Status(Some(Box::new(Status {
        state: state.to_owned(),
        msg,
        ..Status::default()
    })))
}

/// Sixty kilobytes in a status or a title every second: what is kept is what
/// a report can show, and the last one is still the last one.
#[test]
fn long_messages_are_not_kept() {
    let long = "日本".repeat(20_000);
    let mut entries = Vec::new();
    for at in 0..200_u64 {
        let time = 2_000 + at * 1000;
        entries.push((time, 3 * at, status("working", format!("{at}{long}"))));
        entries.push((time, 3 * at + 1, Event::Title(format!("{at}{long}"))));
        let program = Foreground {
            name: format!("{at}{long}"),
            argv: vec![long.clone(); 100],
            cwd: long.clone(),
        };
        entries.push((time, 3 * at + 2, Event::Foreground(Some(Box::new(program)))));
    }
    let history = history(&entries);
    let last = history.changes.last().and_then(|one| one.status.clone());
    let last = last.unwrap_or_else(|| panic!("no status"));
    assert!(last.msg.starts_with("199日本") && last.msg.chars().count() == MAX_WORDS);
    assert!(history.title_at(Moment(u64::MAX)).starts_with("199"));
    let words = |program: &Program| {
        program
            .program
            .iter()
            .flat_map(|program| &program.argv)
            .map(|word| word.chars().count())
            .sum::<usize>()
    };
    assert!(
        history
            .programs
            .iter()
            .all(|one| words(one) <= MAX_ARGUMENTS * MAX_WORDS)
    );
}

/// A program that flickers all night: the list stays short, the state at any
/// moment that stood for a while is still known, and so is the last one.
#[test]
fn a_flood_of_changes_is_thinned_and_not_cut_off() {
    let states = ["working", "done"];
    let mut entries: Vec<(u64, u64, Event)> = (0..3 * MAX_CHANGES as u64)
        .map(|at| {
            (
                2_000 + at * 5,
                at,
                status(states[at as usize % 2], at.to_string()),
            )
        })
        .collect();
    let end = 2_000 + entries.len() as u64 * 5;
    entries.push((end, end, status("blocked", "npm publish".to_owned())));
    let history = history(&entries);
    assert!(
        history.changes.len() < MAX_CHANGES,
        "{}",
        history.changes.len()
    );
    let last = history.changes.last().and_then(|one| one.status.as_deref());
    assert_eq!(last.map(|one| one.state.as_str()), Some("blocked"));
    let places: Vec<Moment> = history.changes.iter().map(|one| one.place.at).collect();
    assert!(places.is_sorted());
    // No stretch of the night is without its state.
    assert!(places.windows(2).all(|pair| pair[1].since(pair[0]) < 1_000));
}

/// What is said again is no change; a spinner in a title is none either.
#[test]
fn repetitions_are_not_kept() {
    let mut entries = Vec::new();
    for at in 0..100_u64 {
        let turn = ["✳", "⠂", "⠐"][at as usize % 3];
        entries.push((2_000 + at, 2 * at, status("working", String::new())));
        entries.push((
            2_000 + at,
            2 * at + 1,
            Event::Title(format!("{turn} Fix it")),
        ));
    }
    let history = history(&entries);
    assert_eq!((history.changes.len(), history.titles.len()), (1, 1));
}

/// A gap is never left out, however many there are.
#[test]
fn too_many_gaps_grow_together() {
    let entries: Vec<(u64, u64, Event)> = (0..3 * MAX_GAPS as u64)
        .map(|at| {
            let from = Moment(2_000 + at * 10);
            let gap = Gap {
                cause: GapCause::FellBehind,
                from,
                to: from.plus(5),
                lines: Some(1),
            };
            (from.0 + 5, at, Event::Gap(gap))
        })
        .collect();
    let history = history(&entries);
    assert_eq!(history.gaps.len(), MAX_GAPS);
    let lines: u64 = history.gaps.iter().filter_map(|gap| gap.lines).sum();
    assert_eq!(lines, 3 * MAX_GAPS as u64);
    let last = Moment(2_000 + (3 * MAX_GAPS as u64 - 1) * 10 + 5);
    assert_eq!(history.gaps.last().map(|gap| gap.to), Some(last));
}

/// The history in front of a drawing is stored as output of the same moment. The
/// program did not print it then, and what it drew before the recording began is
/// not of this night.
#[test]
fn a_drawing_that_goes_on_is_no_output() {
    let paint = |reason| Event::Paint {
        reason,
        bytes: b"old rows\r\n".to_vec(),
    };
    let again = history(&[
        (500_000, 7, paint(PaintReason::AttachedAgain)),
        (500_000, 8, text("more old rows\r\n")),
        (500_001, 9, text("a new one")),
    ]);
    let shown: Vec<u64> = again.shown.iter().map(|one| one.first.seq).collect();
    assert_eq!(shown, [9]);
    let first = history(&[
        (2_000, 0, paint(PaintReason::Attached)),
        (2_000, 1, text("more old rows\r\n")),
        (2_001, 2, text("a new one")),
    ]);
    assert_eq!(first.old.map(|old| old.seq), Some(1));
}
