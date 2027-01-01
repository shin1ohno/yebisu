//! Terminals that no viewer may join, against the scripted core.

use super::*;

/// One that has a person's size on a core that has restarted since.
fn abandoned() -> Terminal {
    Terminal {
        cols: 100,
        rows: 30,
        ..terminal("t1")
    }
}

fn found(at: u64) -> Play {
    let mut play = Play::new(None);
    play.worker.list(Moment(at), &[abandoned()], true);
    play
}

fn glance(play: &mut Play, at: u64, text: &str) {
    play.read(at, Reading::Glance, text);
}

/// Lets the time for another look come.
fn look(play: &mut Play) -> String {
    thread::sleep(Duration::from_millis(260));
    play.worker.tick();
    play.asked()
}

fn stirred(play: &mut Play, at: u64, printed: bool) {
    play.worker.work(Item::Stirred {
        at: Moment(at),
        address: "t1".to_owned(),
        printed,
    });
}

fn shown(event: &Event) -> &[u8] {
    match event {
        Event::Paint { bytes, .. } => bytes,
        _ => panic!("{event:?}"),
    }
}

#[test]
fn a_terminal_that_a_viewer_would_resize_is_only_looked_at() {
    let mut play = found(2000);
    play.worker.tick();
    let asked = play.asked();
    assert!(!asked.contains("terminal.attach"), "{asked}");
    assert!(asked.contains("terminal.read") && asked.contains(r#""lines":0"#));
    assert_eq!(play.events(), [], "nothing is known of it yet");
    glance(&mut play, 2010, "first screen");
    let events = play.events();
    assert!(matches!(events[0], Event::Record(_)));
    assert_eq!(events[1], gap(GapCause::BeforeRecording, 995, 2010, None));
    let size = Event::Size {
        cols: 100,
        rows: 30,
    };
    assert_eq!(events[2], size);
    assert!(matches!(&events[3], Event::Paint { bytes, .. } if bytes == b"first screen"));
    assert_eq!(play.worker.shared.counters.aside.load(Ordering::Relaxed), 1);
    // The same screen again is nothing new, and no proof either. What was missing
    // before the first look is over: this is another cause.
    glance(&mut play, 4010, "first screen");
    let between = |from, to| gap(GapCause::ScreensOnly, from, to, None);
    assert_eq!(play.events(), [between(2010, 4010)]);
    glance(&mut play, 6010, "second screen");
    let events = play.events();
    assert_eq!(events[0], between(4010, 6010));
    assert_eq!(shown(&events[1]), b"second screen");
    assert_eq!(events.len(), 2);
    assert_eq!(play.worker.shared.counters.gaps.load(Ordering::Relaxed), 1);
}

#[test]
fn nothing_is_missing_of_one_that_nobody_wrote_to() {
    let mut play = Play::untouched(None);
    play.worker.list(Moment(2000), &[abandoned()], true);
    play.worker.tick();
    glance(&mut play, 2010, "a screen");
    play.events();
    glance(&mut play, 4010, "a screen");
    play.notice(4020, "t1", Change::Turn(1));
    assert_eq!(play.events(), []);
    glance(&mut play, 6010, "a screen");
    assert_eq!(play.events(), [Event::Turn(1)]);
    let heard = play.shelf.heard.lock().map(|heard| heard.clone());
    assert_eq!(heard.unwrap_or_default(), [2010, 4010, 6010]);
    // Another screen says more than the kernel.
    glance(&mut play, 8010, "another");
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::ScreensOnly, 6010, 8010, None));
    assert_eq!(shown(&events[1]), b"another");
}

