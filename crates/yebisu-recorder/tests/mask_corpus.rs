//! What masking costs, and what it covers by mistake, on real output. By hand:
//!
//! `MASK_CORPUS=a.txt:b.raw cargo test --release -p yebisu-recorder --test
//! mask_corpus -- --ignored --nocapture`
//!
//! A file is played through a terminal of 200x50 (or `MASK_COLS`) as fast as it
//! goes. `MASK_SHOW=1` prints the first lines that were changed.
#![cfg(not(target_os = "ios"))]

use std::{sync::Arc, time::Instant};
use yebisu_recall::model::{Event, Moment};
use yebisu_recorder::mask::{Masker, Rules};

const CHUNK: usize = 64 << 10;

/// Words of `before`, and those of them that differ in `after`.
fn words(before: &[u8], after: &[u8]) -> (usize, usize) {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80;
    let (mut words, mut changed, mut inside, mut differs) = (0, 0, false, false);
    for (was, now) in before.iter().zip(after) {
        if is_word(*was) {
            inside = true;
            differs |= was != now;
        } else if inside {
            words += 1;
            changed += usize::from(differs);
            (inside, differs) = (false, false);
        }
    }
    (words, changed)
}

/// Seconds this thread was on a processor: other work on the machine does not
/// count. The clock elsewhere than on Linux.
fn busy(since: Instant) -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|stat| stat.split(' ').next()?.parse::<f64>().ok())
        .map_or(since.elapsed().as_secs_f64(), |nanoseconds| {
            nanoseconds / 1e9
        })
}

fn number(name: &str, or: u16) -> u16 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(or)
}

#[test]
#[ignore = "a measurement"]
fn cost_and_mistakes() {
    let Ok(files) = std::env::var("MASK_CORPUS") else {
        panic!("set MASK_CORPUS to files separated by colons");
    };
    let (cols, rows) = (number("MASK_COLS", 200), number("MASK_ROWS", 50));
    println!(
        "{:<28}{:>9}{:>9}{:>10}{:>9}{:>9}  kinds",
        "file", "MB", "MB/s", "words", "covered", "per 1000"
    );
    for file in files.split(':') {
        let bytes = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        // Text files have no carriage returns; a terminal gets them.
        let mut input = Vec::with_capacity(bytes.len());
        for (at, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' && at.checked_sub(1).is_none_or(|last| bytes[last] != b'\r') {
                input.push(b'\r');
            }
            input.push(*byte);
        }
        let rules = Rules::load(b"test-key-not-a-secret").unwrap_or_else(|e| panic!("{e}"));
        let mut masker = Masker::new(Arc::new(rules), cols, rows);
        let mut output = Vec::with_capacity(input.len());
        let mut keep = |_: Moment, event: Event| {
            if let Event::Output(bytes) = event {
                output.extend_from_slice(&bytes);
            }
        };
        let mut heaviest = 0;
        let start = Instant::now();
        let before = busy(start);
        for chunk in input.chunks(CHUNK) {
            let now = Moment(start.elapsed().as_millis() as u64);
            masker.push(now, Event::Output(chunk.to_vec()));
            heaviest = heaviest.max(masker.weight());
            masker.poll(now, &mut keep);
        }
        masker.finish(&mut keep);
        let seconds = busy(start) - before;
        assert_eq!(output.len(), input.len(), "a byte is missing");
        let (words, covered) = words(&input, &output);
        let megabytes = input.len() as f64 / 1e6;
        println!(
            "{:<28}{megabytes:>9.1}{:>9.1}{words:>10}{covered:>9}{:>9.3}  {:?}, at most {} KiB waiting",
            file.rsplit('/').next().unwrap_or(file),
            megabytes / seconds,
            1000.0 * covered as f64 / words.max(1) as f64,
            masker.counts().iter().collect::<Vec<_>>(),
            heaviest >> 10,
        );
        if std::env::var_os("MASK_SHOW").is_some() {
            let lines = |bytes: &[u8]| -> Vec<String> {
                bytes
                    .split(|byte| *byte == b'\n')
                    .map(|line| String::from_utf8_lossy(line).into_owned())
                    .collect()
            };
            let changed = lines(&input)
                .into_iter()
                .zip(lines(&output))
                .filter(|(was, now)| was != now);
            for (was, now) in changed.take(usize::from(number("MASK_SHOW", 40))) {
                println!("    - {}\n    + {}", was.trim(), now.trim());
            }
        }
    }
}

/// Twenty terminals at the pace of agents: what the masking of one second of
/// all of them costs. Time is simulated.
#[test]
#[ignore = "a measurement"]
fn cost_of_twenty_terminals() {
    let Ok(files) = std::env::var("MASK_CORPUS") else {
        panic!("set MASK_CORPUS to files separated by colons");
    };
    for file in files.split(':') {
        let bytes = std::fs::read(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        let rates = match number("MASK_RATE", 0) {
            0 => vec![2, 8, 64],
            rate => vec![usize::from(rate)],
        };
        for rate in rates.into_iter().map(|rate| rate << 10) {
            let rules = Arc::new(Rules::load(b"test-key").unwrap_or_else(|e| panic!("{e}")));
            let mut maskers: Vec<Masker> = (0..20)
                .map(|_| Masker::new(rules.clone(), 200, 50))
                .collect();
            let start = Instant::now();
            let (before, mut heaviest) = (busy(start), 0);
            let seconds = 30;
            for tick in 0..seconds * 10 {
                let now = Moment(tick * 100);
                for (index, masker) in maskers.iter_mut().enumerate() {
                    let from = (index * 7_919 + tick as usize) * (rate / 10) % bytes.len();
                    let piece = &bytes[from..bytes.len().min(from + rate / 10)];
                    masker.push(now, Event::Output(piece.to_vec()));
                    if tick % 2 == 0 {
                        masker.poll(now, &mut |_, _| {});
                    }
                }
                heaviest = heaviest.max(maskers.iter().map(Masker::weight).sum());
            }
            let cost = (busy(start) - before) / seconds as f64;
            println!(
                "{:<20} 20 terminals at {:>3} KiB/s each: {:.2}% of a core, {} KiB waiting",
                file.rsplit('/').next().unwrap_or(file),
                rate >> 10,
                cost * 100.0,
                heaviest >> 10,
            );
        }
    }
}
