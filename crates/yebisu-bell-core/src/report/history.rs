//! What the records say about the program itself: runs, stops and gaps, and
//! with them how each wait ended.

use super::{
    clock::{At, HOST_CLOCK_MS, Span},
    index::{Index, Question, Wait},
    row::{End, Ended, Reason},
};
use crate::{
    desk::Closed,
    id::Epoch,
    record::{EndedBy, Event, Handed},
};
use std::collections::HashSet;

/// Something that made the program give up its questions.
struct Break {
    position: usize,
    mono: i64,
    epoch: Epoch,
    /// The source that missed changes; `None` for a stop.
    source: Option<String>,
}

/// What a record says about its own program.
#[derive(Default)]
struct Runs {
    breaks: Vec<Break>,
    /// Lines at which a run was over: a `stop`, or the `start` of the next.
    overs: Vec<usize>,
    trials: HashSet<Epoch>,
}

pub(super) struct History<'i, 'a> {
    pub index: &'i Index<'a>,
    runs: Vec<Runs>,
    /// The highest wall time up to each line of the hub's record.
    hub_wall: Vec<i64>,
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
                for (position, line) in record.lines.iter().enumerate() {
                    let source = match &line.event {
                        Event::Start { .. } => {
                            runs.overs.push(position);
                            continue;
                        }
                        Event::Stop {} => {
                            runs.overs.push(position);
                            None
                        }
                        Event::Gap { source } => Some(source.clone()),
                        _ => continue,
                    };
                    runs.breaks.push(Break {
                        position,
                        mono: At::new(0, position, line).mono,
                        epoch: line.epoch,
                        source,
                    });
                }
                runs
            })
            .collect();
        let hub_wall = index.hub.map_or_else(Vec::new, |hub| {
            let mut highest = i64::MIN;
            index.records[hub]
                .lines
                .iter()
                .enumerate()
                .map(|(position, line)| {
                    highest = highest.max(At::new(hub, position, line).wall);
                    highest
                })
                .collect()
        });
        Self {
            index,
            runs,
            hub_wall,
        }
    }

    /// How many lines the hub's record had when the wait began.
    pub fn hub_position(&self, wait: &Wait<'_>) -> usize {
        if self.index.hub == Some(wait.at.record) {
            wait.at.position
        } else {
            self.hub_wall.partition_point(|wall| *wall < wait.at.wall)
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
        if let Some((at, by, reason)) = resolved {
            let by = match by {
                _ if *reason == Closed::Withdrawn && self.gave_up(wait, at) => Ended::Program,
                EndedBy::Device => Ended::Device,
                EndedBy::Terminal => Ended::Terminal,
                EndedBy::Expiry => Ended::Expiry,
                EndedBy::AgentGone => Ended::AgentGone,
            };
            return found(by, at);
        }
        if let Some((at, _, result)) = home(&question.handed, wait, |(at, ..)| (true, at)) {
            let by = match result {
                Handed::Applied => Ended::Device,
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
    /// source, or a stop, lies within a second of the end.
    fn gave_up(&self, wait: &Wait<'_>, at: &At) -> bool {
        const NEAR: usize = 16;
        let breaks = &self.runs[at.record].breaks;
        let next = breaks.partition_point(|held| held.position < at.position);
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
