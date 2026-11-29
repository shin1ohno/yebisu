use super::{
    InitialDocSelection as Selection,
    doc_tabs::DocTabs,
    herdr_doc::parse_view,
    herdr_doc_sync::{DocSnapshot, Read},
    start_selection::apply,
    store::Workspace,
};
use crate::core_mock::doc::startup_probe as probe;
const SECOND: &str = "sp00000000000000000000000000000016";
fn document(read: Read) -> (DocTabs, Workspace) {
    let mut doc = DocTabs::default();
    let mut workspace = Workspace::default();
    doc.take(
        DocSnapshot {
            version: 1,
            read,
            live: vec!["t1".into(), "t2".into(), "t30".into()],
            busy: Vec::new(),
            names: Default::default(),
            stats: Default::default(),
        },
        &mut workspace,
    );
    (doc, workspace)
}
fn readable() -> Read {
    let value = serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
    Read::Readable(parse_view(&value).unwrap_or_else(|e| panic!("view: {e}")))
}
#[test]
fn initial_selection_space_selects_fresh_target() {
    let (mut doc, mut workspace) = document(readable());
    apply(
        Some(Selection::Space(SECOND.into())),
        "default",
        None,
        &mut doc,
        &mut workspace,
    )
    .unwrap_or_else(|e| panic!("select: {e}"));
    assert_eq!(workspace.doc_view.space.as_deref(), Some(SECOND));
    assert_eq!(workspace.tabs[0].layout.ids[0].as_str(), "t30");
}
macro_rules! rejects_selection {
    ($name:ident, $source:expr, $selection:expr, $session:expr, $focus:expr, $error:pat) => {
        #[test]
        fn $name() {
            let (mut doc, mut workspace) = $source;
            assert!(matches!(
                apply(Some($selection), $session, $focus, &mut doc, &mut workspace),
                Err($error)
            ));
        }
    };
}
rejects_selection!(
    initial_selection_rejects_non_default,
    document(readable()),
    Selection::Space(SECOND.into()),
    "other",
    None,
    crate::Error::CoreDocSelectionInvalid
);
rejects_selection!(
    initial_selection_rejects_empty_id,
    document(readable()),
    Selection::Space(String::new()),
    "default",
    None,
    crate::Error::CoreDocSelectionInvalid
);
rejects_selection!(
    initial_selection_rejects_focus_conflict,
    document(readable()),
    Selection::Space(SECOND.into()),
    "default",
    Some("t1"),
    crate::Error::CoreDocSelectionInvalid
);
rejects_selection!(
    initial_selection_rejects_missing_space,
    document(readable()),
    Selection::Space("deleted".into()),
    "default",
    None,
    crate::Error::CoreDocSelectionGone
);
rejects_selection!(
    initial_selection_rejects_missing_local,
    document(readable()),
    Selection::Local,
    "default",
    None,
    crate::Error::CoreDocSelectionGone
);
rejects_selection!(
    initial_selection_rejects_absent_document,
    (DocTabs::default(), Workspace::default()),
    Selection::Space(SECOND.into()),
    "default",
    None,
    crate::Error::CoreDocSelectionUnavailable
);
rejects_selection!(
    initial_selection_rejects_unreadable_document,
    document(Read::Unreadable),
    Selection::Space(SECOND.into()),
    "default",
    None,
    crate::Error::CoreDocSelectionUnavailable
);
rejects_selection!(
    initial_selection_rejects_unavailable_document,
    document(Read::Unavailable("private".into())),
    Selection::Space(SECOND.into()),
    "default",
    None,
    crate::Error::CoreDocSelectionUnavailable
);
#[test]
fn initial_selection_retired_during_first_read_has_no_side_effects() {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    let value = serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
    host.doc().set_silent(value);
    host.doc().hold_doc_get();
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: "cancel-test".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let finished = session.finished.clone();
    assert!(host.doc().wait_for_doc_get(), "doc.get did not enter gate");
    drop(session);
    host.doc().release_doc_get();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    let methods = host.doc().methods();
    assert!(methods.iter().any(|method| method == "doc.get"));
    assert!(!methods.iter().any(|method| ["terminal.attach", "terminal.run", "doc.set"].contains(&method.as_str())), "unexpected side effect: {methods:?}");
    assert!(!inbox.lock().unwrap_or_else(|e| e.into_inner()).connected);
}
#[test]
fn initial_selection_local_restores_saved_tabs() {
    use super::store::{DocView, Saved, Tab};
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/offline-doc-local-{}",
        std::process::id()
    ));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    let id = sheprd_backend::TerminalId::new("t9").unwrap_or_else(|e| panic!("id: {e}"));
    let workspace = Workspace {
        tabs: vec![Tab {
            id: "local".into(),
            label: "local".into(),
            layout: Saved {
                ids: vec![id],
                ..Saved::default()
            },
        }],
        doc_view: DocView {
            space: Some(SECOND.into()),
            ..DocView::default()
        },
        migrated: Some(1),
        ..Workspace::default()
    };
    super::store::save_workspace(Some(&root), "local-host", "default", &workspace)
        .unwrap_or_else(|e| panic!("save: {e}"));
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30", "t9"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: "local-host".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Local),
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        Some(root.clone()),
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    let epoch = loop {
        let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
        if live.connected {
            assert_eq!(
                crate::board::snapshot(&live)
                    .and_then(|surface| surface.focused_pane_id.as_deref()),
                Some("t9")
            );
            break live.input_epoch;
        }
        assert!(
            !session.finished.load(Ordering::Acquire),
            "local selection failed: {}",
            live.status
        );
        drop(live);
        assert!(Instant::now() < deadline, "local selection did not connect");
        std::thread::sleep(Duration::from_millis(5));
    };
    let doc = session
        .sessions(epoch)
        .into_iter()
        .find_map(|row| row.doc)
        .unwrap_or_else(|| panic!("catalog"));
    assert_eq!(doc.selected, None);
    assert_eq!(doc.local_tabs, 1);
    assert!(host.doc().sets().is_empty());
    let finished = session.finished.clone();
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "worker did not stop");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn cancellation_at_boundary(host_name: &str, phase: &'static str) {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let gate = probe::install(host_name, phase, true);
    let later = (phase == "after-read").then(|| probe::install(host_name, "before-attach", false));
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: host_name.into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let finished = session.finished.clone();
    assert!(gate.wait(), "worker did not reach {phase}");
    drop(session);
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !later.as_ref().is_some_and(|gate| gate.entered()),
        "retired selection advanced past the first stop check"
    );
    let methods = host.doc().methods();
    assert!(!methods.iter().any(|method| ["terminal.attach", "terminal.run", "doc.set"].contains(&method.as_str())), "side effect after retirement: {methods:?}");
    assert!(!inbox.lock().unwrap_or_else(|e| e.into_inner()).connected);
    probe::remove(host_name, phase);
    if later.is_some() {
        probe::remove(host_name, "before-attach");
    }
}
#[test]
fn initial_selection_cancel_after_first_read() {
    cancellation_at_boundary("cancel-after-read", "after-read");
}
#[test]
fn initial_selection_cancel_before_attach() {
    cancellation_at_boundary("cancel-before-attach", "before-attach");
}
#[test]
fn initial_selection_rejects_wrong_core_without_attach() {
    rejected_selection_has_no_wire_side_effects(true);
}
#[test]
fn initial_selection_first_read_timeout_fails_closed() {
    if std::env::var_os("YEBISU_OFFLINE_DOC_TIMEOUT_CHILD").is_none() {
        use std::process::{Command, Stdio};
        let mut child = Command::new(
            std::env::current_exe().unwrap_or_else(|e| panic!("test binary: {e}")),
        )
        .args([
            "--exact",
            "core::initial_selection_tests::initial_selection_first_read_timeout_fails_closed",
            "--nocapture",
        ])
        .env("YEBISU_OFFLINE_DOC_TIMEOUT_CHILD", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("timeout child: {e}"));
        let deadline = Instant::now() + Duration::from_secs(20);
        while child
            .try_wait()
            .unwrap_or_else(|e| panic!("timeout child status: {e}"))
            .is_none()
        {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("timeout child exceeded its bound");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child
            .wait_with_output()
            .unwrap_or_else(|e| panic!("timeout child output: {e}"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success()
                && stdout.contains("running 1 test")
                && stdout.contains("1 passed"),
            "timeout child failed: {stdout} {stderr}"
        );
        return;
    }
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    host.doc().hold_doc_get();
    struct Release(crate::core_mock::doc::Store);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.release_doc_get();
        }
    }
    let _release = Release(host.doc().clone());
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: "timeout".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    assert!(
        host.doc().wait_for_doc_get(),
        "first doc.get did not enter the gate"
    );
    let start = Instant::now();
    while !session.finished.load(Ordering::Acquire)
        && !inbox.lock().unwrap_or_else(|e| e.into_inner()).connected
    {
        assert!(
            start.elapsed() < Duration::from_secs(13),
            "attempt did not reach a result"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        start.elapsed() >= Duration::from_secs(9),
        "first-read bound was not exercised"
    );
    let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!live.connected);
    assert_eq!(
        live.status,
        crate::Error::CoreDocSelectionUnavailable.to_string()
    );
    drop(live);
    assert!(!host.doc().methods().iter().any(|method| ["terminal.attach", "terminal.run", "doc.set"].contains(&method.as_str())));
    host.doc().release_doc_get();
    assert!(host.doc().wait_for_doc_get_release());
    assert!(!inbox.lock().unwrap_or_else(|e| e.into_inner()).connected);
}
#[test]
fn initial_selection_rejects_null_fresh_document() {
    let read = Read::Readable(
        parse_view(&serde_json::Value::Null).unwrap_or_else(|e| panic!("null document: {e}")),
    );
    let (mut doc, mut workspace) = document(read);
    assert!(matches!(
        apply(
            Some(Selection::Space(SECOND.into())),
            "default",
            None,
            &mut doc,
            &mut workspace
        ),
        Err(crate::Error::CoreDocSelectionGone)
    ));
}
#[rustfmt::skip]
fn rejected_selection_has_no_wire_side_effects(wrong_core: bool) {
    use std::{sync::{Arc, Mutex, atomic::Ordering}, time::{Duration, Instant}};
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    let mut value: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("fixture: {e}"));
    if !wrong_core {
        value["spaces"].as_array_mut().unwrap_or_else(|| panic!("spaces")).pop();
    }
    host.doc().set_silent(value);
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: if wrong_core { "wrong-core" } else { "deleted-space" }.into(),
            name: "default".into(), focus: None,
            expected_core_id: wrong_core.then(|| "different-core-id".into()),
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1, inbox.clone(), move || Ok(backend), None,
        crate::shell::single_pane::Mailbox::detached(), Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !session.finished.load(Ordering::Acquire)
        && !inbox.lock().unwrap_or_else(|e| e.into_inner()).connected
    {
        assert!(Instant::now() < deadline, "attempt did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!live.connected);
    if !wrong_core { assert!(live.status.contains("no longer available"), "{}", live.status); }
    let methods = host.doc().methods();
    assert!(!methods.iter().any(|method| ["terminal.attach", "terminal.run", "doc.set"].contains(&method.as_str())), "unexpected side effects: {methods:?}");
}
#[test]
fn initial_selection_deleted_space_has_no_wire_side_effects() {
    rejected_selection_has_no_wire_side_effects(false);
}
#[test]
fn initial_selection_late_old_reader_cannot_replace_newer_connection() {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    host.doc().hold_doc_get();
    let probe = crate::core_mock::paste::Probe::default();
    let (first, _) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("first peer: {e}"));
    let (second, _) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("second peer: {e}"));
    let old_inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let new_inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let target = |id: &str| super::SessionTarget {
        host: "race-host".into(),
        name: "default".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: Some(Selection::Space(id.into())),
    };
    let old = super::Session::start_named(
        target("sp00000000000000000000000000000015"),
        1,
        old_inbox.clone(),
        move || Ok(first),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("old: {e}"));
    assert!(host.doc().wait_for_doc_get(), "old read did not enter gate");
    let old_finished = old.finished.clone();
    drop(old);
    let current = super::Session::start_named(
        target(SECOND),
        2,
        new_inbox.clone(),
        move || Ok(second),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("new: {e}"));
    let deadline = Instant::now() + Duration::from_secs(13);
    loop {
        let live = new_inbox.lock().unwrap_or_else(|e| e.into_inner());
        if live.connected
            && crate::board::snapshot(&live).and_then(|surface| surface.focused_pane_id.as_deref())
                == Some("t30")
        {
            break;
        }
        drop(live);
        assert!(
            Instant::now() < deadline,
            "new connection did not select its own document"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let (epoch, destination) = {
        let live = new_inbox.lock().unwrap_or_else(|e| e.into_inner());
        (
            live.input_epoch,
            crate::terminal_input::destination(&live, 2).unwrap_or_else(|| panic!("destination")),
        )
    };
    current
        .send(super::Command::Input(
            destination,
            sheprd_backend::ClientPaneInputEvent::TextCommit("race-marker".into()),
        ))
        .unwrap_or_else(|e| panic!("input: {e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !probe.lock().inputs.iter().any(|(id, bytes)| {
        id == "t30"
            && bytes
                .windows(b"race-marker".len())
                .any(|part| part == b"race-marker")
    }) {
        assert!(
            Instant::now() < deadline,
            "successor did not receive marker"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let attaches = host
        .doc()
        .methods()
        .iter()
        .filter(|method| *method == "terminal.attach")
        .count();
    host.doc().release_doc_get();
    assert!(
        host.doc().wait_for_doc_get_release(),
        "old read gate was not released"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !old_finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "old attempt did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        host.doc()
            .methods()
            .iter()
            .filter(|method| *method == "terminal.attach")
            .count(),
        attaches,
        "retired reader attached a terminal"
    );
    assert!(
        !old_inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected
    );
    let live = new_inbox.lock().unwrap_or_else(|e| e.into_inner());
    assert!(live.connected);
    assert_eq!(live.input_epoch, epoch);
    assert_eq!(
        crate::board::snapshot(&live).and_then(|surface| surface.focused_pane_id.as_deref()),
        Some("t30")
    );
    drop(live);
    assert_eq!(
        current
            .sessions(epoch)
            .iter()
            .find_map(|row| row.doc.as_ref().and_then(|doc| doc.selected.as_deref())),
        Some(SECOND)
    );
    assert_eq!(
        probe
            .lock()
            .inputs
            .iter()
            .filter(|(id, bytes)| id == "t30"
                && bytes
                    .windows(b"race-marker".len())
                    .any(|part| part == b"race-marker"))
            .count(),
        1
    );
}
#[test]
fn initial_selection_held_read_released_before_deadline_succeeds() {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    host.doc().hold_doc_get();
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_named(
        super::SessionTarget {
            host: "release-read".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: Some(Selection::Space(SECOND.into())),
        },
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    assert!(host.doc().wait_for_doc_get(), "doc.get did not enter gate");
    assert!(
        !host
            .doc()
            .methods()
            .iter()
            .any(|method| method == "terminal.attach")
    );
    host.doc().release_doc_get();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
        if live.connected
            && crate::board::snapshot(&live).and_then(|surface| surface.focused_pane_id.as_deref())
                == Some("t30")
        {
            break;
        }
        assert!(
            !session.finished.load(Ordering::Acquire),
            "reader failed: {}",
            live.status
        );
        drop(live);
        assert!(
            Instant::now() < deadline,
            "released read did not select the target"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn initial_selection_late_dial_cannot_replace_newer_connection() {
    use std::{
        sync::{Arc, Mutex, atomic::Ordering, mpsc},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(
        serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
            .unwrap_or_else(|e| panic!("fixture: {e}")),
    );
    let (first, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("old peer: {e}"));
    let (second, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("new peer: {e}"));
    let (entered, entered_rx) = mpsc::sync_channel(1);
    let (release, release_rx) = mpsc::sync_channel(1);
    let old_inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let new_inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let target = || super::SessionTarget {
        host: "late-dial".into(),
        name: "default".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: Some(Selection::Space(SECOND.into())),
    };
    let old = super::Session::start_named(
        target(),
        1,
        old_inbox.clone(),
        move || {
            entered.send(()).map_err(|_| crate::Error::CoreState)?;
            release_rx.recv().map_err(|_| crate::Error::CoreState)?;
            Ok(first)
        },
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("old: {e}"));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|e| panic!("old dial gate: {e}"));
    let old_finished = old.finished.clone();
    drop(old);
    let current = super::Session::start_named(
        target(),
        2,
        new_inbox.clone(),
        move || Ok(second),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        Default::default(),
    )
    .unwrap_or_else(|e| panic!("new: {e}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let live = new_inbox.lock().unwrap_or_else(|e| e.into_inner());
        if live.connected
            && crate::board::snapshot(&live).and_then(|surface| surface.focused_pane_id.as_deref())
                == Some("t30")
        {
            break;
        }
        drop(live);
        assert!(Instant::now() < deadline, "new connection not ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    let attaches = host
        .doc()
        .methods()
        .iter()
        .filter(|method| *method == "terminal.attach")
        .count();
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !old_finished.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "old dial did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        host.doc()
            .methods()
            .iter()
            .filter(|method| *method == "terminal.attach")
            .count(),
        attaches,
        "retired dial attached a terminal"
    );
    assert!(
        !old_inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .connected
    );
    let live = new_inbox.lock().unwrap_or_else(|e| e.into_inner());
    assert!(live.connected);
    assert_eq!(
        crate::board::snapshot(&live).and_then(|surface| surface.focused_pane_id.as_deref()),
        Some("t30")
    );
    let epoch = live.input_epoch;
    drop(live);
    assert_eq!(
        current
            .sessions(epoch)
            .iter()
            .find_map(|row| row.doc.as_ref().and_then(|doc| doc.selected.as_deref())),
        Some(SECOND)
    );
}
#[test]
fn initial_selection_ordinary_connection_publishes_empty_document() {
    use std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    let host = crate::core_mock::Host::default();
    host.doc().set_silent(serde_json::Value::Null);
    let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(crate::live::Live::default()));
    let session = super::Session::start_doc(
        "empty-doc".into(),
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        super::herdr_doc_sync::DocPlan {
            source: super::herdr_doc_sync::DocSource::Core,
            period: Duration::from_millis(200),
        },
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (connected, epoch) = {
            let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            (live.connected, live.input_epoch)
        };
        let empty = connected && session.sessions(epoch).iter().any(|row| matches!(row.doc.as_ref().map(|doc| &doc.state), Some(super::DocRows::Readable(spaces)) if spaces.is_empty()));
        if empty {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "authoritative empty document not published"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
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
