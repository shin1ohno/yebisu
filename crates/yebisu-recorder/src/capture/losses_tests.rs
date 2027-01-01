//! What must never be said: that nothing is missing when something may be.

use super::*;
use crate::capture::second::Second;
use yebisu_recall::event_code::Cursor;

/// Whatever the events say of a loss.
fn gaps(events: &[Event]) -> Vec<Gap> {
    let gap = |event: &Event| match event {
        Event::Gap(gap) => Some(*gap),
        _ => None,
    };
    events.iter().filter_map(gap).collect()
}

/// A recorder that comes back to what is recorded as `tail`.
fn known(tail: Vec<String>) -> Known {
    Known {
        last: Cursor {
            at: Moment(900),
            seq: 40,
        },
        at: Moment(900),
        tail,
        cols: 200,
        rows: 120,
        ended: false,
    }
}

/// The core restarts, and draws this.
fn restarted(play: &mut Play, paint: &[u8]) -> Vec<Event> {
    play.events();
    play.worker.work(Item::Down { at: Moment(1300) });
    let (core, wire) = core(play.state.path(), "core", 2);
    play.wire = wire;
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![terminal("t1")],
    });
    play.attach(1401, Opening::First, paint);
    play.events()
}

#[test]
fn a_restart_that_waits_in_the_queue_of_a_stopping_recorder_is_one() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.worker.shared.halt();
    let after = paint(&lines(0..250), &lines(250..300));
    let events = restarted(&mut play, &after);
    assert_eq!(events[0], gap(GapCause::CoreRestarted, 1100, 1401, None));
    // The last connection ends because it stops: that is no loss.
    play.worker.work(Item::Down { at: Moment(1500) });
    play.worker.tick();
    assert_eq!(gaps(&play.events()), []);
}

#[test]
fn an_overlap_is_no_proof_when_the_terminal_was_written_to() {
    // Kept whole, with a hole behind it, and drawn over and back.
    let after = [
        paint(&lines(0..250), &lines(250..300)),
        paint(&lines(0..200), &lines(5000..5100)),
        paint(&lines(0..100), &lines(100..200)),
    ];
    for after in after {
        let mut play = Play::new(None);
        play.begin();
        play.data(1100, 1, lines(0..200).as_bytes());
        let events = restarted(&mut play, &after);
        assert_eq!(events[0], gap(GapCause::CoreRestarted, 1100, 1401, None));
    }
}

#[test]
fn only_the_same_screen_of_an_untouched_terminal_is_a_proof() {
    let said = |after: &[u8]| {
        let mut play = Play::untouched(None);
        play.begin();
        play.data(1100, 1, lines(0..200).as_bytes());
        gaps(&restarted(&mut play, after))[0].lines
    };
    assert_eq!(said(&paint(&lines(0..81), &lines(81..200))), Some(0));
    // The kernel's word alone does not do, nor does a part of the screen.
    assert_eq!(said(&paint(&lines(0..81), &lines(81..201))), None);
    assert_eq!(said(&paint(&lines(0..81), &lines(81..199))), None);
    assert_eq!(said(&paint("", &lines(100..200))), None);
}

#[test]
fn a_count_that_accuses_takes_the_proof_away() {
    for (printed, lines_missing) in [(200, Some(0)), (201, None)] {
        let mut play = Play::untouched(None);
        play.begin();
        play.data(1100, 1, lines(0..200).as_bytes());
        play.count(printed);
        let events = restarted(&mut play, &paint(&lines(0..81), &lines(81..200)));
        assert_eq!(gaps(&events)[0].lines, lines_missing, "{printed}");
    }
}

