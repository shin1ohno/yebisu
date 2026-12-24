//! What an idle stream costs: how often its two threads wake, and that a
//! wait it cannot act on is not a spin. Counted by Linux per thread, in
//! /proc, so the file is empty elsewhere. The tests run one at a time,
//! because they find their threads by name.
#![cfg(target_os = "linux")]

#[path = "support/fake_server.rs"]
mod fake_server;
#[path = "support/streams.rs"]
mod streams;

use std::fs;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use fake_server::{FakeServer, serve};
use streams::{CoreThread, TestResult, eventually, open, overfill};
use yebisu_et::session::{Status, Timing};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// How often the thread `name` has gone to sleep, and its processor time in
/// clock ticks of 10 ms.
fn cost(name: &str) -> Result<(u64, u64), Box<dyn std::error::Error>> {
    for task in fs::read_dir("/proc/self/task")? {
        let task = task?.path();
        if fs::read_to_string(task.join("comm"))?.trim_end() != name {
            continue;
        }
        let sleeps = fs::read_to_string(task.join("status"))?
            .lines()
            .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))
            .ok_or("no count of context switches")?
            .trim()
            .parse()?;
        // Fields 14 and 15, after a name that holds no space.
        let ticks = fs::read_to_string(task.join("stat"))?
            .split_whitespace()
            .skip(13)
            .take(2)
            .map(str::parse::<u64>)
            .sum::<Result<_, _>>()?;
        return Ok((sleeps, ticks));
    }
    Err(format!("no thread {name}").into())
}

/// With a caller that nudges, and the production clocks, both threads
/// together wake less than twice a second.
#[test]
fn an_idle_stream_hardly_wakes() -> TestResult {
    const SECONDS: u64 = 10;
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open(&served, Timing::default())?;
    let core = CoreThread::start(stream, handle.clone())?;
    core.send(b"k".to_vec())?;
    assert!(eventually(|| served
        .lock()
        .is_ok_and(|fake| fake.input == b"k")));
    thread::sleep(Duration::from_millis(100));
    let (worker, _) = cost("yebisu-et")?;
    let (reader, _) = cost("herdr-core")?;
    thread::sleep(Duration::from_secs(SECONDS));
    let worker = cost("yebisu-et")?.0 - worker;
    let reader = cost("herdr-core")?.0 - reader;
    println!("in {SECONDS} s idle: yebisu-et woke {worker} times, herdr-core {reader}");
    assert!(worker + reader < 2 * SECONDS, "{worker} and {reader}");
    assert_eq!(handle.losses(), 0);
    Ok(())
}

/// The output is full, its reader is away, and etserver closes the
/// connection. The worker can do nothing about it until there is room, and
/// poll(2) would report the closed socket again at once each time.
#[test]
fn a_full_output_leaves_a_closed_socket_alone() -> TestResult {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let served = serve(FakeServer::new()?)?;
    let (stream, handle) = open(&served, Timing::default())?;
    let total = overfill(&served, &handle)?;
    served.control.cut.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(200));
    let (sleeps, ticks) = cost("yebisu-et")?;
    thread::sleep(Duration::from_secs(2));
    let (sleeps_after, ticks_after) = cost("yebisu-et")?;
    println!(
        "in 2 s with a full output: {} wakeups, {} ticks",
        sleeps_after - sleeps,
        ticks_after - ticks
    );
    assert!(sleeps_after - sleeps < 4);
    assert!(ticks_after - ticks < 20);
    assert_eq!(
        handle.losses(),
        0,
        "the socket was read with the output full"
    );
    // Once it is read, the loss is noticed and the rest comes over the next
    // connection.
    let core = CoreThread::start(stream, handle.clone())?;
    assert!(eventually(|| core.output_len() == total));
    assert!(eventually(|| handle.losses() == 1));
    assert!(eventually(|| handle.status() == Status::Connected));
    Ok(())
}
