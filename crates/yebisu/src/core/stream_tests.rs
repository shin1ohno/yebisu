//! The two layers over a connection's socket, alone: a read ends for bytes, a
//! nudge, the end, and a call's frame, never for the clock (the fallback is a
//! minute here), and frames are announced once the client has them.
use super::{Announced, CALLING, EventStream, Frames, Line, Listener, Nudge, Polled};
use crate::core::{
    fake_core::{NEVER, SOON},
    signal::Signal,
};
use sheprd_core_client::frame::{Kind, encode};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// Far below the fallback, generous for a loaded host.
const PROMPT: Duration = Duration::from_secs(2);

fn stream(idle: Duration) -> (EventStream<UnixStream>, Arc<Line>, UnixStream) {
    let (near, far) = UnixStream::pair().unwrap_or_else(|e| panic!("pair: {e}"));
    let (mut stream, line) = EventStream::new(near, idle).unwrap_or_else(|e| panic!("wake: {e}"));
    // The handshake, before every frame.
    assert!(stream.write_all(b"{}\n").is_ok());
    let _ = timed(&mut stream);
    let mut far = far;
    assert!(far.read_exact(&mut [0; 3]).is_ok());
    (stream, line, far)
}

fn frame(channel: u32, kind: Kind, payload: &[u8]) -> Vec<u8> {
    encode(channel, kind, payload).unwrap_or_else(|e| panic!("frame: {e}"))
}

/// Reads once: how long it took, and what it gave.
fn timed(stream: &mut impl Read) -> (Duration, io::Result<Vec<u8>>) {
    let mut buffer = vec![0; 4096];
    let started = Instant::now();
    let read = stream.read(&mut buffer);
    let took = started.elapsed();
    let read = read.map(|count| {
        buffer.truncate(count);
        buffer
    });
    (took, read)
}

fn waiting(read: &io::Result<Vec<u8>>) -> bool {
    matches!(read, Err(error) if error.kind() == io::ErrorKind::WouldBlock)
}

/// Runs `then` in a moment, while the test thread reads.
fn later(then: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        then();
    });
}

#[test]
fn a_quiet_read_ends_at_the_fallback() {
    let (mut stream, _line, _far) = stream(Duration::from_millis(40));
    let (took, read) = timed(&mut stream);
    assert!(waiting(&read), "{read:?}");
    assert!(took >= Duration::from_millis(40), "{took:?}");
}

#[test]
fn a_nudge_ends_the_read_that_waits_and_the_next_one() {
    let (mut stream, line, _far) = stream(NEVER);
    let other = Arc::clone(&line);
    later(move || other.nudge());
    let (took, read) = timed(&mut stream);
    assert!(waiting(&read) && took < PROMPT, "{took:?} {read:?}");
    // Between two reads, where the client writes: kept for the next, once.
    line.nudge();
    line.nudge();
    let (took, read) = timed(&mut stream);
    assert!(waiting(&read) && took < PROMPT, "{took:?} {read:?}");
    let other = Arc::clone(&line);
    later(move || other.nudge());
    let (took, _) = timed(&mut stream);
    assert!(took >= Duration::from_millis(20), "a stale wake: {took:?}");
}

#[test]
fn a_million_nudges_leave_one_byte() {
    let (mut stream, line, _far) = stream(Duration::from_millis(20));
    let started = Instant::now();
    for _ in 0..1_000_000 {
        line.nudge();
    }
    assert!(started.elapsed() < SOON, "a nudge waited");
    assert!(waiting(&timed(&mut stream).1));
    let (took, _) = timed(&mut stream);
    assert!(took >= Duration::from_millis(20), "a second byte: {took:?}");
}

#[test]
fn bytes_and_the_end_come_through() {
    let (mut stream, _line, mut far) = stream(NEVER);
    later(move || {
        let _ = far.write_all(b"abc");
        std::thread::sleep(Duration::from_millis(30));
        drop(far);
    });
    let (took, read) = timed(&mut stream);
    assert!(took < PROMPT);
    assert_eq!(read.ok().as_deref(), Some(&b"abc"[..]));
    let (took, read) = timed(&mut stream);
    assert!(took < PROMPT);
    assert_eq!(
        read.ok().as_deref(),
        Some(&b""[..]),
        "the end is a read of 0"
    );
}

/// The client writes at most 64 frames between two reads.
#[test]
fn a_read_after_a_write_does_not_sleep() {
    let (mut stream, _line, _far) = stream(NEVER);
    assert!(stream.write_all(&frame(3, Kind::Data, b"k")).is_ok());
    let (took, read) = timed(&mut stream);
    assert!(waiting(&read) && took < PROMPT, "{took:?} {read:?}");
}

