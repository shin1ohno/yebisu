use super::*;
use serde_json::json;
use sheprd_core_client::{frame, wire};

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
