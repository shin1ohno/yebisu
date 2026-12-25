//! The rules, compiled once for all terminals, and what they have found so far.

use super::{Error, Result, r1, t1, taint::Memory};
use aho_corasick::{AhoCorasick, AhoCorasickBuilder, AhoCorasickKind, MatchKind};
use ccs_redact::Redactor;
use regex::Regex;
use std::{
    ops::Range,
    sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};
pub(super) use t1::Shape;
use zeroize::Zeroizing;

/// The name stored with every segment. It changes with the rules, so that old
/// recordings can be found and masked again.
pub const RULES: &str = "r1+t1";

/// A bit of the rules an anchor asks for: r1 from bit 0, t1 from here on.
const T1: usize = 16;
/// The line may be part of a private key.
pub(super) const KEY_BLOCK: u64 = 1 << 63;
const ALL_R1: u64 = (1 << r1::RULES.len()) - 1;

const KEY_ANCHORS: &[&str] = &[
    "-----begin ",
    "-----end ",
    "private-lines:",
    "b3blbnnzac1rzxktdje",
    "ibaakc",
    "ibadanbgkqhkig9w0baqefaas",
    "mhccaqee",
    "mc4caqawbqydk2v",
    "aqyhkozizj0dagegcccqgsm49",
    "migkageb",
    "mhqcaqee",
];

/// A value in a text, and why it is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Span {
    pub range: Range<usize>,
    pub kind: &'static str,
    pub shape: Shape,
}

pub struct Rules {
    key: Zeroizing<Vec<u8>>,
    redactor: Redactor,
    anchors: AhoCorasick,
    /// The rules that each anchor asks for.
    wants: Vec<u64>,
    /// Whether the rules on labels are worth asking.
    labelled: Regex,
    t1: Vec<Regex>,
    unfinished: Vec<Regex>,
    address: [Regex; 1],
    typed: Vec<Regex>,
    memory: RwLock<Memory>,
}

fn compile(kind: &'static str, pattern: &str) -> Result<Regex> {
    Regex::new(pattern).map_err(|source| Error::Rule {
        kind,
        source: Box::new(source),
    })
}

impl Rules {
    /// Compiles the rules. Without a key nothing is recorded, as in session
    /// search: a missing key means a broken installation.
    pub fn load(hmac_key: &[u8]) -> Result<Self> {
        let key = hmac_key.trim_ascii();
        if key.is_empty() {
            return Err(Error::KeyMissing);
        }
        let mut patterns: Vec<&str> = Vec::new();
        let mut wants: Vec<u64> = Vec::new();
        let mut ask = |anchors: &[&'static str], bit: u64| {
            for anchor in anchors {
                match patterns.iter().position(|known| known == anchor) {
                    Some(known) => wants[known] |= bit,
                    None => {
                        patterns.push(anchor);
                        wants.push(bit);
                    }
                }
            }
        };
        for (index, rule) in r1::RULES.iter().enumerate() {
            ask(rule.anchors, 1 << index);
        }
        ask(&r1::FOLDED, ALL_R1);
        for (index, rule) in t1::RULES.iter().enumerate() {
            ask(rule.anchors, 1 << (T1 + index));
        }
        ask(KEY_ANCHORS, KEY_BLOCK);
        let anchors = AhoCorasickBuilder::new()
            .ascii_case_insensitive(true)
            .match_kind(MatchKind::Standard)
            .kind(Some(AhoCorasickKind::DFA))
            .build(&patterns)
            .map_err(|_| Error::Anchors)?;
        let compile_all = |kind, patterns: &[&str]| -> Result<Vec<Regex>> {
            patterns.iter().map(|text| compile(kind, text)).collect()
        };
        Ok(Self {
            key: Zeroizing::new(key.to_vec()),
            redactor: Redactor::new(),
            anchors,
            wants,
            labelled: compile("labelled", r1::LABELLED)?,
            t1: t1::RULES
                .iter()
                .map(|rule| compile(rule.kind, rule.pattern))
                .collect::<Result<_>>()?,
            unfinished: compile_all("unfinished", t1::UNFINISHED)?,
            address: [compile("address", t1::ADDRESS)?],
            typed: compile_all("typed", t1::TYPED)?,
            memory: RwLock::new(Memory::new(key)),
        })
    }

    /// r1 as session search applies it, for what is not a recording.
    pub fn redact(&self, text: &str) -> Result<String> {
        self.redactor
            .redact_text(text, &self.key)
            .map(|(text, _)| text)
            .map_err(Error::Redact)
    }

