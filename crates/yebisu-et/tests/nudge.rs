//! The reader's side of an event-driven stream: when a read that finds no
//! output returns. Core writes only between two reads, so each of these is a
//! key that reaches the network now or a second later. `Timing::idle` is far
//! above every bound here, so a read that returns in time was told to.

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fake_server::{FakeServer, serve};
use streams::{CoreThread, LIMIT, TestResult, eventually, open, spawn};
use yebisu_et::session::Timing;
use yebisu_et::stream::{EtHandle, EtStream};

/// A read that was told to return does so well within this.
const SOON: Duration = Duration::from_secs(1);

fn timing() -> Timing {
    Timing {
        retry: Duration::from_millis(50),
        idle: Duration::from_secs(4),
        ..Timing::default()
    }
}

/// How long one read without output takes.
fn quiet_read(stream: &mut EtStream) -> Result<Duration, String> {
    let start = Instant::now();
    match stream.read(&mut [0_u8; 16]) {
        Err(error) if error.kind() == ErrorKind::TimedOut => Ok(start.elapsed()),
        other => Err(format!("a read without output returned {other:?}")),
    }
}

/// `act`, `after` a read began; how long that read took.
fn read_while(
    stream: &mut EtStream,
    after: Duration,
    act: impl FnOnce() + Send,
) -> Result<Duration, String> {
    thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(after);
            act();
        });
        quiet_read(stream)
    })
}

/// A stream whose caller has nudged, with that nudge already answered.
fn nudging(stream: &mut EtStream, handle: &EtHandle) -> TestResult {
    handle.nudge();
    assert!(quiet_read(stream)? < SOON);
    Ok(())
}

#[test]
fn a_nudge_returns_the_read_in_progress() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served, timing())?;
    nudging(&mut stream, &handle)?;
    let after = Duration::from_millis(200);
    let took = read_while(&mut stream, after, || handle.nudge())?;
    assert!(took >= after, "the read did not wait: {took:?}");
    assert!(took < after + SOON, "the nudge was not heard: {took:?}");
    Ok(())
}

/// What is queued just before the read begins was not seen by the write
/// before it, so its nudge must still count.
#[test]
fn a_nudge_before_the_read_sticks() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served, timing())?;
    nudging(&mut stream, &handle)?;
    handle.nudge();
    handle.nudge();
    assert!(quiet_read(&mut stream)? < SOON);
    // Both were answered by that read.
    assert!(quiet_read(&mut stream)? >= timing().idle);
    Ok(())
}

#[test]
fn output_returns_a_long_read() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served, timing())?;
    nudging(&mut stream, &handle)?;
    let after = Duration::from_millis(200);
    let start = Instant::now();
    let sent = thread::scope(|scope| {
        let sender = scope.spawn(|| {
            thread::sleep(after);
            served
                .lock()
                .and_then(|mut fake| fake.send_stdout(b"out").map_err(|error| error.to_string()))
        });
        let mut buf = [0_u8; 16];
        let count = stream.read(&mut buf);
        assert!(matches!(count, Ok(3)), "{count:?}");
        sender.join()
    });
    assert!(matches!(sent, Ok(Ok(()))));
    assert!(start.elapsed() >= after);
    assert!(start.elapsed() < after + SOON, "{:?}", start.elapsed());
    Ok(())
}

/// Until its caller nudges, a stream keeps the wait Core asks for.
#[test]
fn a_caller_that_never_nudged_keeps_the_short_wait() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, _handle) = open(&served, timing())?;
    for _ in 0..3 {
        assert!(quiet_read(&mut stream)? < SOON);
    }
    Ok(())
}

#[test]
fn a_lively_stream_keeps_its_reads_short() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served, timing())?;
    nudging(&mut stream, &handle)?;
    let first = handle.lively();
    let second = handle.lively();
    for _ in 0..3 {
        assert!(quiet_read(&mut stream)? < SOON);
    }
    drop(first);
    assert!(quiet_read(&mut stream)? < SOON, "one guard still lives");
    drop(second);
    assert!(quiet_read(&mut stream)? >= timing().idle);
    Ok(())
}

/// A call begins while Core's thread is already in a long read.
#[test]
fn a_guard_shortens_the_read_in_progress() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (mut stream, handle) = open(&served, timing())?;
    nudging(&mut stream, &handle)?;
    let (guards, held) = mpsc::channel();
    let took = read_while(&mut stream, Duration::from_millis(200), || {
        // The guard outlives the read.
        let _ = guards.send(handle.lively());
    })?;
    assert!(took < SOON, "the guard was not heard: {took:?}");
    drop(held);
    Ok(())
}

/// Core writes 64 frames between two reads. With more queued under one
/// nudge, the rest must not wait for the end of the next read.
#[test]
fn a_long_batch_is_written_without_further_nudges() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open(&served, timing())?;
    let core = CoreThread::start(stream, handle)?;
    core.send(b"first\n".to_vec())?;
    assert!(eventually(|| input_len(&served) == 6));
    core.stalled.store(true, Ordering::SeqCst);
    core.send(b"held\n".to_vec())?;
    let mut sent = b"first\nheld\n".to_vec();
    for index in 0..300 {
        let frame = format!("frame {index}\n").into_bytes();
        sent.extend_from_slice(&frame);
        core.queue(frame)?;
    }
    let start = Instant::now();
    core.stalled.store(false, Ordering::SeqCst);
    assert!(eventually(|| input_len(&served) >= sent.len()));
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    assert!(served.lock()?.input == sent);
    Ok(())
}

fn input_len(served: &fake_server::Served) -> usize {
    served.lock().map_or(0, |fake| fake.input.len())
}

/// yebisu's dialer refuses for good once a host is pinned to SSH or its
/// session revoked, and the app's stream looks between two reads
/// (Y:et/transport.rs, `Carrying`).
#[test]
fn a_refused_dial_returns_the_read_at_once() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let address = served.address;
    let refuse = Arc::new(AtomicBool::new(false));
    let refusing = Arc::clone(&refuse);
    let (mut stream, handle) = spawn(
        Box::new(move || {
            if refusing.load(Ordering::SeqCst) {
                return Err(io::Error::from(ErrorKind::PermissionDenied));
            }
            TcpStream::connect(address)
        }),
        timing(),
    )?;
    stream.write_all(b"up")?;
    assert!(eventually(|| input_len(&served) == 2));
    nudging(&mut stream, &handle)?;
    let after = Duration::from_millis(200);
    let took = read_while(&mut stream, after, || {
        refuse.store(true, Ordering::SeqCst);
        served.control.cut.store(true, Ordering::SeqCst);
    })?;
    assert!(took >= after);
    assert!(
        took < after + SOON,
        "the refusal was not reported: {took:?}"
    );
    assert!(handle.losses() >= 1);
    Ok(())
}

/// The worker is away in a dial and hears no ring. However many there are,
/// they leave one byte in its pipe, so nobody who rings ever blocks.
#[test]
fn rings_do_not_pile_up() -> TestResult {
    let (release, dialing) = mpsc::channel::<()>();
    let (mut stream, _handle) = spawn(
        Box::new(move || {
            let _ = dialing.recv();
            Err(io::Error::from(ErrorKind::ConnectionRefused))
        }),
        timing(),
    )?;
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        // More than a pipe holds.
        let wrote = (0..70_000).try_for_each(|_| stream.write_all(b"k"));
        let _ = done.send(wrote.map(|()| stream));
    });
    let stream = finished.recv_timeout(LIMIT)??;
    drop(release);
    drop(stream);
    Ok(())
}
