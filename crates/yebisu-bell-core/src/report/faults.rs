//! What weakens the comparison: damaged lines, clocks that disagree, records
//! that were not given. Listed with every report, however good the numbers are.

use super::{
    Options, Role,
    clock::HOST_CLOCK_MS,
    in_range,
    index::Index,
    input::{Damage, Record},
    judge::{Judged, short},
    small,
};
use crate::{
    id::HostId,
    record::{Event, Line},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

/// Places of one kind of damage listed for each record. The last one of them
/// also has the amounts of all that follow.
const MAX_PLACES: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// `amount` lines could not be read.
    Unreadable,
    /// `amount` lines were cut off by a crash. What they described never happened.
    Torn,
    /// The program could not write some lines, `amount` times.
    Unwritten,
    /// `amount` numbers are missing.
    Missing,
    /// `amount` lines before the first one were not given.
    BeginsLate,
    /// `amount` lines were given twice and counted once.
    Repeated,
    /// The numbering goes back.
    Disorder,
    /// The oldest `amount` lines were beyond the size limit and not used.
    TooMany,
    /// The host's clock was moved by up to `amount` ms, or the host slept.
    ClockMoved,
    /// The clocks of this host and the hub are apart by at least `amount` ms.
    HostClock,
    /// The record of this host was not given. Without it nobody knows what was
    /// asked and answered there.
    NoRecord,
    /// No hub record was given, so nothing is known about devices.
    NoHub,
    /// More than one hub record was given; only the first says who was paired.
    SecondHub,
    /// `amount` questions are on record, but no line says when they were asked.
    NoWait,
    /// `amount` devices have no pairing line; they count from the first damage on.
    NoPairing,
    /// `amount` receipts contradict the push they name; they were not used.
    StrayReceipts,
    /// `amount` receipts have times that cannot be; only the order of lines was used.
    DeviceClock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub what: What,
    /// The host whose record it is about; empty when it is about all.
    pub record: String,
    /// The last good line before it.
    pub after_seq: Option<u64>,
    pub amount: u64,
}

/// What one record covers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub name: String,
    pub hub: bool,
    pub host: Option<HostId>,
    pub lines: u64,
    pub first_ms: Option<u64>,
    pub last_ms: Option<u64>,
    pub starts: u32,
    /// Starts that were not preceded by a `stop`.
    pub crashes: u32,
    /// How long the program did not run between the first and the last line.
    /// After a crash this counts from the last line, so it is an upper bound.
    pub stopped_ms: u64,
    /// `gap` lines: changes of a source may have been missed.
    pub gaps: u32,
    /// Runs under the test runner.
    pub trials: u32,
    /// How often the numbering started over. Lines lost right before that
    /// cannot be noticed.
    pub renumbered: u32,
    /// No line is known to be missing or damaged.
    pub whole: bool,
}

pub(super) fn coverage(index: &Index<'_>) -> Vec<Coverage> {
    let covered = |(record, host): (&Record, &Option<HostId>)| {
        let mut covered = Coverage {
            name: record.name.clone(),
            hub: record.role == Role::Hub,
            host: *host,
            lines: u64::try_from(record.lines.len()).unwrap_or(u64::MAX),
            first_ms: record.lines.first().map(|line| line.at_ms),
            last_ms: record.lines.last().map(|line| line.at_ms),
            starts: 0,
            crashes: 0,
            stopped_ms: 0,
            gaps: 0,
            trials: small(record.trials().len()),
            renumbered: record.restarts_of_count,
            whole: record.whole(),
        };
        let mut before: Option<&Line> = None;
        // The last line of the run before the current one.
        let mut run_before: Option<&Line> = None;
        for line in &record.lines {
            if before.is_some_and(|before| before.epoch != line.epoch) {
                run_before = before;
            }
            before = Some(line);
            match &line.event {
                Event::Start { .. } => {
                    covered.starts += 1;
                    if let Some(end) = run_before {
                        covered.crashes += u32::from(!matches!(end.event, Event::Stop {}));
                        let still = line.at_ms.saturating_sub(end.at_ms);
                        covered.stopped_ms = covered.stopped_ms.saturating_add(still);
                    }
                }
                Event::Gap { .. } => covered.gaps += 1,
                _ => {}
            }
        }
        covered
    };
    index
        .records
        .iter()
        .zip(&index.hosts)
        .map(covered)
        .collect()
}

