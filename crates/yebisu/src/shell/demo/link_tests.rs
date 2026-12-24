//! The thread behind one demo connection, without a window.
use super::*;

/// Writes and reads in large pieces at once: neither end may wait for the
/// other until a timeout ends the connection.
#[test]
fn a_client_that_writes_much_while_output_waits_is_still_served() {
    let herd = Herd::start();
    let (mut client, server) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
    server
        .set_write_timeout(Some(BUSY))
        .unwrap_or_else(|e| panic!("{e}"));
    let served = std::thread::spawn(move || herd.serve(server));
    let frame = |json: &str| {
        let mut frame = vec![0, 0, 0, 0, 0];
        frame.extend(u32::try_from(json.len()).unwrap_or(0).to_le_bytes());
        frame.extend(json.bytes());
        frame
    };
    let mut bytes =
        br#"{"jsonrpc":"2.0","id":0,"method":"hello","params":{"framed":true,"generation":1}}"#
            .to_vec();
    bytes.push(b'\n');
    let calls = 2_000;
    for id in 1..=calls {
        let call = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"terminal.list"}}"#);
        bytes.extend(frame(&call));
    }
    // Nothing is read until everything was taken.
    client
        .set_write_timeout(Some(Duration::from_secs(20)))
        .unwrap_or_else(|e| panic!("{e}"));
    client.write_all(&bytes).unwrap_or_else(|e| panic!("{e}"));
    client
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap_or_else(|e| panic!("{e}"));
    let last = format!("\"id\":{calls},");
    let mut seen = Vec::new();
    let mut buffer = [0; 64 << 10];
    while !String::from_utf8_lossy(&seen).contains(&last) {
        let read = client.read(&mut buffer).unwrap_or_else(|e| panic!("{e}"));
        assert!(read > 0, "the demo hung up");
        // The end of what came before is enough to find the last answer.
        let kept = seen.len().saturating_sub(100);
        seen.drain(..kept);
        seen.extend_from_slice(&buffer[..read]);
    }
    drop(client);
    let ended = served.join().unwrap_or_else(|_| panic!("the thread died"));
    assert!(ended.is_ok(), "{ended:?}");
}
