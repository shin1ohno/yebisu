//! Output that nobody read for a while: every line is there or declared.

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, until},
    oracle::{Verdict, is_exact, judge},
    recorder::{Inside, Outside, ended},
    tape::Tape,
};
use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use yebisu_recall::model::{Event, GapCause, Moment, PaintReason};

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(ok(since).as_millis()).unwrap_or(0)
}

fn report(name: &str, tape: &Tape, print: &Print) -> Verdict {
    let verdict = judge(tape, print);
    println!("{name}: {verdict} {:?}", tape.gaps());
    assert_eq!(verdict.undeclared, 0, "{name}: {verdict}");
    assert_eq!(
        (verdict.repeated, verdict.wrong),
        (0, 0),
        "{name}: {verdict}"
    );
    assert!(tape.ended, "{name} has not ended");
    verdict
}

#[test]
fn twenty_terminals_at_agent_rates_are_recorded_byte_for_byte() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 5_000,
        ..Plan::default()
    };
    let prints: Vec<_> = (0..20).map(|_| host.print(&mut client, &plan)).collect();
    prints.iter().for_each(Print::go);
    let tapes = recorder.finish(20);
    for print in &prints {
        let tape = Tape::of(&tapes, &print.address);
        let verdict = report("agent rate", &tape, print);
        assert_eq!((verdict.lost, verdict.holes, verdict.covered), (0, 0, 0));
        assert!(is_exact(&tape, print));
    }
}

#[test]
fn a_program_printing_flat_out_is_recorded_byte_for_byte() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 820_000,
        lines: 1000,
        pause: 0,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("flat out", &tape, &print);
    assert_eq!((verdict.lost, verdict.holes), (0, 0));
    assert!(is_exact(&tape, &print));
}

#[test]
fn a_clock_that_is_set_back_is_noted_once() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let behind = Arc::new(AtomicU64::new(0));
    let clock = behind.clone();
    let recorder = Inside::with(&host, |options| {
        options.clock = Arc::new(move || Moment(now() - clock.load(Ordering::Relaxed)));
    });
    let mut client = Client::new(&host);
    let print = host.print(&mut client, &Plan::default());
    print.go();
    until("some output", 20, || print.printed() > 20_000);
    behind.store(3_600_000, Ordering::Relaxed);
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let clocks = tape.entries.iter().filter_map(|entry| match entry.event {
        Event::Clock(wall) => Some(entry.at.since(wall)),
        _ => None,
    });
    let clocks: Vec<_> = clocks.collect();
    println!("set back by {clocks:?} ms");
    assert!(clocks.len() == 1 && clocks[0].abs_diff(3_600_000) < 1000);
    // The sink has checked that no moment stepped back.
    assert_eq!(report("clock set back", &tape, &print).lost, 0);
}

/// Lets a program print at 640 KB/s and disturbs it in the middle.
fn disturbed(host: &Host, client: &mut Client, disturb: impl FnOnce(&Print)) -> Print {
    let plan = Plan {
        count: 60_000,
        lines: 100,
        pause: 10,
        ..Plan::default()
    };
    let print = host.print(client, &plan);
    print.go();
    until("some output", 20, || print.printed() > 1_000_000);
    disturb(&print);
    print
}

#[test]
fn a_core_that_restarts_costs_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let print = disturbed(&host, &mut client, |_| {
        host.hc(&["server", "restart"]);
    });
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("core restart", &tape, &print);
    let gaps = tape.gaps();
    assert_eq!((gaps.len(), gaps[0].cause), (1, GapCause::CoreRestarted));
    assert_eq!(
        tape.paints(),
        [PaintReason::Attached, PaintReason::AttachedAgain]
    );
    // 640 KB/s are ten lines a millisecond, and the core keeps 2800. On a busy
    // host a restart now and then takes three seconds, with a recorder or
    // without: the new core gives up because the old one still holds the lock.
    if gaps[0].to.since(gaps[0].from) < 250 {
        assert_eq!((verdict.lost, verdict.holes, verdict.covered), (0, 0, 1));
    }
}

#[test]
fn a_core_that_is_killed_costs_only_what_is_declared() {
    let Some(binary) = binary() else { return };
    for (name, pause) in [
        ("core killed at 64 KB/s", 16),
        ("core killed at 640 KB/s", 1),
    ] {
        let host = Host::start(binary.clone());
        let recorder = Inside::start(&host);
        let mut client = Client::new(&host);
        let status = ok(client.call("server.status", &serde_json::json!({})));
        let plan = Plan {
            count: if pause == 1 { 80_000 } else { 8_000 },
            pause,
            ..Plan::default()
        };
        let print = host.print(&mut client, &plan);
        print.go();
        until("some output", 20, || print.printed() > 100_000);
        let pid = status["pid"].to_string();
        assert!(ok(Command::new("kill").args(["-9", &pid]).status()).success());
        let tapes = recorder.finish(1);
        let tape = Tape::of(&tapes, &print.address);
        report(name, &tape, &print);
        assert_eq!(tape.gaps().len(), 1, "{name}");
    }
}

