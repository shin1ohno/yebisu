//! What the index's tests share: made-up terminals, and the plainest search.

use super::*;
use crate::{
    Error, Result,
    extract::Line,
    model::{Moment, Origin, Place, TerminalUid},
    normal::fold,
};
use std::collections::BTreeMap;

pub fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

pub fn some<T>(value: Option<T>) -> T {
    value.unwrap_or_else(|| panic!("nothing there"))
}

/// Repeatable chance.
pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16) as usize % limit.max(1)
    }

    pub fn once_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }
}

pub fn uid(number: usize) -> TerminalUid {
    TerminalUid([number as u8; 16])
}

pub fn line(stream: usize, at: u64, seq: u64, text: &str, joins_next: bool) -> Line {
    Line {
        place: Place {
            uid: uid(stream),
            at: Moment(at),
            seq,
        },
        until: Moment(at + 1_000),
        text: text.to_owned(),
        joins_next,
    }
}

const WORDS: &[&str] = &[
    "error",
    "return",
    "the",
    "layer",
    "version",
    "fn",
    "x",
    "e",
    "_",
    "::",
    "()",
    "/usr/lib",
    "検索",
    "ターミナル",
    "を",
    "の",
    "索引",
    "ﾊﾟﾈﾙ",
    "ｶﾞ",
    "か\u{3099}",
    "Ｅｒｒ",
    "ＯＫ",
    "①",
    "㍿",
    "ß",
    "é",
    "e\u{301}",
    "한글",
    "│",
    "──",
    "> ",
    "|",
    "＞",
    "-",
    "0",
    "42",
    "3f9a",
    "⠋",
    "❯ ",
    "ｱ",
    "ー",
];

/// Lines of a few terminals, mixed as they came.
pub fn world(dice: &mut Dice, streams: usize, bytes: usize) -> Vec<(Origin, Line)> {
    let mut lines = Vec::new();
    let mut clock = 1_790_000_000_000;
    let mut seq = 0;
    let mut written = 0;
    while written < bytes {
        let stream = dice.below(streams) + 1;
        for _ in 0..dice.below(40) + 1 {
            clock += [0, 0, 7, 400, 90_000][dice.below(5)];
            seq += dice.below(3) as u64;
            let mut text = String::new();
            let words = match dice.below(400) {
                0 => 1_200,
                1..60 => 0,
                _ => dice.below(14),
            };
            for _ in 0..words {
                // The first ones are said more often.
                let most = [6, 20, WORDS.len()][dice.below(3)];
                text.push_str(WORDS[dice.below(most)]);
                if dice.once_in(2) {
                    text.push(' ');
                }
            }
            written += text.len();
            // A line that was written late.
            let late = if dice.once_in(30) { 30_000 } else { 0 };
            let origin = [Origin::Core, Origin::ClaudeRecord][stream % 2];
            lines.push((
                origin,
                line(stream, clock - late, seq, &text, !dice.once_in(9)),
            ));
        }
    }
    lines
}

pub fn build(lines: &[(Origin, Line)]) -> Vec<u8> {
    let mut builder = ok(Builder::new());
    for (origin, line) in lines {
        ok(builder.push(*origin, line));
    }
    ok(builder.finish())
}

/// A sign as a letter that folding keeps.
fn keep_signs(text: &str) -> String {
    let keep = |c| match c {
        '>' | '＞' => 'ŋ',
        '|' => 'ƕ',
        c => c,
    };
    text.chars().map(keep).collect()
}

fn folded(text: &str) -> String {
    let mut out = String::new();
    fold(text, &mut out);
    out
}

/// A stream folded line by line, with a line break where nothing runs on.
struct Plain {
    text: String,
    ends: Vec<(usize, usize)>,
}

fn plain(lines: &[Line], map: impl Fn(&str) -> String) -> Plain {
    let mut plain = Plain {
        text: String::new(),
        ends: Vec::new(),
    };
    for line in lines {
        let start = plain.text.len();
        plain.text.push_str(&folded(&map(&line.text)));
        plain.ends.push((start, plain.text.len()));
        if !line.joins_next {
            plain.text.push('\n');
        }
    }
    plain
}

fn occurrences(text: &str, phrase: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|rest| rest.find(phrase)) {
        found.push(from + at);
        let first = text[from + at..].chars().next();
        from += at + first.map_or(1, char::len_utf8);
    }
    found
}

/// The plainest search there is: every line is read.
pub struct Scan {
    pub streams: BTreeMap<TerminalUid, Vec<Line>>,
    /// Folded without the signs, and with them.
    texts: Vec<(TerminalUid, Plain, Plain)>,
}

impl Scan {
    /// Lines are shorter than 8 KiB here.
    pub fn new(world: &[(Origin, Line)]) -> Self {
        let mut streams = BTreeMap::<_, Vec<_>>::new();
        for (_, line) in world {
            let stream = streams.entry(line.place.uid).or_default();
            stream.push(line.clone());
        }
        let texts = streams.iter().map(|(uid, lines)| {
            let text = plain(lines, str::to_owned);
            (*uid, text, plain(lines, keep_signs))
        });
        let texts = texts.collect();
        Self { streams, texts }
    }

