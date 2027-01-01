//! Who started whom: supervisors and their helpers, and the commands that are
//! only steps of an agent's own work.

use super::{
    command::Command,
    history::History,
    marks::{Mark, What},
    naming,
    night::{Read, TOGETHER_MS},
    tasks::{self, Word},
    words,
};
use crate::model::{Moment, Place, Status};
use std::{collections::HashMap, sync::Arc};

/// No agent ends a command so soon after its turn began.
const NEWS_MS: u64 = 1_000;
/// A command that took less is listed only when it failed.
const SHORT_MS: u64 = 60_000;
/// An agent that reports nothing is at work while it draws, and so long after.
const DRAWS_MS: u64 = 60_000;

/// A command that an agent ran in a terminal of its own, and waited for, is a
/// step of the agent's work: its results count there, and it is no task by
/// itself. Only one that still waits for an answer stays in sight.
pub(super) fn fold(all: &mut [Read]) {
    for at in 0..all.len() {
        let read = &all[at];
        let Some(parent) = read.parent.filter(|parent| all[*parent].agent) else {
            continue;
        };
        if read.agent || naming::is_shell(&read.history.known.record.argv) {
            continue;
        }
        if !is_step(&read.history, &all[parent].history) {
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
        by: super::By::Program,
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
pub(super) fn link(all: &mut [Read]) {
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
pub(super) fn in_order(all: &[Read]) -> Vec<usize> {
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

/// Whether a status says that the turn is over.
fn is_over(status: Option<&Status>) -> bool {
    matches!(
        tasks::word(status),
        Some(Word::Done | Word::Idle | Word::Gone)
    )
}

/// Whether an agent was still at the work it had started a command for when the
/// command ended. One that runs on after the turn, as a job of an hour does, is
/// a task of its own: nobody reads its result but who looks for it. Of those that
/// still run only one with a name is a task; the others are servers.
fn is_step(child: &History, parent: &History) -> bool {
    let Some(end) = &child.ended else {
        let name = child.known.record.name.as_deref();
        return name.is_none_or(|name| name.trim().is_empty());
    };
    let at = end.place.at;
    // One that was over at once and went well is no news either way.
    if end.code == Some(0) && at.since(child.from) < SHORT_MS {
        return true;
    }
    let mut state = None;
    let mut spoke = false;
    for (place, status) in tasks::statuses(parent) {
        spoke |= status.is_some();
        // A turn that began just now began with the news of this end.
        if place.at.plus(NEWS_MS) <= at || state.is_some() && place.at <= at && is_over(status) {
            state = tasks::word(status).or(state);
        }
    }
    if spoke {
        return matches!(state, Some(Word::Working | Word::Blocked));
    }
    parent
        .shown
        .iter()
        .any(|stretch| stretch.first.at <= at && stretch.last.at.plus(DRAWS_MS) >= at)
}

/// The terminals that this one started and that do work of their own.
pub(super) fn helpers(all: &[Read], at: usize) -> impl Iterator<Item = &Read> {
    all.iter().filter(move |read| {
        let shell = naming::is_shell(&read.history.known.record.argv);
        read.parent == Some(at) && (read.agent || !(read.folded || shell))
    })
}

/// Whether somebody has to look after it. A program that was stopped from outside
/// is no such work, and of one that still runs nobody knows whether it is a server.
pub(super) fn needs_a_supervisor(read: &Read) -> bool {
    let ended = read.history.ended.as_ref();
    read.agent || ended.is_some_and(|end| end.code.is_some() && end.signal.is_none())
}

/// The oldest supervisor above a terminal, or itself.
pub(super) fn root(all: &[Read], at: usize) -> usize {
    ancestors(all, at).last().unwrap_or(at)
}

/// How many supervisors are above a terminal.
pub(super) fn depth(all: &[Read], at: usize) -> usize {
    ancestors(all, at).count()
}

/// Two of one age could name each other, so this ends after so many.
const GENERATIONS: usize = 32;

fn ancestors(all: &[Read], at: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(all[at].parent, |above| all[*above].parent).take(GENERATIONS)
}
