//! Puts a night together: reads every terminal, judges its tasks, looks for
//! stretches without supervision, and orders the rows.

use super::{
    Answered, Beside, By, Counts, Fact, FullReport, Lane, Missing, NamedBy, Outcome, Report, Row,
    Span, Supervisor, VERSION,
    check::{Draft, Screens},
    family::{self, fold, helpers, in_order, link, needs_a_supervisor},
    fit,
    glance::Glance,
    history::{History, Reader},
    join::{self, Heard, Sentences},
    lanes,
    marks::{Mark, Marker, What, Writer},
    naming::{self, Hints},
    plain, repository,
    source::Source,
    supervision::{self, Helper},
    tasks::{self, Cut, Task},
    told,
    verdict::{
        self, Judged,
        credit::{Credit, Requests, request_key},
    },
    words,
};
use crate::{
    Error, Result,
    model::{Gap, GapCause, Moment, Origin, Place, Status, TerminalUid},
};
use std::collections::{HashMap, HashSet};

/// Gaps listed one by one; beyond it they are summed up by cause.
const MAX_MISSING: usize = 24;
/// A terminal that was recorded so soon after it began is one of many.
pub(super) const LATE_MS: u64 = 1_000;
/// The same interruption reaches every terminal within this time.
pub(super) const TOGETHER_MS: u64 = 5_000;
/// A shorter wait for an answer held nothing up.
const WAITED_MS: u64 = 60_000;
/// Waits of one terminal that are told.
const MAX_WAITS: usize = 16;
/// A supervisor hears of the end of its helper within this time.
const BACK_MS: u64 = 60_000;

/// One terminal, read.
pub(super) struct Read {
    pub history: History,
    pub marks: Vec<Mark>,
    cut: Cut,
    /// Stretches in which it was not recorded, in order and apart.
    blind: Vec<(Moment, Moment)>,
    spans: Vec<Span>,
    /// Its supervisor, or the agent whose command it was.
    pub parent: Option<usize>,
    /// It takes tasks and speaks in turns.
    pub agent: bool,
    /// It was a command of its parent's: `hc run cargo test`.
    pub folded: bool,
    /// What it showed of the sessions whose records were read.
    pub heard: Heard,
    /// Somewhere on its screens stands that something is committed.
    pub speaks_of_commits: bool,
}

impl Read {
    /// Whether it was recorded at a moment, and there.
    pub fn was_recorded(&self, at: Moment) -> bool {
        let history = &self.history;
        history.from <= at
            && at <= history.to
            && !self.blind.iter().any(|(from, to)| *from <= at && at <= *to)
    }

    /// Whether something was at work here from one moment to another.
    pub fn works(&self, from: Moment, to: Moment) -> bool {
        supervision::at_work(&self.spans).any(|(start, end)| start <= to && end >= from)
    }
}

pub(super) fn night(source: &mut impl Source, from: Moment, to: Moment) -> Result<FullReport> {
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
    let sessions = source.sessions(from, to);
    let sentences = Sentences::of(&sessions);
    let mut all = Vec::new();
    for known in source.terminals() {
        // Imported session records are text; there is no screen to show.
        let replays = matches!(known.record.origin, Origin::Core | Origin::Herdr1);
        if replays && known.record.created <= to {
            all.extend(read(source, known, &sentences, &host, from, to));
        }
    }
    all.sort_by_key(|read| (read.history.from, read.history.known.record.address.clone()));
    let (records, own) = join::join(&sentences, &all);
    for (read, own) in all.iter_mut().zip(own) {
        let own: Vec<_> = own.into_iter().map(|index| &sessions[index]).collect();
        if !own.is_empty() {
            read.agent = true;
            told::tell(&mut read.history, &mut read.marks, &own);
        }
        read.spans = lanes::spans(&read.history, &read.blind, to);
    }
    link(&mut all);
    fold(&mut all);
    let mut folders: Vec<String> = all.iter().flat_map(repository::folders).collect();
    folders.sort_unstable();
    folders.dedup();
    let mut found = source.repositories(&folders, from, to);
    found.clean();
    repository::credit(&mut all, &mut found);
    for read in &mut all {
        read.cut = tasks::cut(&read.history, &read.marks);
    }

    let mut report = Report {
        version: VERSION,
        from,
        to,
        ..Report::default()
    };
    let mut beside = Beside {
        records,
        unread: found.unread,
        excluded: count(found.excluded.len()),
        ..Beside::default()
    };
    let mut screens = Screens::new(source);
    let order_of_age = in_order(&all);
    let mut judged = Vec::new();
    for at in &order_of_age {
        for row in rows(&all, *at, &mut screens) {
            match row {
                Some((row, credit)) => judged.push((*at, row, credit)),
                None => report.dropped = report.dropped.saturating_add(1),
            }
        }
        unwatched(&all, *at, to, &mut screens, &mut report);
        beside
            .answered
            .extend(answered(&all[*at].history, &mut screens));
    }
    beside.answered.sort_by_key(|one| one.from);
    credit_to_makers(&all, &mut judged);
    for (_, row, _) in judged {
        report.counts.row(&row);
        report.rows.push(row);
    }
    let folded = count(all.iter().filter(|read| read.folded).count());
    report.counts.terminals = count(all.len()).saturating_sub(folded);
    report.counts.unlisted = all
        .iter()
        .fold(folded, |sum, read| sum.saturating_add(read.cut.unlisted));
    // Git has them, and nobody that was recorded made them.
    let all_made = found.all.iter().flat_map(|one| &one.commits);
    let by_nobody = count(all_made.filter(|one| one.by.is_none()).count());
    report.counts.commits = report.counts.commits.saturating_add(by_nobody);
    beside.repositories = found.all;
    order(&all, &mut report.rows);
    report.lanes = order_of_age
        .into_iter()
        .filter(|at| !all[*at].folded)
        .map(|at| lane(&all, at))
        .collect();
    report.missing = missing(&all, &host);
    report.supervisors = supervisors(&all, &report.rows);
    let mut full = FullReport { report, beside };
    fit::fit(&mut full);
    Ok(full)
}

