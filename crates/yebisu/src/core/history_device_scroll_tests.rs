//! Tests the real attached-screen observation adapter without a physical device.
use super::{fixture_spawns, fixture_workspace};
use crate::core::worker::Active;
use crate::core_mock::Host;
use sheprd_backend::{FrameData, ScrollPosition, Size};
use sheprd_client::protocol::CellData;
use std::sync::mpsc;

fn manifest() -> crate::Result<crate::history_device::Manifest> {
    crate::history_device::Manifest::parse(
        r#"{"run_id":"scroll-run","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )
}

fn frame() -> FrameData {
    FrameData {
        width: 120,
        height: 40,
        cells: vec![
            CellData {
                symbol: " ".into(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
            120 * 40
        ],
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

#[test]
fn post_gate_scroll_changes_are_recorded_once_per_offset() -> crate::Result<()> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let terminal = workspace.tabs[0].layout.ids[0].as_str().to_owned();
    let (sender, received) = mpsc::sync_channel(32);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "test".into(),
    };
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    active.screens[0].frame = Some(frame());
    active.screens[0].scroll = Some(ScrollPosition {
        history: 100,
        offset: 0,
        rows: 40,
    });
    active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    assert_eq!(
        received
            .recv()
            .map_err(|_| crate::Error::HistoryObservation("test receipt missing"))?
            .get("kind")
            .and_then(|v| v.as_str()),
        Some("post-gate-visible")
    );
    for offset in [8, 8, 0] {
        active.screens[0].scroll = Some(ScrollPosition {
            history: 100,
            offset,
            rows: 40,
        });
        active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    }
    let events = received.try_iter().collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["kind"], "post-gate-scroll");
    assert_eq!(events[0]["terminal_id"], terminal);
    assert_eq!(events[0]["offset"], 8);
    assert_eq!(events[1]["offset"], 0);
    Ok(())
}

#[test]
fn ordinary_attachment_emits_no_history_scroll_receipts() -> crate::Result<()> {
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let (sender, received) = mpsc::sync_channel(32);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "test".into(),
    };
    let mut active =
        Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, None)?;
    active.screens[0].frame = Some(frame());
    active.screens[0].scroll = Some(ScrollPosition {
        history: 100,
        offset: 8,
        rows: 40,
    });
    active.observe_history(&qa, "target", 7, 1, Some(40), true)?;
    assert!(received.try_recv().is_err());
    Ok(())
}

#[test]
fn fixture_commands_are_owned_and_do_not_invent_terminal_ids() -> crate::Result<()> {
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let commands = fixture_spawns(&manifest)?;
    assert_eq!(commands.len(), 5);
    for (index, command) in commands.iter().enumerate() {
        assert_eq!(
            command.labels.get("yebisu.history.run").map(String::as_str),
            Some("run-1")
        );
        assert_eq!(
            command
                .labels
                .get("yebisu.history.role")
                .map(String::as_str),
            Some(if index == 4 { "parking" } else { "target" })
        );
        assert!(
            command
                .argv
                .contains(&format!("/owned/fixture-run-1-{index}.json"))
        );
        assert!(command.argv.contains(&"60000".to_owned()));
        assert!(command.argv.contains(&"7860".to_owned()));
    }
    Ok(())
}

