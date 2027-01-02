//! `escape.py`, run as the host's shell runs it, against a socket that
//! speaks herdr-core's framed protocol.
use super::*;
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::Command,
    thread::JoinHandle,
};

struct Peer {
    dir: PathBuf,
    served: JoinHandle<Vec<(String, Value)>>,
}

/// Serves one connection on `session`'s socket as the core `core-7` with the
/// live terminal `t9` (100x30), whose first paint is `paint`; returns every
/// request, and what was typed as `("typed", bytes)`.
fn serve(name: &str, session: &str, paint: &'static [u8]) -> Peer {
    let dir = std::env::temp_dir().join(format!("yesc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join("herdr-core").join(session);
    std::fs::create_dir_all(&home).unwrap_or_else(|error| panic!("{error}"));
    let listener = UnixListener::bind(home.join(format!("{session}.sock")))
        .unwrap_or_else(|error| panic!("bind: {error}"));
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap_or_else(|e| panic!("accept: {e}"));
        let mut seen = Vec::new();
        // The client may leave at any point: what it said until then counts.
        let _ = answer(stream, paint, &mut seen);
        seen
    });
    Peer { dir, served }
}

fn answer(
    mut stream: UnixStream,
    paint: &[u8],
    seen: &mut Vec<(String, Value)>,
) -> std::io::Result<()> {
    let mut line = Vec::new();
    let mut byte = [0];
    while byte != *b"\n" {
        stream.read_exact(&mut byte)?;
        line.push(byte[0]);
    }
    let hello: Value = serde_json::from_slice(&line)?;
    seen.push(("hello".into(), hello["params"].clone()));
    let core = json!({"core": {"id": "core-7", "name": "x"}, "framed": true, "generation": 1});
    writeln!(
        stream,
        "{}",
        json!({"jsonrpc": "2.0", "id": 0, "result": core})
    )?;
    let frame = |channel: u32, payload: &[u8]| {
        let mut bytes = channel.to_le_bytes().to_vec();
        bytes.push(0);
        bytes.extend((payload.len() as u32).to_le_bytes());
        bytes.extend(payload);
        bytes
    };
    loop {
        let mut header = [0; 9];
        stream.read_exact(&mut header)?;
        let channel = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let length = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
        let mut payload = vec![0; length as usize];
        stream.read_exact(&mut payload)?;
        if channel != 0 {
            let what = if header[4] == 2 { "close" } else { "typed" };
            seen.push((what.into(), json!(payload)));
            continue;
        }
        let request: Value = serde_json::from_slice(&payload)?;
        let method = request["method"].as_str().unwrap_or_default().to_owned();
        seen.push((method.clone(), request["params"].clone()));
        let typed = seen.iter().any(|(what, _)| what == "typed");
        let known = request["params"]["terminal"] == "t9" && !(typed && paint == b"QUIT");
        let terminal = json!({"address": "t9", "state": "live", "cols": 100, "rows": 30});
        let result = match method.as_str() {
            "terminal.attach" => json!({"channel": 5, "terminal": terminal}),
            _ => terminal,
        };
        let reply = if known {
            json!({"jsonrpc": "2.0", "id": request["id"], "result": result})
        } else {
            json!({"jsonrpc": "2.0", "id": request["id"], "error": {"kind": "not_found"}})
        };
        // A frame in two pieces, as a slow link brings it.
        let bytes = frame(0, reply.to_string().as_bytes());
        let (head, tail) = bytes.split_at(5);
        stream.write_all(head)?;
        stream.flush()?;
        std::thread::sleep(Duration::from_millis(20));
        stream.write_all(tail)?;
        if method == "terminal.attach" {
            // At once: a machine that lets this thread sleep for longer than
            // the script's pause would end the paint between two parts.
            let parts = paint.split_inclusive(|byte| *byte == b'|');
            stream.write_all(&parts.flat_map(|part| frame(5, part)).collect::<Vec<_>>())?;
        }
    }
}

