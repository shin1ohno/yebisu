//! What the records say about the program itself: runs, stops and gaps, and
//! with them how each wait ended.

use super::{
    clock::{At, HOST_CLOCK_MS, Span, bounded},
    index::{Index, Question, Wait},
    input::SOURCES_GAP,
    row::{End, Ended, Reason},
};
use crate::{
    desk::Closed,
    id::{Epoch, RequestId},
    record::{EndedBy, Event, Handed, Line, Proof},
};
use std::collections::HashSet;

/// After its questions ended, a program still tells the devices before it writes
/// that it stopped.
const STOPPING_MS: i64 = 10_000;

/// Something that made the program give up its questions.
struct Break {
    position: usize,
    mono: i64,
    epoch: Epoch,
    /// The source that missed changes; `None` for a stop, and when all did.
    source: Option<String>,
    stop: bool,
}

/// What a record says about its own program.
#[derive(Default)]
struct Runs {
    breaks: Vec<Break>,
    /// Lines at which a run was over: a `stop`, or the first line of the next.
    overs: Vec<usize>,
    trials: HashSet<Epoch>,
}

pub(super) struct History<'i, 'a> {
    pub index: &'i Index<'a>,
    runs: Vec<Runs>,
    /// Wall times and places of the hub's lines, without those that were
    /// written while its clock was wrong.
    hub_times: Vec<(i64, usize)>,
}

impl<'i, 'a> History<'i, 'a> {
    pub fn new(index: &'i Index<'a>) -> Self {
        let runs = index
            .records
            .iter()
            .map(|record| {
                let mut runs = Runs {
                    trials: record.trials(),
                    ..Runs::default()
                };
                let mut epoch = None;
                for (position, line) in record.lines.iter().enumerate() {
                    if epoch.replace(line.epoch) != Some(line.epoch) {
                        runs.overs.push(position);
                    }
                    let source = match &line.event {
                        Event::Stop {} => {
                            runs.overs.push(position);
                            None
                        }
                        Event::Gap { source } => {
                            Some(source.clone()).filter(|source| source != SOURCES_GAP)
                        }
                        _ => continue,
                    };
                    runs.breaks.push(Break {
                        position,
                        mono: At::new(0, position, line).mono,
                        epoch: line.epoch,
                        source,
                        stop: matches!(line.event, Event::Stop {}),
                    });
                }
                runs
            })
            .collect();
        let hub = index.hub.map(|hub| &index.records[hub]);
        Self {
            index,
            runs,
            hub_times: hub.map_or_else(Vec::new, |hub| rising(&hub.lines)),
        }
    }

    /// How many lines the hub's record had when the wait began, at least and at
    /// most. For another host only its clock says when that was, but the line
    /// with which the hub first names the question is certainly later.
    pub fn at_hub(&self, question: &Question<'_>, wait: &Wait<'_>) -> (usize, usize) {
        let Some(hub) = self.index.hub.filter(|hub| *hub != wait.at.record) else {
            return (wait.at.position, wait.at.position);
        };
        let wall = self.index.clocks.hub_wall(&wait.at);
        let next = self.hub_times.partition_point(|(held, _)| *held < wall);
        let all = self.index.records[hub].lines.len();
        let position = self.hub_times.get(next).map_or(all, |(_, at)| *at);
        match &question.at_hub {
            Some(named) => (position.min(named.position), named.position),
            None => (position, position),
        }
    }

    pub fn in_trial(&self, question: &Question<'_>, wait: &Wait<'_>) -> bool {
        let trial = |at: &At| self.runs[at.record].trials.contains(&at.epoch);
        trial(&wait.at) || question.at_hub.as_ref().is_some_and(trial)
    }

    /// From the moment the agent began to wait to `at`.
    pub fn to(&self, wait: &Wait<'_>, at: &At) -> Span {
        let span = self
            .index
            .clocks
            .between(&wait.at, at)
            .later_by(wait.lead_ms);
        let unsure = if wait.copy { HOST_CLOCK_MS } else { 0 };
        Span {
            ms: span.ms,
            low_ms: span.low_ms - unsure,
            high_ms: span.high_ms + unsure,
        }
        .not_negative()
    }

