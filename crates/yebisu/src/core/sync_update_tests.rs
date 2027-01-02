//! herdr-app #492: a program that wraps a redraw in a synchronized update
//! (DEC 2026) flickers when the half-done screen is shown. On Herdr 2 the
//! pinned emulator holds the update; this drives it through the worker, so
//! a pin or a worker that loses the hold fails here.
use super::{Session, SessionTarget};
use crate::{core_mock::Host, live::Live, shell::single_pane::Mailbox};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const BOUND: Duration = Duration::from_secs(20);
/// The emulator shows an update nobody ends after 150 ms, so a round whose
/// two halves were sent further apart than this proves nothing.
const HELD: Duration = Duration::from_millis(120);

/// Each new surface the worker published, as text, until one shows `last`.
fn published(inbox: &Mutex<Live>, last: &str, seen: &mut Vec<String>) {
    let deadline = Instant::now() + BOUND;
    let mut revision = 0;
    loop {
        let surface = {
            let live = inbox.lock().unwrap_or_else(PoisonError::into_inner);
            live.surface.clone()
        };
        if let Some(surface) = surface
            && surface.surface_revision != revision
        {
            revision = surface.surface_revision;
            let cells = surface.frame.cells.iter();
            let text = cells.map(|cell| cell.symbol.as_str()).collect::<String>();
            seen.push(text.trim().to_owned());
            if seen.last().is_some_and(|text| text == last) {
                return;
            }
        }
        assert!(Instant::now() < deadline, "no {last}: {seen:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn issue_492_a_synchronized_redraw_is_never_shown_half_done() -> crate::Result<()> {
    let host = Host::default();
    host.set_live(&["t1"]);
    let (backend, _wire) = host.recorded(false)?;
    let inbox = Arc::new(Mutex::new(Live::default()));
    let _session = Session::start_named(
        SessionTarget {
            host: "sync-update".into(),
            name: "default".into(),
            focus: Some("t1".into()),
            expected_core_id: None,
            initial_doc_selection: None,
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        Mailbox::detached(),
        Default::default(),
    )?;
    let print = |text: &str| host.history().deliver_fixture("t1", text.as_bytes());
    let deadline = Instant::now() + BOUND;
    while !inbox
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .connected
    {
        assert!(Instant::now() < deadline, "not connected");
        std::thread::sleep(Duration::from_millis(2));
    }
    // A loaded machine can stretch a round past the hold: play another.
    for _ in 0..40 {
        print("\x1b[?25l\x1b[2J\x1b[HFRAME-A");
        published(&inbox, "FRAME-A", &mut Vec::new());
        let began = Instant::now();
        let writer = {
            let host = host.clone();
            std::thread::spawn(move || {
                let print = |text: &str| host.history().deliver_fixture("t1", text.as_bytes());
                print("\x1b[?2026h\x1b[2J\x1b[H");
                std::thread::sleep(Duration::from_millis(50));
                print("FRAME-B\x1b[?2026l");
            })
        };
        let mut seen = Vec::new();
        published(&inbox, "FRAME-B", &mut seen);
        let took = began.elapsed();
        assert!(writer.join().is_ok());
        if took > HELD {
            continue;
        }
        assert!(
            seen.iter()
                .all(|text| text == "FRAME-A" || text == "FRAME-B"),
            "{seen:?}"
        );
        return Ok(());
    }
    panic!("no round stayed within {HELD:?}");
}

/// herdr-app #8: the hold on a hidden cursor ends in the worker, with no
/// more output to wake it.
#[test]
fn issue_8_a_cursor_hidden_for_good_goes_without_more_output() -> crate::Result<()> {
    let host = Host::default();
    host.set_live(&["t1"]);
    let (backend, _wire) = host.recorded(false)?;
    let inbox = Arc::new(Mutex::new(Live::default()));
    let _session = Session::start_named(
        SessionTarget {
            host: "hidden-cursor".into(),
            name: "default".into(),
            focus: Some("t1".into()),
            expected_core_id: None,
            initial_doc_selection: None,
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        Mailbox::detached(),
        Default::default(),
    )?;
    let print = |text: &str| host.history().deliver_fixture("t1", text.as_bytes());
    let until = |visible: bool| {
        let deadline = Instant::now() + BOUND;
        loop {
            let live = inbox.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let cursor = live
                .surface
                .and_then(|surface| surface.frame.cursor.clone());
            if cursor.is_some_and(|cursor| cursor.visible == visible) {
                return;
            }
            assert!(Instant::now() < deadline, "visible: {}", !visible);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until(true);
    print("\x1b[?25h\x1b[2J\x1b[HREADY");
    published(&inbox, "READY", &mut Vec::new());
    let began = Instant::now();
    print("\x1b[?25l");
    until(false);
    assert!(began.elapsed() >= crate::live::cursor_hold::HOLD);
    Ok(())
}