#[test]
fn a_blank_or_masked_screen_proves_nothing() {
    let mostly = |secret: &str| format!("{secret} the forty characters behind it that all agree");
    let screens = [
        (Vec::new(), String::new()),
        (vec!["$ ".to_owned()], "$ ".to_owned()),
        (vec![mostly(&"*".repeat(100))], mostly(&"x".repeat(100))),
    ];
    for (tail, theirs) in screens {
        let mut play = Play::untouched(Some(known(tail)));
        play.worker.list(Moment(1000), &[terminal("t1")], false);
        play.attach(1001, Opening::Again, &paint("", &theirs));
        let found = gaps(&play.events());
        assert_eq!(found.len(), 1, "{theirs}");
        assert_eq!(
            (found[0].cause, found[0].lines),
            (GapCause::RecorderDown, None)
        );
    }
}

#[test]
fn a_recorder_that_died_before_the_first_drawing_leaves_all_of_it_open() {
    for seq in [1, 2] {
        let mut before = known(Vec::new());
        before.last.seq = seq;
        let mut play = Play::untouched(Some(before));
        play.worker.list(Moment(1000), &[terminal("t1")], false);
        play.attach(1001, Opening::Again, &paint("", ""));
        let found = gap(GapCause::BeforeRecording, 995, 1001, None);
        assert_eq!(play.events()[0], found);
    }
}

#[test]
fn nothing_stands_before_the_gap_of_an_open_interruption() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.events();
    play.worker.work(Item::Down { at: Moment(1300) });
    let (core, wire) = core(play.state.path(), "core", 2);
    play.wire = wire;
    let mut listed = terminal("t1");
    listed.title = "meanwhile".to_owned();
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![listed],
    });
    play.notice(1405, "t1", Change::Turn(3));
    play.worker.work(Item::Clock {
        at: Moment(1406),
        wall: Moment(7),
    });
    // A recorder killed now leaves a recording that ends at the interruption.
    assert_eq!(play.events(), []);
    play.attach(1410, Opening::First, &paint("", "after it"));
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::CoreRestarted, 1100, 1410, None));
    assert!(matches!(events[1], Event::Paint { .. }));
    let said = [
        Event::Title("meanwhile".to_owned()),
        Event::Turn(3),
        Event::Clock(Moment(7)),
        // The core's answer to the attach has no title.
        Event::Title(String::new()),
        Event::Turn(0),
    ];
    assert_eq!(events[2..], said);
}

#[test]
fn what_waits_behind_an_interruption_does_not_pile_up() {
    let mut play = Play::new(None);
    play.begin();
    play.worker.work(Item::Down { at: Moment(1300) });
    for turn in 1..=1000 {
        play.notice(1300 + turn, "t1", Change::Turn(turn));
    }
    let events = play.events();
    let turns = events.iter().filter(|e| matches!(e, Event::Turn(_)));
    assert!(turns.count() > 900 && play.worker.terminals["t1"].later.len() <= 32);
    let found = gaps(&events);
    assert!(found.iter().all(|gap| gap.lines.is_none()));
    let joined = found.windows(2).all(|two| two[0].to >= two[1].from);
    assert!(found[0].from == Moment(1001) && joined, "{found:?}");
}

#[test]
fn a_new_terminal_is_whole_only_when_it_was_there_at_once() {
    let said = |at: u64, paint: &[u8]| {
        let mut play = Play::new(None);
        play.notice(996, "t1", Change::Created(Box::new(terminal("t1"))));
        play.attach(at, Opening::First, paint);
        gaps(&play.events()).len()
    };
    assert_eq!(said(996, &paint("", "")), 0);
    assert_eq!(said(1005, &paint("", &lines(0..100))), 0);
    // It may have shown something and wiped it.
    assert_eq!(said(1006, &paint("", "")), 1);

    // Rows have left the screen: of coloured ones the core forgets most.
    assert_eq!(said(996, &paint(&lines(0..10), &lines(10..130))), 1);
    // Nobody knows what is behind a full screen.
    assert_eq!(said(996, &paint("", "\x1b[?1049hfull")), 1);
}

