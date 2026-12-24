//! A long random run of a real stream over localhost TCP: keys and pastes one
//! way, output the other, while the link is cut, torn in the middle of a
//! packet or silent, and the reader stalls. Nothing may be lost, repeated or
//! reordered, in either direction.
//!
//! `YEBISU_ET_CUTS_SEED` repeats a run's decisions, and
//! `YEBISU_ET_CUTS_SECONDS` runs it longer than `just test` does.

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use fake_server::{FakeServer, serve};
use streams::{CoreThread, Random, TestResult, eventually, open};
use yebisu_et::session::{Status, Timing};

/// Short clocks, so that a run holds many losses. `idle` stays long: a nudge
/// or a ring that is missed shows as a run that does not end in time.
fn timing() -> Timing {
    Timing {
        keep_alive: Duration::from_millis(150),
        check: Duration::from_millis(100),
        handshake: Duration::from_millis(300),
        retry: Duration::from_millis(20),
        idle: Duration::from_secs(5),
        ..Timing::default()
    }
}

fn setting(name: &str, default: u64) -> Result<u64, Box<dyn std::error::Error>> {
    match std::env::var(name) {
        Ok(value) => Ok(value.parse()?),
        Err(_) => Ok(default),
    }
}

/// The first place where `got` is not `sent`, for the failure's message.
fn difference(got: &[u8], sent: &[u8]) -> Option<String> {
    if got == sent {
        return None;
    }
    let at = got.iter().zip(sent).take_while(|(a, b)| a == b).count();
    let near = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes.get(at..bytes.len().min(at + 40)).unwrap_or_default())
            .into_owned()
    };
    Some(format!(
        "{} bytes for {}; from byte {at}: {:?} for {:?}",
        got.len(),
        sent.len(),
        near(got),
        near(sent)
    ))
}

#[test]
fn random_cuts_lose_repeat_and_reorder_nothing() -> TestResult {
    let seed = setting("YEBISU_ET_CUTS_SEED", 20_261_224)?;
    let run = Duration::from_secs(setting("YEBISU_ET_CUTS_SECONDS", 12)?);
    let mut random = Random::new(seed);
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open(&served, timing())?;
    let core = CoreThread::start(stream, handle.clone())?;
    let (mut keys, mut output) = (Vec::new(), Vec::new());
    let (mut silent_until, mut stalled_until) = (None, None);
    let start = Instant::now();
    let mut step = 0_u64;
    while start.elapsed() < run {
        step += 1;
        match random.below(100) {
            0..=49 => {
                let key = format!("k{step} ").into_bytes();
                keys.extend_from_slice(&key);
                core.send(key)?;
            }
            50..=54 => {
                let paste = format!("p{step} ")
                    .into_bytes()
                    .repeat(random.length(3_000));
                keys.extend_from_slice(&paste);
                core.send(paste)?;
            }
            55..=84 => {
                let line = format!("o{step} ").into_bytes().repeat(random.length(60));
                output.extend_from_slice(&line);
                served.lock()?.send_stdout(&line)?;
            }
            85..=88 => served.control.cut.store(true, Ordering::SeqCst),
            89..=92 => served.control.tear.store(true, Ordering::SeqCst),
            93..=94 => {
                served.control.stall.store(true, Ordering::SeqCst);
                silent_until = Some(Instant::now() + random.millis(600));
            }
            95 => {
                core.stalled.store(true, Ordering::SeqCst);
                stalled_until = Some(Instant::now() + random.millis(200));
            }
            96 => {
                handle.check_now();
            }
            97 => drop(handle.lively()),
            _ => {}
        }
        if silent_until.is_some_and(|until| Instant::now() >= until) {
            served.control.stall.store(false, Ordering::SeqCst);
            silent_until = None;
        }
        if stalled_until.is_some_and(|until| Instant::now() >= until) {
            core.stalled.store(false, Ordering::SeqCst);
            stalled_until = None;
        }
        thread::sleep(random.millis(12));
    }
    served.control.stall.store(false, Ordering::SeqCst);
    core.stalled.store(false, Ordering::SeqCst);
    let settled = Instant::now();
    eventually(|| {
        core.failed().is_some()
            || (core.output_len() >= output.len()
                && served
                    .lock()
                    .is_ok_and(|fake| fake.input.len() >= keys.len()))
    });
    println!(
        "seed {seed}: {step} steps, {} losses, {} key bytes, {} output bytes, settled in {:?}",
        handle.losses(),
        keys.len(),
        output.len(),
        settled.elapsed()
    );
    assert_eq!(core.failed(), None, "seed {seed}");
    assert_eq!(difference(&core.output(), &output), None, "seed {seed}");
    assert_eq!(
        difference(&served.lock()?.input, &keys),
        None,
        "seed {seed}"
    );
    assert!(
        settled.elapsed() < Duration::from_secs(4),
        "seed {seed}: something waited for a clock"
    );
    assert!(handle.losses() >= 10, "seed {seed}: a quiet run");
    assert!(eventually(|| handle.status() == Status::Connected));
    Ok(())
}
