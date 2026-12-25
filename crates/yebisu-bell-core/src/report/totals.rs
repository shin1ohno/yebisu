//! Counts, shares and percentiles over the rows.

use super::{
    Class, End, Ended, FEW, LIMIT_MS, Options, Row, Span, in_range,
    index::Index,
    judge::{Case, Judged},
    small,
};
use crate::{
    desk::{Closed, Outcome},
    id::{DeviceId, QuestionId},
    record::Handed,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// `count` of `of`, and what that says about the true share.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Share {
    pub count: u32,
    pub of: u32,
    /// Not given below [`FEW`] questions.
    pub percent: Option<f64>,
    /// The 95 % Wilson interval. It takes all rows of one question as a single
    /// trial, because devices share the hub, the network and the owner.
    pub low_percent: Option<f64>,
    pub high_percent: Option<f64>,
}

impl Share {
    pub(super) fn new(count: u32, of: u32, questions: u32) -> Self {
        let trials = f64::from(questions.min(of));
        if of == 0 || questions == 0 {
            return Self {
                count,
                of,
                ..Self::default()
            };
        }
        let share = f64::from(count) / f64::from(of);
        // 97.5 % of a normal distribution lie below this.
        const Z: f64 = 1.959_963_985;
        let spread = Z * Z / trials;
        let middle = (share + spread / 2.0) / (1.0 + spread);
        let inner = share * (1.0 - share) / trials + spread / (4.0 * trials);
        let half = Z * inner.sqrt() / (1.0 + spread);
        let few = questions < FEW;
        let decimals = if few { 1.0 } else { 10.0 };
        let round = |share: f64| (share.clamp(0.0, 1.0) * 100.0 * decimals).round() / decimals;
        // One miss must stay visible, however many arrived.
        let percent = if count < of {
            round(share).min(99.9)
        } else {
            100.0
        };
        Self {
            count,
            of,
            percent: (!few).then_some(percent),
            low_percent: Some(round(middle - half)),
            high_percent: Some(round(middle + half)),
        }
    }
}

/// Rows, or questions, by class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    /// Different questions.
    pub questions: u32,
    pub rows: u32,
    pub arrived: u32,
    pub late: u32,
    pub twice: u32,
    pub never: u32,
    pub uncertain: u32,
    pub not_needed: u32,
    /// Those whose class a later receipt could still change.
    pub unsettled: u32,
    /// Arrived of all rows but `not_needed`.
    pub share: Share,
}

impl Tally {
    fn of<'r>(rows: impl Iterator<Item = (QuestionId, Class, bool)> + 'r) -> Self {
        let mut tally = Self::default();
        let mut questions = HashSet::new();
        let mut needed = HashSet::new();
        for (question, class, settled) in rows {
            tally.rows += 1;
            questions.insert(question);
            let count = match class {
                Class::Arrived => &mut tally.arrived,
                Class::Late => &mut tally.late,
                Class::Twice => &mut tally.twice,
                Class::Never => &mut tally.never,
                Class::Uncertain => &mut tally.uncertain,
                Class::NotNeeded => &mut tally.not_needed,
            };
            *count += 1;
            tally.unsettled += u32::from(!settled);
            if class != Class::NotNeeded {
                needed.insert(question);
            }
        }
        tally.questions = small(questions.len());
        tally.share = Share::new(
            tally.arrived,
            tally.rows - tally.not_needed,
            small(needed.len()),
        );
        tally
    }

    fn rows<'r>(rows: impl Iterator<Item = &'r Row> + 'r) -> Self {
        Self::of(rows.map(|row| (row.question, row.class, row.settled)))
    }
}

/// The tally of one kind of device or of one device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub kind: String,
    pub device: Option<DeviceId>,
    pub tally: Tally,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notices {
    /// Each question once, by its best device.
    pub by_question: Tally,
    /// Every row.
    pub all: Tally,
    pub by_kind: Vec<Group>,
    pub by_device: Vec<Group>,
    /// Paired watches that show the notices of their iPhone. What they show
    /// cannot be measured, so they have no rows.
    pub mirroring: u32,
}

/// Lengths of time over all entries that could be measured. A percentile is the
/// smallest measured value that this share of the values does not exceed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    pub measured: u32,
    /// Left out because the error is larger than the limit.
    pub unsure: u32,
    /// Left out because one end is not on record.
    pub missing: u32,
    pub median_ms: Option<i64>,
    /// Given from 10 values on; below that it would only repeat the longest.
    pub p90_ms: Option<i64>,
    /// Given from 20 values on.
    pub p95_ms: Option<i64>,
    pub max_ms: Option<i64>,
}