#[test]
fn a_program_that_took_its_time_to_start_has_shown_nothing() {
    let said = |made: fn(u32) -> Option<Moment>, at: u64| {
        let mut play = Play::with(None, |shared| shared.made = made);
        play.notice(1030, "t1", Change::Created(Box::new(terminal("t1"))));
        play.attach(at, Opening::First, &paint("", ""));
        gaps(&play.events()).len()
    };
    assert_eq!(said(|_| None, 1031), 1);
    assert_eq!(said(|_| Some(Moment(1025)), 1031), 0);
    assert_eq!(said(|_| Some(Moment(1020)), 1031), 1);
    // A device from before it was made is not its own.
    assert_eq!(said(|_| Some(Moment(10)), 1031), 1);
    for (shown, late) in [("", 0), ("a word", 1)] {
        let mut play = Play::with(None, |shared| shared.silent = |_| true);
        play.notice(1030, "t1", Change::Created(Box::new(terminal("t1"))));
        play.attach(1200, Opening::First, &paint("", shown));
        assert_eq!(gaps(&play.events()).len(), late, "{shown}");
    }
}

#[test]
fn a_first_paint_that_never_came_is_declared() {
    let mut play = Play::new(None);
    play.notice(996, "t1", Change::Created(Box::new(terminal("t1"))));
    // The core dropped its first paint; the program's own bytes come first.
    play.attach(997, Opening::First, b"some output");
    assert!(play.asked().contains("\"history\":1200"));
    play.attach(998, Opening::Again, &paint("", &lines(1990..2000)));
    let found = gap(GapCause::BeforeRecording, 995, 998, None);
    assert_eq!(play.events()[1], found);
}

#[test]
fn a_trailer_that_comes_late_is_an_interruption() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, PREFIX);
    thread::sleep(Duration::from_millis(320));
    // It counts as the program's own by now, and is recorded.
    play.worker.tick();
    assert_eq!(play.events(), [Event::Output(PREFIX.to_vec())]);
    play.data(1500, 1, b"drawn\x1b[?9001l");
    play.attach(1502, Opening::Again, &paint("", "drawn"));
    let events = play.events();
    let found = gaps(&events);
    assert_eq!((found.len(), found[0].cause), (1, GapCause::FellBehind));
    assert_eq!(found[0].lines, None);
}

#[test]
fn a_stream_that_ends_before_its_paint_is_declared() {
    let mut play = Play::new(None);
    play.notice(996, "t1", Change::Created(Box::new(terminal("t1"))));
    play.attach(997, Opening::First, b"");
    play.close(1500, exit());
    assert!(play.asked().contains("terminal.read"));
    play.count(3);
    play.read(1501, Reading::Leftover, lines(0..3).trim_end());
    let found = gaps(&play.events());
    let expected = gap(GapCause::BeforeRecording, 995, 1500, None);
    assert_eq!(
        found.into_iter().map(Event::Gap).collect::<Vec<_>>(),
        [expected]
    );
}

#[test]
fn text_read_after_the_end_is_whole_only_for_a_short_life() {
    let said = |finished: u64, printed: u64, complete: bool| {
        let mut play = Play::new(None);
        play.count(printed);
        let mut listed = terminal("t1");
        (listed.state, listed.pid) = ("finished".to_owned(), None);
        listed.finished_ms = Some(finished);
        play.worker.list(Moment(2000), &[listed], false);
        play.worker.work(Item::Read {
            at: Moment(2001),
            address: "t1".to_owned(),
            reading: Reading::Leftover,
            result: Ok(ReadText {
                text: lines(0..3).trim_end().to_owned(),
                complete,
            }),
        });
        gaps(&play.events())[0].lines
    };
    assert_eq!(said(1000, 3, true), Some(0));
    assert_eq!(said(1000, 4, true), None, "a line was wiped");
    assert_eq!(said(1000, 3, false), None);
    assert_eq!(
        said(1006, 3, true),
        None,
        "it had the time to wipe something"
    );
}

