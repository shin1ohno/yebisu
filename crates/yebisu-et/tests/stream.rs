//! `EtStream` over real localhost TCP against the fake etserver, with short
//! clocks: reads that time out, stderr kept apart, a cut and a stalled link,
//! an unanswered KEEP_ALIVE, a bounded write, `check_now()` and `kill()`.

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use fake_server::{FakeServer, Served, serve};
use streams::{LIMIT, TestResult, eventually, open as open_with, overfill};
use yebisu_et::session::{INPUT_LIMIT, Status, Timing};
use yebisu_et::stream::{EtHandle, EtStream};

fn timing() -> Timing {
    Timing {
        keep_alive: Duration::from_millis(200),
        check: Duration::from_secs(1),
        handshake: Duration::from_secs(1),
        retry: Duration::from_millis(50),
        write_wait: Duration::from_millis(300),
        poll: Duration::from_millis(10),
        idle: Duration::from_secs(1),
    }
}

fn open(served: &Served) -> Result<(EtStream, EtHandle), Box<dyn std::error::Error>> {
    open_with(served, timing())
}

/// Reads until `length` bytes or EOF, through the `TimedOut` reads.
fn read_exactly(
    stream: &mut EtStream,
    length: usize,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let deadline = Instant::now() + LIMIT;
    let mut read = Vec::new();
    let mut buf = [0_u8; 4096];
    while read.len() < length && Instant::now() < deadline {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => read.extend_from_slice(buf.get(..count).unwrap_or_default()),
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(read)
}

fn input_of(served: &Served) -> Vec<u8> {
    served
        .lock()
        .map(|fake| fake.input.clone())
        .unwrap_or_default()
}

#[test]
fn reads_time_out_while_waiting() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, _handle) = open(&served)?;
    let start = Instant::now();
    let mut buf = [0_u8; 16];
    let error = stream
        .read(&mut buf)
        .err()
        .ok_or("a read without data returned")?;
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_millis(500));
    Ok(())
}

#[test]
fn the_stream_carries_bytes_and_keeps_stderr_apart() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served)?;
    stream.write_all(b"ping")?;
    stream.flush()?;
    assert!(eventually(|| input_of(&served) == b"ping"));
    {
        let mut fake = served.lock()?;
        fake.send_stdout(b"po")?;
        fake.send_stderr(b"warning")?;
        fake.send_stdout(b"ng")?;
    }
    assert_eq!(read_exactly(&mut stream, 4)?, b"pong");
    assert!(eventually(|| handle.stderr_tail() == b"warning"));
    Ok(())
}

#[test]
fn the_stream_resumes_after_a_cut() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served)?;
    let mut sent = Vec::new();
    for index in 0..30 {
        let line = format!("line {index}\n").into_bytes();
        served.lock()?.send_stdout(&line)?;
        sent.extend_from_slice(&line);
        if index == 10 {
            served.control.cut.store(true, Ordering::SeqCst);
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(read_exactly(&mut stream, sent.len())?, sent);
    assert!(handle.losses() >= 1);
    assert!(served.control.accepted.load(Ordering::SeqCst) >= 2);
    assert!(eventually(|| handle.status() == Status::Connected));
    Ok(())
}

/// While connected, an unanswered probe makes `check_now()` wait out
/// `Timing::check` before it reports false (review 7d32a9f0, item 6).
#[test]
fn an_unanswered_check_waits_its_time() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (_stream, handle) = open(&served)?;
    assert!(eventually(|| handle.status() == Status::Connected));
    served.lock()?.echo = false;
    let start = Instant::now();
    assert!(!handle.check_now());
    assert!(start.elapsed() >= timing().check);
    Ok(())
}

#[test]
fn an_unanswered_keep_alive_reconnects() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (_stream, handle) = open(&served)?;
    served.lock()?.echo = false;
    assert!(eventually(|| handle.losses() >= 1));
    assert!(eventually(|| served
        .control
        .accepted
        .load(Ordering::SeqCst)
        >= 2));
    assert!(!handle.check_now());
    served.lock()?.echo = true;
    assert!(eventually(|| handle.status() == Status::Connected));
    assert!(handle.check_now());
    Ok(())
}

#[test]
fn a_write_waits_then_fails_while_the_link_is_stalled() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served)?;
    served.control.stall.store(true, Ordering::SeqCst);
    assert!(eventually(|| handle.status() != Status::Connected));
    let big = vec![b'w'; INPUT_LIMIT + 1024];
    let error = stream
        .write_all(&big)
        .err()
        .ok_or("the write never waited")?;
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    served.control.stall.store(false, Ordering::SeqCst);
    assert!(eventually(|| handle.status() == Status::Connected));
    assert!(eventually(|| input_of(&served).len() == INPUT_LIMIT));
    Ok(())
}

/// Production clocks: nothing here may wait for a keep-alive.
fn calm() -> Timing {
    Timing::default()
}

/// While the output is full the worker leaves the socket alone. The read
/// that makes room again must tell it, or the rest waits for a keep-alive.
#[test]
fn a_full_output_flows_on_once_it_is_read() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open_with(&served, calm())?;
    let total = overfill(&served, &handle)?;
    let start = Instant::now();
    assert_eq!(read_exactly(&mut stream, total)?.len(), total);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(handle.losses(), 0);
    Ok(())
}

/// The socket closes while the output is full: that is only noticed once the
/// output is read, and then nothing is lost.
#[test]
fn a_full_output_hides_a_closed_socket() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open_with(&served, calm())?;
    let total = overfill(&served, &handle)?;
    served.control.cut.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(handle.losses(), 0);
    assert_eq!(read_exactly(&mut stream, total)?.len(), total);
    assert!(eventually(|| handle.losses() == 1));
    assert!(eventually(|| handle.status() == Status::Connected));
    Ok(())
}

/// Neither waits for the worker's next deadline.
#[test]
fn a_check_and_a_kill_are_sent_at_once() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (_stream, handle) = open_with(&served, calm())?;
    let start = Instant::now();
    assert!(handle.check_now());
    assert!(handle.kill());
    assert!(start.elapsed() < Duration::from_secs(1));
    Ok(())
}

#[test]
fn a_dropped_stream_closes_its_socket_at_once() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open_with(&served, calm())?;
    let start = Instant::now();
    drop(stream);
    assert!(eventually(|| served
        .lock()
        .is_ok_and(|fake| !fake.connected())));
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(handle.status(), Status::Ended);
    Ok(())
}

#[test]
fn a_kill_ends_the_stream() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served)?;
    assert!(handle.kill());
    assert!(served.lock()?.killed);
    let mut buf = [0_u8; 16];
    assert_eq!(stream.read(&mut buf)?, 0);
    assert_eq!(handle.status(), Status::Ended);
    Ok(())
}

#[test]
fn the_exit_status_ends_the_stream_after_its_output() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served)?;
    {
        let mut fake = served.lock()?;
        fake.send_stdout(b"bye")?;
        fake.send_exit(0)?;
    }
    assert_eq!(read_exactly(&mut stream, 64)?, b"bye");
    assert_eq!(handle.exit_status(), Some(0));
    assert!(stream.write(b"late").is_err());
    Ok(())
}
