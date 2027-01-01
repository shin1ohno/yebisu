//! Reads everything again and says what does not hold: files that are missing or
//! were changed, numbers with a hole, and times without a recorder that a
//! recording does not declare. What a running recorder removes meanwhile is no
//! problem, so whatever seems to be missing is looked up in the list once more.

use super::{
    UNSEEN, aside,
    reader::{Reader, Recorded},
};
use crate::{
    Result,
    journal::{self, Fact, Outage},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use yebisu_recall::{
    model::{Event, Gap, Moment, TerminalUid},
    segment::{Segment, digest},
    sync::FileName,
};

/// Clocks that agree this far agree.
const SLACK: u64 = 1_000;
/// How long the recorder takes to declare a terminal it does not see any more.
const DECLARED: u64 = UNSEEN + 5 * 60 * 1000;

/// What the journal says of the recorders there were.
struct Lives {
    outages: Vec<Outage>,
    /// [`journal::proofs`].
    proofs: HashMap<Moment, HashMap<TerminalUid, Moment>>,
}

/// What was found out about one terminal.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Checked {
    pub uid: String,
    pub session: String,
    pub address: String,
    /// `recording`, `paused`, `ended`, `lost`, `damaged`, `missing`, `aside` for
    /// what was put aside, or `text` for an index file, whose `uid` is its number.
    pub state: &'static str,
    pub from: Moment,
    pub to: Moment,
    pub segments: u32,
    /// Segments removed because their time was over.
    pub expired: u32,
    pub entries: u64,
    /// Entries a newer version wrote.
    pub unknown: u64,
    pub raw_bytes: u64,
    pub stored_bytes: u64,
    pub masked: u64,
    /// Gaps that say something may be missing, and those that say nothing is.
    pub gaps: u32,
    pub covered: u32,
    pub problems: Vec<String>,
}

/// What was found out about all of them.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub terminals: u32,
    pub segments: u64,
    /// Search index files.
    pub texts: u32,
    pub entries: u64,
    pub gaps: u64,
    pub covered: u64,
    /// Times without a recorder, sleeps not counted.
    pub outages: u32,
    /// Damaged or missing files that the recorder found and wrote down. What was
    /// in them is lost, whether or not anything else shows it now.
    pub found_before: u32,
    pub problems: u64,
}

/// Checks every terminal, and hands each result over as it is found.
pub fn verify(reader: &mut Reader, each: &mut dyn FnMut(&Checked)) -> Result<Summary> {
    let journal = reader.journal()?;
    let lives = Lives {
        outages: journal::outages(&journal),
        proofs: journal::proofs(&journal),
    };
    let last = journal.last().map(|line| line.at).unwrap_or_default();
    let listed: HashMap<FileName, [u8; 32]> = reader
        .listing()?
        .files()
        .map(|file| (file.name.clone(), file.sha256))
        .collect();
    let mut summary = Summary {
        outages: lives.outages.iter().filter(|outage| !outage.slept).count() as u32,
        found_before: journal
            .iter()
            .filter(|line| matches!(line.fact, Fact::Damaged { .. } | Fact::DamagedText { .. }))
            .count() as u32,
        ..Summary::default()
    };
    for (name, sum) in &listed {
        // Segments are looked at with their terminals.
        if let FileName::Index { id } = name {
            let content = reader.read(name, 0, usize::MAX);
            let fine = matches!(&content, Ok(Some(content)) if digest(content) == *sum);
            summary.texts += 1;
            if !fine && reader.listing()?.has(name) {
                summary.problems += 1;
                each(&Checked {
                    uid: id.to_string(),
                    state: "text",
                    problems: vec!["this index file does not read as it was listed".to_owned()],
                    ..Checked::default()
                });
            }
        }
    }
    let (terminals, damaged) = reader.terminals()?;
    let checks = terminals.iter().filter_map(|terminal| {
        let found = check(terminal, &lives, last, &listed);
        if found.problems.is_empty() {
            return Some(found);
        }
        // Its oldest segments may have gone while they were read, or all of it.
        match reader.terminal(terminal.uid) {
            Ok(None) => None,
            Ok(Some(now)) if now.meta.kept_from != terminal.meta.kept_from => {
                Some(check(&now, &lives, last, &listed))
            }
            _ => Some(found),
        }
    });
    let unreadable = damaged.iter().map(|uid| Checked {
        uid: uid.to_string(),
        state: "damaged",
        problems: vec!["its key or its record does not read".to_owned()],
        ..Checked::default()
    });
    for checked in checks.chain(unreadable) {
        summary.terminals += 1;
        summary.add(&checked);
        each(&checked);
    }
    for aside in aside::all(reader.root())? {
        let checked = Checked {
            uid: aside.uid.to_string(),
            state: "aside",
            from: aside.at,
            to: aside.at,
            stored_bytes: aside.size(),
            problems: vec!["a file that does not read was put aside".to_owned()],
            ..Checked::default()
        };
        summary.add(&checked);
        each(&checked);
    }
    for checked in vanished(reader, &terminals, &damaged, &listed)? {
        summary.add(&checked);
        each(&checked);
    }
    Ok(summary)
}