/// Counts every commit and pull request once, for who made it: what a supervisor
/// repeats of its helper's work is not its own, so helpers come first.
fn credit_to_makers(all: &[Read], judged: &mut [(usize, Row, Credit)]) {
    let mut commits: HashSet<u32> = HashSet::new();
    // A bare `#12` is that of an address in the same family. Two projects can
    // both have a number 12.
    let mut families: HashMap<usize, Requests> = HashMap::new();
    let mut addresses: HashSet<String> = HashSet::new();
    let mut order: Vec<usize> = (0..judged.len()).collect();
    order.sort_by_key(|index| std::cmp::Reverse(family::depth(all, judged[*index].0)));
    for index in order {
        let (at, row, credit) = &mut judged[index];
        let before = commits.len();
        commits.extend(&credit.commits);
        row.commits = count(commits.len() - before).saturating_add(credit.unnamed);
        let requests = families.entry(family::root(all, *at)).or_default();
        // By one name, for a screen has the address and gh the number.
        let mut repeated: HashSet<String> = HashSet::new();
        for name in &credit.requests {
            let (_, new) = requests.add(name);
            if new && (name.starts_with('#') || addresses.insert(request_key(name))) {
                row.pull_requests = row.pull_requests.saturating_add(1);
            } else {
                repeated.insert(request_key(name));
            }
        }
        // The reason stays, and so does a merge, which is news of its own.
        let mut first = true;
        row.facts.retain(|statement| {
            std::mem::take(&mut first)
                || !matches!(&statement.fact, Fact::PullRequest { url, merged: false }
                    if repeated.contains(&request_key(url)))
        });
    }
}

