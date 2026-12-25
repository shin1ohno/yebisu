//! The thread behind one demo connection, without a window.
use super::*;

fn frame(json: &str) -> Vec<u8> {
    let mut frame = vec![0; 5];
    frame.extend(u32::try_from(json.len()).unwrap_or(0).to_le_bytes());
    frame.extend(json.bytes());
    frame
}

/// A client that wrote its hello line.
fn client() -> UnixStream {
    let mut client = Herd::start().open().unwrap_or_else(|e| panic!("{e}"));
    let limit = Some(Duration::from_secs(15));
    client
        .set_read_timeout(limit)
        .unwrap_or_else(|e| panic!("{e}"));
    let hello =
        r#"{"jsonrpc":"2.0","id":0,"method":"hello","params":{"framed":true,"generation":1}}"#;
    client
        .write_all(format!("{hello}\n").as_bytes())
        .unwrap_or_else(|e| panic!("{e}"));
    client
}

/// Reads until `found` is in the output.
fn until(client: &mut UnixStream, found: &str) {
    let mut seen = Vec::new();
    let mut buffer = [0; 64 << 10];
    while !String::from_utf8_lossy(&seen).contains(found) {
        let read = client.read(&mut buffer).unwrap_or_else(|e| panic!("{e}"));
        assert!(read > 0, "the demo hung up");
        // The end of what came before is enough to find `found`.
        let kept = seen.len().saturating_sub(100);
        seen.drain(..kept);
        seen.extend_from_slice(&buffer[..read]);
    }
}

/// The client writes 12 MB and reads nothing until all of it was taken, while
/// the answers fill the other direction: neither end may wait for the other.
#[test]
fn a_client_that_writes_much_while_output_waits_is_still_served() {
    let mut client = client();
    let calls = 3_000;
    let long = "x".repeat(4_000);
    for id in 1..=calls {
        let call = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"none","params":"{long}"}}"#);
        client
            .write_all(&frame(&call))
            .unwrap_or_else(|e| panic!("the demo stopped reading at {id}: {e}"));
    }
    until(&mut client, &format!("\"id\":{calls},"));
}

/// The herd goes on by itself: changes arrive with nothing written.
#[test]
fn a_silent_client_still_hears_what_changes() {
    let mut client = client();
    let subscribe = r#"{"jsonrpc":"2.0","id":1,"method":"events.subscribe"}"#;
    client
        .write_all(&frame(subscribe))
        .unwrap_or_else(|e| panic!("{e}"));
    until(&mut client, "\"method\":\"event\"");
}

#[test]
fn the_thread_ends_with_its_client() {
    let herd = Herd::start();
    let client = herd.open().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(Arc::strong_count(&herd.demo), 2);
    drop(client);
    let deadline = Instant::now() + Duration::from_secs(4);
    while Arc::strong_count(&herd.demo) > 1 {
        assert!(Instant::now() < deadline, "the thread goes on");
        std::thread::sleep(Duration::from_millis(5));
    }
}
