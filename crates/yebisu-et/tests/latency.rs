//! How long a key waits inside this crate before it is on the socket, and
//! how long output on the socket waits before Core's read returns it, over
//! localhost TCP with the production clocks. Run with `--nocapture` for the
//! numbers. The bound is on the median, well below one `Timing::poll` for
//! both directions, so that a slow machine does not fail it and a poll does.

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::thread;
use std::time::{Duration, Instant};

use fake_server::{FakeServer, serve};
use streams::{CoreThread, Random, TestResult, eventually, open};
use yebisu_et::session::Timing;

const ROUNDS: usize = 100;
/// Two waits of a 10 ms poll, as before the stream was event-driven, have a
/// median of 10 ms.
const MEDIAN: Duration = Duration::from_millis(4);

/// Prints how the `waits` are spread; returns their median.
fn median(name: &str, mut waits: Vec<Duration>) -> Result<Duration, &'static str> {
    waits.sort();
    let at = |percent: usize| waits.get((waits.len() - 1) * percent / 100).copied();
    let middle = at(50).ok_or("nothing was measured")?;
    let mean = waits.iter().sum::<Duration>() / u32::try_from(waits.len()).unwrap_or(1);
    println!(
        "{name}: n={} mean={mean:.0?} p50={middle:.0?} p95={:.0?} max={:.0?}",
        waits.len(),
        at(95).unwrap_or_default(),
        at(100).unwrap_or_default(),
    );
    Ok(middle)
}

#[test]
fn keys_and_output_cross_the_client_at_once() -> TestResult {
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open(&served, Timing::default())?;
    let core = CoreThread::start(stream, handle)?;
    let mut random = Random::new(7);
    // Not in step with any clock of either side.
    let mut pause = || thread::sleep(Duration::from_micros(8_000 + random.below(13_000)));

    let mut keys = Vec::new();
    for round in 0..ROUNDS {
        pause();
        let start = Instant::now();
        core.send(b"k".to_vec())?;
        assert!(eventually(|| served
            .lock()
            .is_ok_and(|fake| fake.input.len() > round)));
        let arrived = *served.control.arrived.lock().map_err(|_| "poisoned")?;
        keys.push(arrived.ok_or("no arrival")?.duration_since(start));
    }

    let mut output = Vec::new();
    for round in 0..ROUNDS {
        pause();
        served.lock()?.send_stdout(b"o")?;
        assert!(eventually(|| core.output_len() > round));
        let wrote = *served.control.wrote.lock().map_err(|_| "poisoned")?;
        let read = core.last_read().ok_or("nothing was read")?;
        output.push(read.duration_since(wrote.ok_or("nothing was written")?));
    }

    let keys = median("key queued to socket", keys)?;
    let output = median("socket to read", output)?;
    assert!(keys < MEDIAN, "{keys:?}");
    assert!(output < MEDIAN, "{output:?}");
    Ok(())
}
