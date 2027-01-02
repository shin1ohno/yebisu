//! herdr-app #1723: two clients show one terminal at different sizes. Only
//! herdr-core answers a program's queries; an answer from this client would
//! carry this client's size, and the program would redraw for it.
use crate::{
    core::{Command, Session},
    core_mock::Host,
    live::Live,
    shell::single_pane::Mailbox,
};
use sheprd_backend::Size;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const BOUND: Duration = Duration::from_secs(20);

fn text(live: &Live) -> String {
    live.surface.as_ref().map_or_else(String::new, |surface| {
        let cells = surface.frame.cells.iter();
        cells.map(|cell| cell.symbol.as_str()).collect()
    })
}

#[test]
fn issue_1723_a_second_viewer_answers_no_size_query_and_resizes_once() -> crate::Result<()> {
    let host = Host::default();
    host.set_live(&["t1"]);
    // Another client's window has it at 165x37.
    host.sizes().set("t1", (165, 37));
    let (backend, wire) = host.recorded(false)?;
    let inbox = Arc::new(Mutex::new(Live::default()));
    let session = Session::start_named(
        crate::core::SessionTarget {
            host: "size-reports".into(),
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
    let until = |what: &str, done: &dyn Fn(&Live) -> bool| {
        let deadline = Instant::now() + BOUND;
        while !done(&inbox.lock().unwrap_or_else(PoisonError::into_inner)) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    until("connected", &|live| live.connected);
    host.sizes().clear();
    session.send(Command::Resize(Size::new(110, 30)?))?;
    until("resized", &|live| {
        live.surface.as_ref().is_some_and(|s| s.frame.width == 110)
    });
    until("the peer read it", &|_| !host.sizes().sent("t1").is_empty());
    for chunk in 0..200 {
        // In-band size reports on, then every query a program sends.
        let queries = "\x1b[?2048h\x1b[18t\x1b[14t\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?2048$p";
        let output = format!("{queries}\r\nchunk {chunk:03}.");
        host.history().deliver_fixture("t1", output.as_bytes());
    }
    until("all output shown", &|live| {
        text(live).contains("chunk 199.")
    });
    let asked = host.sizes().sent("t1");
    let asked = asked.iter().map(|sent| sent.size).collect::<Vec<_>>();
    assert_eq!(asked, [(110, 30)], "one resize");
    let written = wire.try_iter().collect::<Vec<_>>();
    assert!(written.is_empty(), "answered the program: {written:?}");
    Ok(())
}
