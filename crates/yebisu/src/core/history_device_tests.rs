use super::{Census, fixture_workspace};
use sheprd_backend::{FrameData, ScrollPosition};
use sheprd_client::protocol::CellData;

#[path = "history_device_tests/pages.rs"]
mod pages;

fn frame(ordinals: &[usize]) -> FrameData {
    let mut cells = Vec::new();
    for ordinal in ordinals {
        let row = format!("t7:{ordinal:07}");
        for symbol in row.chars().chain(std::iter::repeat(' ')).take(20) {
            cells.push(CellData {
                symbol: symbol.to_string(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            });
        }
    }
    FrameData {
        width: 20,
        height: 3,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

fn scroll(offset: usize) -> ScrollPosition {
    ScrollPosition {
        history: 5,
        offset,
        rows: 3,
    }
}

/// A timing line the CI log keeps for a passing test: libtest captures
/// `eprintln!`, not a direct write to the process's stderr (SH1-499 P1-0).
fn receipt(line: std::fmt::Arguments<'_>) {
    use std::io::Write as _;
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

#[test]
fn fixture_workspace_uses_returned_ids_and_cleans_only_its_own() -> crate::Result<()> {
    let host = crate::core_mock::Host::default();
    host.history().enable(100_000);
    let (backend, _receipts) = host.recorded(false)?;
    let before = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|terminal| terminal.address)
        .collect::<std::collections::BTreeSet<_>>();
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let (mut workspace, lease) = fixture_workspace(&backend, &manifest)?;
    assert_eq!(workspace.tabs.len(), 2);
    assert_eq!(workspace.tabs[0].layout.ids.len(), 4);
    assert_eq!(workspace.tabs[1].layout.ids.len(), 1);
    let owned = workspace
        .tabs
        .iter()
        .flat_map(|tab| tab.layout.ids.iter())
        .map(|id| id.as_str().to_owned())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(owned.len(), 5);
    assert!(owned.is_disjoint(&before));
    let active = super::super::worker::Active::attach_fixed(
        &backend,
        &mut workspace,
        sheprd_backend::Size::new(80, 40)?,
        None,
        Some(200),
    )?;
    for id in &workspace.tabs[0].layout.ids {
        let attaches = host.history().attaches(id.as_str());
        assert_eq!(attaches.len(), 1);
        assert_eq!((attaches[0].cols, attaches[0].rows), (200, 40));
    }
    drop(active);
    drop(lease);
    let after = backend
        .core()
        .list(false)?
        .terminals
        .into_iter()
        .map(|terminal| terminal.address)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(before, after);
    Ok(())
}

#[test]
fn physical_page_overlap_is_consumed_once() -> crate::Result<()> {
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    assert_eq!(census.page(&frame(&[3, 4, 5]), scroll(5))?, Some(3));
    assert_eq!(census.page(&frame(&[6, 7, 8]), scroll(2))?, Some(2));
    assert_eq!(census.page(&frame(&[8, 9, 10]), scroll(0))?, None);
    let result = census.finish()?;
    assert_eq!(result.first, "t7:0000003");
    assert_eq!(result.last, "t7:0000010");
    assert_eq!(result.history_rows, 5);
    assert_eq!(result.digest.len(), 64);
    Ok(())
}

#[test]
fn duplicate_gap_and_changed_geometry_fail() -> crate::Result<()> {
    for (bad, reason) in [
        ([5, 7, 8], "duplicate"),
        ([7, 8, 9], "missing or reordered"),
    ] {
        let mut census = Census::new("t7", 20, 3, 5, 11)?;
        census.page(&frame(&[3, 4, 5]), scroll(5))?;
        let result = census.page(&frame(&bad), scroll(2));
        assert!(result.is_err_and(|error| error.to_string().contains(reason)));
    }
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    let mut wrong = frame(&[3, 4, 5]);
    wrong.width = 19;
    assert!(census.page(&wrong, scroll(5)).is_err());
    assert!(census.finish().is_err());
    Ok(())
}

#[test]
fn census_reads_the_actual_attached_emulator() -> crate::Result<()> {
    use crate::core::screen::Screen;
    use crate::core_mock::Host;
    use sheprd_backend::{
        Backend as _, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, Role, Size,
        Terminal as _, TerminalId,
    };
    use std::time::{Duration, Instant};

    fn step(
        terminal: &mut sheprd_core_client::CoreTerminal,
        screen: &mut Screen,
    ) -> crate::Result<()> {
        for update in terminal.next(Duration::from_millis(5))? {
            screen.apply(update);
        }
        Ok(())
    }
    fn wait_at(
        terminal: &mut sheprd_core_client::CoreTerminal,
        screen: &mut Screen,
        offset: usize,
        first: usize,
    ) -> crate::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let expected = format!("t1:{first:07}");
        loop {
            step(terminal, screen)?;
            let top = screen.frame.as_ref().map(|frame| {
                frame
                    .cells
                    .iter()
                    .take(expected.len())
                    .map(|cell| cell.symbol.as_str())
                    .collect::<String>()
            });
            if screen.scroll.is_some_and(|scroll| scroll.offset == offset)
                && top.as_deref() == Some(&expected)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation(
                    "private peer census timed out",
                ));
            }
        }
    }
    fn scroll(
        terminal: &mut sheprd_core_client::CoreTerminal,
        kind: ClientMouseKind,
        lines: u16,
    ) -> crate::Result<()> {
        terminal.input(&ClientPaneInputEvent::Mouse {
            kind,
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines,
        })?;
        Ok(())
    }

    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _receipts) = host.recorded(false)?;
    let mut terminal =
        backend.attach(&TerminalId::new("t1")?, Size::new(120, 40)?, Role::Active)?;
    let mut screen = Screen::default();
    host.history().print("t1", 1_000);
    wait_at(&mut terminal, &mut screen, 0, 960)?;
    scroll(&mut terminal, ClientMouseKind::ScrollUp, u16::MAX)?;
    wait_at(&mut terminal, &mut screen, 960, 0)?;
    let mut census = Census::new("t1", 120, 40, 960, 1_000)?;
    loop {
        let frame = screen
            .frame
            .as_ref()
            .ok_or(crate::Error::HistoryObservation("missing frame"))?;
        let position = screen
            .scroll
            .ok_or(crate::Error::HistoryObservation("missing scroll"))?;
        let Some(step) = census.page(frame, position)? else {
            break;
        };
        scroll(&mut terminal, ClientMouseKind::ScrollDown, step)?;
        let next_offset = position.offset - usize::from(step);
        wait_at(&mut terminal, &mut screen, next_offset, 960 - next_offset)?;
    }
    let result = census.finish()?;
    assert_eq!(result.first, "t1:0000000");
    assert_eq!(result.last, "t1:0000999");
    Ok(())
}

