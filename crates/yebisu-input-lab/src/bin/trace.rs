//! `cargo run --release -p yebisu-input-lab --bin trace -- [FILE]`
//!
//! Plays a trace copied from a device (docs/input-core.md, "What a device
//! reports") into this version of the core with made-up letters, prints what
//! went where, and names the first call after which a letter was not where
//! it belongs. Without FILE it reads the standard input. The exit code is 0
//! if every letter arrived, 1 if not, 2 if the text is no trace.
//!
//! `trace --past F15.2` plays the order of a past fault (past-faults.json)
//! in the lab and prints its trace, and what the lab says of it to the
//! standard error.
//!
//! `trace --runs ipad|fast|stall|mac|burst COUNT [SEED [STEPS]]` records random
//! runs of the lab and compares what the lab and the trace say of each. It
//! prints the first run of each kind in which they do not agree.
use std::{collections::BTreeMap, io::Read, process::ExitCode};

use yebisu_input::{Error, trace::Record};
use yebisu_input_lab::{
    trace::{Report, play, runs},
    uikit::Timing,
};

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0}")]
    NotRead(#[from] std::io::Error),
    #[error("{0}")]
    NoTrace(#[from] Error),
    #[error("past-faults.json has no order {0}")]
    NoOrder(String),
    #[error("a run is a timing and a count: --runs ipad 1000")]
    NoRuns,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["--past", name] => past(name),
        ["--runs", timing, count, ref more @ ..] => compare(timing, count, more),
        [file] => std::fs::read(file).map_err(Failure::from).and_then(judge),
        _ => {
            let mut text = Vec::new();
            // One byte too many is refused as too long.
            let limit = yebisu_input::trace::text::LONGEST as u64 + 1;
            let read = std::io::stdin().take(limit).read_to_end(&mut text);
            read.map_err(Failure::from).and_then(|_| judge(text))
        }
    };
    done.unwrap_or_else(|failure| {
        eprintln!("{failure}");
        ExitCode::from(2)
    })
}

fn judge(text: Vec<u8>) -> Result<ExitCode, Failure> {
    // What is not ASCII is no word of a trace.
    let record: Record = String::from_utf8_lossy(&text).parse()?;
    for (what, count) in record.counts.iter().filter(|(_, count)| *count > 0) {
        println!("{count:>6} {}", what.code());
    }
    let report = play(&record);
    for line in &report.lines {
        println!("{line}");
    }
    Ok(say(&report))
}

fn say(report: &Report) -> ExitCode {
    if let Some(call) = report.parted {
        println!("PARTED at call {call}: this core did something else than the one on the device");
    }
    if let Some(call) = report.gap {
        println!("ENDS at call {call}: the entries behind it did not fit the trace");
    }
    if let Some(call) = report.restless {
        println!("NEVER QUIET from call {call}: the core asks for the block again and again");
    }
    for waits in &report.waiting {
        println!("ON ITS WAY at the end: {waits}");
    }
    let Some(wrong) = &report.wrong else {
        let until = report.parted.map(|call| format!(" up to call {call}"));
        let until = until.unwrap_or_default();
        println!("RIGHT{until}: every letter arrived once, where it was typed, in order");
        return ExitCode::SUCCESS;
    };
    println!("WRONG after call {}: {wrong}", wrong.call);
    ExitCode::FAILURE
}

fn past(name: &str) -> Result<ExitCode, Failure> {
    let run = runs::past(name).ok_or_else(|| Failure::NoOrder(name.into()))?;
    let record = runs::record(&run);
    print!("{record}");
    match run.fault {
        Some(fault) => {
            let calls = record.entries.len();
            eprintln!("the lab: {} within {calls} calls", fault.name());
            Ok(ExitCode::FAILURE)
        }
        None => {
            eprintln!("the lab: right");
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn compare(timing: &str, count: &str, more: &[&str]) -> Result<ExitCode, Failure> {
    let timing = match timing {
        "ipad" => Timing::Pad,
        "fast" => Timing::Fast,
        "stall" => Timing::Stalled,
        "mac" => Timing::Queued,
        "burst" => Timing::Announced,
        _ => return Err(Failure::NoRuns),
    };
    let number = |text: &str| text.parse::<usize>().map_err(|_| Failure::NoRuns);
    let count = number(count)?;
    let first = more.first().map_or(Ok(0), |text| number(text))?;
    let steps = more.get(1).map_or(Ok(40), |text| number(text))?;
    let mut tally = BTreeMap::<String, usize>::new();
    for seed in first..first + count {
        let run = runs::random(seed as u64, timing, steps);
        // As a person pastes it.
        let record: Record = runs::record(&run).to_string().parse()?;
        let report = play(&record);
        let lab = run.fault.map_or("right", |fault| fault.name());
        let trace = report.wrong.as_ref();
        let parted = if report.parted.is_some() {
            ", parted"
        } else {
            ""
        };
        let says = trace.map_or("right".into(), |wrong| format!("{:?}", wrong.fault));
        let verdict = format!("lab {lab}, trace {}{parted}", says.to_lowercase());
        let agree = run.fault.is_some() == trace.is_some() && parted.is_empty();
        if !agree && !tally.contains_key(&verdict) {
            println!("seed {seed}: {verdict}\n{:?}\n{record}", run.steps);
            say(&report);
        }
        *tally.entry(verdict).or_default() += 1;
    }
    for (verdict, count) in tally {
        println!("{count:>7} {verdict}");
    }
    Ok(ExitCode::SUCCESS)
}
