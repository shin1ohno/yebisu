//! Many small index files into few large ones, in the background: the small
//! files of a quarter of an hour soon, the larger ones of a night rarely. Text is
//! written three times until it is in a file that stays, for each time takes about
//! as much work as reading the terminal did. So what a merge makes is not of the
//! kind that it was made from.

use super::cache;
use crate::{
    Error, Result,
    store::{Cover, Store, TextInfo, Texts, text::Index},
};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
};
use yebisu_recall::{
    index::{FULL, rewrite},
    model::{Moment, TerminalUid},
    sync::FileName,
};

/// Bytes of a file that is not merged any more, and of one that is made at most.
const LARGE: u64 = 8 << 20;
const MOST: u64 = 48 << 20;
/// Bytes of text of one that is made at most. Ten minutes of a program that counts
/// its seconds take a seventh of their text, those of a build nearly all of it.
const TEXT: u64 = 2 * FULL;
/// Files below each size are merged with their like, once there are so many: what
/// the segments of ten minutes give, and what sixteen of those give. Until they are
/// merged, each of the first is read whole by every search.
const KINDS: [(u64, usize); 2] = [(256 << 10, 16), (LARGE, 32)];
/// Or so many bytes of one kind.
const MUCH: u64 = 32 << 20;
/// Unsealed blocks that are kept during a merge.
const CACHE: usize = 4 << 20;

/// An index file and its bytes.
#[derive(Debug, Clone)]
struct Item {
    info: TextInfo,
    len: u64,
    spans: Spans,
    /// It has as much text as a file should, though it is not long.
    full: bool,
}

/// Where the text of each terminal begins and ends: numbers of segments, or
/// places in a session record. A terminal has either.
type Spans = HashMap<TerminalUid, (u64, u64)>;

impl Item {
    fn new(info: TextInfo, len: u64) -> Self {
        let spans = info
            .covers
            .iter()
            .filter_map(|cover| Some((cover.uid, span(cover)?)));
        Self {
            spans: spans.collect(),
            info,
            len,
            full: false,
        }
    }
}

fn span(cover: &Cover) -> Option<(u64, u64)> {
    let segments = cover.segments;
    let segments = segments.map(|(first, last)| (first.into(), last.into()));
    segments.or(cover.bytes)
}

/// Merges some files if there are enough that are alike. Returns whether it did:
/// then there may be more to do. Whoever records does not wait for it.
pub fn merge(store: &Store) -> Result<bool> {
    // Most of the time there are too few, and nothing needs to be read for that.
    let lens: Vec<u64> = lens(store).into_values().collect();
    if !kinds().any(|kind| kind.is_due(lens.iter().copied())) {
        return Ok(false);
    }
    let texts = store.texts();
    let mut items = items(store, &texts)?;
    while let Some(mut chosen) = choose(&items) {
        let files = open(&texts, &chosen, TEXT)?;
        // Those at the end can wait: none of the others goes on behind them.
        chosen.truncate(files.len());
        if chosen.len() > 1 {
            return merge_these(&texts, &chosen, &files);
        }
        let first = chosen.first().map(|item| item.info.id);
        let full = items.iter_mut().find(|item| Some(item.info.id) == first);
        full.ok_or(Error::NotKept)?.full = true;
    }
    Ok(false)
}

/// Opens the first of the files, as many as have `most` bytes of text together,
/// and one in any case.
fn open(texts: &Texts<'_>, chosen: &[Item], most: u64) -> Result<Vec<Index>> {
    let cache = cache(CACHE);
    let mut files: Vec<Index> = Vec::new();
    let mut text = 0;
    for item in chosen {
        let file = texts.open(item.info.id, &cache)?.1;
        text += file.text_bytes();
        if text > most && !files.is_empty() {
            break;
        }
        files.push(file);
    }
    Ok(files)
}

fn merge_these(texts: &Texts<'_>, chosen: &[Item], files: &[Index]) -> Result<bool> {
    let Some(content) = rewrite(files, |_| true)? else {
        // Files without a line: the covers go on in an empty one.
        return put(
            texts,
            chosen,
            &yebisu_recall::index::Builder::new()?.finish()?,
        );
    };
    put(texts, chosen, &content)
}