#[test]
fn worker_arms_all_fixture_panes_without_persisting_workspace() -> crate::Result<()> {
    use crate::{
        core::{Command, Queued, SessionLists, SessionTarget, vacate::Removal},
        live::Live,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    };
    use std::time::{Duration, Instant};

    let host = crate::core_mock::Host::default();
    host.history().enable(100_000);
    let (backend, _wire) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let (observed, events) = mpsc::sync_channel(128);
    let qa = Arc::new(crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(observed),
        launch_id: "test-launch".to_owned(),
    });
    let (commands, receive) = mpsc::channel();
    commands
        .send(Queued {
            command: Command::Resize(sheprd_backend::Size::new(90, 40)?),
            input_epoch: 0,
        })
        .map_err(|_| crate::Error::HistoryObservation("test command channel closed"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| crate::Error::HistoryObservation("test clock unavailable"))?;
    let root = std::env::temp_dir().join(format!(
        "history-worker-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    ));
    std::fs::create_dir(&root)?;
    let worker_root = root.clone();
    let target = SessionTarget {
        host: "host".to_owned(),
        name: "owned".to_owned(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: None,
    };
    let worker = std::thread::spawn(move || {
        crate::core::history_transport::register(
            Arc::new(Mutex::new(
                crate::core::history_transport::Accounting::default(),
            )),
            Arc::new(AtomicBool::new(false)),
        )?;
        crate::history_device::set_test_active(Some(qa));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let sessions = Arc::new(Mutex::new(SessionLists::default()));
        let removal = Mutex::<Option<Removal>>::new(None);
        let epoch = AtomicU64::new(0);
        let column = crate::shell::single_pane::Mailbox::detached();
        let ready = AtomicBool::new(false);
        let result = super::super::worker::run(
            backend,
            target,
            7,
            (&inbox, &sessions, &removal),
            (&stopped, &epoch, &column, &ready, &AtomicBool::new(true)),
            (receive, None, None),
            Some(worker_root),
        );
        crate::history_device::set_test_active(None);
        result
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut receipts = Vec::new();
    while Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => receipts.push(event),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if receipts
            .iter()
            .filter(|event| event["kind"] == "attachment-ready")
            .count()
            == 4
        {
            break;
        }
    }
    stop.store(true, Ordering::Release);
    worker
        .join()
        .map_err(|_| crate::Error::HistoryObservation("test worker panicked"))??;
    assert!(std::fs::read_dir(&root)?.next().is_none());
    std::fs::remove_dir(root)?;
    let spawned = receipts
        .iter()
        .find(|event| event["kind"] == "fixture-spawned")
        .ok_or(crate::Error::HistoryObservation(
            "worker hook did not spawn fixtures",
        ))?;
    assert_eq!(spawned["terminal_ids"].as_array().map(Vec::len), Some(5));
    let ready = receipts
        .iter()
        .filter(|event| event["kind"] == "attachment-ready")
        .collect::<Vec<_>>();
    assert_eq!(ready.len(), 4, "all target panes must publish readiness");
    assert!(ready.iter().all(|event| event["columns"] == 200
        && event["live_rows"] == 40
        && event["blank"] == true));
    Ok(())
}

#[test]
fn paged_census_keeps_published_screen_and_restores_offset() -> crate::Result<()> {
    use crate::core::screen::Screen;
    use crate::core_mock::Host;
    use sheprd_backend::{Backend as _, Role, Size, Terminal as _, TerminalId};
    use std::time::{Duration, Instant};
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let mut terminal =
        backend.attach(&TerminalId::new("t1")?, Size::new(120, 40)?, Role::Active)?;
    host.history().print("t1", 1_000);
    let mut visible = Screen::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while visible.scroll.is_none_or(|p| p.history != 960) {
        for update in terminal.next(Duration::from_millis(5))? {
            visible.apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("fixture timeout"));
        }
    }
    super::scroll_terminal(&mut terminal, true, 80)?;
    while visible.scroll.is_none_or(|p| p.offset != 80) {
        for update in terminal.next(Duration::from_millis(5))? {
            visible.apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("scroll timeout"));
        }
    }
    let before = visible.frame.clone();
    let mut scan = super::PagedCensus::start(&mut terminal, &visible, "t1", 1_000, 960)?;
    loop {
        let updates = terminal.next(Duration::from_millis(5))?;
        assert_eq!(visible.frame, before);
        if let Some((restored, result)) = scan.advance(&mut terminal, updates)? {
            assert_eq!(restored.scroll.map(|p| p.offset), Some(80));
            assert_eq!(restored.frame, before);
            assert_eq!(result.first, "t1:0000000");
            assert_eq!(result.last, "t1:0000999");
            visible = restored;
            break;
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("scan timeout"));
        }
    }
    let mut cancelled = super::PagedCensus::start(&mut terminal, &visible, "t1", 1_000, 960)?;
    cancelled.cancel(&mut terminal)?;
    loop {
        let updates = terminal.next(Duration::from_millis(5))?;
        match cancelled.advance(&mut terminal, updates) {
            Err(error) => {
                assert!(error.to_string().contains("census cancelled"));
                assert_eq!(cancelled.screen.scroll.map(|p| p.offset), Some(80));
                assert_eq!(cancelled.screen.frame, before);
                break;
            }
            Ok(Some(_)) => return Err(crate::Error::HistoryObservation("cancelled scan passed")),
            Ok(None) => (),
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("cancel timeout"));
        }
    }
    let mut invalid = super::PagedCensus::start(&mut terminal, &visible, "wrong", 1_000, 960)?;
    loop {
        let updates = terminal.next(Duration::from_millis(5))?;
        match invalid.advance(&mut terminal, updates) {
            Err(error) => {
                assert!(error.to_string().contains("census invalid"));
                assert_eq!(invalid.screen.scroll.map(|p| p.offset), Some(80));
                break;
            }
            Ok(Some(_)) => return Err(crate::Error::HistoryObservation("invalid scan passed")),
            Ok(None) => (),
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("restore timeout"));
        }
    }
    Ok(())
}