    /// The ranks of all lines in which a match ends, the best first.
    pub fn ranks(&self, typed: &str) -> Vec<Rank> {
        let phrase = folded(typed);
        let signed = folded(&keep_signs(typed));
        let mut ranks = Vec::new();
        if phrase.is_empty() {
            return ranks;
        }
        for (uid, text, kept) in &self.texts {
            let lines = some(self.streams.get(uid));
            let agreeing = if signed == phrase {
                Vec::new()
            } else {
                agreeing(kept, &signed)
            };
            let found = occurrences(&text.text, &phrase);
            for (number, (start, end)) in text.ends.iter().enumerate() {
                let ends = |at: usize| at + phrase.len();
                let ends_here = |at: &&usize| ends(**at) > *start && ends(**at) <= *end;
                let inside = found.iter().filter(ends_here).find(|at| *at >= start);
                let Some(at) = inside.or_else(|| found.iter().find(ends_here)) else {
                    continue;
                };
                let touched =
                    |(from, to): &(usize, usize)| from < to && to > at && *from < ends(*at);
                let touched = text.ends.iter().zip(lines).filter(|line| touched(line.0));
                let latest = touched.map(|(_, line)| (line.place.at, line.place.seq));
                let (at, seq) = latest.max().unwrap_or_default();
                ranks.push(Rank {
                    agrees: signed == phrase || agreeing.contains(&number),
                    at,
                    uid: *uid,
                    file: 0,
                    line: number as u64,
                    seq,
                });
            }
        }
        ranks.sort_unstable_by(|a, b| b.cmp(a));
        ranks
    }

    /// Something a person could type: a stretch of what was shown, or nearly.
    pub fn phrase(&self, dice: &mut Dice, length: usize) -> String {
        let stream = some(self.streams.values().nth(dice.below(self.streams.len())));
        let mut at = dice.below(stream.len());
        let mut text: Vec<char> = Vec::new();
        let skip = dice.below(60);
        while text.len() < skip + length && at < stream.len() {
            text.extend(stream[at].text.chars());
            text.push('\n');
            at += 1;
        }
        let skip = skip.min(text.len().saturating_sub(length));
        let mut phrase: String = text.iter().skip(skip).take(length).collect();
        match dice.below(8) {
            0 => phrase = phrase.to_uppercase(),
            1 => phrase = phrase.replace(' ', ""),
            2 => phrase = phrase.replace("> ", "| "),
            3 => phrase.insert_str(0, " ─ "),
            4 => phrase.push('x'),
            _ => {}
        }
        phrase
    }
}

/// The lines in which a match with the right signs ends.
fn agreeing(kept: &Plain, signed: &str) -> Vec<usize> {
    let is_sign = |c: char| matches!(c, 'ŋ' | 'ƕ');
    let inner = signed.trim_matches(is_sign).len();
    let before = signed.len() - signed.trim_start_matches(is_sign).len();
    let line = |at: usize| kept.ends.partition_point(|(_, end)| *end <= at);
    let mut agreeing = Vec::new();
    for at in occurrences(&kept.text, signed) {
        let last = line(at + before + inner - 1);
        // A sign beside the phrase counts if it is in the same line.
        if line(at) == line(at + before) && line(at + signed.len() - 1) == last {
            agreeing.push(last);
        }
    }
    agreeing
}

pub fn ranks(hits: &[Hit]) -> Vec<Rank> {
    hits.iter().map(|hit| hit.rank).collect()
}

pub fn search_all(file: &IndexFile<impl Source>, query: &Query) -> Found {
    ok(file.search(query, &Limits::new(usize::MAX), || false))
}

#[test]
fn finds_what_a_plain_scan_finds_at_every_length() {
    let mut dice = Dice(7);
    let world = world(&mut dice, 5, 300_000);
    let file = ok(IndexFile::open(build(&world)));
    let scan = Scan::new(&world);
    assert!(file.units() > 30, "{} units", file.units());
    let mut hits = 0;
    let mut crossing = 0;
    for length in 1..=300 {
        let typed = scan.phrase(&mut dice, length);
        let Some(query) = Query::new(&typed) else {
            continue;
        };
        let expected = scan.ranks(&typed);
        let found = search_all(&file, &query);
        assert_eq!(ranks(&found.hits), expected, "{length}: {typed:?}");
        assert!(found.complete && found.exact && found.more == 0);
        // The best few are the same few.
        let few = Limits::new(dice.below(20) + 1);
        let best = ok(file.search(&query, &few, || false));
        assert_eq!(best.hits, found.hits[..few.hits.min(expected.len())]);
        for hit in &found.hits {
            let matched = some(hit.text.get(hit.found.clone()));
            crossing += usize::from(matched.contains('\n'));
            if !hit.cut.1 {
                assert_eq!(folded(matched), folded(&typed), "{:?}", hit.text);
            }
        }
        hits += expected.len();
    }
    assert!(hits > 3_000 && crossing > 100, "{hits} {crossing}");
}

#[test]
fn damage_is_an_error_of_the_index() {
    assert!(matches!(BAD, Error::Invalid("index file")));
}