    /// What r1 finds in `line`, with everything the shorter way leaves out.
    #[cfg(test)]
    pub(super) fn r1_spans(&self, line: &str) -> Vec<(Range<usize>, usize)> {
        let (mut wants, mut found) = (0, Vec::new());
        self.anchors(line, |_, wanted| wants |= wanted & ALL_R1);
        let wants = r1::possible(line, wants, &self.labelled);
        if let Err(error) = r1::spans(&self.redactor, line, wants, &mut found) {
            panic!("{error}");
        }
        found
    }

    pub(super) fn memory(&self) -> RwLockReadGuard<'_, Memory> {
        self.memory.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn memory_mut(&self) -> RwLockWriteGuard<'_, Memory> {
        self.memory.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new start for one test after another: rules take long to compile.
    #[cfg(test)]
    pub(super) fn forget_values(&self) {
        *self.memory_mut() = Memory::new(&self.key);
    }

    /// Calls `found` with the end of every anchor in `text`, in order, and the
    /// rules it asks for. Most output has none.
    pub(super) fn anchors(&self, text: &str, mut found: impl FnMut(usize, u64)) {
        for hit in self.anchors.find_overlapping_iter(text) {
            found(hit.end(), self.wants[hit.pattern().as_usize()]);
        }
    }

    /// Every value in one line, without overlaps, in order. `wants` are the
    /// rules that [`anchors`](Self::anchors) named for it.
    pub(super) fn spans(&self, line: &str, wants: u64) -> Vec<Span> {
        let mut found = Vec::new();
        let r1 = match wants & ALL_R1 {
            0 => 0,
            asked => r1::possible(line, asked, &self.labelled),
        };
        if r1 != 0 {
            let mut places = Vec::new();
            if r1::spans(&self.redactor, line, r1, &mut places).is_err() {
                // No reason is known why this could happen; if it does, the
                // line is not trusted.
                places = vec![(0..line.len(), usize::MAX)];
            }
            found.extend(places.into_iter().map(|(range, rule)| {
                let rule = r1::RULES.get(rule);
                Span {
                    range,
                    kind: rule.map_or("oversize", |rule| rule.kind),
                    shape: rule.map_or(Shape::Labelled, |rule| rule.shape),
                }
            }));
        }
        for (index, rule) in t1::RULES.iter().enumerate() {
            if wants & (1 << (T1 + index)) == 0 {
                continue;
            }
            for groups in self.t1[index].captures_iter(line) {
                let value = (1..groups.len())
                    .find_map(|group| groups.get(group))
                    .or_else(|| groups.get(0));
                let Some(range) = value.map(|value| value.range()) else {
                    continue;
                };
                if !range.is_empty() && (rule.accept)(line, &range) {
                    found.push(Span {
                        range,
                        kind: rule.kind,
                        shape: rule.shape,
                    });
                }
            }
        }
        merged(found)
    }

    /// As [`spans`](Self::spans), for a line that was not searched yet.
    pub(super) fn spans_of(&self, line: &str) -> Vec<Span> {
        let mut wants = 0;
        self.anchors(line, |_, wanted| wants |= wanted);
        if wants == 0 {
            Vec::new()
        } else {
            self.spans(line, wants)
        }
    }

    /// The value at the end of `line` that may only have begun, and whether it
    /// surely is a secret. `typed` says that the cursor stands right behind it.
    pub(super) fn unfinished(&self, line: &str, typed: bool) -> Option<(Range<usize>, bool)> {
        let value = |patterns: &[Regex]| {
            let mut found = patterns.iter().filter_map(|pattern| {
                let groups = pattern.captures(line)?;
                groups.get(1).map(|value| value.range())
            });
            found.find(|range| !range.is_empty())
        };
        let labelled =
            || value(&self.typed).filter(|range| typed && !t1::is_count(&line[range.clone()]));
        value(&self.unfinished)
            .or_else(labelled)
            .map(|range| (range, true))
            .or_else(|| value(&self.address).map(|range| (range, typed)))
    }
}

/// Overlapping findings as one, under the name that says most.
fn merged(mut found: Vec<Span>) -> Vec<Span> {
    found.sort_by_key(|span| (span.range.start, std::cmp::Reverse(span.range.end)));
    let mut out: Vec<Span> = Vec::with_capacity(found.len());
    for span in found {
        match out.last_mut() {
            Some(last) if span.range.start < last.range.end => {
                last.range.end = last.range.end.max(span.range.end);
                if span.shape == Shape::Known && last.shape != Shape::Known {
                    (last.kind, last.shape) = (span.kind, span.shape);
                }
            }
            _ => out.push(span),
        }
    }
    out
}

impl std::fmt::Debug for Rules {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Rules")
            .field("name", &RULES)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