    /// How and when the wait ended, and the line that says so.
    pub fn end(&self, question: &Question<'_>, wait: &Wait<'_>) -> Option<(End, At)> {
        let found = |by, at: &At| {
            let after = self.to(wait, at);
            Some((End { by, after }, *at))
        };
        let runs = &self.runs[wait.at.record];
        // A run that is over took its open questions with it. The end of a run
        // of the hub does not end a question of another host.
        let next = runs
            .overs
            .partition_point(|position| *position <= wait.at.position);
        let over = runs.overs.get(next).filter(|_| !wait.copy);
        let resolved = home(&question.resolved, wait, |(at, ..)| (true, at)).filter(|(at, ..)| {
            at.record != wait.at.record || over.is_none_or(|over| at.position < *over)
        });
        let handed = home(&question.handed, wait, |(at, ..)| (true, at));
        let handed = handed.map(|(at, request, result)| {
            let proof = proof(question, wait, *request);
            (at, *result, result.with(proof))
        });
        if let Some((at, by, reason)) = resolved {
            let by = match by {
                _ if *reason == Closed::Withdrawn && self.gave_up(wait, at) => Ended::Program,
                // The agent said later that the terminal had been faster.
                EndedBy::Device if matches!(handed, Some((_, Handed::Started, Handed::Lost))) => {
                    Ended::Terminal
                }
                EndedBy::Device => Ended::Device,
                EndedBy::Terminal => Ended::Terminal,
                EndedBy::Expiry => Ended::Expiry,
                EndedBy::AgentGone => Ended::AgentGone,
                EndedBy::NoRoom => Ended::NoRoom,
            };
            return found(by, at);
        }
        if let Some((at, _, result)) = handed {
            let by = match result {
                Handed::Applied | Handed::Started => Ended::Device,
                Handed::Lost => Ended::Terminal,
                Handed::Unknown => Ended::Program,
            };
            return found(by, at);
        }
        let position = over?;
        let line = &self.index.records[wait.at.record].lines[*position];
        found(Ended::Program, &At::new(wait.at.record, *position, line))
    }

    /// Whether the program itself withdrew the question: a gap of the same
    /// source or of all lies within a second of the end, or it stopped then.
    fn gave_up(&self, wait: &Wait<'_>, at: &At) -> bool {
        const NEAR: usize = 16;
        let breaks = &self.runs[at.record].breaks;
        let next = breaks.partition_point(|held| held.position < at.position);
        let stopped = breaks[next..].iter().find(|held| held.stop);
        if stopped.is_some_and(|stop| {
            stop.epoch == at.epoch && (0..=STOPPING_MS).contains(&(stop.mono - at.mono))
        }) {
            return true;
        }
        breaks[next.saturating_sub(NEAR)..]
            .iter()
            .take(2 * NEAR)
            .any(|held| {
                held.epoch == at.epoch
                    && held.position > wait.at.position
                    && (held.mono - at.mono).abs() <= 1_000
                    && held
                        .source
                        .as_ref()
                        .is_none_or(|source| source == wait.source)
            })
    }

    /// For a question of a satellite that the hub did not push: the last thing
    /// the hub wrote about itself or about the link to that host.
    pub fn why_not_sent(&self, wait: &Wait<'_>, position: usize) -> Reason {
        const NEAR: usize = 10_000;
        let other = |hub: &usize| *hub != wait.at.record;
        let Some(hub) = self.index.hub.filter(other) else {
            return Reason::NotSent;
        };
        let lines = &self.index.records[hub].lines;
        let position = position.min(lines.len());
        // A crash writes no `stop`: then the next line is of a new run.
        let runs = (position.checked_sub(1), lines.get(position));
        if let (Some(before), Some(next)) = runs
            && lines[before].epoch != next.epoch
        {
            return Reason::HubDown;
        }
        for line in lines[..position].iter().rev().take(NEAR) {
            match &line.event {
                Event::LinkDown { host } if *host == wait.host => return Reason::LinkDown,
                Event::LinkUp { host } if *host == wait.host => return Reason::NotSent,
                Event::Stop {} => return Reason::HubDown,
                // Links do not outlive a run.
                Event::Start { .. } => return Reason::LinkDown,
                _ => {}
            }
        }
        Reason::NotSent
    }
}

/// The longest series of lines whose wall times never go back. A clock that was
/// wrong for a moment, a week ahead or in 1970, puts its lines outside.
fn rising(lines: &[Line]) -> Vec<(i64, usize)> {
    // `ends[n]` is the line with the earliest time that ends a series of n + 1.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(lines.len());
    for (position, line) in lines.iter().enumerate() {
        let length = ends.partition_point(|end| lines[*end].at_ms <= line.at_ms);
        before.push(length.checked_sub(1).map(|last| ends[last]));
        match ends.get_mut(length) {
            Some(end) => *end = position,
            None => ends.push(position),
        }
    }
    let mut series = Vec::with_capacity(ends.len());
    let mut next = ends.last().copied();
    while let Some(position) = next {
        series.push((bounded(lines[position].at_ms), position));
        next = before[position];
    }
    series.reverse();
    series
}

/// Who allowed the call of a press, if the agent has said so later.
pub(super) fn proof(question: &Question<'_>, wait: &Wait<'_>, request: RequestId) -> Option<Proof> {
    let said = home(&question.proved, wait, |(at, held, _)| {
        (*held == request, at)
    });
    said.map(|(.., proof)| *proof)
}

/// The first entry that fits: the asking host's own lines before copies of them.
pub(super) fn home<'e, T>(
    entries: &'e [T],
    wait: &Wait<'_>,
    fits: impl Fn(&'e T) -> (bool, &'e At),
) -> Option<&'e T> {
    let mut fitting = entries.iter().filter(|entry| fits(entry).0);
    fitting
        .clone()
        .find(|entry| fits(entry).1.record == wait.at.record)
        .or_else(|| fitting.next())
}
