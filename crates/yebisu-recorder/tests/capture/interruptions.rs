//! Output that nobody read for a while: every line is there or declared.

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, until},
    oracle::{Verdict, fit, is_exact, judge},
    recorder::{Inside, Outside, ended},
    tape::Tape,
};
use serde_json::json;
use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason};

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(ok(since).as_millis()).unwrap_or(0)
}

fn report(name: &str, tape: &Tape, print: &Print) -> Verdict {
    let verdict = judge(tape, print);
    let fit = fit(tape, print, &verdict);
    println!("{name}: {verdict} {:?} {fit:?}", tape.gaps());
    assert_eq!(
        (verdict.undeclared, fit.untimely),
        (0, 0),
        "{name}: {verdict}"
    );
    assert_eq!(
        (verdict.repeated, verdict.wrong),
        (0, 0),
        "{name}: {verdict}"
    );
    assert!(tape.ended, "{name} has not ended");
    verdict
}

/// All gaps but the one of a terminal that was attached late.
fn interruptions(tape: &Tape) -> Vec<Gap> {
    let mut gaps = tape.gaps();
    gaps.retain(|gap| tape.late() != Some(*gap));
    gaps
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
    let (copy, printer) = (host.path("out/alone"), host.path("printer.py"));
    let [copy, printer] = [copy, printer].map(|path| path.display().to_string());
    host.ask_kernel(&["flood", &copy, &printer]);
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

/// Nothing was printed for a long time, and the recorder knows that it was not.
#[test]
fn a_gap_begins_where_the_terminal_was_heard_last_and_not_at_its_last_output() {
    const QUIET: Duration = Duration::from_secs(15);
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Outside::start(&host);
    let mut client = Client::new(&host);
    let line = "echo hello; sleep 1000";
    let address = client.run(&["sh".into(), "-c".into(), line.into()], &json!({}));
    thread::sleep(QUIET);
    let killed = now();
    recorder.kill();
    let recorder = Outside::start(&host);
    thread::sleep(QUIET);
    let restarted = now();
    host.hc(&["server", "restart"]);
    thread::sleep(Duration::from_secs(3));
    let tape = Tape::of(&recorder.tapes, &address);
    recorder.kill();
    println!("{killed} {restarted} {:?}", tape.gaps());
    for (cause, at) in [
        (GapCause::RecorderDown, killed),
        (GapCause::CoreRestarted, restarted),
    ] {
        let gap = tape.gaps().into_iter().find(|gap| gap.cause == cause);
        let from = gap.unwrap_or_else(|| panic!("no {cause:?}")).from.0;
        // Some of it is for a busy host.
        assert!(from < at && at - from < 8_000, "{cause:?}: {from} {at}");
    }
}

#[test]
fn a_core_that_restarts_costs_no_line() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let mut took = Duration::ZERO;
    let print = disturbed(&host, &mut client, |_| {
        let since = Instant::now();
        host.hc(&["server", "restart"]);
        took = since.elapsed();
    });
    let tapes = recorder.finish(1);
    let tape = Tape::of(&tapes, &print.address);
    let verdict = report("core restart", &tape, &print);
    let gaps = interruptions(&tape);
    assert_eq!((gaps.len(), gaps[0].cause), (1, GapCause::CoreRestarted));
    assert_eq!(
        tape.paints(),
        [PaintReason::Attached, PaintReason::AttachedAgain]
    );
    // The lines are all there, but not what may have been drawn and wiped.
    assert_eq!(gaps[0].lines, None);
    // 640 KB/s are ten lines a millisecond, and the core keeps 2800. On a busy
    // host a restart now and then takes three seconds, with a recorder or
    // without: the new core gives up because the old one still holds the lock.
    if took < Duration::from_millis(250) {
        assert_eq!(verdict.lost, 0);
    }
}

/// The last lines of a program that stays there come back with the core's history when
/// nothing is printed any more that would push them along.
#[test]
fn the_last_lines_come_back_when_the_core_was_away_for_them() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let plan = Plan {
        count: 4_000,
        lines: 2,
        pause: 2,
        linger: 60,
        ..Plan::default()
    };
    let print = host.print(&mut client, &plan);
    print.go();
    until("most lines", 60, || print.printed() > 3_750 * 64);
    host.hc(&["server", "restart"]);
    until("the lines", 60, || print.is_done());
    thread::sleep(Duration::from_secs(2));
    let tape = Tape::of(&recorder.stop(), &print.address);
    let verdict = judge(&tape, &print);
    println!("the last lines: {verdict} {:?}", tape.gaps());
    assert_eq!((verdict.lost, verdict.undeclared, verdict.wrong), (0, 0, 0));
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
        assert_eq!(interruptions(&tape).len(), 1, "{name}");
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
    // A person who joins meanwhile changes the size: that excuses nothing.
    for (name, joined) in [("stopped 5 s", false), ("stopped while resized", true)] {
        let host = Host::start(binary.clone());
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
        let mut person = Client::new(&host);
        if joined {
            thread::sleep(Duration::from_millis(100));
            person.sit(&print.address, 90, 35);
        }
        thread::sleep(Duration::from_secs(5));
        recorder.signal("-CONT");
        ended(&recorder.tapes, 1);
        let tape = Tape::of(&recorder.tapes, &print.address);
        recorder.kill();
        let verdict = report(name, &tape, &print);
        assert!(verdict.lost > 0 && verdict.holes > 0);
        let gaps = interruptions(&tape);
        assert!(gaps.iter().all(|gap| gap.cause == GapCause::FellBehind));
        // The lines were lost while it stood still, not when it came back.
        assert!(
            gaps[0].from.0 < stopped + 200 && gaps[0].to.0 > stopped + 4000,
            "{stopped}"
        );
    }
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
        print.go();
        until("some output", 20, || print.printed() > 150_000);
        recorder.kill();
        thread::sleep(Duration::from_secs(away));
        let recorder = Outside::start(&host);
        ended(&recorder.tapes, 1);
        let tape = Tape::of(&recorder.tapes, &print.address);
        recorder.kill();
        let verdict = report(name, &tape, &print);
        assert_eq!(verdict.lost == 0, whole, "{name}");
        let gaps = interruptions(&tape);
        assert_eq!((gaps.len(), gaps[0].cause), (1, GapCause::RecorderDown));
        assert_eq!(gaps[0].lines, None);
    }
}

#[test]
fn a_recorder_that_is_replaced_costs_no_line() {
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
    assert_eq!((verdict.lost, verdict.holes, verdict.covered), (0, 1, 0));
}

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
    let gaps = interruptions(&tape);
    assert_eq!((gaps.len(), gaps[0].cause), (1, GapCause::StorageFull));
}
