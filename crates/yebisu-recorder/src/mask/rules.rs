//! The rules, compiled once for all terminals, and what they have found so far.

use super::{
    Error, Result, context,
    page::is_drawn_frame,
    r1, t1,
    taint::{self, Memory},
    vendors,
};
use aho_corasick::{AhoCorasick, AhoCorasickBuilder, AhoCorasickKind, MatchKind};
use ccs_redact::Redactor;
use regex::{Captures, Regex};
use std::{
    ops::Range,
    sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};
pub(super) use t1::Shape;
use zeroize::Zeroizing;

/// The name stored with every segment. It changes with the rules, so that old
/// recordings can be found and masked again.
pub const RULES: &str = "r1+t2";

/// The rules that a line asks for, a bit each.
pub(super) type Wants = u128;
/// A bit of the rules an anchor asks for: r1 from bit 0, ours from here on.
const OURS: usize = 16;
/// The line may be part of a private key.
pub(super) const KEY_BLOCK: Wants = 1 << 127;
/// The line can name a value in another row.
pub(super) const CONTEXT: Wants = 1 << 126;
const ALL_R1: Wants = (1 << r1::RULES.len()) - 1;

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
    "ls0tls1crudjti",
];

/// A value in a text, and why it is one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Span {
    pub range: Range<usize>,
    pub kind: &'static str,
    pub shape: Shape,
}

/// A rule of ours, ready to be asked.
struct Compiled {
    pattern: Regex,
    kind: &'static str,
    shape: Shape,
    accept: fn(&str, &Range<usize>) -> bool,
}

