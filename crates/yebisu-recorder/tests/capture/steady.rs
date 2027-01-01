//! The recorder keeps its promises to every terminal while others make demands.

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, until},
    recorder::Inside,
    tape::Tape,
};
use std::{
    fs,
    process::{Child, Command},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::Event;

#[test]
fn twenty_terminals_that_never_rest_are_all_compared() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let every = Duration::from_secs(5);
    let recorder = Inside::with(&host, |options| options.compare_every = every);
    let mut client = Client::new(&host);
    // Half of them at 50 Hz, the others a line a millisecond.
    let print = |n: u32| {
        let plan = Plan {
            count: if n.is_multiple_of(2) { 3500 } else { 70_000 },
            lines: 1,
            pause: if n.is_multiple_of(2) { 20 } else { 1 },
            ..Plan::default()
        };
        host.print(&mut client, &plan)
    };
    let prints: Vec<_> = (0..20).map(print).collect();
    prints.iter().for_each(Print::go);
    let since = Instant::now();
    let tapes = &recorder.tapes;
    let is_compared = |print: &Print| {
        let tape = Tape::of(tapes, &print.address);
        let is_one = |event: &Event| matches!(event, Event::Compared { rows: 1.., .. });
        tape.entries.iter().any(|entry| is_one(&entry.event))
    };
    // Two intervals do on an idle host. One that is busy puts some off, and they print
    // for longer than this waits.
    until("every comparison", 60, || {
        // Reading the tapes is work as well.
        thread::sleep(Duration::from_millis(500));
        prints.iter().all(is_compared)
    });
    let stats = recorder.stats();
    println!("all compared after {:?}, {stats:?}", since.elapsed());
    assert!(!prints.iter().any(Print::is_done), "they rest");
    recorder.stop();
    assert_eq!(stats.differed, 0);
}

/// A session whose socket is there, and whose core takes nobody.
fn hang(host: &Host, name: &str, backlog: u32) -> Child {
    let state = host.path(&format!("state/herdr-core/{name}"));
    let socket = host.path(&format!("{name}.sock"));
    ok(fs::create_dir_all(&state));
    ok(fs::write(
        state.join("core.lock"),
        socket.display().to_string(),
    ));
    let code = "import socket,sys,time\n\
        s=socket.socket(socket.AF_UNIX);s.bind(sys.argv[1]);s.listen(int(sys.argv[2]))\n\
        c=socket.socket(socket.AF_UNIX);c.connect(sys.argv[1])\n\
        open(sys.argv[1]+'.up','w')\ntime.sleep(1000)";
    let arguments = [
        "-c",
        code,
        &socket.display().to_string(),
        &backlog.to_string(),
    ];
    let child = ok(Command::new("python3").args(arguments).spawn());
    let up = host.path(&format!("{name}.sock.up"));
    until("the listener", 10, || up.exists());
    child
}

#[test]
fn a_core_that_hangs_costs_the_others_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    // Both sort before the healthy one: a full queue, and one that takes the
    // connection and never answers.
    let mut hung = [hang(&host, "aa", 0), hang(&host, "ab", 100)];
    let since = Instant::now();
    let recorder = Inside::start(&host);
    println!(
        "connected beside two hung cores after {:?}",
        since.elapsed()
    );
    let mut client = Client::new(&host);
    let print = host.print(&mut client, &Plan::default());
    print.go();
    until("the lines", 20, || print.is_done());
    let (done, stopped) = mpsc::channel();
    let since = Instant::now();
    thread::spawn(move || {
        recorder.stop();
        let _ = done.send(());
    });
    let stopped = stopped.recv_timeout(Duration::from_secs(8));
    println!("stopped after {:?}", since.elapsed());
    for child in &mut hung {
        ok(child.kill());
        ok(child.wait());
    }
    assert!(stopped.is_ok(), "it waits for a core that hangs");
}
