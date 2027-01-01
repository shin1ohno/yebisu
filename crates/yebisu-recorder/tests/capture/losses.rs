//! Losses that no overlap shows, by programs that draw in other ways than line
//! after line. Each of these was once recorded as complete.

use crate::{
    host::{Client, Host, Plan, Print, binary, until},
    oracle::{Verdict, judge},
    recorder::{Inside, Outside},
    tape::Tape,
};
use serde_json::json;
use std::{thread, time::Duration};
use yebisu_recall::model::{Event, GapCause};

fn pause(milliseconds: u64) {
    thread::sleep(Duration::from_millis(milliseconds));
}

/// Every missing line has a gap that says so.
fn declared(name: &str, tape: &Tape, print: &Print) -> Verdict {
    let verdict = judge(tape, print);
    println!("{name}: {verdict} {:?}", tape.gaps());
    assert_eq!(verdict.undeclared, 0, "{name}: {verdict}");
    verdict
}

/// Rows of a thousand bytes fill the tail that a restarting core gets back
/// before they push its last screen out of the history: the overlap is there,
/// and a hole behind it.
#[test]
fn a_hole_in_the_cores_own_history_is_declared() {
    let Some(binary) = binary() else { return };
    let mut lost = 0;
    for _ in 0..3 {
        let host = Host::start(binary.clone());
        let recorder = Inside::start(&host);
        let mut client = Client::new(&host);
        let plan = Plan {
            count: 60_000,
            lines: 20,
            pause: 0,
            linger: 60,
            style: "rich",
            ..Plan::default()
        };
        let print = host.print(&mut client, &plan);
        print.go();
        pause(400);
        host.hc(&["server", "restart"]);
        until("the lines", 60, || print.is_done());
        pause(1500);
        let tape = Tape::of(&recorder.stop(), &print.address);
        lost += declared("rich rows across a restart", &tape, &print).lost;
        assert!(
            tape.holes()
                .iter()
                .any(|gap| gap.cause == GapCause::CoreRestarted)
        );
    }
    println!("lost in three rounds: {lost}");
}

/// Holds the recorder up while a new terminal prints all it has.
fn unseen(plan: &Plan, wait: u64) -> Option<(Host, Tape, Print)> {
    let host = Host::start(binary()?);
    let recorder = Outside::start(&host);
    let mut client = Client::new(&host);
    recorder.signal("-STOP");
    let print = host.print(&mut client, plan);
    print.go();
    until("the lines", 60, || print.is_done());
    recorder.signal("-CONT");
    until("the recording", 20, || {
        let tape = Tape::find(&recorder.tapes, &print.address);
        tape.is_some_and(|tape| !tape.paints().is_empty())
    });
    pause(wait);
    let tape = Tape::of(&recorder.tapes, &print.address);
    recorder.kill();
    Some((host, tape, print))
}

#[test]
fn what_a_new_terminal_showed_before_it_was_attached_is_declared() {
    // Coloured rows of which the core keeps fewer than of plain ones, a first
    // paint above 4 MiB, which never comes, and frames that were wiped.
    for (name, style, count, lines) in [
        ("coloured rows", "cells", 6000, 20),
        ("a paint too large", "cells", 1800, 20),
        ("wiped frames", "frames", 1000, 50),
    ] {
        let plan = Plan {
            count,
            lines,
            pause: 1,
            linger: 60,
            style,
            ..Plan::default()
        };
        let Some((_host, tape, print)) = unseen(&plan, 1000) else {
            return;
        };
        let verdict = declared(name, &tape, &print);
        assert!(verdict.lost > 0 && verdict.late > 0, "{name}");
    }
}

/// Stops the recorder, lets the program print, and starts another one.
fn replaced(plan: &Plan) -> Option<(Host, Tape, Print)> {
    let host = Host::start(binary()?);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let print = host.print(&mut client, plan);
    pause(800);
    recorder.stop();
    print.go();
    until("the lines", 60, || print.is_done());
    pause(300);
    let recorder = Inside::start(&host);
    pause(1000);
    let tape = Tape::of(&recorder.stop(), &print.address);
    Some((host, tape, print))
}

#[test]
fn a_screen_that_looks_the_same_after_a_recorder_was_away_is_no_proof() {
    for (name, style, count) in [
        ("a blank screen", "plain", 50_000),
        ("frames", "frames", 1000),
    ] {
        let plan = Plan {
            count,
            lines: 50,
            pause: 1,
            linger: 60,
            style,
            ..Plan::default()
        };
        let Some((_host, tape, print)) = replaced(&plan) else {
            return;
        };
        let verdict = declared(name, &tape, &print);
        assert!(verdict.lost > 0 && verdict.holes > 0, "{name}");
    }
}

/// The one thing that can be proven: nobody wrote to the terminal meanwhile.
#[test]
fn an_idle_terminal_is_known_to_have_missed_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let eager = || {
        Inside::with(&host, |options| {
            options.compare_every = Duration::from_secs(17)
        })
    };
    let recorder = eager();
    let mut client = Client::new(&host);
    let line = "for i in 1 2 3 4 5 6; do echo \"$i of the lines an idle shell shows\"; done; \
        printf '$ '; sleep 1000";
    let address = client.run(&["sh".into(), "-c".into(), line.into()], &json!({}));
    // The kernel notes writes in steps of eight seconds, and the last one has to lie
    // some steps before the moment until which the recorder has heard the terminal.
    const STEP: u64 = 8000;
    until("the comparison and three steps", 90, || {
        let Some(tape) = Tape::find(&recorder.tapes, &address) else {
            return false;
        };
        let printed = tape
            .entries
            .iter()
            .rev()
            .find_map(|entry| match entry.event {
                Event::Output(_) | Event::Paint { .. } => Some(entry.at.0 / STEP),
                _ => None,
            });
        let last = tape.entries.last().map(|entry| &entry.event);
        matches!(last, Some(Event::Compared { rows: 1.., .. }))
            && printed.is_some_and(|step| tape.heard / STEP > step + 2)
    });
    recorder.stop();
    pause(500);
    let recorder = eager();
    pause(500);
    host.hc(&["server", "restart"]);
    pause(1000);
    let tape = Tape::of(&recorder.stop(), &address);
    println!("idle: {:?}", tape.gaps());
    let gaps = tape.gaps();
    let found: Vec<_> = gaps[gaps.len() - 2..]
        .iter()
        .map(|gap| (gap.cause, gap.lines))
        .collect();
    let expected = [GapCause::RecorderDown, GapCause::CoreRestarted].map(|cause| (cause, Some(0)));
    if cfg!(target_os = "linux") {
        assert_eq!(found, expected);
    }
}