#[test]
fn a_sink_that_stalls_costs_nothing_while_the_queue_holds() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 820_000,
        lines: 1000,
        pause: 0,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    recorder.trouble.stall.store(5000, Ordering::Relaxed);
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("sink stalled 5 s", &tape, &print);
    assert_eq!((verdict.lost, verdict.holes), (0, 0));
}

#[test]
fn a_full_queue_is_declared() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::with(&host, |options| options.queue_bytes = 8 << 20);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 400_000,
        lines: 1000,
        pause: 0,
        linger: 4,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    recorder.trouble.stall.store(2000, Ordering::Relaxed);
    until("the program to end", 60, || client.ended(&print.address));
    let stats = recorder.stats();
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("queue full", &tape, &print);
    assert!(stats.dropped > 0 && verdict.lost > 0 && verdict.holes > 0);
}

#[test]
fn a_recorder_that_stops_reading_declares_what_the_core_dropped() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Outside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 820_000,
        lines: 1000,
        pause: 0,
        linger: 8,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    until("some output", 20, || print.printed() > 4_000_000);
    let stopped = now();
    recorder.signal("-STOP");
    thread::sleep(Duration::from_secs(5));
    recorder.signal("-CONT");
    ended(&recorder.tapes, 1);
    let tape = Tape::of(&recorder.tapes, &print.address);
    recorder.kill();
    let verdict = report("recorder stopped 5 s", &tape, &print);
    assert!(verdict.lost > 0 && verdict.holes > 0);
    let gaps = tape.gaps();
    assert!(gaps.iter().all(|gap| gap.cause == GapCause::FellBehind));
    // The lines were lost while it stood still, not when it came back.
    assert!(
        gaps[0].from.0 < stopped + 200 && gaps[0].to.0 > stopped + 4000,
        "{stopped}"
    );
}

#[test]
fn a_recorder_that_is_killed_goes_on_where_it_was() {
    let Some(binary) = binary() else { return };
    // At 64 KB/s the core's history reaches back almost three seconds.
    for (name, away, whole) in [("killed for 1 s", 1, true), ("killed for 6 s", 6, false)] {
        let host = Host::start(binary.clone());
        let recorder = Outside::start(&host);
        let mut client = Client::new(&host);
        let plan = Plan {
            count: 12_000,
            ..Plan::default()
        };
        let print = host.print(&mut client, &plan);
        let idle = client.run(
            &["sh".into(), "-c".into(), IDLE.into()],
            &serde_json::json!({}),
        );
        print.go();
        until("some output", 20, || print.printed() > 150_000);
        recorder.kill();
        thread::sleep(Duration::from_secs(away));
        let recorder = Outside::start(&host);
        ended(&recorder.tapes, 1);
        client
            .call("terminal.kill", &serde_json::json!({"terminal": idle}))
            .ok();
        ended(&recorder.tapes, 2);
        let tape = Tape::of(&recorder.tapes, &print.address);
        let quiet = Tape::of(&recorder.tapes, &idle);
        recorder.kill();
        let verdict = report(name, &tape, &print);
        assert_eq!(verdict.lost == 0 && verdict.holes == 0, whole, "{name}");
        assert_eq!(tape.gaps()[0].cause, GapCause::RecorderDown);
        // Nothing happened there, and the recording says so.
        assert_eq!(quiet.gaps().len(), 1);
        assert_eq!(quiet.holes(), [], "{name}: idle terminal");
    }
}

#[test]
fn a_recorder_that_is_replaced_costs_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let recorder = Inside::start(&host);
    let plan = Plan {
        count: 8_000,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    until("some output", 20, || print.printed() > 200_000);
    recorder.stop();
    let tapes = Inside::start(&host).finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("recorder replaced", &tape, &print);
    assert_eq!((verdict.lost, verdict.holes, verdict.covered), (0, 0, 1));
}

/// A shell at rest under some output.
const IDLE: &str = "for i in 1 2 3 4 5 6; do echo \"$i of the lines an idle shell shows\"; done; \
    printf '$ '; sleep 1000";

#[test]
fn a_program_that_ends_while_the_core_is_away_is_read_afterwards() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let status = ok(client.call("server.status", &serde_json::json!({})));
    let plan = Plan {
        count: 1_500,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    until("some output", 20, || print.printed() > 60_000);
    // It ends within the three seconds until the holder starts another core.
    let pid = status["pid"].to_string();
    assert!(ok(Command::new("kill").args(["-9", &pid]).status()).success());
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("ended while the core was away", &tape, &print);
    assert_eq!(verdict.lost, 0);
    assert_eq!(tape.end().map(|end| end.0), Some(Some(0)));
}

#[test]
fn a_sink_that_refuses_gets_the_rest_later() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 9_000,
        linger: 8,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    until("some output", 20, || print.printed() > 60_000);
    recorder.trouble.refuse.store(1, Ordering::Relaxed);
    thread::sleep(Duration::from_secs(1));
    recorder.trouble.refuse.store(0, Ordering::Relaxed);
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    report("disk full for 1 s", &tape, &print);
    assert_eq!(tape.gaps().len(), 1);
    assert_eq!(tape.gaps()[0].cause, GapCause::StorageFull);
}