#[test]
fn active_adapter_drains_scan_without_publishing_pages() -> crate::Result<()> {
    use crate::core::worker::Active;
    use crate::core_mock::Host;
    use sheprd_backend::{Size, Terminal as _};
    use std::time::{Duration, Instant};
    let host = Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":1000,"fixture_timeout":7860}"#,
    )?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    host.history().print(&id, 1000);
    let deadline = Instant::now() + Duration::from_secs(30);
    while active.screens[0].scroll.is_none_or(|p| p.history != 960) {
        for update in active.terminals[0].next(Duration::from_millis(5))? {
            active.screens[0].apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("fixture timeout"));
        }
    }
    let visible = active.screens[0].frame.clone();
    active.start_census(0, 1000, 960)?;
    loop {
        let updates = active.terminals[0].next(Duration::from_millis(5))?;
        let result = active.drain_census(0, updates)?;
        assert_eq!(active.screens[0].frame, visible);
        if let Some(result) = result {
            assert_eq!(result.first, format!("{id}:0000000"));
            assert_eq!(result.last, format!("{id}:0000999"));
            break;
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("adapter timeout"));
        }
    }
    Ok(())
}

#[test]
fn gate_progress_requires_all_panes_intervals_and_twenty_real_returns() -> crate::Result<()> {
    use std::time::{Duration, Instant};
    let mut gate = super::GateProgress::new("target".into(), "parking".into(), 4)?;
    let mut now = Instant::now();
    assert!(gate.transition("target", "parking").is_err());
    assert_eq!(gate.start_scan()?, 0);
    assert!(gate.pane_complete(1, now).is_err());
    for pane in 0..4 {
        assert_eq!(
            gate.pane_complete(pane, now)?,
            (pane < 3).then_some(pane + 1)
        );
    }
    assert!(!gate.tick(now + Duration::from_millis(2999))?);
    assert!(gate.transition("target", "parking").is_err());
    now += Duration::from_secs(3);
    assert!(gate.tick(now)?);
    for number in 1..=20 {
        gate.transition("target", "parking")?;
        assert!(gate.transition("target", "parking").is_err());
        gate.transition("parking", "target")?;
        assert_eq!(gate.start_scan()?, 0);
        for pane in 0..4 {
            gate.pane_complete(pane, now)?;
        }
        assert_eq!(gate.completed(), number - 1);
        now += Duration::from_secs(3);
        assert!(gate.tick(now)?);
        assert_eq!(gate.completed(), number);
    }
    assert!(gate.finished());
    gate.transition("target", "parking")?;
    assert_eq!(gate.completed(), 20);
    Ok(())
}