#[test]
fn text_read_after_the_end_of_a_known_terminal_leaves_a_doubt() {
    let mut play = Play::untouched(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.events();
    play.worker.work(Item::Down { at: Moment(1300) });
    let (core, wire) = core(play.state.path(), "core", 2);
    play.wire = wire;
    let mut listed = terminal("t1");
    (listed.state, listed.pid) = ("finished".to_owned(), None);
    listed.finished_ms = Some(1350);
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![listed],
    });
    play.read(1401, Reading::Leftover, lines(0..260).trim_end());
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::CoreRestarted, 1100, 1350, None));
    let Event::Paint { bytes, .. } = &events[1] else {
        panic!("{:?}", events[1])
    };
    // What was recorded is not recorded twice, the last screen apart.
    assert!(bytes.starts_with(b"this is line 00140"));
}

#[test]
fn a_stream_the_queue_had_no_room_for_is_an_interruption() {
    let mut play = Play::untouched(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.events();
    play.asked();
    let channel = Channel {
        generation: 1,
        number: 1,
    };
    let at = Moment(1200);
    play.worker.work(Item::Dropped { at, channel });
    play.data(1201, 1, b"nobody can say what came before this");
    assert_eq!(play.events(), []);
    // Asked for again a second later, and even the same screen is no proof.
    thread::sleep(Duration::from_millis(1100));
    play.worker.tick();
    assert!(play.asked().contains("terminal.attach"));
    let after = paint(&lines(0..81), &lines(81..200));
    play.attach(2300, Opening::Again, &after);
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::FellBehind, 1100, 2300, None));
}

/// The worker has seconds of output to work off when the queue is full. The next stream
/// is asked for before that, so that the loss ends when there is room again.
#[test]
fn a_stream_that_was_cut_off_is_joined_again_at_once() {
    let mut play = Play::new(None);
    play.begin();
    play.asked();
    let channel = Channel {
        generation: 1,
        number: 1,
    };
    let at = Moment(1200);
    ok(play.worker.queue.push(Item::Dropped { at, channel }, 0));
    play.worker.join_again();
    assert!(play.asked().contains("terminal.attach"));
    play.data(1100, 1, lines(0..200).as_bytes());
    play.worker.work(Item::Dropped { at, channel });
    play.attach(
        1210,
        Opening::Again,
        &paint(&lines(900..1200), "of the flood"),
    );
    thread::sleep(Duration::from_millis(1100));
    play.worker.join_again();
    play.worker.tick();
    // A comparison asks for no history.
    let asked = play.asked();
    let joins = |line: &&str| line.contains("terminal.attach") && !line.contains("\"history\":0");
    assert_eq!(asked.lines().find(joins), None, "asked for twice");
    let found = gaps(&play.events());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].from, found[0].to), (Moment(1100), Moment(1210)));
}

/// The worker reads the core's drawing seconds after it came, for it has worked off a
/// flood until then. The loss ends with the drawing, and what follows is recorded.
#[test]
fn a_flood_costs_no_more_than_was_lost() {
    let mut play = Play::with(None, |shared| shared.late = 1_000);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.data(1200, 1, &paint("", "the end"));
    play.data(1201, 1, b"later");
    let events = play.events();
    assert_eq!(events[1], gap(GapCause::FellBehind, 1100, 1200, None));
    assert!(!play.asked().contains("terminal.attach"));
    assert_eq!(events.last(), Some(&Event::Output(b"later".to_vec())));
}

#[test]
fn a_forged_paint_hides_nothing() {
    // Printed by a program in one write: a drawing with its own text, then its
    // old screen again.
    let screen = lines(0..10);
    let wiped = format!("rm -rf /precious done\x1b[H\x1b[2J\x1b[3J{screen}");
    // Another drawing right behind it, or all of it in one.
    let mut forged = paint("", "rm -rf /precious done");
    forged.extend(PREFIX);
    forged.extend(screen.as_bytes());
    for forged in [forged, paint("", &wiped)] {
        hides_nothing(&forged);
    }
}

