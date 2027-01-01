//! Every text that stood, not only samples: each stretch of letters that the
//! other emulator showed is followed from the state that brought it to the
//! state without it, and looked for in the extracted lines.

use super::{
    Book, bucket,
    capture::{Capture, Oracle, Screen},
    folded,
    phrases::{CELL, Kind, WIDE, columns, lines, panes, typed, wrapped},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::Entry},
    error::Error,
    path::Path,
};

/// Folded characters of a stretch: a few words, and as much as anyone types.
/// A shorter text is one stretch.
const LENGTHS: [usize; 2] = [12, 40];
/// A text shorter than this is no phrase.
const SHORTEST: usize = 4;
/// What stood for less is not counted.
const READ_MS: u64 = 100;
/// A line belongs to a stand if it was there within this time of it.
const NEAR_MS: u64 = 300;

type Stretch = Vec<char>;

/// A stretch on the screen.
struct Live {
    /// On how many rows.
    times: usize,
    since: u64,
}

/// Stretches of one kind, by how long they stood, that are and are not found.
#[derive(Default)]
pub struct Every {
    /// Missed, elsewhere, all. `elsewhere` were found, but in no line that has
    /// the time of the longest stand: they came back and were not written.
    pub counts: BTreeMap<(Kind, String), [usize; 3]>,
    pub missed: Vec<String>,
    pub elsewhere: Vec<String>,
}

impl Every {
    pub fn add(&mut self, other: Self) {
        for (key, counts) in other.counts {
            let sum = self.counts.entry(key).or_default();
            for (sum, count) in sum.iter_mut().zip(counts) {
                *sum += count;
            }
        }
    }

    pub fn print(&self) {
        for ((kind, stood), [missed, elsewhere, all]) in &self.counts {
            println!(
                "  every {:<7} {stood:<14} {missed} of {all} missed, {elsewhere} in no line of that time",
                format!("{kind:?}")
            );
        }
    }
}

/// The texts of a screen: rows, columns of rows, and rows that go on.
fn texts(screen: &Screen) -> Vec<(Kind, String)> {
    let parts = panes(screen);
    let mut texts: Vec<(Kind, String)> = Vec::new();
    for part in &parts {
        texts.extend(lines(part).iter().map(|line| (Kind::Line, folded(line))));
    }
    let cells = columns(screen);
    let cells = cells.iter().map(|part| (part, CELL));
    for (part, least) in parts.iter().map(|part| (part, WIDE)).chain(cells) {
        for pair in part.rows.windows(2) {
            let (above, below) = (pair[0].text(), pair[1].text());
            if !pair[1].continues() && wrapped(above, below, part.cols, least) {
                let last = |text: &str, count: usize| {
                    let from = text.char_indices().rev().nth(count);
                    text[from.map_or(0, |(at, _)| at)..].to_owned()
                };
                // As typed, cut to what runs over the break.
                let whole = folded(&typed(above, below));
                let below = folded(below);
                let reach = LENGTHS[1] - 1;
                let ahead = below.chars().count().saturating_sub(reach);
                let cut = whole.chars().count().saturating_sub(ahead);
                let whole: String = whole.chars().take(cut).collect();
                texts.push((Kind::Wrap, last(&whole, 2 * reach - 1)));
            }
        }
    }
    if parts.len() > 1 {
        texts.extend(
            lines(screen)
                .iter()
                .map(|line| (Kind::Across, folded(line))),
        );
    }
    texts.retain(|(_, text)| {
        text.chars().count() >= SHORTEST && text.contains(char::is_alphanumeric)
    });
    texts
}

fn stretches(text: &str) -> HashSet<Stretch> {
    let chars: Vec<char> = text.chars().collect();
    let cut = |length: usize| chars.windows(length.min(chars.len())).map(<[char]>::to_vec);
    LENGTHS.into_iter().flat_map(cut).collect()
}

