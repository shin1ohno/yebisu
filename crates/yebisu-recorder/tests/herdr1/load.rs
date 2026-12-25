//! What recording costs, measured on an otherwise idle host:
//! `cargo test --test herdr1 load -- --ignored --nocapture`.

use crate::{
    replay::Memory,
    server::{Server, cpu, sleep},
    stop, watch,
};
use std::{path::Path, time::Instant};

const PANES: usize = 20;

/// Percent of one processor that server and this process take for a while.
fn measure(server: &Server, seconds: u64) -> (f64, f64) {
    let own = Path::new("/proc/self/stat");
    let (server_before, own_before, started) = (server.cpu(), cpu(own), Instant::now());
    sleep(seconds * 1000);
    let elapsed = started.elapsed().as_secs_f64() / 100.0;
    (
        (server.cpu() - server_before) / elapsed,
        (cpu(own) - own_before) / elapsed,
    )
}

fn memory_of_this_process() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmRSS"));
    line.unwrap_or("").to_owned()
}

#[test]
#[ignore = "a measurement that wants an idle host"]
fn load_of_twenty_panes() {
    let Some(server) = Server::start() else {
        return;
    };
    let panes: Vec<String> = (0..PANES)
        .map(|at| server.pane(&format!("w{at}")))
        .collect();
    let (quiet, _) = measure(&server, 8);
    let memory = Memory::default();
    let running = watch(&server, &memory);
    sleep(12_000);
    let (watched, own) = measure(&server, 8);
    eprintln!("idle panes: server {quiet:.1}% alone, {watched:.1}% recorded; recorder {own:.1}%");
    stop(running);

    for (at, pane) in panes.iter().enumerate() {
        let out = server.path(&format!("load{at}.txt"));
        server.run(pane, &format!("bursts w{at} 60 {} 2", out.display()));
    }
    sleep(3000);
    let (alone, _) = measure(&server, 12);
    let memory = Memory::default();
    let running = watch(&server, &memory);
    sleep(3000);
    let events = || {
        memory
            .lock()
            .terminals
            .values()
            .map(Vec::len)
            .sum::<usize>()
    };
    let before = events();
    let (recorded, own) = measure(&server, 12);
    let rate = (events() - before) as f64 / 12.0 / PANES as f64;
    eprintln!(
        "busy panes: server {alone:.1}% alone, {recorded:.1}% recorded; recorder {own:.1}%; \
         {rate:.1} events per pane and second; {}",
        memory_of_this_process()
    );
    stop(running);
}