/// Hosts that were linked in the range, or that a question names, and whose
/// record is not here.
pub(super) fn missing_hosts(index: &Index<'_>, options: &Options) -> BTreeSet<HostId> {
    let mut hosts: BTreeSet<HostId> = index
        .questions
        .values()
        .filter_map(|question| question.wait.as_ref())
        .filter(|wait| wait.copy)
        .map(|wait| wait.host)
        .collect();
    // Linked when the range began.
    let mut linked = BTreeSet::new();
    let hub = index.hub.map(|hub| &index.records[hub]);
    for line in hub.into_iter().flat_map(|record| &record.lines) {
        let inside = in_range(options, line.at_ms);
        let before = options.since_ms.is_some_and(|since| line.at_ms < since);
        match &line.event {
            Event::LinkUp { host } | Event::LinkDown { host } if inside => {
                hosts.insert(*host);
            }
            Event::LinkUp { host } if before => {
                linked.insert(*host);
            }
            Event::LinkDown { host } if before => {
                linked.remove(host);
            }
            // Links do not outlive a run.
            Event::Start { .. } if before => linked.clear(),
            _ => {}
        }
    }
    hosts.extend(linked);
    hosts.retain(|host| !index.hosts.contains(&Some(*host)));
    hosts
}

pub(super) fn faults(index: &Index<'_>, judged: &Judged, missing: &BTreeSet<HostId>) -> Vec<Fault> {
    let mut faults = Vec::new();
    let mut add = |what, record: &str, after_seq, amount| {
        if amount > 0 {
            faults.push(Fault {
                what,
                record: record.to_owned(),
                after_seq,
                amount,
            });
        }
    };
    if index.hub.is_none() {
        add(What::NoHub, "", None, 1);
    }
    for host in missing {
        add(What::NoRecord, &short(host), None, 1);
    }
    for (record, apart) in index.clocks.wrong() {
        add(
            What::HostClock,
            &index.records[record].name,
            None,
            apart.unsigned_abs(),
        );
    }
    add(What::NoWait, "", None, index.without_wait());
    let assumed = index.devices.values().filter(|device| device.assumed);
    add(What::NoPairing, "", None, u64::from(small(assumed.count())));
    add(What::StrayReceipts, "", None, index.stray);
    let rows = judged.cases.iter().flat_map(|case| &case.rows);
    let conflicts = rows.filter(|row| row.clock_conflict).count();
    add(What::DeviceClock, "", None, u64::from(small(conflicts)));
    for (position, record) in index.records.iter().enumerate() {
        if record.role == Role::Hub && index.hub != Some(position) {
            add(What::SecondHub, &record.name, None, 1);
        }
        if let Some((after_seq, moved)) = clock_moved(&record.lines) {
            add(What::ClockMoved, &record.name, Some(after_seq), moved);
        }
        for (what, after_seq, amount) in damage(record) {
            add(what, &record.name, after_seq, amount);
        }
    }
    faults
}

/// The damaged places of one record, in their order.
fn damage(record: &Record) -> Vec<(What, Option<u64>, u64)> {
    let mut places: Vec<(What, Option<u64>, u64)> = Vec::new();
    let mut listed: HashMap<What, (usize, usize)> = HashMap::new();
    for hurt in &record.hurts {
        let what = match hurt.damage {
            Damage::Unreadable => What::Unreadable,
            Damage::Torn => What::Torn,
            Damage::Unwritten => What::Unwritten,
            Damage::Missing => What::Missing,
            Damage::BeginsLate => What::BeginsLate,
            Damage::Repeated => What::Repeated,
            Damage::Disorder => What::Disorder,
            Damage::TooMany => What::TooMany,
        };
        let (count, last) = listed.entry(what).or_default();
        if *count < MAX_PLACES {
            (*count, *last) = (*count + 1, places.len());
            places.push((what, hurt.after_seq, hurt.amount));
        } else if let Some((_, _, amount)) = places.get_mut(*last) {
            *amount = amount.saturating_add(hurt.amount);
        }
    }
    places
}

/// The largest step of the wall clock against the monotonic one within a run.
fn clock_moved(lines: &[Line]) -> Option<(u64, u64)> {
    lines
        .windows(2)
        .filter_map(|pair| {
            let [before, after] = pair else { return None };
            let mono = after.mono_ms.checked_sub(before.mono_ms)?;
            let wall = i128::from(after.at_ms) - i128::from(before.at_ms);
            let moved = (wall - i128::from(mono)).unsigned_abs();
            // A clock that NTP slows or speeds up is not a step.
            let normal = u128::from(HOST_CLOCK_MS.unsigned_abs() + mono / 5_000);
            (before.epoch == after.epoch && moved > normal)
                .then(|| (before.seq, u64::try_from(moved).unwrap_or(u64::MAX)))
        })
        .max_by_key(|(_, moved)| *moved)
}
