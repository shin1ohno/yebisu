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
    // The same screen again is nothing new, and no proof either.
    glance(&mut play, 4010, "first screen");
    assert_eq!(play.events(), []);
    glance(&mut play, 6010, "second screen");
    let events = play.events();
    assert_eq!(events[0], gap(GapCause::BeforeRecording, 2010, 6010, None));
    assert_eq!(events.len(), 2);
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
    assert_eq!(look(&mut play), "", "not before two seconds are over");
    play.notice(2100, "t1", Change::Turn(1));
    assert_eq!(play.events(), [], "a fact does not hide the open gap");
    assert!(look(&mut play).contains("terminal.read"));
    glance(&mut play, 2400, "a screen");
    let between = gap(GapCause::BeforeRecording, 2010, 2400, None);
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
    assert_eq!(events[0], gap(GapCause::BeforeRecording, 2010, 3001, None));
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
    assert_eq!(events[0], gap(GapCause::BeforeRecording, 2010, 3000, None));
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
