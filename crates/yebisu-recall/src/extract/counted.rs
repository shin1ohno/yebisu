//! Rows that count: a clock, a spinner with its seconds, a progress. They are
//! most of what a terminal shows while a program works, and each state is
//! written, for a person may remember any of them. So they leave in a form that
//! takes little room: all states of one row together, without what search never
//! sees.

use super::{
    chain::{Item, OPEN_MS},
    news::{AWAY_MS, FLICKER_MS},
    row::{Row, without_bullet},
};
use crate::{model::Moment, normal::fold};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// States of a row that leave together, and the next one's joint for each.
pub(super) type Rows = (Vec<Item>, Vec<bool>);

/// Puts the runs of joined rows that differ in their numbers only behind one
/// another, in the order in which the first of each kind came. Words that did
/// not go away meanwhile are written once, and so are the rows above and below
/// that a run was written with because a phrase may run into them.
pub(super) fn sort(items: Vec<Item>, joins: &[bool]) -> Rows {
    let mut kinds: HashMap<String, usize> = HashMap::new();
    let mut sorted: Vec<Vec<Vec<Item>>> = Vec::new();
    let mut said = Said::default();
    let mut run = Vec::new();
    for (item, joins) in items.into_iter().zip(joins) {
        run.push(item);
        if *joins {
            continue;
        }
        let run = said.news(std::mem::take(&mut run));
        if run.is_empty() {
            continue;
        }
        let kind = *kinds.entry(kind(&run)).or_insert_with(|| {
            sorted.push(Vec::new());
            sorted.len() - 1
        });
        if let Some(runs) = sorted.get_mut(kind) {
            runs.push(run);
        }
    }
    let mut out: Rows = (Vec::new(), Vec::new());
    for runs in sorted {
        let leads = leads(&runs);
        for run in runs {
            let last = run.len() - 1;
            for (at, (mut item, lead)) in run.into_iter().zip(&leads).enumerate() {
                if last == 0 {
                    item.until = roughly(item.place.at, item.until);
                }
                item.row = with_lead(item.row, lead);
                out.0.push(item);
                out.1.push(at < last);
            }
        }
    }
    out
}

/// Folded characters on either side of a joint that a remembered phrase may
/// reach into.
const REACH: usize = 40;

/// The rows of a chain so far, and what runs from one into the next.
#[derive(Default)]
struct Said {
    rows: HashSet<u64>,
    joints: HashMap<(String, String), Joint>,
}

/// Where two rows met.
struct Joint {
    /// When they did in the copy that was kept last.
    kept: Moment,
    /// Until when they did at all.
    until: Moment,
}

impl Said {
    /// What is left of a run without the rows at its ends that say nothing new,
    /// neither alone nor together with their neighbour.
    fn news(&mut self, mut run: Vec<Item>) -> Vec<Item> {
        let is_new: Vec<bool> = run
            .iter()
            .map(|item| self.rows.insert(item.row.words) || item.news)
            .collect();
        let joints: Vec<bool> = run
            .windows(2)
            .map(|pair| self.joins_anew(&pair[0], &pair[1]))
            .collect();
        // A joint needs both of its rows.
        let first = is_new.iter().position(|new| *new).unwrap_or(run.len());
        let first = first.min(joints.iter().position(|new| *new).unwrap_or(run.len()));
        let last = is_new.iter().rposition(|new| *new).map_or(0, |at| at + 1);
        let last = last.max(joints.iter().rposition(|new| *new).map_or(0, |at| at + 2));
        run.truncate(last);
        run.drain(..first.min(last));
        run
    }

    /// Whether what runs from one row into the next is to be written. A copy says
    /// when the two met, but not for how long: the number in it was soon another.
    /// So one is written for each minute that they stood.
    fn joins_anew(&mut self, above: &Item, below: &Item) -> bool {
        let (tail, head) = (&above.row.folded, &below.row.folded);
        let from = tail.char_indices().rev().nth(REACH - 1);
        let to = head.char_indices().nth(REACH);
        let tail = &tail[from.map_or(0, |(at, _)| at)..];
        let head = &head[..to.map_or(head.len(), |(at, _)| at)];
        let at = above.place.at.max(below.place.at);
        let until = above.until.min(below.until).max(at);
        let away = match above.news || below.news {
            true => FLICKER_MS,
            false => AWAY_MS,
        };
        let mut is_new = false;
        let joint = self.joints.entry((tail.to_owned(), head.to_owned()));
        let joint = joint.or_insert_with(|| {
            is_new = true;
            Joint { kept: at, until }
        });
        is_new |= at.since(joint.until) >= away || at.since(joint.kept) >= OPEN_MS;
        if is_new {
            joint.kept = at;
        }
        joint.until = joint.until.max(until);
        is_new
    }
}

/// What all states of a kind begin with, for each of its rows: as the first of
/// them did. Search knows the asterisk, so a row gets that only if each had it.
fn leads(runs: &[Vec<Item>]) -> Vec<String> {
    let first = runs.first().map_or(&[][..], Vec::as_slice);
    (0..first.len())
        .map(|at| {
            let states = runs.iter().filter_map(|run| run.get(at));
            let mut leads = states.map(|item| lead(&item.row.text));
            let first = leads.next().unwrap_or_default();
            let bare = |lead: &&str| !lead.contains('*');
            let found = Some(first).filter(bare).or_else(|| leads.find(bare));
            found.unwrap_or(first).to_owned()
        })
        .collect()
}

/// The words of a run without their numbers.
fn kind(run: &[Item]) -> String {
    let mut kind = String::new();
    for item in run {
        let words = item.row.folded.chars();
        kind.extend(words.filter(|c| !c.is_ascii_digit()));
        kind.push('\n');
    }
    kind
}

/// What stands before the first letter that search knows: blanks and the sign
/// that turns.
fn lead(text: &str) -> &str {
    // Signs say something, though they are not searched for alone.
    let signs = ['>', '|', '\u{fe65}', '\u{ff1e}', '\u{ff5c}'];
    let mut folded = String::new();
    let mut counts = |c: char| {
        folded.clear();
        fold(c.encode_utf8(&mut [0; 4]), &mut folded);
        !folded.is_empty()
    };
    let words = without_bullet(text).trim_start_matches(|c| !counts(c));
    let lead = &text[..text.len() - words.len()];
    &lead[..lead.find(signs).unwrap_or(lead.len())]
}

/// The same row behind another turn of its sign.
fn with_lead(row: Arc<Row>, wanted: &str) -> Arc<Row> {
    let own = lead(&row.text);
    if own == wanted {
        return row;
    }
    let mut turned = (*row).clone();
    turned.text.replace_range(..own.len(), wanted);
    Arc::new(turned)
}

/// A moment up to which the state stood as well. It is at least half as long
/// after the first one, and never that one itself.
fn roughly(from: Moment, until: Moment) -> Moment {
    match until.since(from).checked_ilog2() {
        Some(power) => from.plus(1 << power),
        None => until,
    }
}

#[cfg(test)]
#[path = "counted_tests.rs"]
mod tests;
