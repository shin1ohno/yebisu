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
}
impl Read for PartialIo {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let limit = output.len().min(2);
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
        a.feed(
            true,
            &frame::encode(7, Kind::Close, b"").unwrap_or_else(|e| panic!("frame: {e}")),
        );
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
