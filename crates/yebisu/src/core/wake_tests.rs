//! The Herdr 2 session's helper threads raise the wake of the thread that
//! started them once a change is in the mailbox, and stay silent without one.
use super::{
    herdr_doc_sync::{DocMailbox, DocPlan, DocSource, DocSync},
    named_close::spawn_close_listed,
    status::{StatusMailbox, StatusPoll},
    vacate::Expect,
    *,
};
use crate::{
    shell::herdr2_frame::CoreStatus,
    wake::tests::{installed, wait_raised},
};
use std::time::Duration;

/// The mailbox was marked for the UI; clears the mark, as a pass does.
fn dirty(inbox: &Mutex<Live>) -> bool {
    inbox
        .lock()
        .is_ok_and(|mut live| std::mem::take(&mut live.dirty))
}

fn quiet() -> Arc<Mutex<Live>> {
    let mut live = Live::default();
    live.dirty = false;
    Arc::new(Mutex::new(live))
}

#[test]
fn the_status_poll_raises_for_a_change_and_only_for_one() {
    let wake = installed();
    let inbox = quiet();
    let listed = Arc::new(AtomicU64::new(0));
    let lists = Arc::new(AtomicU64::new(0));
    let list = {
        let (listed, lists) = (listed.clone(), lists.clone());
        move || {
            lists.fetch_add(1, Ordering::AcqRel);
            Some(
                (0..listed.load(Ordering::Acquire))
                    .map(|address| CoreStatus {
                        address: address.to_string(),
                        status: None,
                    })
                    .collect(),
            )
        }
    };
    let _poll = StatusPoll::start(
        Box::new(list),
        StatusMailbox::default(),
        inbox.clone(),
        Arc::default(),
        Duration::from_millis(1),
    )
    .unwrap_or_else(|e| panic!("poll: {e}"));
    wait_raised(&wake);
    assert!(dirty(&inbox), "raised before the mailbox had it");
    // The same list again and again is no news: an idle session is silent.
    let before = lists.load(Ordering::Acquire);
    while lists.load(Ordering::Acquire) < before + 20 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!wake.lower(), "raised without a change");
    listed.store(2, Ordering::Release);
    wait_raised(&wake);
    assert!(dirty(&inbox));
}

#[test]
fn the_document_reader_raises_when_it_read_a_change() {
    let wake = installed();
    let inbox = quiet();
    let host = crate::core_mock::Host::default();
    let value = || {
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}"))
    };
    host.doc().set_silent(value());
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let _reader = DocSync::start(
        DocPlan {
            source: DocSource::Core,
            period: Duration::from_secs(600),
        },
        (&backend, "wake-doc"),
        DocMailbox::default(),
        inbox.clone(),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap_or_else(|e| panic!("reader: {e}"));
    wait_raised(&wake);
    assert!(dirty(&inbox), "raised before the mailbox had it");
    // The next version comes by the server's own event.
    host.doc().set_external(value());
    wait_raised(&wake);
    assert!(dirty(&inbox));
}

#[test]
fn a_close_that_failed_raises_with_its_notice() {
    let wake = installed();
    let inbox = quiet();
    let lists = SessionList::default();
    let refuse: vacate::Stopper = Arc::new(|_, _| Err(crate::Error::Ssh("refused".into())));
    spawn_close_listed(
        (lists, inbox.clone()),
        (None, "wake-close".into()),
        ("space-1".into(), Expect::seen("core".into(), None)),
        refuse,
    )
    .unwrap_or_else(|e| panic!("close: {e}"));
    wait_raised(&wake);
    assert!(dirty(&inbox), "raised before the mailbox had it");
}

#[test]
fn the_session_raises_for_a_frame_and_for_a_refused_command() {
    let wake = installed();
    let inbox = quiet();
    let (backend, _wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let session = Session::start(
        "wake-session".into(),
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("session: {e}"));
    let state = || {
        inbox
            .lock()
            .map(|live| (live.connected, live.surface.is_some(), live.status.clone()))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    while !matches!(state(), (true, true, _)) {
        wait_raised(&wake);
    }
    // Without a document there is nothing to rename; no frame changes.
    let (_, _, before) = state();
    session
        .send(Command::RenameSpace {
            id: "none".into(),
            name: "refused".into(),
        })
        .unwrap_or_else(|e| panic!("send: {e}"));
    while state().2 == before {
        wait_raised(&wake);
    }
}