#[gpui::test]
fn explicit_detach_arms_only_an_active_post_gate_qa(cx: &mut gpui::TestAppContext) {
    use crate::history_device::{
        ReconnectIdentity, retain_reconnect, set_test_active, take_reconnect,
    };
    use gpui::AppContext as _;
    use std::sync::Arc;
    let result = (|| -> crate::Result<()> {
        let identity = ReconnectIdentity {
            run_id: "scroll-run".into(),
            host: "host".into(),
            core_id: "core".into(),
            terminals: vec!["t1".into(), "parking".into()],
        };
        let view = cx.new(crate::app::Smoke::new);
        set_test_active(None);
        retain_reconnect("detach-normal", identity.clone(), Box::new(1_u32))?;
        view.update(cx, |this, _| this.detach_core());
        assert!(take_reconnect("detach-normal", &identity).is_err());
        let (sender, receiver) = mpsc::sync_channel(8);
        let qa = Arc::new(crate::history_device::HistoryQa {
            manifest: manifest()?,
            observation: crate::observation::Observation::injected(sender),
            launch_id: "detach-qa".into(),
        });
        retain_reconnect("detach-qa", identity.clone(), Box::new(2_u32))?;
        set_test_active(Some(qa));
        view.update(cx, |this, _| this.detach_core());
        let event = receiver
            .try_recv()
            .map_err(|_| crate::Error::HistoryObservation("detach receipt missing"))?;
        assert_eq!(event["kind"], "qa-detach");
        assert!(take_reconnect("detach-qa", &identity)?.is_some());
        assert!(take_reconnect("detach-qa", &identity).is_err());
        let (sender, receiver) = mpsc::sync_channel(8);
        let qa = Arc::new(crate::history_device::HistoryQa {
            manifest: manifest()?,
            observation: crate::observation::Observation::injected(sender),
            launch_id: "detach-background".into(),
        });
        retain_reconnect("detach-background", identity.clone(), Box::new(3_u32))?;
        set_test_active(Some(qa));
        view.update(cx, |this, _| this.detach_core());
        crate::app::history_lifecycle(gpui::AppLifecyclePhase::Background);
        let kinds = receiver
            .try_iter()
            .filter_map(|event| event["kind"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        assert_eq!(kinds, ["qa-detach", "qa-background"]);
        assert!(take_reconnect("detach-background", &identity).is_err());
        Ok(())
    })();
    set_test_active(None);
    assert!(result.is_ok(), "detach adapter failed: {result:?}");
}

#[test]
fn retained_fixture_reattaches_same_terminal_and_scans_duplicate_free_tail() -> crate::Result<()> {
    use crate::core::worker::active::{restore_fixture, retain_fixture};
    use sheprd_backend::Terminal as _;
    use std::time::{Duration, Instant};
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, lease) = fixture_workspace(&backend, &manifest)?;
    let terminal = workspace.tabs[0].layout.ids[0].as_str().to_owned();
    let (sender, _received) = mpsc::sync_channel(16);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "fixture-resume-test".into(),
    };
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    host.history().print(&terminal, 1_000);
    let deadline = Instant::now() + Duration::from_secs(30);
    while active.screens[0]
        .scroll
        .is_none_or(|position| position.history != 960)
    {
        for update in active.terminals[0].next(Duration::from_millis(5))? {
            active.screens[0].apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("fixture fill timeout"));
        }
    }
    drop(active);
    retain_fixture(
        &qa,
        &backend,
        "host",
        &workspace,
        lease,
        7,
        Size::new(120, 40)?,
    )?;
    assert!(crate::history_device::arm_reconnect(&qa.launch_id)?);
    let (mut restored, lease, restored_size) = restore_fixture(&qa, &backend, "host", 8)?
        .ok_or(crate::Error::HistoryObservation("fixture was not restored"))?;
    assert_eq!(restored.tabs[0].layout.ids[0].as_str(), terminal);
    assert_eq!(restored_size.rows(), 40);
    let mut active = Active::attach_fixed(
        &backend,
        &mut restored,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    while active.screens[0]
        .scroll
        .is_none_or(|position| position.history != 960)
    {
        for update in active.terminals[0].next(Duration::from_millis(5))? {
            active.screens[0].apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("fixture replay timeout"));
        }
    }
    active.start_census(0, 1_000, 960)?;
    loop {
        let updates = active.terminals[0].next(Duration::from_millis(5))?;
        if let Some(result) = active.drain_census(0, updates)? {
            assert_eq!(result.first, format!("{terminal}:0000000"));
            assert_eq!(result.last, format!("{terminal}:0000999"));
            break;
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("reconnect census timeout"));
        }
    }
    drop(active);
    drop(lease);
    Ok(())
}

#[test]
fn unexpected_worker_exit_cannot_arm_a_retained_fixture() -> crate::Result<()> {
    use crate::core::worker::active::FixtureRunGuard;
    use crate::history_device::{ReconnectIdentity, retain_reconnect, take_reconnect};
    let identity = ReconnectIdentity {
        run_id: "guard-run".into(),
        host: "host".into(),
        core_id: "core".into(),
        terminals: vec!["t1".into(), "parking".into()],
    };
    retain_reconnect("unexpected-exit", identity.clone(), Box::new(1_u32))?;
    drop(FixtureRunGuard("unexpected-exit".into()));
    assert!(take_reconnect("unexpected-exit", &identity).is_err());
    Ok(())
}

