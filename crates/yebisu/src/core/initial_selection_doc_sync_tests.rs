use super::InitialDocSelection as Selection;
use crate::core_mock::doc::startup_probe as probe;
const SECOND: &str = "sp00000000000000000000000000000016";

fn initial_selection_unsent_gate(cancel: bool) {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let host_name = if cancel {
        "unsent-cancel"
    } else {
        "unsent-failure"
    };
    let phase = if cancel {
        "before-attach"
    } else {
        "after-read"
    };
    let worker_gate = probe::install(host_name, phase, true);
    let read_gate = probe::install(host_name, "doc-before-write", true);
    let after_read = probe::install(host_name, "doc-after-write", false);
    struct Cleanup {
        host: &'static str,
        phase: &'static str,
        worker: Arc<probe::Gate>,
        reader: Arc<probe::Gate>,
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            self.worker.release();
            self.reader.release();
            for phase in [self.phase, "doc-before-write", "doc-after-write"] {
                probe::remove(self.host, phase);
            }
            super::herdr_doc_sync::clear_unsent(self.host);
        }
    }
    let _cleanup = Cleanup {
        host: host_name,
        phase,
        worker: worker_gate.clone(),
        reader: read_gate.clone(),
    };
    super::herdr_doc_sync::seed_unsent(
        host_name,
        super::herdr_doc::Intent::RenameSpace {
            id: "sp00000000000000000000000000000015".into(),
            name: "Queued rename".into(),
        },
    );
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let target = if cancel { SECOND } else { "deleted" };
    let session = super::Session::start_named(
        super::SessionTarget {
            host: host_name.into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(target.into())),
        },
        1,
        inbox,
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    assert!(read_gate.wait(), "reader did not reach the write gate");
    assert!(worker_gate.wait(), "worker did not reach validation gate");
    read_gate.release();
    assert!(
        after_read.wait(),
        "reader did not finish its gated write check"
    );
    assert!(
        host.doc().sets().is_empty(),
        "unvalidated reader wrote the document"
    );
    assert!(
        super::herdr_doc_sync::has_unsent(host_name),
        "unvalidated reader consumed the queued intent"
    );
    let finished = session.finished.clone();
    let mut session = Some(session);
    if cancel {
        drop(session.take());
    }
    worker_gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "attempt did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(session);
    assert!(host.doc().sets().is_empty());
    assert!(super::herdr_doc_sync::has_unsent(host_name));
    for name in [phase, "doc-before-write", "doc-after-write"] {
        probe::remove(host_name, name);
    }
    let (peer, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("ordinary peer: {e}"));
    let ordinary = super::Session::start_doc(
        host_name.into(),
        2,
        Arc::new(Mutex::new(crate::live::Live::default())),
        move || Ok(peer),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        super::herdr_doc_sync::DocPlan {
            source: super::herdr_doc_sync::DocSource::Core,
            period: Duration::from_millis(200),
        },
    )
    .unwrap_or_else(|e| panic!("ordinary: {e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while host.doc().sets().is_empty() {
        assert!(Instant::now() < deadline, "queued intent was not replayed");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(host.doc().sets().len(), 1);
    assert!(!super::herdr_doc_sync::has_unsent(host_name));
    drop(ordinary);
}
#[test]
fn initial_selection_failed_validation_preserves_unsent_intent() {
    initial_selection_unsent_gate(false);
}
#[test]
fn initial_selection_cancel_preserves_unsent_intent() {
    initial_selection_unsent_gate(true);
}

#[test]
fn initial_selection_success_replays_unsent_once() {
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    let name = "unsent-success";
    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            super::herdr_doc_sync::clear_unsent("unsent-success");
        }
    }
    let _cleanup = Cleanup;
    super::herdr_doc_sync::seed_unsent(
        name,
        super::herdr_doc::Intent::RenameSpace {
            id: "sp00000000000000000000000000000015".into(),
            name: "Queued rename".into(),
        },
    );
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: name.into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1,
        Arc::new(Mutex::new(crate::live::Live::default())),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let deadline = Instant::now() + Duration::from_secs(8);
    while host.doc().sets().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        host.doc().sets().len(),
        1,
        "assertion: queued intent replay"
    );
    assert!(!super::herdr_doc_sync::has_unsent(name));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(host.doc().sets().len(), 1, "assertion: replay once");
    drop(session);
}

fn initial_selection_disconnect_early(retired: bool) {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering, mpsc},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    let probe = crate::core_mock::paste::Probe::default();
    let (backend, _) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let held = backend.clone();
    let (entered, entered_rx) = mpsc::sync_channel(1);
    let (release, release_rx) = mpsc::sync_channel(1);
    let session = super::Session::start_named(
        super::SessionTarget {
            host: "disconnect-early".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: (!retired).then(|| "wrong-core".into()),
            initial_doc_selection: None,
        },
        1,
        Arc::new(Mutex::new(crate::live::Live::default())),
        move || {
            entered.send(()).map_err(|_| crate::Error::CoreState)?;
            release_rx.recv().map_err(|_| crate::Error::CoreState)?;
            Ok(backend)
        },
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|e| panic!("dial: {e}"));
    let finished = session.finished.clone();
    let mut session = Some(session);
    if retired {
        drop(session.take());
    }
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        finished.load(Ordering::Acquire),
        "assertion: worker did not finish"
    );
    while !probe.closed.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        probe.closed.load(Ordering::Acquire),
        "assertion: early return did not disconnect"
    );
    drop(held);
    drop(session);
}
#[test]
fn initial_selection_retired_dial_disconnects() {
    initial_selection_disconnect_early(true);
}
#[test]
fn initial_selection_wrong_core_disconnects() {
    initial_selection_disconnect_early(false);
}

#[test]
fn initial_selection_ended_removal_waits_for_validation() {
    use super::herdr_doc_sync::{DocMailbox, DocPlan, DocSource, DocSync};
    use std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let ready = Arc::new(AtomicBool::new(false));
    let reader = DocSync::start(
        DocPlan {
            source: DocSource::Core,
            period: Duration::from_millis(100),
        },
        (&backend, "ended-gate"),
        DocMailbox::default(),
        Arc::new(Mutex::new(crate::live::Live::default())),
        (Arc::new(AtomicBool::new(false)), ready.clone()),
    )
    .unwrap_or_else(|e| panic!("reader: {e}"))
    .unwrap_or_else(|| panic!("reader missing"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while host
        .doc()
        .methods()
        .iter()
        .filter(|m| *m == "doc.get")
        .count()
        < 3
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        host.doc().sets().is_empty(),
        "assertion: ended space removed before validation"
    );
    ready.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    while host.doc().sets().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !host.doc().sets().is_empty(),
        "assertion: ended space never became eligible"
    );
    drop(reader);
}
