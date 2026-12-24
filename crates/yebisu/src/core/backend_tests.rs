//! Everything a session queues reaches the core at once though the stream's
//! own fallback is a minute: calls, keys, credit, and the end.
use super::super::fake_core::{FakeCore, NEVER, SOON, request};
use super::Backend;
use crate::core::stream::Polled;
use serde_json::{Value, json};
use sheprd_backend::{Size, Spawn, TerminalId};
use sheprd_core_client::{
    Method, Result,
    frame::Kind,
    wire::{Attach, Run},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Far below the fallback and the client's 10 s, generous for a loaded host.
const PROMPT: Duration = Duration::from_secs(2);

type Call = (&'static str, fn(&Backend) -> Result<()>);

const CALLS: [Call; 11] = [
    ("list", |b| b.list(true).map(drop)),
    ("get", |b| b.get("t1").map(drop)),
    ("run", |b| b.run(&Run::default()).map(drop)),
    ("spawn", |b| b.spawn(&Spawn::default()).map(drop)),
    ("kill", |b| b.kill("t1")),
    ("put", |b| b.put("t1", "a", b"abc").map(drop)),
    ("doc_get", |b| b.doc_get("d").map(drop)),
    ("doc_set", |b| b.doc_set("d", &Value::Null, 0).map(drop)),
    ("subscribe", |b| b.subscribe().map(drop)),
    ("open", |b| b.open(&attach()).map(drop)),
    ("attach", |b| {
        let id = TerminalId::new("t1")?;
        b.attach(&id, Size::new(80, 24)?).map(drop)
    }),
];

fn attach() -> Attach<'static> {
    Attach {
        cols: 80,
        rows: 24,
        terminal: "t1",
        ..Attach::default()
    }
}

#[test]
fn no_call_waits_for_the_fallback() {
    let (backend, _core) = FakeCore::start(NEVER);
    for (name, call) in CALLS {
        for _ in 0..20 {
            let started = Instant::now();
            let result = call(&backend);
            assert!(result.is_ok(), "{name}: {result:?}");
            assert!(
                started.elapsed() < PROMPT,
                "{name}: {:?}",
                started.elapsed()
            );
        }
    }
}

#[test]
fn calls_side_by_side_are_all_answered_at_once() {
    let (backend, _core) = FakeCore::start(NEVER);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..100 {
                    assert!(backend.list(false).is_ok());
                }
            });
        }
    });
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
}

/// A carrier that cannot be nudged and whose reads time out by themselves,
/// as an ET stream's do.
#[test]
fn a_polled_carrier_works_as_before() {
    let (client, core) = FakeCore::pair();
    assert!(
        client
            .set_read_timeout(Some(Duration::from_millis(10)))
            .is_ok()
    );
    let backend = Backend::carried(client, Arc::new(Polled)).unwrap_or_else(|e| panic!("{e}"));
    for (name, call) in CALLS {
        let started = Instant::now();
        assert!(call(&backend).is_ok(), "{name}");
        assert!(started.elapsed() < PROMPT, "{name}");
    }
    drop(backend);
    core.ended();
}

/// More frames than the client writes between two reads (64), queued without
/// a pause: none stays behind and none changes its place.
#[test]
fn a_burst_longer_than_the_clients_batch_goes_out_whole() {
    let (backend, core) = FakeCore::start(NEVER);
    let attachment = backend.open(&attach()).unwrap_or_else(|e| panic!("{e}"));
    let started = Instant::now();
    for index in 0..1000_u32 {
        let written = attachment.write(&index.to_le_bytes());
        assert!(written.is_ok(), "{index}: {written:?}");
    }
    for index in 0..1000_u32 {
        let (_, frame) = core.stream(Kind::Data);
        assert_eq!(frame.payload, index.to_le_bytes());
    }
    assert!(started.elapsed() < SOON);
}

