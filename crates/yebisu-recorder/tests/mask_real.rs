//! Recordings of real programs with planted secrets, at the speed they had. By
//! hand, with a directory of captures:
//!
//! `MASK_REAL=<directory> cargo test --release -p yebisu-recorder --test
//! mask_real -- --ignored --nocapture`
//!
//! A capture is a `.jsonl` file: `{"cols", "rows", "secrets"}`, then one
//! `[milliseconds, base64]` for each write.
#![cfg(not(target_os = "ios"))]

use base64::Engine;
use std::{path::Path, sync::Arc};
use yebisu_recall::model::{Event, Moment};
use yebisu_recorder::mask::{Masker, Rules, leak::Planted};

struct Capture {
    cols: u16,
    rows: u16,
    secrets: Vec<String>,
    writes: Vec<(u64, Vec<u8>)>,
}

fn read(path: &Path) -> Capture {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
    let mut lines = text.lines().map(|line| {
        serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| panic!("{e}"))
    });
    let head = lines.next().unwrap_or_default();
    let side = |name: &str| {
        head[name]
            .as_u64()
            .and_then(|side| u16::try_from(side).ok())
            .unwrap_or(80)
    };
    let secrets = head["secrets"].as_array().cloned().unwrap_or_default();
    let engine = base64::engine::general_purpose::STANDARD;
    Capture {
        cols: side("cols"),
        rows: side("rows"),
        secrets: secrets
            .iter()
            .filter_map(|secret| secret.as_str().map(str::to_owned))
            .collect(),
        writes: lines
            .map(|write| {
                let bytes = engine.decode(write[1].as_str().unwrap_or_default());
                (
                    write[0].as_u64().unwrap_or(0),
                    bytes.unwrap_or_else(|e| panic!("{e}")),
                )
            })
            .collect(),
    }
}

#[test]
#[ignore = "needs captures"]
fn no_program_leaks() {
    let Some(directory) = std::env::var_os("MASK_REAL") else {
        panic!("set MASK_REAL to a directory of captures");
    };
    let mut failures = 0;
    let entries = std::fs::read_dir(directory).unwrap_or_else(|e| panic!("{e}"));
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    files.sort();
    for path in files
        .iter()
        .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
    {
        let capture = read(path);
        let rules = Rules::load(b"test-key-not-a-secret").unwrap_or_else(|e| panic!("{e}"));
        let mut masker = Masker::new(Arc::new(rules), capture.cols, capture.rows);
        let (mut out, mut now, mut slowest) = (Vec::new(), 0, 0);
        for (at, bytes) in &capture.writes {
            while now + 100 < *at {
                now += 100;
                masker.poll(Moment(now), &mut |at, event| {
                    slowest = slowest.max(now - at.0);
                    out.push((at, event));
                });
            }
            now = *at;
            masker.push(Moment(now), Event::Output(bytes.clone()));
        }
        masker.finish(&mut |at, event| out.push((at, event)));
        let planted = Planted::new(&capture.secrets);
        let size = Event::Output(Vec::new());
        out.insert(0, (Moment(0), size));
        let leaks = planted.in_events(capture.cols, capture.rows, &out);
        let before: Vec<_> = capture
            .writes
            .iter()
            .map(|(at, bytes)| (Moment(*at), Event::Output(bytes.clone())))
            .collect();
        println!(
            "{:<20} {:>4} leaks without masking, {} with; waited {slowest} ms at most; {:?}",
            path.file_stem().unwrap_or_default().to_string_lossy(),
            planted.in_events(capture.cols, capture.rows, &before).len(),
            leaks.len(),
            masker.counts().iter().collect::<Vec<_>>(),
        );
        for leak in leaks.iter().take(6) {
            println!("    {leak:?}");
        }
        failures += leaks.len();
    }
    assert_eq!(failures, 0);
}