fn run(
    peer: Peer,
    session: &str,
    core_id: &str,
    address: &str,
) -> (crate::Result<()>, Vec<(String, Value)>) {
    let command = command(&Elsewhere {
        session: session.into(),
        core_id: core_id.into(),
        address: address.into(),
    })
    .unwrap_or_else(|error| panic!("{error}"));
    let output = Command::new("/bin/sh")
        .args(["-c", &command])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &peer.dir)
        .env("XDG_STATE_HOME", &peer.dir)
        .env("XDG_RUNTIME_DIR", peer.dir.join("none"))
        .output()
        .unwrap_or_else(|error| panic!("sh: {error}"));
    let said = result(output.status.code(), &output.stdout);
    let seen = peer.served.join().unwrap_or_else(|_| panic!("peer"));
    let _ = std::fs::remove_dir_all(&peer.dir);
    (said, seen)
}

fn typed(seen: &[(String, Value)]) -> Vec<Value> {
    let typed = seen.iter().filter(|(what, _)| what == "typed");
    typed.map(|(_, bytes)| bytes.clone()).collect()
}

/// The terminal is attached at its own size, gets one Esc and is left.
#[test]
fn escape_types_one_esc_and_resizes_nothing() {
    let (said, seen) = run(serve("plain", "space-7", b"$ "), "space-7", "core-7", "t9");
    said.unwrap_or_else(|error| panic!("{error}"));
    let attach = seen.iter().find(|(what, _)| what == "terminal.attach");
    let size = attach.map(|(_, params)| (params["cols"].clone(), params["rows"].clone()));
    assert_eq!(size, Some((json!(100), json!(30))));
    assert_eq!(typed(&seen), [json!([0x1b])]);
    assert_eq!(seen.last().map(|(what, _)| what.as_str()), Some("close"));
}

/// A program that set the kitty key protocol gets Esc in its form; one that
/// left it gets the plain byte.
#[test]
fn escape_follows_the_programs_key_mode() {
    let kitty = run(
        serve("kitty", "space-7", b"\x1b[>1ux"),
        "space-7",
        "core-7",
        "t9",
    );
    assert_eq!(typed(&kitty.1), [json!(b"\x1b[27u")]);
    let left = run(
        serve("left", "space-7", b"\x1b[>1u\x1b[<u"),
        "space-7",
        "core-7",
        "t9",
    );
    assert_eq!(typed(&left.1), [json!([0x1b])]);
}

/// Another core, or a terminal it does not have: nothing is attached.
#[test]
fn escape_is_refused_on_another_core_or_a_gone_terminal() {
    for (core_id, address, why) in [("core-8", "t9", "changed"), ("core-7", "t1", "ended")] {
        let (said, seen) = run(serve(why, "space-7", b""), "space-7", core_id, address);
        let error = said.err().map(|error| error.to_string());
        assert!(error.is_some_and(|error| error.contains(why)), "{why}");
        assert!(
            seen.iter().all(|(what, _)| what != "terminal.attach"),
            "{seen:?}"
        );
    }
}

/// No server: refused, and none is started.
#[test]
fn escape_starts_no_server_and_refuses_unsafe_names() {
    let target = |core_id: &str, address: &str| Elsewhere {
        session: "space-1".into(),
        core_id: core_id.into(),
        address: address.into(),
    };
    assert!(result(Some(3), b"absent").is_err());
    assert!(command(&target("core-7", "t9; rm")).is_err());
    assert!(command(&target("core'7", "t9")).is_err());
    assert!(!include_str!("../shell/herdr2_frame/escape.py").contains("subprocess"));
}

#[test]
fn escape_a_program_that_ends_on_esc_was_sent_its_esc() {
    let (said, seen) = run(serve("quit", "space-7", b"QUIT"), "space-7", "core-7", "t9");
    assert_eq!(typed(&seen), [json!([0x1b])]);
    assert!(said.is_ok(), "{said:?}");
}

#[test]
fn escape_a_key_mode_in_a_later_chunk_counts() {
    let (_, seen) = run(
        serve("late", "space-7", b"text|\x1b[>1u"),
        "space-7",
        "core-7",
        "t9",
    );
    assert_eq!(typed(&seen), [json!(b"\x1b[27u")]);
}

#[test]
fn escape_a_popped_inner_mode_restores_the_outer_one() {
    let (_, seen) = run(
        serve("nest", "space-7", b"\x1b[>1u\x1b[>1u\x1b[<u"),
        "space-7",
        "core-7",
        "t9",
    );
    assert_eq!(typed(&seen), [json!(b"\x1b[27u")]);
}