/// The core sends no more than the credit it was given (256 KiB, as
/// herdr-core); a reader that takes the bytes keeps 4 MiB flowing.
#[test]
fn credit_goes_back_as_the_reader_takes_bytes() {
    const WINDOW: usize = 256 << 10;
    const TOTAL: usize = 4 << 20;
    let (backend, core) = FakeCore::start(NEVER);
    let attachment = backend.open(&attach()).unwrap_or_else(|e| panic!("{e}"));
    let started = Instant::now();
    std::thread::scope(|scope| {
        let sender = scope.spawn(move || {
            let (mut credit, mut sent) = (WINDOW, 0);
            while sent < TOTAL {
                while credit == 0 {
                    let (_, frame) = core.stream(Kind::Credit);
                    let mut bytes = [0; 4];
                    bytes.copy_from_slice(&frame.payload);
                    credit += u32::from_le_bytes(bytes) as usize;
                }
                let next = credit.min(16 << 10).min(TOTAL - sent);
                core.send(core.channel(), Kind::Data, &vec![b'x'; next]);
                credit -= next;
                sent += next;
            }
            core
        });
        let mut read = 0;
        while read < TOTAL {
            let chunk = attachment.read(SOON).unwrap_or_else(|e| panic!("{e}"));
            assert!(!chunk.bytes.is_empty(), "stalled after {read} bytes");
            read += chunk.bytes.len();
        }
        assert_eq!(read, TOTAL);
        assert!(sender.join().is_ok());
    });
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
}

#[test]
fn detaching_is_told_at_once() {
    let (backend, core) = FakeCore::start(NEVER);
    let attachment = backend.open(&attach()).unwrap_or_else(|e| panic!("{e}"));
    let channel = core.channel();
    let started = Instant::now();
    drop(attachment);
    let (_, frame) = core.stream(Kind::Close);
    assert_eq!(frame.channel, channel);
    assert!(started.elapsed() < PROMPT);

    let mut attachment = backend.open(&attach()).unwrap_or_else(|e| panic!("{e}"));
    attachment.close();
    let (_, frame) = core.stream(Kind::Close);
    assert_eq!(frame.channel, core.channel());
    assert!(attachment.write(b"k").is_err() && attachment.read(NEVER).is_err());
}

#[test]
fn a_disconnect_ends_the_stream_and_every_wait_at_once() {
    let (backend, core) = FakeCore::start(NEVER);
    core.silence(Method::DocGet);
    let mut events = backend.subscribe().unwrap_or_else(|e| panic!("{e}"));
    std::thread::scope(|scope| {
        let call = scope.spawn(|| (backend.doc_get("d").is_err(), Instant::now()));
        let wait = scope.spawn(|| (events.next(NEVER).is_err(), Instant::now()));
        let _ = core.request(Method::DocGet);
        std::thread::sleep(Duration::from_millis(50));
        let asked = Instant::now();
        backend.disconnect();
        let ended = core.ended();
        for (what, thread) in [("the call", call), ("the events", wait)] {
            let (failed, at) = thread.join().unwrap_or_else(|_| panic!("{what}"));
            assert!(failed, "{what} went on");
            assert!(at.duration_since(asked) < PROMPT, "{what} waited");
        }
        assert!(ended.duration_since(asked) < PROMPT);
    });
    assert!(backend.is_lost());
}

#[test]
fn the_last_owner_ends_the_connection_and_an_earlier_one_does_not() {
    let (backend, core) = FakeCore::start(NEVER);
    drop(backend.clone());
    assert!(backend.list(false).is_ok());
    let started = Instant::now();
    drop(backend);
    assert!(core.ended().duration_since(started) < PROMPT);
}

#[test]
fn a_lost_core_ends_a_call_and_marks_the_connection() {
    let (backend, core) = FakeCore::start(NEVER);
    core.silence(Method::TerminalList);
    std::thread::scope(|scope| {
        let call = scope.spawn(|| backend.list(false).is_err());
        let _ = core.request(Method::TerminalList);
        let started = Instant::now();
        core.hang_up();
        assert!(call.join().is_ok_and(|failed| failed));
        assert!(started.elapsed() < PROMPT);
    });
    assert!(backend.is_lost());
}

#[test]
fn a_call_asks_what_it_says() {
    let (backend, core) = FakeCore::start(NEVER);
    assert!(backend.get("t7").is_ok());
    let (_, frame) = core.next();
    let request = request(&frame).unwrap_or_else(|| panic!("no request"));
    assert_eq!(request["method"], "terminal.get");
    assert_eq!(request["params"], json!({"terminal": "t7"}));
    assert!(backend.offers(Method::TerminalGet));
    let (client, _bare) = FakeCore::offering(&[
        Method::DocGet,
        Method::DocSet,
        Method::EventsSubscribe,
        Method::TerminalAttach,
        Method::TerminalKill,
        Method::TerminalList,
        Method::TerminalRun,
    ]);
    let backend = Backend::over(client).unwrap_or_else(|e| panic!("{e}"));
    assert!(!backend.offers(Method::TerminalGet));
}