#[test]
fn worker_reattaches_retained_fixture_and_closes_after_reconnect_census() -> crate::Result<()> {
    use crate::core::history_transport::{Accounting, register};
    use crate::core::worker::active::retain_fixture;
    use crate::core::{Command, Queued, SessionLists, SessionTarget, vacate::Removal};
    use sheprd_backend::Terminal as _;
    use sheprd_core_client::frame::{Kind, encode};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    };
    use std::time::{Duration, Instant};
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = manifest()?;
    let (mut workspace, lease) = fixture_workspace(&backend, &manifest)?;
    let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
    let (sender, events) = mpsc::sync_channel(64);
    let qa = Arc::new(crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "worker-resume-test".into(),
    });
    let mut first = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    host.history().print(&id, 60_000);
    let timeout = if std::env::var_os("YEBISU_HISTORY_TEST_MUTATION").is_some() {
        5
    } else {
        360
    };
    let deadline = Instant::now() + Duration::from_secs(timeout);
    while first.screens[0]
        .scroll
        .is_none_or(|position| position.history != 50_000)
    {
        for update in first.terminals[0].next(Duration::from_millis(5))? {
            first.screens[0].apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation(
                "worker fixture fill timeout",
            ));
        }
    }
    drop(first);
    retain_fixture(
        &qa,
        &backend,
        "host",
        &workspace,
        lease,
        7,
        Size::new(120, 40)?,
    )?;
    assert!(crate::history_device::arm_reconnect(&qa.launch_id)?);
    let mut accounting = Accounting::default();
    accounting.feed(false, b"{}\n");
    accounting.feed(true, b"{}\n");
    let request = serde_json::json!({"id":1,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
    let answer = serde_json::json!({"id":1,"result":{"channel":7,"terminal":{"address":id}}});
    for (inbound, value) in [(false, request), (true, answer)] {
        let frame = encode(0, Kind::Data, value.to_string().as_bytes())
            .map_err(|_| crate::Error::HistoryObservation("worker test frame failed"))?;
        accounting.feed(inbound, &frame);
    }
    let (commands, receive) = mpsc::channel();
    commands
        .send(Queued {
            command: Command::Resize(Size::new(300, 40)?),
            input_epoch: 0,
        })
        .map_err(|_| crate::Error::HistoryObservation("worker resize failed"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let worker = std::thread::spawn(move || -> crate::Result<()> {
        register(
            Arc::new(Mutex::new(accounting)),
            Arc::new(AtomicBool::new(false)),
        )?;
        crate::history_device::set_test_active(Some(qa));
        let live = Arc::new(Mutex::new(crate::live::Live::default()));
        let sessions = Arc::new(Mutex::new(SessionLists::default()));
        let removal = Mutex::<Option<Removal>>::new(None);
        let epoch = AtomicU64::new(0);
        let column = crate::shell::single_pane::Mailbox::detached();
        let ready = AtomicBool::new(false);
        let target = SessionTarget {
            host: "host".into(),
            name: "owned".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let result = crate::core::worker::run(
            backend,
            target,
            8,
            (&live, &sessions, &removal),
            (&stopped, &epoch, &column, &ready, &AtomicBool::new(true)),
            (receive, None, None),
            None,
        );
        crate::history_device::set_test_active(None);
        result
    });
    let mut started = false;
    let mut observed_kinds = Vec::new();
    let mut census = None;
    let mut ended = false;
    while Instant::now() < deadline && !ended {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => {
                observed_kinds.push(event.to_string());
                match event["kind"].as_str() {
                    Some("reconnect-start") => started = true,
                    Some("reconnect-pane-census") => census = Some(event),
                    Some("reconnect-end") => ended = true,
                    Some("fixture-spawned") | Some("run-end") => break,
                    _ => (),
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    stop.store(true, Ordering::Release);
    worker
        .join()
        .map_err(|_| crate::Error::HistoryObservation("reconnect worker panicked"))??;
    if census.is_none() {
        eprintln!("observed reconnect events: {observed_kinds:?}");
    }
    let census = census.ok_or(crate::Error::HistoryObservation(
        "reconnect worker census missing",
    ))?;
    assert!(started && ended);
    assert_eq!(census["terminal_id"], id);
    assert_eq!(census["history_rows"], 10_000);
    assert_eq!(census["oldest_seen"], format!("{id}:0049960"));
    assert_eq!(census["newest_seen"], format!("{id}:0059999"));
    Ok(())
}

#[test]
fn expired_reconnect_cleans_only_the_owned_fixture() -> crate::Result<()> {
    use crate::core::worker::active::retain_fixture;
    use crate::history_device::{RECONNECT_LIMIT, arm_reconnect, expire_reconnect_for_test};
    use std::collections::BTreeSet;
    use std::time::Instant;
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let before = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|row| row.address)
        .collect::<BTreeSet<_>>();
    let manifest = manifest()?;
    let (workspace, lease) = fixture_workspace(&backend, &manifest)?;
    let (sender, _receiver) = mpsc::sync_channel(8);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(sender),
        launch_id: "expired-fixture-test".into(),
    };
    retain_fixture(
        &qa,
        &backend,
        "host",
        &workspace,
        lease,
        7,
        Size::new(120, 40)?,
    )?;
    assert!(arm_reconnect(&qa.launch_id)?);
    expire_reconnect_for_test(&qa.launch_id, Instant::now() + RECONNECT_LIMIT);
    let after = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|row| row.address)
        .collect::<BTreeSet<_>>();
    assert_eq!(after, before);
    Ok(())
}
