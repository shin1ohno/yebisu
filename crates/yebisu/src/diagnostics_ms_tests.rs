//! M0: every line has `ms`, the milliseconds since the process's first line
//! on the monotonic clock, beside the three fields it always had and no
//! other. NC: `WallClockMs` writes wall-clock milliseconds, and the row fails.
use super::{LOG_LOCATION, Writer};
use crate::hosts::mutants::{self, Mutant};
use std::{path::PathBuf, time::Duration};

type Row = Result<(), String>;

/// A day: far longer than a test process lives, far shorter than any
/// wall-clock reading in milliseconds.
const DAY_MS: u64 = 86_400_000;
/// The pause between the two lines the row writes.
const PAUSE_MS: u64 = 30;

/// Writes two lines `PAUSE_MS` apart and reads their fields back.
fn lines_carry_process_ms(name: &str) -> Row {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/log-tests")
        .join(format!("ms-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let path = directory.join(LOG_LOCATION.trim());
    let mut writer = Writer::open(&path).map_err(|e| e.to_string())?;
    writer.line("startup").map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(PAUSE_MS));
    writer.line("connected").map_err(|e| e.to_string())?;
    drop(writer);
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string());
    let _ = std::fs::remove_dir_all(&directory);
    let mut seen = Vec::new();
    for line in content?.lines() {
        let value: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let mut keys = value
            .as_object()
            .map(|object| object.keys().map(String::as_str).collect::<Vec<_>>())
            .unwrap_or_default();
        keys.sort_unstable();
        if keys != ["event", "ms", "pid", "time"] {
            return Err(format!("fields {keys:?}"));
        }
        seen.push(value["ms"].as_u64().ok_or("ms is not a whole number")?);
    }
    match seen[..] {
        [first, second] if second < first => Err("ms went back".into()),
        [_, second] if second >= DAY_MS => Err("ms is not measured from the process start".into()),
        [first, second] if second - first < PAUSE_MS => Err("ms did not count the pause".into()),
        [_, _] => Ok(()),
        _ => Err(format!("{} lines", seen.len())),
    }
}

#[test]
fn m0_lines_carry_milliseconds_since_the_process_started() {
    assert_eq!(lines_carry_process_ms("row"), Ok(()));
}

#[test]
fn m0_nc_wall_clock_milliseconds_fail_the_row() {
    assert_eq!(
        mutants::with(Mutant::WallClockMs, || lines_carry_process_ms("nc")),
        Err("ms is not measured from the process start".into())
    );
}
