use super::*;
use serde_json::json;
use sheprd_core_client::frame::encode;

const COPY: &[u8] = b"\x1b]52;c;aGk=\x07";

fn reader() -> Reader {
    let mut reader = Tap::new(io::empty(), Arc::default()).reader;
    reader.sent(b"{\"hello\":1}\n");
    reader.received(b"{\"hello\":1}\n");
    reader
}

fn frame(channel: u32, kind: Kind, payload: &[u8]) -> Vec<u8> {
    encode(channel, kind, payload).unwrap_or_else(|e| panic!("frame: {e}"))
}

fn request(id: u64, terminal: &str, observe: bool) -> Vec<u8> {
    let params = json!({"terminal": terminal, "cols": 80, "rows": 24, "observe": observe});
    let request = json!({"id": id, "method": "terminal.attach", "params": params});
    frame(0, Kind::Data, request.to_string().as_bytes())
}

fn reply(id: u64, channel: u32) -> Vec<u8> {
    let reply = json!({"id": id, "result": {"channel": channel}});
    frame(0, Kind::Data, reply.to_string().as_bytes())
}

fn waiting(reader: &Reader) -> Vec<(String, String)> {
    locked(&reader.copies.0)
        .drain(..)
        .map(|(from, text)| (from.to_string(), text))
        .collect()
}

fn from(terminal: &str) -> Vec<(String, String)> {
    vec![(terminal.into(), "hi".into())]
}

#[test]
fn a_copy_is_known_by_its_terminal_at_every_split_position() {
    let received = [
        frame(0, Kind::Data, br#"{"id":3,"result":{"terminals":[]}}"#),
        reply(4, 9),
        frame(9, Kind::Credit, b""),
        frame(9, Kind::Data, &COPY[..6]),
        frame(7, Kind::Data, COPY),
        frame(9, Kind::Data, &COPY[6..]),
    ]
    .concat();
    let sent = request(4, "t1", false);
    for at in 0..=received.len() {
        let mut reader = reader();
        let (left, right) = sent.split_at(at.min(sent.len()));
        reader.sent(left);
        reader.sent(right);
        reader.received(&received[..at]);
        reader.received(&received[at..]);
        assert_eq!(waiting(&reader), from("t1"), "split at {at}");
    }
}

#[test]
fn an_observer_never_copies() {
    let mut reader = reader();
    reader.sent(&request(1, "t1", true));
    reader.received(&reply(1, 5));
    reader.received(&frame(5, Kind::Data, COPY));
    assert!(waiting(&reader).is_empty());
}

#[test]
fn a_refused_attach_and_a_detached_channel_copy_nothing() {
    let mut reader = reader();
    reader.sent(&request(1, "t1", false));
    reader.received(&frame(
        0,
        Kind::Data,
        br#"{"id":1,"error":{"message":"no"}}"#,
    ));
    reader.received(&frame(5, Kind::Data, COPY));
    assert!(reader.asked.is_empty());
    for inbound in [false, true] {
        reader.sent(&request(2, "t1", false));
        reader.received(&reply(2, 6));
        assert_eq!(reader.routes.len(), 1);
        let close = frame(6, Kind::Close, b"");
        if inbound {
            reader.received(&close);
        } else {
            reader.sent(&close);
        }
        reader.received(&frame(6, Kind::Data, COPY));
    }
    assert!(waiting(&reader).is_empty());
}

#[test]
fn a_long_message_is_not_kept() {
    let mut reader = reader();
    let image = format!(
        r#"{{"id":1,"method":"terminal.put","params":"{}"}}"#,
        "A".repeat(MAX_CONTROL)
    );
    let image = frame(0, Kind::Data, image.as_bytes());
    for piece in image.chunks(10_000) {
        reader.sent(piece);
        assert_eq!(reader.request.capacity(), 0);
    }
    reader.sent(&request(2, "t1", false));
    reader.received(&reply(2, 6));
    reader.received(&frame(6, Kind::Data, COPY));
    assert_eq!(waiting(&reader), from("t1"));
}

#[test]
fn the_queue_keeps_the_newest_and_only_the_drawn_panes_copy() {
    let copies = Copies::default();
    let inbox = Mutex::new(Live::default());
    let id = |id: &str| TerminalId::new(id).unwrap_or_else(|e| panic!("id: {e}"));
    let drawn = [id("t1"), id("t3")];
    // Another tab's copy is dropped, not kept for its return.
    copies.push(&"t2".into(), "other tab".into());
    copies.deliver(&drawn, &inbox);
    copies.deliver(&[id("t2")], &inbox);
    assert!(!locked(&inbox).dirty);
    for number in 0..osc52::MAX_PENDING + 3 {
        copies.push(&"t3".into(), number.to_string());
    }
    assert_eq!(locked(&copies.0).len(), osc52::MAX_PENDING);
    copies.deliver(&drawn, &inbox);
    copies.push(&"t1".into(), "last".into());
    copies.deliver(&drawn, &inbox);
    let live = locked(&inbox);
    assert!(live.dirty);
    assert_eq!(live.clipboard.len(), osc52::MAX_PENDING);
    assert_eq!(live.clipboard.back().map(String::as_str), Some("last"));
    assert_eq!(live.clipboard.front().map(String::as_str), Some("4"));
}

/// However many terminals ask, and however often, few wait, and only those
/// of the tab in use reach the view.
#[test]
fn issue_373_requests_for_the_clipboard_are_bounded() {
    let mut reader = reader();
    let ids: Vec<_> = (1..=20).map(|id| format!("t{id}")).collect();
    for (id, terminal) in (1..).zip(&ids) {
        reader.sent(&request(u64::from(id), terminal, false));
        reader.received(&reply(u64::from(id), id));
    }
    reader.sent(&request(40, "seen", true));
    reader.received(&reply(40, 40));
    for channel in [40, 20, 20].into_iter().chain((1..=20).rev()).chain(1..=20) {
        reader.received(&frame(channel, Kind::Data, b"\x1b]52;c;?\x07"));
    }
    let waiting = locked(&reader.copies.1).clone();
    let expected: Vec<Arc<str>> = ids
        .iter()
        .rev()
        .take(8)
        .map(|id| id.as_str().into())
        .collect();
    assert_eq!(waiting, expected, "an observer never asks");
    let panes = ["t20", "t1"]
        .map(|id| TerminalId::new(id.to_owned()).unwrap_or_else(|e| panic!("id: {e}")));
    let inbox = Mutex::new(Live::default());
    reader.copies.deliver(&panes, &inbox);
    assert_eq!(locked(&inbox).clipboard_asks, ["t20"]);
    assert!(locked(&reader.copies.1).is_empty(), "kept for a later tab");
}
