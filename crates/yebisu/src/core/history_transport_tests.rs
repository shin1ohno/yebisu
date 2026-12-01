use super::*;
use serde_json::json;
use sheprd_core_client::{frame, wire};

#[test]
fn post_gate_records_nonblank_zero_history_without_rejecting_editor() -> crate::Result<()> {
    use crate::core::history_device::fixture_workspace;
    use crate::core::worker::Active;
    use sheprd_backend::{Size, Terminal as _};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let host = crate::core_mock::Host::default();
    let (backend, _) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"editor","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"matrix","panes":1,"columns":120,"emitted_rows":1000,"fixture_timeout":7860}"#,
    )?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let (events, received) = mpsc::sync_channel(8);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(events),
        launch_id: "test".into(),
    };
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(120, 40)?,
        None,
        Some(120),
    )?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while active.screens[0]
        .frame
        .as_ref()
        .is_none_or(|frame| frame.width != 120 || frame.height != 40)
        || active.screens[0]
            .scroll
            .is_none_or(|scroll| scroll.rows != 40)
    {
        for update in active.terminals[0].next(Duration::from_millis(5))? {
            active.screens[0].apply(update);
        }
        if Instant::now() >= deadline {
            return Err(crate::Error::HistoryObservation("blank screen timed out"));
        }
    }
    let frame = active.screens[0]
        .frame
        .as_mut()
        .ok_or(crate::Error::HistoryObservation("frame missing"))?;
    frame.cells[0].symbol = "x".into();
    let scroll = active.screens[0]
        .scroll
        .as_mut()
        .ok_or(crate::Error::HistoryObservation("scroll missing"))?;
    scroll.history = 0;
    scroll.offset = 0;
    assert!(
        active
            .observe_history(&qa, "target", 1, 1, Some(40), false)
            .is_err()
    );
    active.observe_history(&qa, "target", 1, 1, Some(40), true)?;
    let record = received
        .try_recv()
        .map_err(|_| crate::Error::HistoryObservation("post-gate receipt missing"))?;
    assert_eq!(record["kind"], "post-gate-visible");
    assert_eq!(record["history_rows"], 0);
    assert_eq!(record["blank"], false);
    Ok(())
}

#[test]
fn matrix_fill_finishes_without_manufacturing_returns() -> crate::Result<()> {
    use crate::core::history_device::GateProgress;
    use std::time::{Duration, Instant};
    for panes in [1, 2, 4] {
        let mut gate = GateProgress::for_case("target".into(), "parking".into(), panes, "matrix")?;
        let now = Instant::now();
        gate.start_scan()?;
        for pane in 0..panes {
            gate.pane_complete(pane, now)?;
        }
        assert!(!gate.tick(now + Duration::from_millis(2999))?);
        assert!(gate.tick(now + Duration::from_secs(3))?);
        assert!(gate.finished());
        assert_eq!(gate.completed(), 0);
    }
    assert!(GateProgress::for_case("target".into(), "parking".into(), 1, "unknown").is_err());
    Ok(())
}

#[test]
fn completed_gate_leaves_finished_editor_to_normal_worker() -> crate::Result<()> {
    use crate::core::history_device::{GateDriver, GateProgress, fixture_workspace};
    use crate::core::worker::Active;
    use sheprd_backend::Size;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    let host = crate::core_mock::Host::default();
    let (backend, _) = host.recorded(false)?;
    let manifest = crate::history_device::Manifest::parse(
        r#"{"run_id":"post-gate","host":"host","core_session":"owned","fixture_script":"/owned/history-fixture.py","case":"primary","panes":4,"columns":200,"emitted_rows":60000,"fixture_timeout":7860}"#,
    )?;
    let (mut workspace, _lease) = fixture_workspace(&backend, &manifest)?;
    let (events, _received) = mpsc::sync_channel(16);
    let qa = crate::history_device::HistoryQa {
        manifest,
        observation: crate::observation::Observation::injected(events),
        launch_id: "test".into(),
    };
    let mut active = Active::attach_fixed(
        &backend,
        &mut workspace,
        Size::new(200, 40)?,
        None,
        Some(200),
    )?;
    active.screens[0].ended = true;
    let mut progress = GateProgress::new("target".into(), "parking".into(), 4)?;
    let mut now = Instant::now();
    for iteration in 0..=20 {
        if iteration != 0 {
            progress.transition("target", "parking")?;
            progress.transition("parking", "target")?;
        }
        progress.start_scan()?;
        for pane in 0..4 {
            progress.pane_complete(pane, now)?;
        }
        now += Duration::from_secs(3);
        assert!(progress.tick(now)?);
    }
    let mut driver = GateDriver::new(progress);
    assert!(driver.progress.finished());
    assert!(!driver.poll(&mut active, &qa, 1, 1, Some(40))?);
    assert!(active.screens[0].ended);
    Ok(())
}