pub struct Rules {
    key: Zeroizing<Vec<u8>>,
    redactor: Redactor,
    anchors: AhoCorasick,
    /// Bytes before a line that can tell what an anchor in it means.
    reach: usize,
    /// The rules that each anchor asks for, anywhere and at the start of a
    /// word only.
    wants: Vec<(Wants, Wants)>,
    /// Whether the rules on labels are worth asking.
    labelled: Regex,
    ours: Vec<Compiled>,
    /// The rules for tokens with two dots, which no anchor finds.
    dotted: Wants,
    /// Rules for tokens that a known prefix begins.
    prefixed: Wants,
    unfinished: Vec<Regex>,
    address: [Regex; 1],
    typed: Vec<Regex>,
    /// Words of which each of these has one, but for those in other scripts.
    typed_words: AhoCorasick,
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
        let mut patterns: Vec<String> = Vec::new();
        let mut wants: Vec<(Wants, Wants)> = Vec::new();
        let mut ask = |anchor: &str, anywhere: Wants, start: Wants| {
            let known = patterns.iter().position(|known| known == anchor);
            let at = known.unwrap_or_else(|| {
                patterns.push(anchor.to_owned());
                wants.push((0, 0));
                wants.len() - 1
            });
            wants[at].0 |= anywhere;
            wants[at].1 |= start;
        };
        for (index, rule) in r1::RULES.iter().enumerate() {
            for anchor in rule.anchors {
                ask(anchor, 1 << index, 0);
            }
        }
        for letter in r1::FOLDED {
            ask(letter, ALL_R1, 0);
        }
        let mut ours = Vec::new();
        let (mut dotted, mut prefixed) = (0, 0);
        let vendor = [
            (
                vendors::whole(),
                t1::always as fn(&str, &Range<usize>) -> bool,
            ),
            (vendors::cut(), t1::is_cut_token),
        ];
        for (pattern, accept) in vendor {
            let bit = 1 << (OURS + ours.len());
            prefixed |= bit;
            for (anchor, anywhere) in vendors::anchors() {
                ask(&anchor, if anywhere { bit } else { 0 }, bit);
            }
            ours.push(Compiled {
                pattern: compile("vendor-token", &pattern)?,
                kind: "vendor-token",
                shape: Shape::Known,
                accept,
            });
        }
        for rule in t1::rules() {
            let bit = 1 << (OURS + ours.len());
            for anchor in rule.anchors {
                if t1::BEGINNINGS.contains(anchor) {
                    prefixed |= bit;
                }
                if *anchor == t1::DOTTED {
                    dotted |= bit;
                } else if let Some(label) = anchor.strip_suffix('~') {
                    for sign in t1::SIGNS {
                        ask(&[label, sign].concat(), bit, 0);
                    }
                } else {
                    ask(anchor, bit, 0);
                }
            }
            ours.push(Compiled {
                pattern: compile(rule.kind, rule.pattern)?,
                kind: rule.kind,
                shape: rule.shape,
                accept: rule.accept,
            });
        }
        if OURS + ours.len() >= 126 {
            return Err(Error::Anchors); // no bit is left for the last rule
        }
        for anchor in KEY_ANCHORS {
            ask(anchor, KEY_BLOCK, 0);
        }
        for anchor in context::ANCHORS {
            ask(anchor, CONTEXT, 0);
        }
        let anchors = AhoCorasickBuilder::new()
            .ascii_case_insensitive(true)
            .match_kind(MatchKind::Standard)
            .kind(Some(AhoCorasickKind::DFA))
            .build(&patterns)
            .map_err(|_| Error::Anchors)?;
        // With the escape before a word, as in `%20`.
        let reach = patterns.iter().map(String::len).max().unwrap_or(0) + 3;
        let growing = vendors::unfinished();
        let growing = [growing.as_str()].into_iter();
        Ok(Self {
            key: Zeroizing::new(key.to_vec()),
            redactor: Redactor::new(),
            anchors,
            reach: reach.max(taint::WINDOW),
            wants,
            labelled: compile("labelled", r1::LABELLED)?,
            ours,
            dotted,
            prefixed,
            unfinished: growing
                .chain(t1::UNFINISHED.iter().copied())
                .map(|pattern| compile("unfinished", pattern))
                .collect::<Result<_>>()?,
            address: [compile("address", t1::ADDRESS)?],
            typed: t1::typed()
                .map(|pattern| compile("typed", pattern))
                .collect::<Result<_>>()?,
            typed_words: AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .kind(Some(AhoCorasickKind::DFA))
                .build(t1::TYPED_WORDS)
                .map_err(|_| Error::Anchors)?,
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

    /// How much of the text before a line matters for the anchors that end in it,
    /// and for the fragments of known values.
    pub(super) fn reach(&self) -> usize {
        self.reach
    }

    /// Calls `found` with the end of every anchor in `text` and the rules it
    /// asks for. Most output has none.
    pub(super) fn anchors(&self, text: &str, mut found: impl FnMut(usize, Wants)) {
        for hit in self.anchors.find_overlapping_iter(text) {
            let (anywhere, start) = self.wants[hit.pattern().as_usize()];
            let wants = if start & !anywhere != 0 && is_start(&text.as_bytes()[..hit.start()]) {
                anywhere | start
            } else {
                anywhere
            };
            if wants != 0 {
                found(hit.end(), wants);
            }
        }
        for end in vendors::dotted(text) {
            found(end, self.dotted);
        }
    }

    /// Every value in one line, without overlaps, in order. `wants` are the
    /// rules that [`anchors`](Self::anchors) named for it.
    pub(super) fn spans(&self, line: &str, wants: Wants) -> Vec<Span> {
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
        for (index, rule) in self.ours.iter().enumerate() {
            if wants & (1 << (OURS + index)) == 0 {
                continue;
            }
            for groups in rule.pattern.captures_iter(line) {
                let Some(range) =
                    first_group(&groups).or_else(|| groups.get(0).map(|all| all.range()))
                else {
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
        for span in &mut found {
            // The border of a pane is no part of what stands before it.
            let value = &line[span.range.clone()];
            if !value.is_ascii()
                && let Some(end) = value.find(is_drawn_frame)
            {
                span.range.end = span.range.start + value[..end].trim_end().len();
            }
        }
        found.retain(|span| !span.range.is_empty());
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

    /// Whether one of the rules on labels that are being typed can match.
    fn may_be_typed(&self, line: &str) -> bool {
        self.typed_words.is_match(line)
            || (!line.is_ascii() && line.chars().any(|c| !c.is_ascii() && c.is_alphabetic()))
    }

    /// Whether an anchor in `text` ends behind byte `from`.
    pub(super) fn has_anchor(&self, text: &str, from: usize) -> bool {
        // Nearly every text has none, and then the faster search is enough.
        let mut hits = self
            .anchors
            .is_match(text)
            .then(|| self.anchors.find_overlapping_iter(text))
            .into_iter()
            .flatten();
        hits.any(|hit| {
            let (anywhere, start) = self.wants[hit.pattern().as_usize()];
            hit.end() > from
                && (anywhere != 0 || (start != 0 && is_start(&text.as_bytes()[..hit.start()])))
        }) || vendors::dotted(text).any(|end| end > from)
    }

    /// The value at the end of `line` that may only have begun, and whether it
    /// surely is a secret. `typed` says that the cursor stands right behind it.
    pub(super) fn unfinished(&self, line: &str, typed: bool) -> Option<(Range<usize>, bool)> {
        let value = |patterns: &[Regex]| {
            let mut found = patterns
                .iter()
                .filter_map(|pattern| first_group(&pattern.captures(line)?));
            found.find(|range| !range.is_empty())
        };
        let labelled = || {
            let may = typed && self.may_be_typed(line);
            let found = may.then(|| value(&self.typed)).flatten();
            found.filter(|range| !t1::is_count(&line[range.clone()]))
        };
        // Nearly every line ends in a word that nothing begins with.
        let word = line.rfind([' ', '"', '\'', '=']).map_or(0, |at| at + 1);
        let mut begins = false;
        self.anchors(&line[word..], |_, wants| {
            begins |= wants & self.prefixed != 0
        });
        let begun = begins.then(|| value(&self.unfinished)).flatten();
        begun
            .or_else(labelled)
            .map(|range| (range, true))
            .or_else(|| {
                let has_address = line.contains("://");
                let value = has_address.then(|| value(&self.address)).flatten();
                value.map(|range| (range, typed))
            })
    }
}

/// Whether a word can begin after `before`: also behind an escape like `\n` in
/// a JSON string, or `%20`.
fn is_start(before: &[u8]) -> bool {
    match before {
        [] => true,
        [.., b'\\', b'n' | b'r' | b't'] => true,
        [.., b'%', one, other] if one.is_ascii_hexdigit() && other.is_ascii_hexdigit() => true,
        [.., last] => !last.is_ascii_alphanumeric() && *last != b'_',
    }
}

fn first_group(groups: &Captures<'_>) -> Option<Range<usize>> {
    (1..groups.len()).find_map(|group| groups.get(group).map(|value| value.range()))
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