fn put(texts: &Texts<'_>, chosen: &[Item], content: &[u8]) -> Result<bool> {
    let from = chosen.iter().map(|item| item.info.from).min();
    let to = chosen.iter().map(|item| item.info.to).max();
    let span: (Moment, Moment) = (from.unwrap_or_default(), to.unwrap_or_default());
    let ids = chosen.iter().map(|item| item.info.id).collect();
    match texts.put(span, covers(chosen), content, ids) {
        Ok(_) => Ok(true),
        // One of them was rewritten meanwhile, because a terminal was forgotten.
        Err(Error::NoSuchTerminal | Error::NotKept) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Files of about the same size.
struct Kind {
    sizes: Range<u64>,
    many: usize,
}

fn kinds() -> impl Iterator<Item = Kind> {
    let mut above = 0;
    KINDS.into_iter().map(move |(below, many)| Kind {
        sizes: std::mem::replace(&mut above, below)..below,
        many,
    })
}

impl Kind {
    /// Whether there are so many that merging is worth it.
    fn is_due(&self, lens: impl Iterator<Item = u64>) -> bool {
        let alike = lens.filter(|len| self.sizes.contains(len));
        let (count, bytes) = alike.fold((0, 0), |(count, bytes), len| (count + 1, bytes + len));
        count >= self.many || (count > 1 && bytes >= MUCH)
    }
}

/// The index files and their bytes.
fn lens(store: &Store) -> BTreeMap<u64, u64> {
    store.listed(|file| match file.name {
        FileName::Index { id } => Some((id, file.len)),
        FileName::Segment { .. } => None,
    })
}

fn items(store: &Store, texts: &Texts<'_>) -> Result<Vec<Item>> {
    let lens = lens(store);
    let items = texts.list()?.into_iter();
    Ok(items
        .filter_map(|info| {
            let len = *lens.get(&info.id)?;
            Some(Item::new(info, len))
        })
        .collect())
}

/// The files to merge next, in the order in which their text goes on.
fn choose(items: &[Item]) -> Option<Vec<Item>> {
    for kind in kinds() {
        let alike: Vec<&Item> = items
            .iter()
            .filter(|item| !item.full && kind.sizes.contains(&item.len))
            .collect();
        // The oldest may have no way past a file that is done.
        for first in 0..alike.len() {
            let alike = &alike[first..];
            if !kind.is_due(alike.iter().map(|item| item.len)) {
                break;
            }
            let mut sum = 0;
            let fits = alike.iter().take_while(|item| {
                sum += item.len;
                sum <= MOST
            });
            let mut chosen: Vec<Item> = fits.map(|item| (*item).clone()).collect();
            while chosen.len() > 1 {
                if let Some(whole) = whole(&chosen, items) {
                    return Some(whole);
                }
                chosen.pop();
            }
        }
    }
    None
}

/// `chosen` in their order, with the files between them. `None` if that is too
/// much, one between them is full, or they have no order.
fn whole(chosen: &[Item], items: &[Item]) -> Option<Vec<Item>> {
    let mut chosen = chosen.to_vec();
    let mut spans = Spans::new();
    let mut added = 0;
    loop {
        for (uid, (start, end)) in chosen[added..].iter().flat_map(|item| &item.spans) {
            let known = spans.entry(*uid).or_insert((*start, *end));
            *known = (known.0.min(*start), known.1.max(*end));
        }
        added = chosen.len();
        let between = items.iter().find(|item| {
            let meets = |(uid, (start, end)): (&TerminalUid, &(u64, u64))| {
                spans
                    .get(uid)
                    .is_some_and(|span| *start <= span.1 && *end >= span.0)
            };
            let is_chosen = chosen.iter().any(|one| one.info.id == item.info.id);
            !is_chosen && item.spans.iter().any(meets)
        });
        match between {
            Some(item) if item.full => return None,
            Some(item) => chosen.push(item.clone()),
            None => break,
        }
        if chosen.iter().map(|item| item.len).sum::<u64>() > MOST {
            return None;
        }
    }
    in_order(chosen)
}

/// Text of a terminal has to stay in its order, so a file goes after all that
/// begin before it, for every terminal in it.
fn in_order(mut left: Vec<Item>) -> Option<Vec<Item>> {
    let mut sorted: Vec<Item> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let is_first = |item: &Item| {
            item.spans.iter().all(|(uid, (start, _))| {
                let mut others = left.iter().filter_map(|other| other.spans.get(uid));
                others.all(|(other, _)| other >= start)
            })
        };
        let first = left.iter().position(is_first)?;
        sorted.push(left.remove(first));
    }
    Some(sorted)
}

/// What all of them cover, a terminal at a time.
fn covers(items: &[Item]) -> Vec<Cover> {
    let mut all: Vec<&Cover> = items.iter().flat_map(|item| &item.info.covers).collect();
    all.sort_by_key(|cover| (cover.uid, span(cover)));
    let mut found: Vec<Cover> = Vec::new();
    let mut of: Option<TerminalUid> = None;
    for cover in all {
        match found.last_mut().filter(|_| of == Some(cover.uid)) {
            Some(last) => last.join(cover.clone()),
            None => found.push(cover.clone()),
        }
        of = Some(cover.uid);
    }
    found
}

#[cfg(test)]
pub(crate) use tests::merge_all;

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