fn count(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn read(
    source: &mut impl Source,
    known: super::Known,
    sentences: &Sentences<'_>,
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
    let mut heard = Heard::default();
    let mut speaks_of_commits = false;
    readable &= source
        .each_line(uid, from, to, &mut |line| {
            if !sentences.is_empty() {
                sentences.hear(&line, &mut heard);
            }
            speaks_of_commits |= line.text.contains("ommit") || line.text.contains("コミット");
            marks.take(line);
        })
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
        heard,
        speaks_of_commits,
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
    let mut lost = Vec::new();
    for (at, draft) in judged.facts.into_iter().enumerate() {
        let fact = draft.fact.clone();
        match screens.prove(draft) {
            Some(statement) => facts.push(statement),
            // Without its reason an outcome is only a claim.
            None if at == 0 => return None,
            None => lost.push(fact),
        }
    }
    let kept = facts.iter_mut().map(|one| &mut one.fact);
    fit::count_again(kept, lost.iter());
    let program = task
        .command
        .clone()
        .unwrap_or_else(|| naming::program(&record.argv).to_owned());
    // Under a shell the folder says what was built; the terminal's name does not.
    let folder = task.run.as_ref().filter(|_| task.program.is_some());
    let folder = folder.map(|run| run.dir.as_deref().unwrap_or(&record.cwd));
    let folder = folder.map(words::base_name).filter(|one| !one.is_empty());
    let program = match folder {
        Some(folder) => format!("{program}, in {folder}"),
        None => program,
    };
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

/// The waits for a person that went on, when they took long enough to matter.
fn answered(history: &History, screens: &mut Screens<'_, impl Source>) -> Vec<Answered> {
    let mut all = Vec::new();
    let mut open: Option<(Place, &Status)> = None;
    for (place, status) in tasks::statuses(history) {
        let is_same = open.is_some_and(|(_, before)| Some(before) == status);
        let Some((from, before)) = open.take_if(|_| !is_same) else {
            if open.is_none() && tasks::word(status) == Some(tasks::Word::Blocked) {
                open = status.map(|status| (place, status));
            }
            continue;
        };
        if tasks::word(status) == Some(tasks::Word::Blocked) {
            open = status.map(|status| (place, status));
        }
        if place.at.since(from.at) < WAITED_MS || all.len() >= MAX_WAITS {
            continue;
        }
        let said = words::quote(&before.msg);
        let wanted = said
            .split_once(": ")
            .map_or(said.as_str(), |(_, what)| what);
        let kind = before.kind.as_deref().map(words::name);
        let fact = Fact::Blocked {
            kind: kind.clone(),
            said: said.clone(),
        };
        let draft = Draft::new(fact)
            .shown(history.settled(from, Some(place.at)), wanted)
            .by(By::Status, from, None);
        all.extend(screens.prove(draft).map(|statement| Answered {
            uid: history.uid(),
            from: from.at,
            to: place.at,
            kind,
            said,
            evidence: statement.evidence,
        }));
    }
    all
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
        .filter(|helper| needs_a_supervisor(helper))
        .map(|helper| Helper {
            name: naming::terminal(&helper.history.known.record),
            spans: helper.spans.clone(),
        })
        .collect();
    if helpers.is_empty() {
        return;
    }
    let record = &read.history.known.record;
    // Nobody saw it in a gap. Its record tells whether it did anything, and so does
    // what it had on its screen before and after.
    let mut same = |from: Moment, to: Moment| {
        if let Some(told) = &read.history.told
            && told.covers(from)
        {
            return !told.did(from, to);
        }
        let mut rows = |at: Moment| screens.at(read.history.place_at(at)?);
        let before = rows(from);
        before
            .zip(rows(to.plus(TOGETHER_MS)))
            .is_some_and(|(before, after)| supervision::is_same(&before, &after))
    };
    let found = supervision::unwatched(&read.history, &helpers, &read.blind, to, &mut same);
    for stretch in found {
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
        // What brought it back, when that was no person: a helper that was done.
        let near = |mark: &&Mark| {
            mark.place.at.plus(TOGETHER_MS) >= stretch.to
                && mark.place.at <= stretch.to.plus(BACK_MS)
        };
        let news = read.marks.iter().filter(near).find_map(|mark| {
            let What::Notice(news) = &mark.what else {
                return None;
            };
            let text = format!("<hc>{news}");
            let draft = Draft::new(Fact::Said { text: text.clone() });
            Some(
                draft
                    .shown(mark.place, &text)
                    .shown(read.history.settled(mark.place, None), &text),
            )
        });
        let news = news.and_then(|draft| screens.prove(draft));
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
                    facts: std::iter::once(statement).chain(news).collect(),
                };
                report.counts.row(&row);
                report.rows.push(row);
            }
            None => report.dropped = report.dropped.saturating_add(1),
        }
    }
}

/// What needs the reader first; inside an outcome families stay together, a
/// supervisor before its helpers. Who waits stands in the order of waiting, and
/// what was started again after it failed comes behind what was not.
fn order(all: &[Read], rows: &mut [Row]) {
    let place: HashMap<TerminalUid, usize> = in_order(all)
        .into_iter()
        .enumerate()
        .map(|(place, at)| (all[at].history.uid(), place))
        .collect();
    let again: HashSet<(TerminalUid, Moment)> = rows
        .iter()
        .filter(|row| plain::started_again(rows, row).is_some())
        .map(|row| (row.uid, row.from))
        .collect();
    rows.sort_by_key(|row| {
        (
            row.outcome,
            row.is_unknown(),
            again.contains(&(row.uid, row.from)),
            (row.outcome == Outcome::Waits).then_some(row.until),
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