#[test]
fn worker_rejects_a_real_early_tab_selection() -> crate::Result<()> {
    use crate::core::{Command, Queued, SessionLists, SessionTarget, vacate::Removal};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64},
        mpsc,
    };
    let host = crate::core_mock::Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let (observed, _events) = mpsc::sync_channel(128);
    let qa = Arc::new(crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(observed),
        launch_id: "test".into(),
    });
    let (sender, receiver) = mpsc::channel();
    sender
        .send(Queued {
            command: Command::SelectTab("history-run-1-parking".into()),
            input_epoch: 0,
        })
        .map_err(|_| crate::Error::HistoryObservation("test command failed"))?;
    let target = SessionTarget {
        host: "host".into(),
        name: "owned".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: None,
    };
    let live = Arc::new(Mutex::new(crate::live::Live::default()));
    let sessions = Arc::new(Mutex::new(SessionLists::default()));
    let removal = Mutex::<Option<Removal>>::new(None);
    let stop = Arc::new(AtomicBool::new(false));
    let timeout_stop = stop.clone();
    let (done, waited) = mpsc::channel::<()>();
    let stopper = std::thread::spawn(move || {
        if waited
            .recv_timeout(std::time::Duration::from_secs(3))
            .is_err()
        {
            timeout_stop.store(true, std::sync::atomic::Ordering::Release);
        }
    });
    let epoch = AtomicU64::new(0);
    let column = crate::shell::single_pane::Mailbox::detached();
    let ready = AtomicBool::new(false);
    crate::history_device::set_test_active(Some(qa));
    let result = super::super::worker::run(
        backend,
        target,
        7,
        (&live, &sessions, &removal),
        (&stop, &epoch, &column, &ready, &AtomicBool::new(true)),
        (receiver, None, None),
        None,
    );
    crate::history_device::set_test_active(None);
    let _ = done.send(());
    stopper
        .join()
        .map_err(|_| crate::Error::HistoryObservation("test stopper panicked"))?;
    assert!(result.is_err_and(|error| error.to_string().contains("premature tab transition")));
    Ok(())
}