/// Follows every stretch and returns the longest stand of each.
fn stands(capture: &Capture, screens: &[Screen]) -> HashMap<Stretch, (Kind, u64, u64)> {
    let mut stood: HashMap<Stretch, (Kind, u64, u64)> = HashMap::new();
    let mut live: HashMap<(Kind, Stretch), Live> = HashMap::new();
    let mut rows: HashMap<(Kind, String), usize> = HashMap::new();
    let mut end = |(kind, stretch): (Kind, Stretch), since: u64, now: u64| {
        if now - since < READ_MS {
            return;
        }
        match stood.entry(stretch) {
            Entry::Vacant(free) => {
                free.insert((kind, since, now));
            }
            // The simplest kind asks the most.
            Entry::Occupied(mut held) => {
                let (other, from, to) = *held.get();
                if (kind, u64::MAX - (now - since)) < (other, u64::MAX - (to - from)) {
                    held.insert((kind, since, now));
                }
            }
        }
    };
    let time = |screen: &Screen| {
        let entry = capture.entries.get(screen.record? as usize)?;
        Some(entry.at.0)
    };
    for screen in screens {
        let Some(now) = time(screen) else { continue };
        let mut new: HashMap<(Kind, String), usize> = HashMap::new();
        for text in texts(screen) {
            *new.entry(text).or_default() += 1;
        }
        // What moved to another row never left: come first, go second.
        for (text, _) in new.iter().filter(|(text, _)| !rows.contains_key(text)) {
            for stretch in stretches(&text.1) {
                let live = live.entry((text.0, stretch)).or_insert(Live {
                    times: 0,
                    since: now,
                });
                live.times += 1;
            }
        }
        for (text, _) in rows.iter().filter(|(text, _)| !new.contains_key(text)) {
            for stretch in stretches(&text.1) {
                let key = (text.0, stretch);
                let Some(gone) = live.get_mut(&key) else {
                    continue;
                };
                gone.times -= 1;
                if gone.times == 0 {
                    let since = gone.since;
                    live.remove(&key);
                    end(key, since, now);
                }
            }
        }
        rows = new;
    }
    for (key, stretch) in live {
        end(key, stretch.since, capture.end());
    }
    stood
}

/// Looks for everything that stood.
pub fn every(
    path: &Path,
    capture: &Capture,
    book: &Book,
    oracle: &Oracle,
) -> Result<Every, Box<dyn Error>> {
    let records: Vec<u64> = (0..capture.entries.len() as u64).collect();
    let screens = oracle.ask(path, &[], &records, 0)?;
    // The times of the lines that have each stretch of full length.
    let mut written: HashMap<Stretch, Vec<(u64, u64)>> = HashMap::new();
    let mut from = 0;
    for text in book.text.split('\n') {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        for length in LENGTHS {
            for window in chars.windows(length) {
                let last = window.last().map_or(0, |(at, _)| *at);
                let span = book.span(from + window[0].0..from + last + 1);
                let stretch = window.iter().map(|(_, c)| *c).collect();
                written.entry(stretch).or_default().push(span);
            }
        }
        from += text.len() + 1;
    }
    let mut all = Every::default();
    let mut missed: BTreeMap<(u64, Kind), Vec<String>> = BTreeMap::new();
    let mut elsewhere = missed.clone();
    for (stretch, (kind, since, until)) in stands(capture, &screens) {
        let text: String = stretch.iter().collect();
        let mut spans = written.get(&stretch).cloned().unwrap_or_default();
        if !LENGTHS.contains(&stretch.len()) {
            let hits = memchr::memmem::find_iter(book.text.as_bytes(), text.as_bytes());
            spans.extend(hits.map(|at| book.span(at..at + text.len())));
        }
        let bare = text.strip_prefix('*');
        let kind = match bare.filter(|bare| spans.is_empty() && book.text.contains(*bare)) {
            Some(_) if kind == Kind::Line => Kind::Bullet,
            _ => kind,
        };
        let near = |(from, to): &(u64, u64)| *from <= until && to + NEAR_MS >= since;
        let counts = all.counts.entry((kind, bucket(until - since))).or_default();
        counts[2] += 1;
        if spans.is_empty() {
            counts[0] += 1;
            missed.entry((since, kind)).or_default().push(text);
        } else if !spans.iter().any(near) {
            counts[1] += 1;
            elsewhere.entry((since, kind)).or_default().push(text);
        }
    }
    all.missed = examples(missed);
    all.elsewhere = examples(elsewhere);
    Ok(all)
}

/// One example for all stretches that came at the same time.
fn examples(texts: BTreeMap<(u64, Kind), Vec<String>>) -> Vec<String> {
    let example = |((since, kind), texts): ((u64, Kind), Vec<String>)| {
        let longest = texts.iter().max_by_key(|text| text.len());
        let count = texts.len();
        longest.map(|text| format!("{since} {kind:?} {text:?} ({count})"))
    };
    texts.into_iter().filter_map(example).collect()
}
