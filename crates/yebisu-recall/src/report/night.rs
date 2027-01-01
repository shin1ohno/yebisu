//! Puts a night together: reads every terminal, judges its tasks, looks for
//! stretches without supervision, and orders the rows.

use super::{
    By, Counts, Lane, Missing, NamedBy, Outcome, Report, Row, Span, Supervisor, VERSION,
    check::{Draft, Screens},
    command::Command,
    fit,
    glance::Glance,
    history::{History, Reader},
    lanes,
    marks::{Mark, Marker, What, Writer},
    naming::{self, Hints},
    source::Source,
    supervision::{self, Helper},
    tasks::{self, Cut, Task},
    verdict::{
        self, Judged,
        credit::{Credit, Requests},
    },
    words,
};
use crate::{
    Error, Result,
    model::{Gap, GapCause, Moment, Origin, Place, TerminalUid},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Gaps listed one by one; beyond it they are summed up by cause.
const MAX_MISSING: usize = 24;
/// A terminal that was recorded so soon after it began is one of many.
pub(super) const LATE_MS: u64 = 1_000;
/// The same interruption reaches every terminal within this time.
const TOGETHER_MS: u64 = 5_000;

/// One terminal, read.
struct Read {
    history: History,
    marks: Vec<Mark>,
    cut: Cut,
    /// Stretches in which it was not recorded, in order and apart.
    blind: Vec<(Moment, Moment)>,
    spans: Vec<Span>,
    /// Its supervisor, or the agent whose command it was.
    parent: Option<usize>,
    /// It takes tasks and speaks in turns.
    agent: bool,
    /// It was a command of its parent's: `hc run cargo test`.
    folded: bool,
}

pub(super) fn night(source: &mut impl Source, from: Moment, to: Moment) -> Result<Report> {
    if to < from {
        return Err(Error::Invalid("night"));
    }
    let host: Vec<Gap> = source
        .unrecorded(from, to)
        .into_iter()
        .filter(|gap| gap.lines != Some(0) && gap.to >= from && gap.from <= to)
        .map(|gap| Gap {
            from: gap.from.max(from),
            to: gap.to.min(to),
            ..gap
        })
        .collect();
    let mut all = Vec::new();
    for known in source.terminals() {
        // Imported session records are text; there is no screen to show.
        let replays = matches!(known.record.origin, Origin::Core | Origin::Herdr1);
        if replays && known.record.created <= to {
            all.extend(read(source, known, &host, from, to));
        }
    }
    all.sort_by_key(|read| (read.history.from, read.history.known.record.address.clone()));
    link(&mut all);
    fold(&mut all);
    for read in &mut all {
        read.cut = tasks::cut(&read.history, &read.marks);
        read.spans = lanes::spans(&read.history, &read.blind, to);
    }

    let mut report = Report {
        version: VERSION,
        from,
        to,
        ..Report::default()
    };
    let mut screens = Screens::new(source);
    // What a supervisor repeats of its helper's work is not a second commit.
    let mut commits: HashSet<u32> = HashSet::new();
    let mut requests = Requests::default();
    for at in in_order(&all) {
        for row in rows(&all, at, &mut screens) {
            match row {
                Some((mut row, credit)) => {
                    let before = (commits.len(), requests.len());
                    commits.extend(credit.commits);
                    for name in &credit.requests {
                        requests.add(name);
                    }
                    row.commits = count(commits.len() - before.0).saturating_add(credit.unnamed);
                    row.pull_requests = count(requests.len() - before.1);
                    report.counts.row(&row);
                    report.rows.push(row);
                }
                None => report.dropped = report.dropped.saturating_add(1),
            }
        }
        unwatched(&all, at, to, &mut screens, &mut report);
    }
    let folded = count(all.iter().filter(|read| read.folded).count());
    report.counts.terminals = count(all.len()).saturating_sub(folded);
    report.counts.unlisted = all
        .iter()
        .fold(folded, |sum, read| sum.saturating_add(read.cut.unlisted));
    order(&all, &mut report.rows);
    report.lanes = in_order(&all)
        .into_iter()
        .filter(|at| !all[*at].folded)
        .map(|at| lane(&all, at))
        .collect();
    report.missing = missing(&all, &host);
    report.supervisors = supervisors(&all, &report.rows);
    fit::fit(&mut report);
    Ok(report)
}

fn count(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn read(
    source: &mut impl Source,
    known: super::Known,
    host: &[Gap],
    from: Moment,
    to: Moment,
) -> Option<Read> {
    let uid = known.uid;
    let (standing, mut readable) = match source.standing(&known, from) {
        Ok(standing) => (standing, true),
        Err(_) => (super::Standing::default(), false),
    };
    let over = standing.ended;
    let mut reader = Reader::new(known, standing, from, to);
    let mut any = false;
    readable &= source
        .entries(uid, from, to, &mut |entry| {
            any = true;
            reader.take(entry);
        })
        .is_ok();
    if over && !any {
        return None;
    }
    let history = reader.so_far();
    let record = history.known.record.clone();
    let agent = naming::is_agent(&record.argv)
        || tasks::statuses(history).any(|(_, status)| status.is_some())
        || history
            .programs
            .iter()
            .filter_map(|entry| entry.program.as_deref())
            .any(|program| naming::is_agent(&program.argv));
    let writer = Writer {
        agent,
        parent: record.parent.as_deref(),
        cols: record.cols,
        cwd: &record.cwd,
        old: history.old,
    };
    let mut marks = Marker::new(writer);
    readable &= source
        .each_line(uid, from, to, &mut |line| marks.take(line))
        .is_ok();
    let marks = marks.finish();
    if !readable {
        // The recording exists, so silence about it would be a lie.
        reader.broken();
    }
    let history = reader.finish();
    let blind = together(history.gaps.iter().chain(host));
    Some(Read {
        history,
        marks,
        cut: Cut::default(),
        blind,
        spans: Vec::new(),
        parent: None,
        agent,
        folded: false,
    })
}

/// Gaps as stretches in order, those that touch each other as one.
fn together<'a>(gaps: impl Iterator<Item = &'a Gap>) -> Vec<(Moment, Moment)> {
    let mut all: Vec<_> = gaps.map(|gap| (gap.from, gap.to)).collect();
    all.sort_unstable();
    let mut blind: Vec<(Moment, Moment)> = Vec::with_capacity(all.len());
    for (from, to) in all {
        match blind.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => blind.push((from, to)),
        }
    }
    blind
}