#[test]
fn replay_bytes_require_unique_live_channels_without_fallback() -> crate::Result<()> {
    use crate::core::history_transport::{Attachment, Snapshot};
    let ids = vec!["t1".to_owned(), "t2".to_owned()];
    let item = |id: &str, request_id| Attachment {
        request_id,
        terminal: id.into(),
        history: 10_000,
        columns: 200,
        rows: 40,
        channel: Some(request_id as u32),
        inbound_payload: 100,
        inbound_wire: 109,
        outbound_wire: 0,
        closed: false,
        refused: false,
    };
    let mut snapshot = Snapshot {
        attachments: vec![item("t1", 1), item("t2", 2)],
        ..Snapshot::default()
    };
    assert_eq!(
        super::target_bytes(&snapshot, &ids, 200)?,
        Some(vec![(1, 100), (2, 100)])
    );
    snapshot.incomplete = true;
    assert_eq!(super::target_bytes(&snapshot, &ids, 200)?, None);
    snapshot.incomplete = false;
    snapshot.attachments[0].history = 0;
    assert!(super::target_bytes(&snapshot, &ids, 200).is_err());
    snapshot.attachments[0].history = 10_000;
    snapshot.attachments.push(item("t1", 3));
    assert_eq!(super::target_bytes(&snapshot, &ids, 200)?, None);
    Ok(())
}

#[test]
fn driver_scans_full_private_emulator_with_injected_transport_receipts() -> crate::Result<()> {
    std::thread::spawn(|| -> crate::Result<()> {
        use crate::core::history_transport::{Accounting, register};
        use crate::core::worker::Active;
        use crate::core_mock::Host;
        use sheprd_backend::Size;
        use sheprd_core_client::frame::{Kind, encode};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};
        let host = Host::default();
        host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        let manifest = crate::history_device::Manifest::parse(
            r#"{"run_id":"run-1","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":60000,"fixture_timeout":7860}"#,
        )?;
        let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
        let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
        let (events, received) = mpsc::sync_channel(32);
        let qa = crate::history_device::HistoryQa { manifest,
            observation: crate::observation::Observation::injected(events), launch_id: "test".into() };
        let mut active = Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, Some(120))?;
        let mut accounting = Accounting::default();
        accounting.feed(false, b"{}\n"); accounting.feed(true, b"{}\n");
        let request = serde_json::json!({"id":1,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
        let answer = serde_json::json!({"id":1,"result":{"channel":7,"terminal":{"address":id}}});
        let request = encode(0, Kind::Data, request.to_string().as_bytes()).map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
        let answer = encode(0, Kind::Data, answer.to_string().as_bytes()).map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
        accounting.feed(false, &request); accounting.feed(true, &answer);
        register(Arc::new(Mutex::new(accounting)), Arc::new(AtomicBool::new(false)))?;
        host.history().print(&id, 60_000);
        let mut driver = super::GateDriver::new(super::GateProgress::for_case("target".into(), "parking".into(), 1, "matrix")?);
        driver.initial_recorded = true; // Test starts after the blank replay receipt.
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut census = None;
        let mut interval = false;
        while Instant::now() < deadline && !interval {
            driver.poll(&mut active, &qa, 7, 1, Some(40))?;
            for event in received.try_iter() {
                match event["kind"].as_str() {
                    Some("pane-census") => census = Some(event),
                    Some("interval-complete") => interval = true,
                    _ => (),
                }
            }
        }
        let census = census.ok_or(crate::Error::HistoryObservation("driver census missing"))?;
        assert!(interval);
        assert!(driver.progress.finished());
        assert_eq!(driver.progress.completed(), 0);
        assert_eq!(census["return_index"], 0);
        assert_eq!(census["history_rows"], 50_000);
        assert_eq!(census["oldest_seen"], format!("{id}:0009960"));
        assert_eq!(census["newest_seen"], format!("{id}:0059999"));
        assert_eq!(active.screens[0].scroll.map(|p| p.offset), Some(0));
        Ok(())
    }).join().map_err(|_| crate::Error::HistoryObservation("driver test panicked"))?
}

