//! The one-by-one comparison of what the hosts wrote with what the devices
//! received: one row for every question and every device paired at that time.
//! Pure functions over [`Record`]s. The rules, with examples, and the shape of
//! the JSON are in docs/bell-report.md; change both together.
//!
//! - `input`, `line`: raw lines, checked, cleaned, damage kept;
//! - `clock`: lengths of time with bounds, across hosts and devices;
//! - `index`, `device`: lines joined by question, push and device;
//! - `history`: runs and gaps of the programs, and how each wait ended;
//! - `judge`: the rows; `classify`: their classes;
//! - `totals`: counts, shares and percentiles; `faults`: what weakens them;
//! - `audit`: answers that reached a wrong or closed question, found by a
//!   second reading of the lines that shares only `clock` with the rows;
//! - `print`, `words`: the table for a terminal.

mod audit;
mod classify;
mod clock;
mod device;
mod faults;
mod history;
mod index;
mod input;
mod judge;
mod line;
mod print;
mod row;
mod totals;
mod words;

pub use audit::{Audit, Broken, Violation};
pub use clock::{HOST_CLOCK_MS, Span};
pub use faults::{Coverage, Fault, What};
pub use input::{
    MAX_LINE, MAX_LINES, RECORD_GAP, REPLACES, Record, Role, SOURCES_GAP, TEST_SOURCE, TRIAL_BUILD,
};
pub use print::text;
pub use row::{Class, End, Ended, Reason, Row};
pub use totals::{Answers, Ends, Group, Notices, Refused, Share, Surface, Tally, Times, Totals};

use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// A notice that came this long after the wait began still counts as arrived.
pub const LIMIT_MS: i64 = 10_000;
/// Below this many questions a percentage says more than is known.
pub const FEW: u32 = 20;

/// What to compare. The default is every real question of the records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Only questions asked from this moment on, on the asking host's clock.
    pub since_ms: Option<u64>,
    /// Only questions asked before this moment.
    pub until_ms: Option<u64>,
    /// Also counts `ask-test` questions and runs of the test runner. For the
    /// test runner itself; never for the owner's score.
    pub include_tests: bool,
    /// For the times in [`text`]: minutes east of UTC.
    pub utc_offset_minutes: i32,
}

/// Questions that were left out of every count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    /// Asked with `yebisu-bell ask-test`.
    pub test: u32,
    /// Asked while the test runner drove the program.
    pub trial: u32,
}

/// The whole comparison.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub v: u8,
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
    pub utc_offset_minutes: i32,
    pub limit_ms: i64,
    /// True when tests were counted too: then this is not the owner's score.
    pub includes_tests: bool,
    /// Real questions in the range.
    pub questions: u32,
    /// Of these, asked while no device was paired; they have no row.
    pub without_device: u32,
    pub excluded: Excluded,
    /// Oldest question first, then by device.
    pub rows: Vec<Row>,
    pub totals: Totals,
    pub audit: Audit,
    pub records: Vec<Coverage>,
    pub faults: Vec<Fault>,
}

impl Report {
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string(self).map_err(|_| Error::Json)
    }
}

/// Compares the hub's record with itself and with the records of satellites.
///
/// Everything outside the range still counts as evidence: a pairing, a clock
/// or a damaged line before it can change what a row inside it means.
pub fn compare(records: &[Record], options: &Options) -> Report {
    let index = index::Index::new(records);
    let judged = judge::judge(&index, options);
    let totals = totals::count(&index, &judged, options);
    let missing = faults::missing_hosts(&index, options);
    let faults = faults::faults(&index, &judged, &missing);
    let without_device = judged.cases.iter().filter(|case| case.rows.is_empty());
    Report {
        v: 1,
        since_ms: options.since_ms,
        until_ms: options.until_ms,
        utc_offset_minutes: options.utc_offset_minutes,
        limit_ms: LIMIT_MS,
        includes_tests: options.include_tests,
        questions: small(judged.cases.len()),
        without_device: small(without_device.count()),
        excluded: judged.excluded,
        rows: judged
            .cases
            .into_iter()
            .flat_map(|case| case.rows)
            .collect(),
        totals,
        audit: audit::audit(records, options, missing.is_empty()),
        records: faults::coverage(&index),
        faults,
    }
}

/// Whether a wall time lies in the asked range.
fn in_range(options: &Options, wall: u64) -> bool {
    options.since_ms.is_none_or(|since| wall >= since)
        && options.until_ms.is_none_or(|until| wall < until)
}

fn small(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}