/// A call's frame that is queued long after the call began still goes out at
/// once, and the wait for its answer is a sleep.
#[test]
fn a_call_is_awaited_until_its_frame_is_out_and_no_longer() {
    let (mut stream, line, _far) = stream(Duration::from_millis(300));
    let (queue, queued) = mpsc::channel::<Vec<u8>>();
    let (end, ended) = mpsc::channel::<()>();
    let caller = Arc::clone(&line);
    let call = std::thread::spawn(move || {
        let _lively = caller.lively();
        std::thread::sleep(Duration::from_millis(50));
        let sent = Instant::now();
        let _ = queue.send(frame(0, Kind::Data, b"{}"));
        let _ = ended.recv();
        sent
    });
    // The client's loop: write what is queued, read.
    let (mut written, mut quiet) = (None, 0);
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(900) {
        if let Ok(frame) = queued.try_recv() {
            assert!(stream.write_all(&frame).is_ok());
            written = Some(Instant::now());
        }
        if written.is_some() {
            quiet += 1;
        }
        let _ = timed(&mut stream);
    }
    let _ = end.send(());
    let sent = call.join().unwrap_or_else(|_| panic!("caller"));
    let written = written.unwrap_or_else(|| panic!("the call's frame never went out"));
    assert!(written.duration_since(sent) < Duration::from_millis(100));
    assert!(quiet <= 6, "{quiet} reads while the call waited");
}

#[test]
fn a_call_that_never_queued_a_frame_leaves_the_reader_asleep() {
    let (mut stream, line, _far) = stream(Duration::from_millis(60));
    drop(line.lively());
    let _ = timed(&mut stream);
    let (took, read) = timed(&mut stream);
    assert!(waiting(&read));
    assert!(
        took >= Duration::from_millis(60),
        "still {CALLING:?}: {took:?}"
    );
    // A frame of an earlier call that comes late does not hide the next one.
    assert!(stream.write_all(&frame(0, Kind::Data, b"{}")).is_ok());
    let _held = line.lively();
    for _ in 0..3 {
        let (took, _) = timed(&mut stream);
        assert!(took < Duration::from_millis(50), "{took:?}");
    }
}

#[test]
fn a_polled_stream_needs_no_nudge() {
    Polled.nudge();
    drop(Polled.lively());
}

#[test]
fn frames_are_counted_however_the_bytes_are_split() {
    let mut bytes = b"{\"hello\":\n".to_vec();
    bytes.extend(frame(0, Kind::Data, b"{\"id\":1}"));
    bytes.extend(frame(7, Kind::Data, b"output\n"));
    bytes.extend(frame(7, Kind::Focus, b""));
    bytes.extend(frame(0, Kind::Credit, b"1234"));
    bytes.extend(frame(0, Kind::Data, b""));
    for step in 1..=bytes.len() {
        let mut frames = Frames::default();
        let (mut calls, mut streams) = (0, 0);
        for piece in bytes.chunks(step) {
            let passed = frames.pass(piece);
            calls += passed.calls;
            streams += passed.streams;
        }
        assert_eq!((calls, streams), (2, 2), "in pieces of {step}");
    }
}

/// A stream that tells when it is read and when it is dropped.
struct Slow(UnixStream, Signal);
impl Read for Slow {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}
impl Drop for Slow {
    fn drop(&mut self) {
        assert!(
            self.1.wait_until(Instant::now()),
            "the carrier ended before the worker heard of it"
        );
    }
}

#[test]
fn stream_frames_are_announced_at_the_next_read_and_answers_are_not() {
    let (near, mut far) = UnixStream::pair().unwrap_or_else(|e| panic!("pair: {e}"));
    let (signal, listener) = (Signal::default(), Listener::default());
    assert!(listener.set(signal.clone()).is_ok());
    let raised = || signal.wait_until(Instant::now());
    let mut stream = Announced::new(Slow(near, signal.clone()), listener);
    let mut pass = |bytes: &[u8]| {
        assert!(far.write_all(bytes).is_ok());
        let _ = timed(&mut stream);
    };
    pass(b"{}\n");
    pass(&frame(0, Kind::Data, b"{\"id\":1}"));
    assert!(!raised(), "an answer is not the worker's");
    let output = frame(5, Kind::Data, b"output");
    let (first, rest) = output.split_at(12);
    pass(first);
    pass(rest);
    assert!(!raised(), "the client has not seen the frame yet");
    pass(&frame(0, Kind::Data, b"{\"id\":2}"));
    assert!(raised(), "the client took it before this read");
    pass(&frame(5, Kind::Close, b""));
    assert!(!raised());
    // Announced though no read follows, and before the carrier's own end.
    drop(stream);
}