fn frame_json(value: serde_json::Value) -> Vec<u8> {
    frame::encode(0, Kind::Data, value.to_string().as_bytes())
        .unwrap_or_else(|e| panic!("frame: {e}"))
}

fn feed_parts(accounting: &mut Accounting, inbound: bool, bytes: &[u8], size: usize) {
    for part in bytes.chunks(size) {
        accounting.feed(inbound, part);
    }
}

#[test]
fn fragmented_real_frames_count_nine_byte_payload_and_other_channels() {
    let mut a = Accounting::default();
    feed_parts(&mut a, false, b"{}\n", 1);
    feed_parts(&mut a, true, b"{}\n", 2);
    let request = wire::Attach {
        terminal: "term-a",
        cols: 200,
        rows: 24,
        history: 50000,
        ..Default::default()
    };
    let attach =
        frame_json(json!({"jsonrpc":"2.0", "id":1, "method":"terminal.attach", "params":request}));
    feed_parts(&mut a, false, &attach, 2);
    let response = frame_json(
        json!({"jsonrpc":"2.0", "id":1, "result":{"channel":7,"terminal":{"address":"term-a"}}}),
    );
    feed_parts(&mut a, true, &response, 3);
    let subscribe = frame_json(json!({"id":2,"method":"events.subscribe","params":{}}));
    a.feed(false, &subscribe);
    let subscribed = frame_json(json!({"id":2,"result":{"channel":8}}));
    a.feed(true, &subscribed);
    let data = frame::encode(7, Kind::Data, b"123456789").unwrap_or_else(|e| panic!("frame: {e}"));
    feed_parts(&mut a, true, &data, data.len());
    let data2 =
        frame::encode(7, Kind::Data, b"1234567890123").unwrap_or_else(|e| panic!("frame: {e}"));
    feed_parts(&mut a, true, &data2, 4);
    let other = frame::encode(8, Kind::Data, b"other").unwrap_or_else(|e| panic!("frame: {e}"));
    a.feed(true, &other);
    let s = a.snapshot();
    assert!(!s.incomplete);
    assert_eq!(s.attachments[0].inbound_payload, 22);
    assert_eq!(s.attachments[0].inbound_wire, 40);
    assert_eq!(
        s.inbound_wire,
        (response.len() + subscribed.len() + data.len() + data2.len() + other.len()) as u64
    );
    assert_eq!(
        s.other_wire + s.attachments[0].inbound_wire + s.attachments[0].outbound_wire,
        s.inbound_wire + s.outbound_wire
    );
}

#[test]
fn missing_route_and_truncated_frame_fail_closed() {
    let mut a = Accounting::default();
    a.feed(false, b"{}\n");
    a.feed(true, b"{}\n");
    let frame = frame::encode(77, Kind::Data, b"hello").unwrap_or_else(|e| panic!("frame: {e}"));
    a.feed(true, &frame[..4]);
    assert!(a.snapshot().incomplete);
    a.feed(true, &frame[4..]);
    assert!(a.snapshot().incomplete);
}

#[test]
fn refused_attach_and_zero_history_are_recorded() {
    let mut a = Accounting::default();
    a.feed(false, b"{}\n");
    a.feed(true, b"{}\n");
    let request = wire::Attach {
        terminal: "term-a",
        cols: 80,
        rows: 24,
        ..Default::default()
    };
    a.feed(
        false,
        &frame_json(json!({"id":1,"method":"terminal.attach","params":request})),
    );
    a.feed(true, &frame_json(json!({"id":1,"error":{"code":-1}})));
    let s = a.snapshot();
    assert!(!s.incomplete);
    assert!(s.attachments[0].refused);
    assert_eq!(s.attachments[0].history, 0);
}