/// A command that an agent ran in a terminal of its own is a step of the
/// agent's work: its results count there, and it is no task by itself. Only
/// one that still waits for an answer stays in sight.
fn fold(all: &mut [Read]) {
    for at in 0..all.len() {
        let read = &all[at];
        let Some(parent) = read.parent.filter(|parent| all[*parent].agent) else {
            continue;
        };
        if read.agent || naming::is_shell(&read.history.known.record.argv) {
            continue;
        }
        all[at].folded = true;
        // `hc run` prints the command's output in the parent as well.
        let own = &all[at].marks;
        let known = &all[parent].marks;
        let from = own.first().map_or(Moment(0), |mark| mark.place.at);
        let to = own.last().map_or(Moment(0), |mark| mark.place.at);
        let from = known.partition_point(|one| one.place.at.plus(TOGETHER_MS) < from);
        let to = known.partition_point(|one| one.place.at <= to.plus(TOGETHER_MS));
        let mut said: HashMap<&str, Vec<Moment>> = HashMap::new();
        for one in known.get(from..to).unwrap_or_default() {
            said.entry(&one.quote).or_default().push(one.place.at);
        }
        let new: Vec<Mark> = own
            .iter()
            .filter(|mark| {
                let when = said.get(mark.quote.as_str()).map_or(&[][..], Vec::as_slice);
                let next = when.partition_point(|at| at.plus(TOGETHER_MS) <= mark.place.at);
                when.get(next)
                    .is_none_or(|at| at.since(mark.place.at) >= TOGETHER_MS)
            })
            .cloned()
            .collect();
        let started = started(&all[at].history, &all[parent].history);
        let marks = &mut all[parent].marks;
        marks.push(started);
        marks.extend(new);
        marks.sort_by_key(|mark| (mark.place.at, mark.place.uid, mark.place.seq));
    }
}