#[test]
fn driver_restores_pane_when_transport_changes_during_scan() -> crate::Result<()> {
    std::thread::spawn(|| -> crate::Result<()> {
        use crate::core::history_transport::{Accounting, register};
        use crate::core::worker::Active;
        use crate::core_mock::Host;
        use sheprd_backend::{Size, Terminal as _};
        use sheprd_core_client::frame::{Kind, encode};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};
        let host = Host::default(); host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        let manifest = crate::history_device::Manifest::parse(
            r#"{"run_id":"run-2","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":1000,"fixture_timeout":7860}"#,
        )?;
        let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
        let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
        let (events, _received) = mpsc::sync_channel(32);
        let qa = crate::history_device::HistoryQa { manifest,
            observation: crate::observation::Observation::injected(events), launch_id: "test".into() };
        let mut active = Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, Some(120))?;
        host.history().print(&id, 1000);
        let deadline = Instant::now() + Duration::from_secs(10);
        while active.screens[0].scroll.is_none_or(|p| p.history != 960) {
            for update in active.terminals[0].next(Duration::from_millis(5))? { active.screens[0].apply(update); }
            if Instant::now() >= deadline { return Err(crate::Error::HistoryObservation("fixture timeout")); }
        }
        let visible = active.screens[0].frame.clone();
        let mut accounting = Accounting::default();
        accounting.feed(false, b"{}\n"); accounting.feed(true, b"{}\n");
        let request = serde_json::json!({"id":1,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
        let answer = serde_json::json!({"id":1,"result":{"channel":7,"terminal":{"address":id}}});
        for (inbound, value) in [(false, request), (true, answer)] {
            let frame = encode(0, Kind::Data, value.to_string().as_bytes()).map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
            accounting.feed(inbound, &frame);
        }
        let accounting = Arc::new(Mutex::new(accounting));
        register(accounting.clone(), Arc::new(AtomicBool::new(false)))?;
        let mut driver = super::GateDriver::new(super::GateProgress::new("target".into(), "parking".into(), 1)?);
        driver.progress.start_scan()?;
        driver.baseline = Some(vec![(1, 0)]);
        active.start_census(0, 1000, 960)?;
        let data = encode(7, Kind::Data, b"late").map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
        accounting.lock().map_err(|_| crate::Error::HistoryObservation("test lock failed"))?.feed(true, &data);
        loop {
            if let Err(error) = driver.poll(&mut active, &qa, 7, 1, Some(40)) {
                assert!(error.to_string().contains("census invalidated"));
                assert_eq!(active.screens[0].frame, visible);
                break;
            }
            if Instant::now() >= deadline { return Err(crate::Error::HistoryObservation("cancel timeout")); }
        }
        Ok(())
    }).join().map_err(|_| crate::Error::HistoryObservation("driver test panicked"))?
}

