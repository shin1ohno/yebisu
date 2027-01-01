//! What a program says it showed, against what a recording holds.

use crate::replay::{Entry, Player, bytes, gaps};
use std::{collections::BTreeSet, fs, path::Path};
use yebisu_recall::{
    extract::{Extractor, Line},
    model::{Event, Moment, TerminalUid},
};

/// A line as search compares it: a character that is two cells wide in Herdr
/// alone may leave a blank where a line wraps.
fn ink(line: &str) -> String {
    line.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The lines that the recording gives to search, without blanks, and all of
/// them as one text: a match may run across lines that stood below each other,
/// but not across a blank here.
fn extracted(entries: &[Entry]) -> (Vec<String>, String) {
    let (mut lines, mut text) = (Vec::new(), String::new());
    let mut take = |line: Line| {
        lines.push(ink(&line.text));
        text.push_str(&ink(&line.text));
        text.push_str(if line.joins_next { "" } else { " " });
    };
    let mut extractor = Extractor::new(TerminalUid([0; 16]));
    let mut last = Moment(0);
    for (seq, (at, event)) in (0..).zip(entries) {
        last = *at;
        let entry = yebisu_recall::model::Entry {
            at: *at,
            seq,
            event: event.clone(),
        };
        extractor.feed(&entry, &mut take);
    }
    extractor.flush(last.plus(60_000), &mut take);
    (lines, text)
}

/// A line and the moment the program showed it.
type Shot = (Moment, String);

/// Lines a program wrote down itself. Each starts with a word that no other
/// line has.
pub struct Shown {
    lines: Vec<Shot>,
}

#[derive(Debug, Default, Clone)]
pub struct Judgement {
    pub shown: usize,
    pub lost: usize,
    /// Lost and in no declared gap.
    pub undeclared: usize,
    /// Every line scrolled into the replay's history once and in order.
    pub in_order: bool,
    pub twice: usize,
    /// Recorded, but not among the lines that search is made of; and lines
    /// that search has more than once.
    pub unfound: usize,
    pub repeated: usize,
    pub gaps: usize,
    pub events: usize,
    pub bytes: usize,
}

impl Judgement {
    pub fn add(&mut self, other: &Self) {
        self.shown += other.shown;
        self.lost += other.lost;
        self.undeclared += other.undeclared;
        self.twice += other.twice;
        self.unfound += other.unfound;
        self.repeated += other.repeated;
        self.gaps += other.gaps;
        self.events += other.events;
        self.bytes += other.bytes;
        self.in_order = other.in_order;
    }
}

impl Shown {
    pub fn read(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{e}"));
        let lines = text
            .lines()
            .filter_map(|line| {
                let (at, line) = line.split_once(' ')?;
                Some((Moment(at.parse().ok()?), line.to_owned()))
            })
            .collect();
        Self { lines }
    }

    /// Replays the recording and looks for every line, whole.
    pub fn judge(&self, entries: &[Entry]) -> Judgement {
        let tag = self
            .lines
            .first()
            .and_then(|(_, line)| line.split_once('-'))
            .map_or(String::new(), |(tag, _)| format!("{tag}-"));
        let mut seen = BTreeSet::new();
        let mut player = Player::new(80, 24);
        // A screen replaced by the next one is seen as well as history is.
        for (_, event) in entries {
            player.event(event);
            if matches!(event, Event::Output(_) | Event::Paint { .. }) {
                let screen = player.screen().into_iter();
                seen.extend(
                    screen
                        .filter(|row| row.starts_with(&tag))
                        .map(|row| ink(&row)),
                );
            }
        }
        let history: Vec<String> = player
            .everything()
            .into_iter()
            .filter(|line| line.starts_with(&tag))
            .map(|line| ink(&line))
            .collect();
        let once: BTreeSet<&String> = history.iter().collect();
        let declared = gaps(entries);
        let (kept, lost): (Vec<&Shot>, Vec<&Shot>) = self.lines.iter().partition(|(_, line)| {
            let line = ink(line);
            once.contains(&line) || seen.contains(&line)
        });
        let undeclared = lost
            .iter()
            .filter(|(at, _)| {
                !declared
                    .iter()
                    .any(|gap| gap.lines != Some(0) && gap.from <= *at && *at <= gap.to)
            })
            .count();
        if let Some((at, line)) = lost.first() {
            let word = line.split(' ').next().unwrap_or("");
            let near: Vec<&String> = history.iter().filter(|row| row.starts_with(word)).collect();
            eprintln!("first lost at {at:?}: {line}\n  has: {near:?}\n  gaps: {declared:?}");
        }
        let (mut found, text) = extracted(entries);
        found.retain(|line| line.starts_with(&tag));
        let known: BTreeSet<&String> = found.iter().collect();
        // Only a line that is not one of its own is looked for across lines.
        let unfound = kept
            .iter()
            .map(|(_, line)| ink(line))
            .filter(|line| !known.contains(line) && !text.contains(line.as_str()));
        let unfound = unfound.count();
        Judgement {
            unfound,
            repeated: found.len() - known.len(),
            shown: self.lines.len(),
            lost: lost.len(),
            undeclared,
            // The numbers in the first words grow, so the lines are sorted.
            in_order: history.is_sorted(),
            twice: history.len() - once.len(),
            gaps: declared.len(),
            events: entries.len(),
            bytes: bytes(entries),
        }
    }
}