/// The command that a terminal was started for, as a line of its parent's: its
/// results are read with it.
fn started(child: &History, parent: &History) -> Mark {
    let record = &child.known.record;
    let line = naming::command(&record.argv);
    let first = child.first();
    Mark {
        // Before everything that it printed.
        place: Place { seq: 0, ..first },
        until: first.at,
        quote: words::quote(&line),
        shown: None,
        what: What::Command(Arc::new(Command::of(
            &record.argv,
            line,
            &record.cwd,
            &parent.known.record.cwd,
        ))),
    }
}

/// Finds each terminal's supervisor: the one with the parent's address in the
/// same core. An address can be used twice in a night; the newest that is not
/// younger than the helper is meant.
fn link(all: &mut [Read]) {
    let mut by_address: HashMap<(String, String, String, String), Vec<usize>> = HashMap::new();
    let key = |read: &Read, address: &str| {
        let known = &read.history.known;
        (
            known.host.clone(),
            known.record.core.clone(),
            known.record.session.clone(),
            address.to_owned(),
        )
    };
    for (at, read) in all.iter().enumerate() {
        by_address
            .entry(key(read, &read.history.known.record.address))
            .or_default()
            .push(at);
    }
    let parents: Vec<Option<usize>> = all
        .iter()
        .enumerate()
        .map(|(at, read)| {
            let record = &read.history.known.record;
            let named = by_address.get(&key(read, record.parent.as_deref()?))?;
            named
                .iter()
                .copied()
                .filter(|other| *other != at)
                .filter(|other| all[*other].history.known.record.created <= record.created)
                .max_by_key(|other| all[*other].history.known.record.created)
        })
        .collect();
    for (read, parent) in all.iter_mut().zip(parents) {
        read.parent = parent;
    }
}

/// Supervisors before their helpers, families by age.
fn in_order(all: &[Read]) -> Vec<usize> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); all.len()];
    let mut next = Vec::new();
    for (at, read) in all.iter().enumerate().rev() {
        match read.parent {
            Some(parent) => children[parent].push(at),
            None => next.push(at),
        }
    }
    // A parent is never younger than its child, but two of one age could name
    // each other: whatever no family reaches comes at the end.
    let mut seen = vec![false; all.len()];
    let mut order = Vec::with_capacity(all.len());
    while let Some(at) = next.pop() {
        if !std::mem::replace(&mut seen[at], true) {
            order.push(at);
            next.extend(&children[at]);
        }
    }
    order.extend((0..all.len()).filter(|at| !seen[*at]));
    order
}

/// The rows of one terminal; `None` for one whose evidence did not replay.
fn rows(
    all: &[Read],
    at: usize,
    screens: &mut Screens<'_, impl Source>,
) -> Vec<Option<(Row, Credit)>> {
    let read = &all[at];
    let tasks = &read.cut.tasks;
    let mut rows = Vec::with_capacity(tasks.len());
    // An agent's finished commands need no look at their screens.
    if read.folded && read.history.ended.is_some() {
        return rows;
    }
    for (index, task) in tasks.iter().enumerate() {
        let next = tasks.get(index + 1).map(|next| next.from.at);
        let judged = verdict::judge(&read.history, task, &read.marks, next, &read.blind, screens);
        if read.folded && judged.outcome != Outcome::Waits {
            continue;
        }
        // What a screen has shown since before the night is no news, unless
        // somebody is still needed or it is still running.
        let stale = read.history.shown.is_empty() && read.history.changes.is_empty();
        let over = matches!(
            judged.outcome,
            Outcome::Finished | Outcome::Stopped | Outcome::Ended
        );
        if stale && over {
            continue;
        }
        rows.push(row(all, read, task, tasks.len() > 1, judged, screens));
    }
    rows
}