#[derive(Default)]
struct PartialIo {
    read: std::io::Cursor<Vec<u8>>,
    written: Vec<u8>,
    calls: usize,
    read_limit: usize,
}
impl Read for PartialIo {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let limit = output.len().min(if self.read_limit == 0 {
            2
        } else {
            self.read_limit
        });
        self.read.read(&mut output[..limit])
    }
}
impl Write for PartialIo {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if self.calls == 2 {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let count = bytes.len().min(2);
        self.written.extend_from_slice(&bytes[..count]);
        Ok(count)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn actual_wrapper_preserves_partial_io_and_would_block() {
    let stream = PartialIo {
        read: std::io::Cursor::new(b"{}\n".to_vec()),
        ..Default::default()
    };
    let (mut observed, accounting, lost) = Observed::new(stream);
    let mut read = [0; 3];
    observed
        .read_exact(&mut read)
        .unwrap_or_else(|e| panic!("read: {e}"));
    assert_eq!(&read, b"{}\n");
    assert_eq!(
        observed
            .write(b"{}\n")
            .unwrap_or_else(|e| panic!("write: {e}")),
        2
    );
    assert_eq!(
        observed.write(b"\n").err().map(|e| e.kind()),
        Some(std::io::ErrorKind::WouldBlock)
    );
    assert_eq!(
        observed
            .write(b"\n")
            .unwrap_or_else(|e| panic!("write: {e}")),
        1
    );
    assert_eq!(observed.inner.written, b"{}\n");
    assert!(!lost.load(Ordering::Acquire));
    assert!(
        !accounting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
            .incomplete
    );
}

#[test]
fn channel_close_allows_reuse_and_closed_attachment_stays_distinct() {
    let mut a = Accounting::default();
    a.feed(false, b"{}\n");
    a.feed(true, b"{}\n");
    for id in 1..=2 {
        let request = wire::Attach {
            terminal: "term-a",
            cols: 80,
            rows: 24,
            history: 10000,
            ..Default::default()
        };
        a.feed(
            false,
            &frame_json(json!({"id":id,"method":"terminal.attach","params":request})),
        );
        a.feed(
            true,
            &frame_json(json!({"id":id,"result":{"channel":7,"terminal":{"address":"term-a"}}})),
        );
        a.feed(
            true,
            &frame::encode(7, Kind::Data, b"x").unwrap_or_else(|e| panic!("frame: {e}")),
        );
        let close = frame::encode(7, Kind::Close, b"").unwrap_or_else(|e| panic!("frame: {e}"));
        // The server acknowledges a viewer's close on the same channel.
        a.feed(false, &close);
        assert!(a.snapshot().incomplete);
        a.feed(true, &close);
    }
    let s = a.snapshot();
    assert!(!s.incomplete);
    assert_eq!(s.attachments.len(), 2);
    assert!(
        s.attachments
            .iter()
            .all(|attachment| attachment.closed && attachment.inbound_payload == 1)
    );
}

#[test]
fn unrelated_scalar_rpc_result_does_not_hide_later_attach() {
    let mut a = Accounting::default();
    a.feed(false, b"{}\n");
    a.feed(true, b"{}\n");
    a.feed(
        false,
        &frame_json(json!({"id":3,"method":"terminal.stop","params":{}})),
    );
    a.feed(true, &frame_json(json!({"id":3,"result":null})));
    assert!(!a.snapshot().incomplete);
}

#[test]
fn observer_registration_is_thread_scoped_and_loss_fails_closed() {
    std::thread::spawn(|| {
        assert!(current_snapshot().is_err());
        let (_stream, accounting, lost) = Observed::new(PartialIo::default());
        register(accounting.clone(), lost.clone()).unwrap_or_else(|e| panic!("register: {e}"));
        assert!(
            current_snapshot()
                .unwrap_or_else(|e| panic!("snapshot: {e}"))
                .is_some_and(|snapshot| snapshot.incomplete)
        );
        assert!(register(accounting, lost.clone()).is_err());
        lost.store(true, Ordering::Release);
        assert!(current_snapshot().is_err());
    })
    .join()
    .unwrap_or_else(|_| panic!("worker panicked"));
    assert!(current_snapshot().is_err());
}

#[test]
fn wrapper_observes_coalesced_hello_and_real_frames_without_altering_them() {
    let request = wire::Attach {
        terminal: "t1",
        cols: 120,
        rows: 40,
        history: 10000,
        ..Default::default()
    };
    let mut outgoing = b"{}\n".to_vec();
    outgoing.extend(frame_json(
        json!({"id":1,"method":"terminal.attach","params":request}),
    ));
    let mut incoming = b"{}\n".to_vec();
    incoming.extend(frame_json(
        json!({"id":1,"result":{"channel":7,"terminal":{"address":"t1"}}}),
    ));
    incoming.extend(
        frame::encode(7, Kind::Data, b"terminal data").unwrap_or_else(|e| panic!("frame: {e}")),
    );
    let stream = PartialIo {
        read: std::io::Cursor::new(incoming.clone()),
        read_limit: usize::MAX,
        ..Default::default()
    };
    let (mut observed, accounting, lost) = Observed::new(stream);
    let mut sent = 0;
    while sent < outgoing.len() {
        match observed.write(&outgoing[sent..]) {
            Ok(n) if n > 0 => sent += n,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => (),
            other => panic!("unexpected write: {other:?}"),
        }
    }
    let mut received = vec![0; incoming.len()];
    observed
        .read_exact(&mut received)
        .unwrap_or_else(|e| panic!("read: {e}"));
    assert_eq!(received, incoming);
    assert_eq!(observed.inner.written, outgoing);
    let snapshot = accounting
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .snapshot();
    assert!(!snapshot.incomplete);
    assert_eq!(snapshot.attachments[0].inbound_payload, 13);
    assert!(!lost.load(Ordering::Acquire));
}

#[test]
fn eof_marks_collection_incomplete_without_changing_io_result() {
    let (mut observed, _accounting, lost) = Observed::new(PartialIo::default());
    let mut byte = [0];
    assert_eq!(
        observed
            .read(&mut byte)
            .unwrap_or_else(|e| panic!("read: {e}")),
        0
    );
    assert!(lost.load(Ordering::Acquire));
}

#[test]
fn unrelated_channels_have_a_bounded_route_table() {
    let mut a = Accounting::default();
    a.feed(false, b"{}\n");
    a.feed(true, b"{}\n");
    for id in 1..=(MAX_TRACKED as u64 + 1) {
        a.feed(
            false,
            &frame_json(json!({"id":id,"method":"events.subscribe","params":{}})),
        );
        a.feed(true, &frame_json(json!({"id":id,"result":{"channel":id}})));
    }
    assert!(a.snapshot().incomplete);
    assert_eq!(a.routes.len(), MAX_TRACKED);
}

/// Captures only a task-owned core and dummy fixture; never run against a user's session.
#[cfg(unix)]
#[test]
#[ignore = "requires the controller-allocated disposable core and fixture"]
fn disposable_core_exchange_records_real_attach_and_reattach()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{
        fs::{self, OpenOptions},
        os::unix::net::UnixStream,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    struct Capture {
        stream: UnixStream,
        incoming: fs::File,
        outgoing: fs::File,
    }
    impl Read for Capture {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            let count = self.stream.read(output)?;
            self.incoming.write_all(&output[..count])?;
            Ok(count)
        }
    }
    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let count = self.stream.write(bytes)?;
            self.outgoing.write_all(&bytes[..count])?;
            Ok(count)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.stream.flush()
        }
    }
    fn fixture_control(
        script: &str,
        directory: &str,
        op: &str,
        sequence: &str,
        terminal: Option<&str>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut command = Command::new("python3");
        command.args([
            "-I",
            "-B",
            script,
            "control",
            "--control-dir",
            directory,
            "--run-id",
            "t5",
            "--sequence",
            sequence,
            "--op",
            op,
        ]);
        if let Some(id) = terminal {
            command.args(["--terminal", id]);
        }
        if !command.status()?.success() {
            return Err("fixture control failed".into());
        }
        Ok(())
    }
    fn read_until(
        attachment: &sheprd_core_client::Attachment,
        marker: &[u8],
    ) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut received = Vec::new();
        while Instant::now() < deadline {
            let chunk = attachment.read(Duration::from_millis(100))?;
            if chunk.end.is_some() {
                return Err("fixture stream closed".into());
            }
            received.extend(chunk.bytes);
            if received
                .windows(marker.len())
                .any(|window| window == marker)
            {
                return Ok(received);
            }
            if received.len() > 4 * 1024 * 1024 {
                return Err("fixture stream exceeded bound".into());
            }
        }
        Err("fixture DATA timed out".into())
    }
    let root = std::env::var("YEBISU_T5_OUTPUT_DIR")?;
    let terminal = std::env::var("YEBISU_T5_TERMINAL")?;
    let script = std::env::var("YEBISU_T5_SCRIPT")?;
    let control = std::env::var("YEBISU_T5_CONTROL")?;
    if std::env::var("HC_SESSION")? != "cos-7be92c11-t5"
        || !std::path::Path::new(&root).is_absolute()
    {
        return Err("wrong disposable core or output directory".into());
    }
    let incoming = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(format!("{root}/t5-incoming.bin"))?;
    let outgoing = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(format!("{root}/t5-outgoing.bin"))?;
    let (stream, peer) = UnixStream::pair()?;
    stream.set_read_timeout(Some(Duration::from_millis(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let peer_in = std::os::fd::OwnedFd::from(peer.try_clone()?);
    let peer_out = std::os::fd::OwnedFd::from(peer);
    let mut child = Command::new("timeout")
        .args(["60s", "hc", "connect"])
        .stdin(Stdio::from(peer_in))
        .stdout(Stdio::from(peer_out))
        .stderr(Stdio::null())
        .spawn()?;
    let (observed, accounting, lost) = Observed::new(Capture {
        stream,
        incoming,
        outgoing,
    });
    let core = sheprd_core_client::Core::over(observed)?;
    let request = wire::Attach {
        terminal: &terminal,
        cols: 200,
        rows: 120,
        history: 10_000,
        ..Default::default()
    };
    let first = core.attach(&request)?;
    let first_channel = first.channel();
    fixture_control(&script, &control, "init", "1", Some(&terminal))?;
    let receipt = format!("{root}/t5-fixture.json");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&receipt)?)?;
        if value["phase"] == "ready" {
            break;
        }
        if value["phase"] == "failed" || Instant::now() >= deadline {
            return Err("fixture readiness failed".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    fixture_control(&script, &control, "fill", "2", None)?;
    let marker = format!("{terminal}:0000019");
    let first_bytes = read_until(&first, marker.as_bytes())?;
    drop(first);
    core.list(false)?;
    let second = core.attach(&request)?;
    let second_channel = second.channel();
    let second_bytes = read_until(&second, marker.as_bytes())?;
    drop(second);
    core.list(false)?;
    let snapshot = accounting
        .lock()
        .map_err(|_| "observer lock poisoned")?
        .snapshot();
    if snapshot.incomplete
        || lost.load(Ordering::Acquire)
        || snapshot.attachments.len() != 2
        || first_channel == second_channel
        || !snapshot
            .attachments
            .iter()
            .all(|item| item.closed && item.history == 10_000)
        || snapshot.attachments[0].inbound_payload < first_bytes.len() as u64
        || snapshot.attachments[1].inbound_payload < second_bytes.len() as u64
    {
        return Err("actual transport accounting did not reconcile".into());
    }
    let evidence = json!({"core_id":core.hello().core.id, "terminal":terminal,
        "channels":[first_channel,second_channel], "inbound_wire":snapshot.inbound_wire,
        "outbound_wire":snapshot.outbound_wire, "other_wire":snapshot.other_wire,
        "attachment_payloads":snapshot.attachments.iter().map(|item| item.inbound_payload).collect::<Vec<_>>(),
        "consumed_payloads":[first_bytes.len(),second_bytes.len()], "incomplete":snapshot.incomplete});
    fs::write(
        format!("{root}/t5-observed.json"),
        serde_json::to_vec_pretty(&evidence)?,
    )?;
    core.disconnect();
    drop(core);
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("owned hc connect exited {status}").into());
    }
    Ok(())
}