impl Times {
    fn of(spans: impl Iterator<Item = Option<Span>>) -> Self {
        let mut times = Self::default();
        let mut values = Vec::new();
        for span in spans {
            match span {
                None => times.missing += 1,
                Some(span) if span.error_ms() > LIMIT_MS => times.unsure += 1,
                Some(span) => values.push(span.ms),
            }
        }
        values.sort_unstable();
        times.measured = small(values.len());
        let rank = |percent: usize| {
            let rank = (values.len() * percent).div_ceil(100);
            values.get(rank.saturating_sub(1)).copied()
        };
        times.median_ms = rank(50);
        times.p90_ms = rank(90).filter(|_| values.len() >= 10);
        times.p95_ms = rank(95).filter(|_| values.len() >= 20);
        times.max_ms = values.last().copied();
        times
    }
}

/// How the questions ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ends {
    pub device: u32,
    pub terminal: u32,
    pub expiry: u32,
    pub agent_gone: u32,
    #[serde(default)]
    pub no_room: u32,
    pub program: u32,
    /// Still open at the end of the record.
    pub open: u32,
}

/// Where a person answered: `terminal`, or the surface the device named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Surface {
    pub name: String,
    pub share: Share,
}

/// Answers that were not accepted, each press once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// Too late: the sum of the next five.
    pub late: u32,
    pub answered: u32,
    pub answered_at_terminal: u32,
    pub expired: u32,
    pub withdrawn: u32,
    pub unknown_question: u32,
    pub changed: u32,
    pub not_offered: u32,
    pub needs_more_trust: u32,
    pub unauthorized: u32,
    pub malformed: u32,
    pub host_unreachable: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answers {
    /// Accepted answers of devices, by what the agent did with them. A
    /// `started` one counts as what the agent said about it later.
    pub applied: u32,
    /// The allowed call began, and the agent never said who had allowed it.
    pub started: u32,
    pub lost: u32,
    pub unknown: u32,
    /// Accepted, but no line says how the hand-over ended.
    pub unfinished: u32,
    /// Shares of the questions a person answered, most used first.
    pub surfaces: Vec<Surface>,
    pub ends: Ends,
    pub refused: Refused,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub notices: Notices,
    /// Over the questions that needed a notice: the first device to alert.
    pub wait_to_first_notice: Times,
    /// Over the rows that needed a notice.
    pub wait_to_notice: Times,
    /// Over the accepted answers of devices.
    pub press_to_decision: Times,
    /// Over the answers an agent took from a device.
    pub press_to_resume: Times,
    pub wait_to_resume: Times,
    pub answers: Answers,
}

pub(super) fn count(index: &Index<'_>, judged: &Judged, options: &Options) -> Totals {
    let cases = &judged.cases;
    let rows = || cases.iter().flat_map(|case| &case.rows);
    let accepted = || cases.iter().filter_map(|case| case.accepted.as_ref());
    let applied = || accepted().filter(|accepted| accepted.handed == Some(Handed::Applied));
    Totals {
        notices: notices(index, cases),
        wait_to_first_notice: Times::of(
            cases
                .iter()
                .filter(|case| {
                    let mut rows = case.rows.iter();
                    rows.any(|row| row.class != Class::NotNeeded)
                })
                .map(|case| {
                    let notices = case.rows.iter().filter_map(|row| row.notice);
                    notices.min_by_key(|notice| notice.ms)
                }),
        ),
        wait_to_notice: Times::of(
            rows()
                .filter(|row| row.class != Class::NotNeeded)
                .map(|row| row.notice),
        ),
        press_to_decision: Times::of(
            accepted().map(|answer| answer.pressed.map(|pressed| answer.decided.since(pressed))),
        ),
        press_to_resume: Times::of(applied().map(|answer| {
            let (resumed, pressed) = (answer.resumed?, answer.pressed?);
            Some(resumed.since(pressed))
        })),
        wait_to_resume: Times::of(applied().map(|answer| answer.resumed)),
        answers: answers(index, judged, options),
    }
}

fn notices(index: &Index<'_>, cases: &[Case]) -> Notices {
    let rows = || cases.iter().flat_map(|case| &case.rows);
    let mut kinds: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    let mut devices: BTreeMap<(&str, DeviceId), Vec<&Row>> = BTreeMap::new();
    for row in rows() {
        kinds.entry(&row.device_kind).or_default().push(row);
        devices
            .entry((&row.device_kind, row.device))
            .or_default()
            .push(row);
    }
    let group = |kind: &str, device, rows: Vec<&Row>| Group {
        kind: kind.to_owned(),
        device,
        tally: Tally::rows(rows.into_iter()),
    };
    let mirroring = index
        .devices
        .values()
        .filter(|device| !device.has_notices());
    Notices {
        by_question: Tally::of(cases.iter().filter_map(best)),
        all: Tally::rows(rows()),
        by_kind: kinds
            .into_iter()
            .map(|(kind, rows)| group(kind, None, rows))
            .collect(),
        by_device: devices
            .into_iter()
            .map(|((kind, device), rows)| group(kind, Some(device), rows))
            .collect(),
        mirroring: small(mirroring.count()),
    }
}

