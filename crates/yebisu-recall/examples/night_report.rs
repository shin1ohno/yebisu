//! Prints the report of a night that tests/night/night.py recorded:
//!
//! ```text
//! cargo run --release -p yebisu-recall --example night_report -- FOLDER [--json] [--offset MINUTES]
//! ```

#[path = "../tests/report/tapes.rs"]
mod tapes;

use std::{fs, path::Path, process::ExitCode, time::Instant};
use tapes::Tapes;
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    report::{self, Report, plain},
};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        let at = arguments.iter().position(|word| word == name)?;
        arguments.get(at + 1)
    };
    let Some(folder) = arguments.first() else {
        eprintln!("usage: night_report FOLDER [--json] [--offset MINUTES] [--from MS] [--to MS]");
        return ExitCode::FAILURE;
    };
    let moment = |name| value(name).and_then(|ms| ms.parse().ok()).map(Moment);
    let offset = value("--offset").and_then(|m| m.parse().ok()).unwrap_or(0);
    match night(Path::new(folder), moment("--from"), moment("--to")) {
        Ok(report) if arguments.iter().any(|word| word == "--json") => {
            println!("{}", serde_json::to_string(&report).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Ok(report) => {
            print!("{}", plain::render(&report, offset));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn night(
    folder: &Path,
    from: Option<Moment>,
    to: Option<Moment>,
) -> Result<Report, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        let Some(address) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".events"))
        else {
            continue;
        };
        let uid = TerminalUid::new(HostId([0; 16]), "generated", address, Moment(0));
        found.extend(Tapes::decode("generated", uid, &fs::read(&path)?)?);
    }
    found.sort_by_key(|tape| tape.known.record.created);
    let times = || {
        found
            .iter()
            .flat_map(|tape| &tape.entries)
            .map(|entry| entry.at)
    };
    let from = from.or(times().min()).unwrap_or_default();
    let to = to.or(times().max()).unwrap_or_default();
    let entries: usize = found.iter().map(|tape| tape.entries.len()).sum();
    let mut tapes = Tapes::new(found);
    let began = Instant::now();
    let report = report::night(&mut tapes, from, to)?;
    let took = began.elapsed();
    eprintln!(
        "{entries} entries, {} rows, {} bytes of JSON in {took:.2?} ({:.2?} extracting lines, {:.2?} drawing {} screens)",
        report.rows.len(),
        serde_json::to_vec(&report)?.len(),
        tapes.reading.get(),
        tapes.drawing.get(),
        tapes.screens.get(),
    );
    Ok(report)
}