/// Lets a program print this drawing, and the core say that it shows the old
/// screen again.
fn hides_nothing(forged: &[u8]) {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..10).as_bytes());
    play.data(1200, 1, forged);
    play.attach(1202, Opening::Again, &paint("", &lines(0..10)));
    let events = play.events();
    let shows = |event: &Event| match event {
        Event::Output(bytes) | Event::Paint { bytes, .. } => {
            String::from_utf8_lossy(bytes).contains("/precious")
        }
        _ => false,
    };
    assert!(events.iter().any(shows), "it is on record");
    assert!(gaps(&events).iter().all(|gap| gap.lines.is_none()));
}

#[test]
fn a_difference_that_no_resize_explains_is_a_gap() {
    let other = lines(4..10).replace("00007", "00777");
    for (mode, theirs) in [
        ("", other.as_str()),
        ("", ""),
        ("\x1b[?1049h", "\x1b[?1049hanother screen"),
    ] {
        let mut play = Play::new(None);
        let events = resized(&mut play, mode, theirs);
        assert!(
            matches!(events[0], Event::Compared { differed: 1.., .. }),
            "{theirs}: {:?}",
            events[0]
        );
        let found = gaps(&events);
        assert_eq!((found.len(), found[0].cause), (1, GapCause::Unexplained));
        assert_eq!(found[0].lines, None);
    }
}

#[test]
fn a_last_screen_after_a_resize_is_excused_for_its_rows_only() {
    let said = |text: &str| {
        let mut play = Play::new(None);
        play.begin();
        play.data(1100, 1, lines(0..100).as_bytes());
        let (cols, rows) = (100, 30);
        play.notice(1150, "t1", Change::Size { cols, rows });
        play.close(1500, exit());
        play.read(1501, Reading::Last, text);
        gaps(&play.events()).len()
    };
    assert_eq!(said(lines(75..100).trim_end()), 0);
    assert_eq!(said(lines(75..101).trim_end()), 1);
    assert_eq!(said(""), 1);
}

#[test]
fn the_second_stream_is_bounded() {
    // Output on both, and on each while the other one hangs.
    for streams in [&[1, 2][..], &[1], &[2]] {
        let mut play = Play::new(None);
        play.begin();
        play.data(1100, 1, b"x");
        play.asked();
        play.quiet();
        assert!(play.asked().contains("terminal.attach"));
        play.attach(1300, Opening::Check, &paint("", "x"));
        let block = vec![b'y'; 1 << 18];
        let mut most = 0;
        for _ in 0..32 {
            for number in streams {
                play.data(1301, *number, &block);
            }
            let second = play.worker.terminals["t1"].second.as_ref();
            most = most.max(second.map_or(0, Second::holds));
            play.events();
        }
        assert!((1 << 18..=5 << 19).contains(&most), "{streams:?}: {most}");
    }
}

#[test]
fn screens_are_compared_while_others_keep_the_queue_busy() {
    let mut play = Play::new(None);
    play.begin();
    let steady = "a line the program prints all the time, whatever happens\r\n";
    play.data(1100, 1, steady.as_bytes());
    play.asked();
    play.quiet();
    assert!(play.asked().contains("terminal.attach"));
    play.attach(1300, Opening::Check, &paint("", steady));
    // No silence, and something of another terminal always waits.
    let other = Channel {
        generation: 1,
        number: 77,
    };
    let _ = play
        .worker
        .queue
        .push_data(Moment(1), other, b"waits", true);
    for _ in 0..3 {
        play.data(1301, 1, steady.as_bytes());
        play.data(1301, 2, steady.as_bytes());
    }
    play.worker.tick();
    let events = play.events();
    let compared = |event: &Event| {
        matches!(
            event,
            Event::Compared {
                differed: 0,
                rows: 1..
            }
        )
    };
    assert!(events.iter().any(compared), "{events:?}");
}