fn row(
    all: &[Read],
    read: &Read,
    task: &Task,
    shared: bool,
    judged: Judged,
    screens: &mut Screens<'_, impl Source>,
) -> Option<(Row, Credit)> {
    let record = &read.history.known.record;
    let (name, named_by) = naming::task(
        record,
        Hints {
            title: task.title.as_deref(),
            instruction: task.instruction.as_deref(),
            command: task.command.as_deref(),
            shared,
            same_title: task.same_title,
        },
    );
    let mut facts = Vec::with_capacity(judged.facts.len());
    for (at, draft) in judged.facts.into_iter().enumerate() {
        match screens.prove(draft) {
            Some(statement) => facts.push(statement),
            // Without its reason an outcome is only a claim.
            None if at == 0 => return None,
            None => {}
        }
    }
    let program = task
        .command
        .clone()
        .unwrap_or_else(|| naming::program(&record.argv).to_owned());
    let row = Row {
        outcome: judged.outcome,
        uid: read.history.uid(),
        task: name,
        named_by,
        terminal: naming::terminal(record),
        program: words::name(&program),
        under: read.parent.map(|parent| all[parent].history.uid()),
        from: task.from.at,
        until: judged.until,
        not_before: judged.not_before,
        unknown_since: judged.unknown_since,
        commits: 0,
        pull_requests: 0,
        facts,
    };
    Some((row, judged.credit))
}

/// The terminals this one supervises. A server or a build that it started is
/// not a helper.
fn helpers(all: &[Read], at: usize) -> impl Iterator<Item = &Read> {
    all.iter()
        .filter(move |read| read.parent == Some(at) && read.agent)
}

/// Adds a row for every stretch in which this terminal should have watched its
/// helpers and showed nothing.
fn unwatched(
    all: &[Read],
    at: usize,
    to: Moment,
    screens: &mut Screens<'_, impl Source>,
    report: &mut Report,
) {
    let read = &all[at];
    let helpers: Vec<Helper> = helpers(all, at)
        .map(|helper| Helper {
            name: naming::terminal(&helper.history.known.record),
            spans: helper.spans.clone(),
        })
        .collect();
    if helpers.is_empty() {
        return;
    }
    let record = &read.history.known.record;
    for stretch in supervision::unwatched(&read.history, &helpers, &read.blind, to) {
        let glance = screens
            .at(stretch.place)
            .map(|screen| Glance::of(&screen, read.history.width_at(stretch.place.at)))
            .unwrap_or_default();
        // What it waited for says more than the last row of the dialog.
        let quote = glance
            .asks
            .map(|ask| ask.question)
            .or(glance.trouble.map(|trouble| trouble.said))
            .or(glance.last);
        let draft = Draft::new(stretch.fact).by(By::Silence, stretch.place, quote);
        match screens.prove(draft) {
            Some(statement) => {
                let row = Row {
                    outcome: Outcome::Unwatched,
                    uid: read.history.uid(),
                    task: naming::terminal(record),
                    named_by: NamedBy::Terminal,
                    terminal: naming::terminal(record),
                    program: words::name(naming::program(&record.argv)),
                    under: read.parent.map(|parent| all[parent].history.uid()),
                    from: stretch.from,
                    until: stretch.to,
                    not_before: None,
                    unknown_since: None,
                    commits: 0,
                    pull_requests: 0,
                    facts: vec![statement],
                };
                report.counts.row(&row);
                report.rows.push(row);
            }
            None => report.dropped = report.dropped.saturating_add(1),
        }
    }
}

/// What needs the reader first; inside an outcome families stay together, a
/// supervisor before its helpers.
fn order(all: &[Read], rows: &mut [Row]) {
    let place: HashMap<TerminalUid, usize> = in_order(all)
        .into_iter()
        .enumerate()
        .map(|(place, at)| (all[at].history.uid(), place))
        .collect();
    rows.sort_by_key(|row| {
        (
            row.outcome,
            row.is_unknown(),
            place.get(&row.uid).copied().unwrap_or(usize::MAX),
            row.from,
        )
    });
}

fn lane(all: &[Read], at: usize) -> Lane {
    let read = &all[at];
    let known = &read.history.known;
    Lane {
        uid: known.uid,
        terminal: naming::terminal(&known.record),
        host: words::name(&known.host),
        under: read.parent.map(|parent| all[parent].history.uid()),
        spans: lanes::abridged(&read.spans, usize::MAX),
    }
}

