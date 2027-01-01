//! Faults at random, for as long as one likes. Not run by default:
//! `YEBISU_TEST_SECONDS=600 YEBISU_TEST_SEED=7 cargo test -p yebisu-recorder
//! --test capture -- --ignored --nocapture faults_at_random`

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, until},
    oracle::{fit, judge},
    recorder::Outside,
    tape::Tape,
};
use serde_json::json;
use std::{
    env, fs,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::GapCause;

/// Numbers that look random and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        // Knuth's constants; the high bits are the good ones.
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

fn number(name: &str, default: u64) -> u64 {
    let given = env::var(name).ok().and_then(|text| text.parse().ok());
    given.unwrap_or(default)
}

/// Says all there is to know of a recording that does not come to its end.
fn failed(client: &mut Client, recorder: &Outside, print: &Print) {
    println!(
        "{} has no end: {}",
        print.address,
        client.terminal(&print.address)
    );
    let Some(tape) = Tape::find(&recorder.tapes, &print.address) else {
        println!("  it is not recorded at all");
        return;
    };
    println!("  {:?}", tape.gaps());
    for entry in tape.entries.iter().rev().take(6) {
        let event = format!("{:?}", entry.event);
        println!("  {} {} {:.200}", entry.at.0, entry.seq, event);
    }
}

/// Leaves what was printed and what was recorded in `YEBISU_TEST_KEEP`.
fn keep(recorder: &Outside, print: &Print) {
    let Some(to) = env::var_os("YEBISU_TEST_KEEP").map(PathBuf::from) else {
        return;
    };
    ok(fs::create_dir_all(&to));
    ok(fs::copy(
        &print.copy,
        to.join(format!("{}.copy", print.address)),
    ));
    for entry in ok(fs::read_dir(&recorder.tapes)).flatten() {
        let path = entry.path();
        let is_tape = path.extension().is_some_and(|kind| kind == "tape");
        let is_it = |tape: Tape| tape.record().is_some_and(|r| r.address == print.address);
        if is_tape && is_it(Tape::read(&path)) {
            ok(fs::copy(&path, to.join(format!("{}.tape", print.address))));
        }
    }
}

#[test]
#[ignore = "takes minutes"]
fn faults_at_random() {
    let Some(binary) = binary() else { return };
    let (seconds, seed) = (
        number("YEBISU_TEST_SECONDS", 120),
        number("YEBISU_TEST_SEED", 1),
    );
    println!("seed {seed}, {seconds} s");
    let mut dice = Dice(seed);
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let mut recorder = Outside::eager(&host);
    let mut prints: Vec<Print> = Vec::new();
    let since = Instant::now();
    let mut faults = Vec::new();
    while since.elapsed().as_secs() < seconds {
        // Eight programs at 30 KB/s to 3 MB/s, each for some seconds.
        while prints
            .iter()
            .filter(|print| !client.ended(&print.address))
            .count()
            < 8
        {
            // Half of them do more than to append plain lines, and each of theirs
            // costs ten or sixty times as much.
            let style = ["plain", "plain", "plain", "rich", "cells", "frames"]
                [usize::try_from(dice.roll(6)).unwrap_or(0)];
            let (most, writes) = if style == "plain" {
                (400, 900)
            } else {
                (10, 300)
            };
            let lines = 1 + u32::try_from(dice.roll(most)).unwrap_or(1);
            let pause = 5 + u32::try_from(dice.roll(20)).unwrap_or(1);
            let plan = Plan {
                count: lines * (100 + u32::try_from(dice.roll(writes)).unwrap_or(1)),
                width: 30 + u32::try_from(dice.roll(170)).unwrap_or(1),
                lines,
                pause,
                linger: u32::try_from(dice.roll(3)).unwrap_or(0),
                winch: false,
                style,
            };
            let print = host.print(&mut client, &plan);
            print.go();
            prints.push(print);
        }
        thread::sleep(Duration::from_millis(dice.roll(4000)));
        let fault = dice.roll(6);
        faults.push(fault);
        match fault {
            0 | 1 => {
                host.hc(&["server", "restart"]);
            }
            2 => {
                let status = ok(client.call("server.status", &json!({})));
                let pid = status["pid"].to_string();
                assert!(ok(Command::new("kill").args(["-9", &pid]).status()).success());
                // It takes a moment to die, and answers until then.
                until("the core to die", 5, || Client::try_new(&host).is_none());
            }
            3 => {
                recorder.kill();
                thread::sleep(Duration::from_millis(dice.roll(1500)));
                recorder = Outside::eager(&host);
            }
            4 => {
                recorder.signal("-STOP");
                thread::sleep(Duration::from_millis(dice.roll(2000)));
                recorder.signal("-CONT");
            }
            _ => {}
        }
        if fault < 3 {
            let gone = Instant::now();
            until("another core", 30, || {
                if gone.elapsed().as_secs() >= 6 {
                    // A holder gives up on a core that crashes too often.
                    host.hc(&["server", "start"]);
                }
                match Client::try_new(&host) {
                    Some(new) => {
                        client = new;
                        true
                    }
                    None => false,
                }
            });
        }
    }
    until("the programs to end", 120, || {
        prints.iter().all(|print| client.ended(&print.address))
    });
    let open = || {
        let is_open = |print: &&Print| {
            let tape = Tape::find(&recorder.tapes, &print.address);
            tape.is_none_or(|tape| !tape.ended)
        };
        prints.iter().filter(is_open).collect::<Vec<_>>()
    };
    let since = Instant::now();
    while !open().is_empty() && since.elapsed().as_secs() < 90 {
        thread::sleep(Duration::from_secs(1));
    }
    for print in open() {
        failed(&mut client, &recorder, print);
    }
    let mut total = [0; 8];
    let mut causes = std::collections::BTreeMap::<GapCause, (usize, usize)>::new();
    let mut faulty = open().len();
    let (mut before, mut after, mut needless_ms) = (Vec::new(), Vec::new(), Vec::new());
    let mut off = 0;
    for print in &prints {
        let tape = Tape::of(&recorder.tapes, &print.address);
        let v = judge(&tape, print);
        for gap in tape.gaps() {
            let count = causes.entry(gap.cause).or_default();
            if gap.lines == Some(0) {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
        }
        let fit = fit(&tape, print, &v);
        off = off.max(fit.off);
        if (v.undeclared, v.repeated, v.wrong, fit.untimely) != (0, 0, 0, 0) {
            faulty += 1;
            println!(
                "{}: {v}, {} outside of the gaps by {} ms {:?} {:?}",
                print.address,
                fit.untimely,
                fit.off,
                tape.gaps(),
                tape.paints()
            );
            keep(&recorder, print);
        }
        before.extend(fit.before);
        after.extend(fit.after);
        needless_ms.extend(fit.needless);
        let needless = usize::from(v.lost == 0 && v.holes > 0);
        let counts = [
            v.printed,
            v.lost,
            v.undeclared,
            v.repeated,
            v.wrong,
            v.covered,
            needless,
            v.late,
        ];
        total
            .iter_mut()
            .zip(counts)
            .for_each(|(sum, count)| *sum += count);
    }
    recorder.kill();
    let [
        printed,
        lost,
        undeclared,
        repeated,
        wrong,
        covered,
        needless,
        late,
    ] = total;
    println!(
        "{} terminals, {} faults, {printed} lines: lost {lost}, undeclared {undeclared}, repeated \
         {repeated}, wrong {wrong}; {covered} interruptions without a loss, {needless} terminals \
         with an open gap though nothing was lost, {late} attached late",
        prints.len(),
        faults.len(),
    );
    println!("gaps by cause (covered, open): {causes:?}");
    println!("a loss is off by {off} ms at most; open gaps, in ms:");
    for (name, mut times) in [
        ("from the start to the first loss", before),
        ("from the last loss to the end", after),
        ("those without a loss", needless_ms),
    ] {
        times.sort_unstable();
        let at = |part: usize| times.get(times.len() * part / 100).or(times.last());
        let of = [at(50), at(90), times.last()].map(|ms| ms.copied().unwrap_or(0));
        println!(
            "  {name}: {} gaps, median, 90% and most {of:?}",
            times.len()
        );
    }
    assert_eq!(faulty, 0);
}