#[test]
fn it_is_looked_at_as_soon_as_it_prints() {
    let mut play = found(2000);
    play.worker.tick();
    glance(&mut play, 2010, "a screen");
    assert!(!play.asked().contains("terminal.wait"), "it may go on");
    for at in 0..4 {
        glance(&mut play, 3000 + at, "a screen");
    }
    let asked = play.asked();
    assert_eq!(asked.matches("terminal.wait").count(), 1, "{asked}");
    assert!(asked.contains(r#""output":"""#) && !asked.contains("caller"));
    assert_eq!(look(&mut play), "", "by now looks are seconds apart");
    stirred(&mut play, 3500, true);
    thread::sleep(Duration::from_millis(60));
    play.worker.tick();
    assert!(play.asked().contains("terminal.read"));
    // An end of the time is no reason to look, but to ask again.
    glance(&mut play, 3600, "a screen");
    assert!(play.asked().contains("terminal.wait"));
    stirred(&mut play, 3700, false);
    play.worker.tick();
    assert_eq!(play.asked(), "");
    glance(&mut play, 3800, "a screen");
    assert!(play.asked().contains("terminal.wait"));
}

#[test]
fn looks_that_take_long_are_followed_by_longer_rests() {
    let mut play = found(2000);
    play.worker.tick();
    play.asked();
    // By the clock of this test each look was asked for at 5000.
    for text in ["one", "two", "three"] {
        play.read(5009, Reading::Glance, text);
        thread::sleep(Duration::from_millis(200));
        assert!(look(&mut play).contains("terminal.read"), "{text}");
    }
    play.read(5009, Reading::Glance, "four");
    assert_eq!(look(&mut play), "", "800 ms for 8 of 9 ms");
    thread::sleep(Duration::from_millis(600));
    play.worker.tick();
    assert!(play.asked().contains("terminal.read"));
}

/// The host may have been busy for that moment: a program that prints goes on.
#[test]
fn one_late_answer_does_not_put_the_next_look_off() {
    let mut play = found(2000);
    play.worker.tick();
    play.asked();
    play.read(5001, Reading::Glance, "one");
    assert!(look(&mut play).contains("terminal.read"));
    play.read(5400, Reading::Glance, "two");
    assert!(look(&mut play).contains("terminal.read"));
}

#[test]
fn when_the_core_goes_away_the_looks_are_over() {
    let mut play = found(2000);
    play.worker.tick();
    glance(&mut play, 2010, "a screen");
    play.events();
    play.worker.work(Item::Down { at: Moment(3000) });
    let (core, _wire) = core(play.state.path(), "core", 2);
    play.worker.work(Item::Up {
        at: Moment(4000),
        core,
        terminals: vec![abandoned()],
    });
    play.worker.tick();
    glance(&mut play, 4010, "a screen");
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::CoreRestarted, 2010, 4010, None));
    assert_eq!(shown(&events[1]), b"a screen");
    glance(&mut play, 4510, "another");
    let next = gap(GapCause::ScreensOnly, 4010, 4510, None);
    assert_eq!(play.events()[0], next);
}

#[test]
fn what_is_heard_of_it_leads_to_another_look() {
    let mut play = found(2000);
    play.worker.tick();
    glance(&mut play, 2010, "a screen");
    play.events();
    let heard = play.shelf.heard.lock().map(|heard| heard.clone());
    assert_eq!(heard.unwrap_or_default(), [2010], "all of it is declared");
    play.asked();
    for at in 0..3 {
        glance(&mut play, 2020 + at, "a screen");
    }
    play.events();
    play.asked();
    assert_eq!(look(&mut play), "", "not before two seconds are over");
    play.notice(2100, "t1", Change::Turn(1));
    assert_eq!(play.events(), [], "a fact does not hide the open gap");
    assert!(look(&mut play).contains("terminal.read"));
    glance(&mut play, 2400, "another screen");
    let between = gap(GapCause::ScreensOnly, 2022, 2400, None);
    let events = play.events();
    assert_eq!(events[0], between);
    assert!(matches!(events[1], Event::Paint { .. }));
    assert_eq!(events[2..], [Event::Turn(1)]);
}

#[test]
fn it_is_joined_once_the_core_has_sized_it() {
    let mut play = found(2000);
    play.worker.tick();
    glance(&mut play, 2010, &lines(0..30));
    play.events();
    play.asked();
    // Somebody types in it, or the last one has gone. The settings of this
    // test are older than its events only for the size that is headless.
    let (cols, rows) = (200, 120);
    play.notice(3000, "t1", Change::Size { cols, rows });
    assert!(play.asked().contains("terminal.attach"));
    play.attach(3001, Opening::Again, &paint(&lines(0..20), &lines(20..50)));
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::ScreensOnly, 2010, 3001, None));
    assert_eq!(events[1], Event::Size { cols, rows });
    assert!(matches!(events[2], Event::Paint { .. }));
    play.worker.tick();
    assert_eq!(play.worker.shared.counters.aside.load(Ordering::Relaxed), 0);
    play.data(3002, 1, b"live");
    assert_eq!(play.events(), [Event::Output(b"live".to_vec())]);
}