#[test]
fn driver_records_blank_replay_before_fill_is_released() -> crate::Result<()> {
    std::thread::spawn(|| -> crate::Result<()> {
        use crate::core::history_transport::{Accounting, register};
        use crate::core::worker::Active;
        use crate::core_mock::Host;
        use sheprd_backend::Size;
        use sheprd_core_client::frame::{Kind, encode};
        use std::sync::{Arc, Mutex, atomic::AtomicBool, mpsc};
        use std::time::{Duration, Instant};
        let host = Host::default(); host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        let manifest = crate::history_device::Manifest::parse(
            r#"{"run_id":"run-3","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":60000,"fixture_timeout":7860}"#,
        )?;
        let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
        let id = workspace.tabs[0].layout.ids[0].as_str().to_owned();
        let (events, received) = mpsc::sync_channel(32);
        let qa = crate::history_device::HistoryQa { manifest,
            observation: crate::observation::Observation::injected(events), launch_id: "test".into() };
        let mut active = Active::attach_fixed(&backend, &mut workspace, Size::new(120, 40)?, None, Some(120))?;
        let mut accounting = Accounting::default();
        accounting.feed(false, b"{}\n"); accounting.feed(true, b"{}\n");
        let request = serde_json::json!({"id":1,"method":"terminal.attach","params":{"terminal":id,"cols":120,"rows":40,"history":10000}});
        let answer = serde_json::json!({"id":1,"result":{"channel":7,"terminal":{"address":id}}});
        for (inbound, value) in [(false, request), (true, answer)] {
            let frame = encode(0, Kind::Data, value.to_string().as_bytes()).map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
            accounting.feed(inbound, &frame);
        }
        register(Arc::new(Mutex::new(accounting)), Arc::new(AtomicBool::new(false)))?;
        let mut driver = super::GateDriver::new(super::GateProgress::new("target".into(), "parking".into(), 1)?);
        let deadline = Instant::now() + Duration::from_secs(15);
        let event = loop {
            driver.poll(&mut active, &qa, 7, 1, Some(40))?;
            if let Some(event) = received.try_iter().find(|event| event["kind"] == "initial-replay") { break event; }
            if Instant::now() >= deadline { return Err(crate::Error::HistoryObservation("blank replay timeout")); }
        };
        assert_eq!(event["connection_id"], 7);
        assert_eq!(event["panes"][0]["terminal_id"], id);
        assert_eq!(event["panes"][0]["request_id"], 1);
        assert_eq!(event["panes"][0]["payload_bytes"], 0);
        assert_eq!(event["wire"]["attempts"][0]["terminal_id"], id);
        assert_eq!(event["wire"]["attempts"][0]["request_id"], 1);
        assert_eq!(event["wire"]["incomplete"], false);
        Ok(())
    }).join().map_err(|_| crate::Error::HistoryObservation("driver test panicked"))?
}