impl Summary {
    fn add(&mut self, checked: &Checked) {
        self.segments += u64::from(checked.segments);
        self.entries += checked.entries;
        self.gaps += u64::from(checked.gaps);
        self.covered += u64::from(checked.covered);
        self.problems += checked.problems.len() as u64;
    }
}

/// Terminals of which segments are listed and no folder is there. Of the others
/// [`check`] says what is missing.
fn vanished(
    reader: &mut Reader,
    terminals: &[Recorded],
    damaged: &[TerminalUid],
    listed: &HashMap<FileName, [u8; 32]>,
) -> Result<Vec<Checked>> {
    let mut missing: BTreeMap<TerminalUid, u32> = BTreeMap::new();
    let now = reader.listing()?;
    for name in listed.keys() {
        if let FileName::Segment { uid, .. } = name
            && now.has(name)
        {
            *missing.entry(*uid).or_default() += 1;
        }
    }
    for uid in terminals
        .iter()
        .map(|terminal| &terminal.uid)
        .chain(damaged)
    {
        missing.remove(uid);
    }
    let forgotten = journal::forgotten(&reader.journal()?);
    missing.retain(|uid, _| !forgotten.contains(uid) && !reader.root().terminal(*uid).exists());
    let missing = missing.into_iter().map(|(uid, count)| Checked {
        uid: uid.to_string(),
        state: "missing",
        problems: vec![format!(
            "its folder is not there; {count} segments of it are listed"
        )],
        ..Checked::default()
    });
    Ok(missing.collect())
}

/// What one walk over the entries collects.
#[derive(Default)]
struct Walk {
    gaps: Vec<Gap>,
    /// For each outage: the last entry before its end, and whether any came
    /// after it.
    around: Vec<(Option<(Moment, Kind)>, bool)>,
    last: Option<Kind>,
    /// Where the clock was set back: what it showed then, and the moment of the
    /// recording, which goes on at half the pace until the clock has caught up.
    steps: Vec<(Moment, Moment)>,
    /// The latest moment that the end of each outage can have.
    ends: Vec<Moment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ended,
    Paused,
    Gap,
    Other,
}

fn check(
    terminal: &Recorded,
    lives: &Lives,
    now: Moment,
    listed: &HashMap<FileName, [u8; 32]>,
) -> Checked {
    let meta = &terminal.meta;
    let mut found = Checked {
        uid: terminal.uid.to_string(),
        session: meta.record.session.clone(),
        address: meta.record.address.clone(),
        state: match meta {
            meta if meta.ended => "ended",
            meta if meta.paused.is_some() => "paused",
            meta if meta.lost => "lost",
            _ => "recording",
        },
        from: meta.first,
        to: meta.at,
        expired: meta.kept_from,
        stored_bytes: terminal.stored(),
        ..Checked::default()
    };
    let mut walk = Walk {
        around: vec![(None, false); lives.outages.len()],
        ends: lives.outages.iter().map(|outage| outage.to).collect(),
        ..Walk::default()
    };
    let mut before: Option<([u8; 32], Moment, u64)> = None;
    let mut expected = meta.kept_from;
    let unfinished = match terminal.read_unfinished() {
        Ok(unfinished) => {
            if unfinished.as_ref().is_some_and(|found| found.damaged) {
                let problem = "the unfinished segment: a part of it does not read";
                found.problems.push(problem.to_owned());
            }
            unfinished
        }
        Err(error) => {
            found
                .problems
                .push(format!("the unfinished segment: {error}"));
            None
        }
    };
    let closed = terminal
        .segments
        .iter()
        .filter(|index| **index >= meta.kept_from);
    let closed = closed.map(|index| (*index, terminal.segment(*index), true));
    let rest = unfinished.map(|found| (found.index, Ok(found.plain), false));
    for (index, plain, is_closed) in closed.chain(rest) {
        found.segments += u32::from(is_closed);
        if index != expected {
            found
                .problems
                .push(format!("segments {expected} to {} are missing", index - 1));
            before = None;
        }
        expected = index + 1;
        let decoded = plain.and_then(|plain| Ok((digest(&plain), Segment::decode(&plain)?)));
        let (sum, segment) = match decoded {
            Ok(decoded) => decoded,
            Err(error) => {
                found.problems.push(format!("segment {index}: {error}"));
                before = None;
                continue;
            }
        };
        let head = segment.head();
        if head.uid != terminal.uid || head.index != index {
            found
                .problems
                .push(format!("segment {index} is another one"));
        }
        let name = FileName::Segment {
            uid: terminal.uid,
            index,
        };
        if is_closed && listed.get(&name).is_some_and(|expected| *expected != sum) {
            found
                .problems
                .push(format!("segment {index} is not the one that was listed"));
        }
        if let Some((sum, at, seq)) = before {
            if head.previous != Some(sum) {
                found
                    .problems
                    .push(format!("segment {index} does not follow the one before it"));
            }
            if (head.first.at, head.first.seq) != (at, seq) {
                found.problems.push(format!(
                    "entries {seq} to {} are missing before segment {index}",
                    head.first.seq
                ));
            }
        } else if index == 0 && head.first.seq != 0 {
            found
                .problems
                .push("the first entry is not number 0".to_owned());
        }
        before = Some((sum, head.last.at, head.last.seq));
        found.to = head.last.at;
        found.raw_bytes += head.raw_bytes;
        found.masked += head.masked;
        walk.segment(&segment, index, &lives.outages, &mut found);
    }
    if expected < meta.next {
        found.problems.push(format!(
            "segments {expected} to {} are missing",
            meta.next - 1
        ));
    }
    found.gaps = walk.gaps.iter().filter(|gap| gap.lines != Some(0)).count() as u32;
    found.covered = walk.gaps.len() as u32 - found.gaps;
    walk.declares(terminal, lives, now, &mut found);
    found
}