#[test]
fn its_end_brings_the_rest_of_its_text() {
    let mut play = found(2000);
    play.worker.tick();
    glance(&mut play, 2010, lines(0..30).trim_end());
    play.events();
    play.asked();
    let end = End {
        finished_ms: Some(3000),
        ..exit()
    };
    play.notice(3000, "t1", Change::Finished(end));
    assert!(play.asked().contains("terminal.read"));
    play.read(3001, Reading::Leftover, lines(0..90).trim_end());
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::ScreensOnly, 2010, 3000, None));
    let Event::Paint { bytes, .. } = &events[1] else {
        panic!("{:?}", events[1])
    };
    assert!(bytes.starts_with(b"this is line 00030"));
    assert_eq!(events.last(), Some(&ended()));
}

#[test]
fn a_stream_that_may_not_be_left_stays_open_unheard() {
    let mut play = Play::new(None);
    play.begin();
    play.asked();
    // The owner has changed the size of terminals nobody types in.
    play.headless("150x50");
    *play
        .shelf
        .full
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = true;
    play.data(1100, 1, b"refused");
    let close = |asked: &str| asked.bytes().any(|byte| byte == 2);
    let asked = play.asked();
    assert!(!close(&asked), "leaving it would resize it: {asked:?}");
    *play
        .shelf
        .full
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = false;
    for terminal in play.worker.terminals.values_mut() {
        terminal.recover();
    }
    play.quiet();
    let asked = play.asked();
    assert!(!asked.contains("terminal.attach") && asked.contains("terminal.read"));
    assert_eq!(play.events(), []);
    glance(&mut play, 1500, "what it shows");
    assert_eq!(
        play.events()[0],
        gap(GapCause::StorageFull, 1001, 1500, None)
    );
}

#[test]
fn no_screen_is_compared_where_that_would_resize() {
    let mut play = Play::new(None);
    play.begin();
    play.headless("150x50");
    play.data(1100, 1, b"something new");
    play.asked();
    play.quiet();
    assert_eq!(
        play.asked(),
        "",
        "even one more observer would apply the size"
    );
    play.headless("200x120");
    for terminal in play.worker.terminals.values_mut() {
        assert!(terminal.paused.take().is_some());
    }
    thread::sleep(Duration::from_millis(200));
    play.quiet();
    assert!(play.asked().contains("terminal.attach"));
}

#[test]
fn a_recorder_that_comes_back_finds_it_left_alone() {
    let known = |still: bool| {
        let known = Known {
            last: Cursor {
                at: Moment(1500),
                seq: 7,
            },
            at: Moment(1400),
            tail: lines(0..30).lines().map(str::to_owned).collect(),
            cols: 100,
            rows: 30,
            ended: false,
        };
        let mut play = match still {
            true => Play::untouched(Some(known)),
            false => Play::new(Some(known)),
        };
        play.worker.list(Moment(2000), &[abandoned()], true);
        play.worker.tick();
        play
    };
    let first = |play: &mut Play, text: &str| {
        glance(play, 2010, text);
        let events = play.events();
        let gap = events.iter().find(|event| matches!(event, Event::Gap(_)));
        gap.cloned()
    };
    let down = |lines| Some(gap(GapCause::RecorderDown, 1400, 2010, lines));
    let screen = lines(0..30);
    assert_eq!(first(&mut known(true), screen.trim_end()), down(Some(0)));
    assert_eq!(first(&mut known(true), "another screen"), down(None));
    assert_eq!(first(&mut known(false), screen.trim_end()), down(None));
}

#[test]
fn a_stop_between_two_looks_is_no_loss_when_nobody_wrote() {
    for still in [true, false] {
        let mut play = match still {
            true => Play::untouched(None),
            false => Play::new(None),
        };
        play.worker.list(Moment(2000), &[abandoned()], true);
        play.worker.tick();
        glance(&mut play, 2010, "a screen");
        play.events();
        let shelf = play.shelf.clone();
        play.worker.queue.close();
        play.worker.run();
        let events = shelf.events.lock().unwrap_or_else(PoisonError::into_inner);
        let gaps = events
            .iter()
            .filter(|(_, event)| matches!(event, Event::Gap(_)));
        assert_eq!(gaps.count(), usize::from(!still));
        let heard = shelf.heard.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(heard.last(), Some(&5000), "{still}");
    }
}