#[test]
fn worker_scans_four_full_panes_through_real_dispatch() -> crate::Result<()> {
    use crate::core::history_transport::{Accounting, register};
    use crate::core::{Command, Queued, SessionLists, SessionTarget, vacate::Removal};
    use sheprd_core_client::frame::{Kind, encode};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    };
    use std::time::{Duration, Instant};
    let host = crate::core_mock::Host::default();
    host.history().enable(100_000);
    let (backend, _) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"run-four","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let (observed, events) = mpsc::sync_channel(128);
    let qa = Arc::new(crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(observed),
        launch_id: "test".into(),
    });
    let accounting = Arc::new(Mutex::new(Accounting::default()));
    let worker_accounting = accounting.clone();
    let (commands, receive) = mpsc::channel();
    commands
        .send(Queued {
            command: Command::Resize(sheprd_backend::Size::new(300, 40)?),
            input_epoch: 0,
        })
        .map_err(|_| crate::Error::HistoryObservation("test command failed"))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let worker = std::thread::spawn(move || -> crate::Result<()> {
        register(worker_accounting, Arc::new(AtomicBool::new(false)))?;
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
        let result = super::super::worker::run(
            backend,
            target,
            7,
            (&live, &sessions, &removal),
            (&stopped, &epoch, &column, &ready, &AtomicBool::new(true)),
            (receive, None, None),
            None,
        );
        let timing = super::super::worker::pass_timing::take();
        receipt(format_args!("four-pane {timing}"));
        crate::history_device::set_test_active(None);
        result
    });
    let timeout = if std::env::var_os("YEBISU_HISTORY_TEST_MUTATION").is_some() {
        5
    } else {
        1800
    };
    let started = Instant::now();
    let deadline = started + Duration::from_secs(timeout);
    let mut ids = Vec::<String>::new();
    let mut seeded = false;
    let mut filled = false;
    let mut censuses = Vec::new();
    let mut complete = false;
    let mut tabs = Vec::<String>::new();
    while Instant::now() < deadline && !complete {
        let event = match events.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => event,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match event["kind"].as_str() {
            Some("fixture-spawned") => {
                tabs = event["tab_ids"]
                    .as_array()
                    .ok_or(crate::Error::HistoryObservation("tab IDs missing"))?
                    .iter()
                    .filter_map(|id| id.as_str().map(str::to_owned))
                    .collect();
                ids = event["terminal_ids"]
                    .as_array()
                    .ok_or(crate::Error::HistoryObservation("spawn IDs missing"))?
                    .iter()
                    .take(4)
                    .map(|id| id.as_str().unwrap_or_default().to_owned())
                    .collect();
                let mut telemetry = accounting
                    .lock()
                    .map_err(|_| crate::Error::HistoryObservation("test lock failed"))?;
                telemetry.feed(false, b"{}\n");
                telemetry.feed(true, b"{}\n");
                for (index, id) in ids.iter().enumerate() {
                    let number = index + 1;
                    let request = serde_json::json!({"id":number,"method":"terminal.attach","params":{"terminal":id,"cols":200,"rows":40,"history":10000}});
                    let answer = serde_json::json!({"id":number,"result":{"channel":number,"terminal":{"address":id}}});
                    for (inbound, value) in [(false, request), (true, answer)] {
                        let frame = encode(0, Kind::Data, value.to_string().as_bytes())
                            .map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
                        telemetry.feed(inbound, &frame);
                    }
                }
                seeded = true;
            }
            Some("initial-replay") if seeded && !filled => {
                for id in &ids {
                    host.history().print(id, 60_000);
                }
                filled = true;
                receipt(format_args!("fill printed after {:?}", started.elapsed()));
            }
            Some("pane-census") => {
                receipt(format_args!(
                    "pane census {} return {} completed after {:?}",
                    event["pane_index"],
                    event["return_index"],
                    started.elapsed()
                ));
                censuses.push(event);
            }
            Some("interval-complete") if event["return_index"] == 0 => {
                let parking = tabs
                    .get(1)
                    .ok_or(crate::Error::HistoryObservation("parking tab missing"))?;
                commands
                    .send(Queued {
                        command: Command::SelectTab(parking.clone()),
                        input_epoch: 0,
                    })
                    .map_err(|_| crate::Error::HistoryObservation("test away failed"))?;
            }
            Some("tab-transition") if event["to"].as_str() == tabs.get(1).map(String::as_str) => {
                let mut telemetry = accounting
                    .lock()
                    .map_err(|_| crate::Error::HistoryObservation("test lock failed"))?;
                for (index, id) in ids.iter().enumerate() {
                    let channel = u32::try_from(index + 1)
                        .map_err(|_| crate::Error::HistoryObservation("channel overflow"))?;
                    let close = encode(channel, Kind::Close, b"")
                        .map_err(|_| crate::Error::HistoryObservation("close encode failed"))?;
                    telemetry.feed(false, &close);
                    telemetry.feed(true, &close);
                    let number = index + 5;
                    let request = serde_json::json!({"id":number,"method":"terminal.attach","params":{"terminal":id,"cols":200,"rows":40,"history":10000}});
                    let answer = serde_json::json!({"id":number,"result":{"channel":number,"terminal":{"address":id}}});
                    for (inbound, value) in [(false, request), (true, answer)] {
                        let frame = encode(0, Kind::Data, value.to_string().as_bytes())
                            .map_err(|_| crate::Error::HistoryObservation("test frame failed"))?;
                        telemetry.feed(inbound, &frame);
                    }
                }
                drop(telemetry);
                let target = tabs
                    .first()
                    .ok_or(crate::Error::HistoryObservation("target tab missing"))?;
                commands
                    .send(Queued {
                        command: Command::SelectTab(target.clone()),
                        input_epoch: 0,
                    })
                    .map_err(|_| crate::Error::HistoryObservation("test return failed"))?;
            }
            Some("interval-complete") if event["return_index"] == 1 => complete = true,
            _ => (),
        }
    }
    receipt(format_args!(
        "four-pane gate ended after {:?}",
        started.elapsed()
    ));
    stop.store(true, Ordering::Release);
    let result = worker
        .join()
        .map_err(|_| crate::Error::HistoryObservation("worker panicked"))?;
    result?;
    assert!(
        seeded && filled && complete,
        "worker did not complete fill and return censuses: seeded={seeded} filled={filled} completed={complete} censuses={}",
        censuses.len()
    );
    assert_eq!(censuses.len(), 8);
    for id in ids {
        let rows = censuses
            .iter()
            .filter(|event| event["terminal_id"] == id)
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["history_rows"], 50_000);
        assert_eq!(rows[0]["oldest_seen"], format!("{id}:0009960"));
        assert_eq!(rows[0]["newest_seen"], format!("{id}:0059999"));
        assert_eq!(rows[1]["history_rows"], 10_000);
        assert_eq!(rows[1]["oldest_seen"], format!("{id}:0049960"));
        assert_eq!(rows[1]["newest_seen"], format!("{id}:0059999"));
    }
    Ok(())
}