fn supervisors(all: &[Read], rows: &[Row]) -> Vec<Supervisor> {
    in_order(all)
        .into_iter()
        .filter_map(|at| {
            let read = &all[at];
            let helpers: Vec<TerminalUid> = helpers(all, at)
                .map(|helper| helper.history.uid())
                .collect();
            if helpers.is_empty() {
                return None;
            }
            let mut counts = Counts {
                terminals: count(helpers.len()),
                ..Counts::default()
            };
            rows.iter()
                .filter(|row| helpers.contains(&row.uid))
                .for_each(|row| counts.row(row));
            Some(Supervisor {
                uid: read.history.uid(),
                terminal: naming::terminal(&read.history.known.record),
                helpers,
                counts,
                last_shown: read.history.shown.last().map(|stretch| stretch.last.at),
            })
        })
        .collect()
}

/// The night's gaps. One interruption that reached many terminals is one
/// entry, and none is left out: when there are too many they are summed up.
fn missing(all: &[Read], host: &[Gap]) -> Vec<Missing> {
    let entry = |gap: &Gap, uids: Vec<TerminalUid>| Missing {
        cause: gap.cause,
        from: gap.from,
        to: gap.to,
        stretches: 1,
        ms: gap.to.since(gap.from),
        lines: gap.lines,
        uids,
    };
    let mut found: Vec<Missing> = host.iter().map(|gap| entry(gap, Vec::new())).collect();
    let mut own: Vec<(TerminalUid, Gap)> = all
        .iter()
        .flat_map(|read| {
            read.history
                .gaps
                .iter()
                .map(|gap| (read.history.uid(), *gap))
        })
        // The host's journal says the same for all of them.
        .filter(|(_, gap)| {
            !host.iter().any(|whole| {
                whole.from.0 <= gap.from.0.saturating_add(TOGETHER_MS)
                    && gap.to.0 <= whole.to.0.saturating_add(TOGETHER_MS)
            })
        })
        .collect();
    own.sort_by_key(|(_, gap)| (gap.from, gap.cause));
    let is_late =
        |gap: &Gap| gap.cause == GapCause::BeforeRecording && gap.to.since(gap.from) < LATE_MS;
    let (late, own): (Vec<_>, Vec<_>) = own.into_iter().partition(|(_, gap)| is_late(gap));
    let late = late.into_iter().map(|(uid, gap)| entry(&gap, vec![uid]));
    let late = late.reduce(|mut all, one| {
        all.stretches = all.stretches.saturating_add(1);
        all.ms = all.ms.max(one.ms);
        all.to = all.to.max(one.to);
        all.lines = add(all.lines, one.lines);
        all.uids.extend(one.uids);
        all
    });
    let whole = found.len();
    for (uid, gap) in &own {
        let near = |a: Moment, b: Moment| a.0.abs_diff(b.0) <= TOGETHER_MS;
        let same = found[whole..].iter_mut().rev().take(64).find(|one| {
            one.cause == gap.cause
                && near(one.from, gap.from)
                && near(one.to, gap.to)
                && !one.uids.contains(uid)
        });
        match same {
            Some(one) => {
                one.uids.push(*uid);
                one.from = one.from.min(gap.from);
                one.to = one.to.max(gap.to);
                one.ms = one.to.since(one.from);
                one.lines = add(one.lines, gap.lines);
            }
            None => found.push(entry(gap, vec![*uid])),
        }
    }
    if found.len() > MAX_MISSING {
        found = summed(found);
    }
    found.extend(late);
    found.sort_by_key(|one| (one.from, one.cause));
    found
}

/// Lost lines add up only when all are known.
fn add(one: Option<u64>, other: Option<u64>) -> Option<u64> {
    Some(one?.saturating_add(other?))
}

fn summed(all: Vec<Missing>) -> Vec<Missing> {
    let mut found: Vec<Missing> = Vec::new();
    for one in all {
        match found.iter_mut().find(|sum| sum.cause == one.cause) {
            Some(sum) => {
                sum.from = sum.from.min(one.from);
                sum.to = sum.to.max(one.to);
                sum.stretches = sum.stretches.saturating_add(one.stretches);
                sum.ms = sum.ms.saturating_add(one.ms);
                sum.lines = add(sum.lines, one.lines);
                // Empty means the whole host, and stays so.
                if sum.uids.is_empty() || one.uids.is_empty() {
                    sum.uids.clear();
                } else {
                    for uid in one.uids {
                        if !sum.uids.contains(&uid) {
                            sum.uids.push(uid);
                        }
                    }
                }
            }
            None => found.push(one),
        }
    }
    found
}