/// The class of a question is the best any device got. It was not needed only
/// if no device needed it.
fn best(case: &Case) -> Option<(QuestionId, Class, bool)> {
    let rank = |class| match class {
        Class::Arrived => 0,
        Class::Twice => 1,
        Class::Uncertain => 2,
        Class::Late => 3,
        Class::Never => 4,
        Class::NotNeeded => 5,
    };
    let row = case.rows.iter().min_by_key(|row| rank(row.class))?;
    // Nothing is better than one notice in time.
    let final_best = |row: &Row| row.class == Class::Arrived && row.settled;
    let settled = case.rows.iter().any(final_best) || case.rows.iter().all(|row| row.settled);
    Some((row.question, row.class, settled))
}

fn answers(index: &Index<'_>, judged: &Judged, options: &Options) -> Answers {
    let mut answers = Answers {
        applied: 0,
        started: 0,
        lost: 0,
        unknown: 0,
        unfinished: 0,
        surfaces: Vec::new(),
        ends: Ends::default(),
        refused: refused(index, judged, options),
    };
    let mut surfaces: BTreeMap<&str, u32> = BTreeMap::new();
    for case in &judged.cases {
        let handed = case.accepted.as_ref().map(|accepted| accepted.handed);
        match handed {
            Some(Some(Handed::Applied)) => answers.applied += 1,
            Some(Some(Handed::Started)) => answers.started += 1,
            Some(Some(Handed::Lost)) => answers.lost += 1,
            Some(Some(Handed::Unknown)) => answers.unknown += 1,
            Some(None) => answers.unfinished += 1,
            None => {}
        }
        let ends = &mut answers.ends;
        let by = case.end.map(|End { by, .. }| by);
        *match by {
            Some(Ended::Device) => &mut ends.device,
            Some(Ended::Terminal) => &mut ends.terminal,
            Some(Ended::Expiry) => &mut ends.expiry,
            Some(Ended::AgentGone) => &mut ends.agent_gone,
            Some(Ended::NoRoom) => &mut ends.no_room,
            Some(Ended::Program) => &mut ends.program,
            None => &mut ends.open,
        } += 1;
        match (&case.accepted, handed) {
            (Some(accepted), Some(Some(Handed::Applied))) => {
                *surfaces.entry(&accepted.surface).or_default() += 1;
            }
            _ if by == Some(Ended::Terminal) => *surfaces.entry("terminal").or_default() += 1,
            _ => {}
        }
    }
    let all = surfaces.values().sum();
    answers.surfaces = surfaces
        .into_iter()
        .map(|(name, count)| Surface {
            name: name.to_owned(),
            share: Share::new(count, all, all),
        })
        .collect();
    answers
        .surfaces
        .sort_by_key(|surface| std::cmp::Reverse(surface.share.count));
    answers
}

fn refused(index: &Index<'_>, judged: &Judged, options: &Options) -> Refused {
    let mut refused = Refused::default();
    let mut seen = HashSet::new();
    for (id, question) in &index.questions {
        if judged.excluded_questions.contains(id) {
            continue;
        }
        for (at, device, request, outcome) in &question.decided {
            let inside = in_range(options, u64::try_from(at.wall).unwrap_or(0));
            if !inside || !seen.insert((*device, *request, *id)) {
                continue;
            }
            let (count, late) = match outcome {
                Outcome::Applied | Outcome::Started | Outcome::Lost | Outcome::Unknown => continue,
                Outcome::Closed(Closed::Answered) => (&mut refused.answered, true),
                Outcome::Closed(Closed::AnsweredAtTerminal) => {
                    (&mut refused.answered_at_terminal, true)
                }
                Outcome::Closed(Closed::Expired) => (&mut refused.expired, true),
                Outcome::Closed(Closed::Withdrawn) => (&mut refused.withdrawn, true),
                Outcome::Closed(Closed::UnknownQuestion) => (&mut refused.unknown_question, true),
                Outcome::Changed => (&mut refused.changed, false),
                Outcome::NotOffered => (&mut refused.not_offered, false),
                Outcome::NeedsMoreTrust => (&mut refused.needs_more_trust, false),
                Outcome::Unauthorized => (&mut refused.unauthorized, false),
                Outcome::Malformed => (&mut refused.malformed, false),
                Outcome::HostUnreachable => (&mut refused.host_unreachable, false),
            };
            *count += 1;
            refused.late += u32::from(late);
        }
    }
    refused
}