impl Walk {
    /// The first and the last moment that a recording can have for what happened when
    /// the clock showed `wall`. Older recorders stood still in place of going on.
    fn recorded(&self, wall: Moment) -> (Moment, Moment) {
        let steps = self.steps.iter().filter(|(shown, _)| *shown <= wall);
        steps.fold((wall, wall), |(first, last), (shown, at)| {
            let went_on = at.plus(wall.since(*shown) / 2);
            (first.max(*at), last.max(went_on))
        })
    }

    fn segment(&mut self, segment: &Segment, index: u32, outages: &[Outage], found: &mut Checked) {
        for entry in segment.entries() {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    found.problems.push(format!("segment {index}: {error}"));
                    return;
                }
            };
            found.entries += 1;
            let kind = match entry.event {
                None => {
                    found.unknown += 1;
                    Kind::Other
                }
                Some(Event::Gap(gap)) => {
                    self.gaps.push(gap);
                    Kind::Gap
                }
                Some(Event::Ended { .. }) => Kind::Ended,
                Some(Event::Paused) => Kind::Paused,
                Some(Event::Clock(wall)) => {
                    self.steps.push((wall, entry.at));
                    let ends = outages.iter().map(|outage| self.recorded(outage.to).1);
                    self.ends = ends.collect();
                    Kind::Other
                }
                // The start of a segment says nothing new.
                _ if entry.seq < segment.head().first.seq + 3 => continue,
                Some(_) => Kind::Other,
            };
            self.last = Some(kind);
            for (end, (last, after)) in self.ends.iter().zip(&mut self.around) {
                if entry.at < *end {
                    *last = Some((entry.at, kind));
                } else {
                    *after = true;
                }
            }
        }
    }

    /// Whether every time without a recorder is in a gap of the recording.
    fn declares(&self, terminal: &Recorded, lives: &Lives, now: Moment, found: &mut Checked) {
        let Lives { outages, proofs } = lives;
        let meta = &terminal.meta;
        for (outage, (last, after)) in outages.iter().zip(&self.around) {
            let Some((last, kind)) = last.filter(|_| !outage.slept) else {
                continue;
            };
            // It had ended, or nothing of it was wanted.
            if matches!(kind, Kind::Ended | Kind::Paused) {
                continue;
            }
            // The gap begins where the recorder that came then found a proof that
            // the terminal was heard.
            let proof = proofs
                .get(&outage.to)
                .and_then(|all| all.get(&terminal.uid));
            let from = proof.copied().unwrap_or(outage.from);
            let from = self.recorded(from).1.max(last).plus(SLACK);
            let to = self.recorded(outage.to).0;
            let declared = self
                .gaps
                .iter()
                .any(|gap| gap.from <= from && gap.to.plus(SLACK) >= to);
            let still_open = !after
                && (meta.ended
                    || (meta.lost && self.last == Some(Kind::Gap))
                    || now.since(outage.to) < DECLARED);
            if !declared && !still_open {
                found.problems.push(format!(
                    "nothing says that {} s from {} on were not recorded",
                    outage.to.since(outage.from.max(last)).div_ceil(1000),
                    crate::cli::time(outage.from.max(last)),
                ));
            }
        }
    }
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
