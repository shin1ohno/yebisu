//! Jump to any terminal: the search behind the TERMINALS list.
//!
//! Every word of the query must match somewhere in an entry. A terminal whose
//! own label starts with the query comes first, then one where every word
//! starts a word, then one that only contains them. Ties go to a terminal
//! that needs the person, then to the last used.
use crate::family::MAX_DEPTH;
use crate::map::Mark;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

mod fold;
mod pull;
mod recent;
pub use fold::fold;
pub use pull::{PULL, Pull};
pub use recent::{RECENT, Recent, Recents};

/// The most hits a search gives.
pub const LIMIT: usize = 200;

/// How many characters of a field and of a query are read.
const FIELD_CHARS: usize = 256;
const QUERY_CHARS: usize = 256;
/// How many different words of a query are matched.
const WORDS: usize = 16;

/// One terminal of any host. Empty fields are not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The caller's own number for the terminal.
    pub key: u64,
    /// The name a person gave it.
    pub name: String,
    /// The title the program set.
    pub title: String,
    /// The program that runs in it.
    pub program: String,
    /// The folder it works in.
    pub folder: String,
    /// The space it is in.
    pub space: String,
    /// The tab it is in.
    pub tab: String,
    /// The host it runs on.
    pub host: String,
    /// Its address on that host, or its pane id.
    pub address: String,
    /// `NoStatus` for a plain shell.
    pub mark: Mark,
    /// The key of the terminal that started this one.
    pub parent: Option<u64>,
    /// 0 when it was never opened here (`Recents::last_used`).
    pub last_used_ms: u64,
}

/// How well an entry matches, the weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Matched {
    /// There was no query.
    Listed,
    /// Some word is only found inside a word.
    Contains,
    /// Every word of the query starts a word.
    WordStart,
    /// The name, title or program starts with the query.
    Prefix,
}

/// One result, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The key of the entry.
    pub key: u64,
    /// How well it matches.
    pub matched: Matched,
    /// How many parents the terminal has among the entries.
    pub depth: usize,
}

/// The terminals `query` finds, at most `limit` and never more than `LIMIT`.
/// An empty query lists those that need the person, then the last used, then
/// the others in their order. The cost grows with the number of entries, so a
/// caller with a UI thread runs this on a worker.
pub fn search(entries: &[Entry], query: &str, limit: usize) -> Vec<Hit> {
    let query = Query::new(query);
    let mut seen = BTreeSet::new();
    let mut found: Vec<(Matched, &Entry)> = entries
        .iter()
        .filter_map(|entry| Some((query.matches(entry)?, entry)))
        .filter(|(_, entry)| seen.insert(entry.key))
        .collect();
    // Stable: equal entries stay in the caller's order.
    found.sort_by_key(|(matched, entry)| {
        (
            Reverse(*matched),
            entry.mark != Mark::NeedsYou,
            Reverse(entry.last_used_ms),
        )
    });
    found.truncate(limit.min(LIMIT));
    let mut parents = BTreeMap::new();
    for entry in entries {
        parents.entry(entry.key).or_insert(entry.parent);
    }
    found
        .into_iter()
        .map(|(matched, entry)| Hit {
            key: entry.key,
            matched,
            depth: depth(entry.key, &parents),
        })
        .collect()
}

fn depth(key: u64, parents: &BTreeMap<u64, Option<u64>>) -> usize {
    let mut chain = vec![key];
    let mut at = key;
    while chain.len() <= MAX_DEPTH
        && let Some(&Some(parent)) = parents.get(&at)
        && parents.contains_key(&parent)
        && !chain.contains(&parent)
    {
        chain.push(parent);
        at = parent;
    }
    chain.len() - 1
}

struct Query {
    whole: String,
    words: Vec<String>,
}

impl Query {
    fn new(text: &str) -> Self {
        let whole = fold(text, QUERY_CHARS);
        let mut words: Vec<String> = Vec::new();
        for word in whole.split(' ').filter(|word| !word.is_empty()) {
            if words.len() == WORDS {
                break;
            }
            if !words.iter().any(|known| known == word) {
                words.push(word.to_owned());
            }
        }
        Self { whole, words }
    }

    fn matches(&self, entry: &Entry) -> Option<Matched> {
        if self.words.is_empty() {
            return Some(Matched::Listed);
        }
        // What the terminal is, then where it is.
        let label = [&entry.name, &entry.title, &entry.program];
        let place = [
            &entry.space,
            &entry.tab,
            end_of(&entry.folder),
            &entry.host,
            &entry.address,
        ];
        let label = label.map(|field| fold(field, FIELD_CHARS));
        if label.iter().any(|field| starts(field, &self.whole)) {
            return Some(Matched::Prefix);
        }
        let place = place.map(|field| fold(field, FIELD_CHARS));
        let mut weakest = Matched::WordStart;
        for word in &self.words {
            let best = label
                .iter()
                .chain(&place)
                .filter_map(|field| find(field, word))
                .max()?;
            weakest = weakest.min(best);
        }
        Some(weakest)
    }
}

/// The part of a path that is read: people look for its last folder.
fn end_of(path: &str) -> &str {
    let start = path.char_indices().rev().nth(FIELD_CHARS - 1);
    start.map_or(path, |(at, _)| &path[at..])
}

/// True when `field` starts with `query`. Agents put a symbol before their
/// title, so symbols at the start can be left out.
fn starts(field: &str, query: &str) -> bool {
    field.starts_with(query)
        || field
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .starts_with(query)
}

fn find(field: &str, word: &str) -> Option<Matched> {
    let mut found = None;
    for (at, _) in field.match_indices(word) {
        if starts_word(field, at) {
            return Some(Matched::WordStart);
        }
        found = Some(Matched::Contains);
    }
    found
}

/// How letters are grouped into words. Japanese has no spaces, so a change
/// between kana, Han and other letters also starts a word.
#[derive(PartialEq)]
enum Script {
    Kana,
    Han,
    Other,
}

fn script(c: char) -> Script {
    match c {
        '\u{3040}'..='\u{30ff}' => Script::Kana,
        '\u{3005}'..='\u{3007}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}' => Script::Han,
        _ => Script::Other,
    }
}

fn starts_word(field: &str, at: usize) -> bool {
    let (before, after) = field.split_at(at);
    match (before.chars().next_back(), after.chars().next()) {
        (Some(before), Some(first)) => {
            !before.is_alphanumeric()
                || (first.is_alphanumeric() && script(before) != script(first))
        }
        _ => true,
    }
}
