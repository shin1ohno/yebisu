//! Many small index files into few large ones, in the background: the small
//! files of an hour soon, the larger ones of some days rarely. Text is written
//! three times until it is in a file that stays, for each time takes about as
//! much work as reading the terminal did.

use super::cache;
use crate::{
    Error, Result,
    store::{Cover, Store, TextInfo, Texts},
};
use std::collections::{BTreeMap, HashMap};
use yebisu_recall::{
    index::rewrite,
    model::{Moment, TerminalUid},
    sync::FileName,
};

/// Bytes of a file that is not merged any more, and of one that is made at most:
/// that is about 64 MB of text.
const LARGE: u64 = 24 << 20;
const MOST: u64 = 48 << 20;
/// Files below each size are merged with their like, once there are so many.
const KINDS: [(u64, usize); 2] = [(1 << 20, 16), (LARGE, 24)];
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
    let texts = store.texts();
    let items = items(store, &texts)?;
    match choose(&items) {
        Some(chosen) => merge_these(&texts, &chosen),
        None => Ok(false),
    }
}

fn merge_these(texts: &Texts<'_>, chosen: &[Item]) -> Result<bool> {
    let cache = cache(CACHE);
    let mut files = Vec::new();
    for item in chosen {
        files.push(texts.open(item.info.id, &cache)?.1);
    }
    let content = rewrite(&files, |_| true)?;
    drop(files);
    let Some(content) = content else {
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

fn items(store: &Store, texts: &Texts<'_>) -> Result<Vec<Item>> {
    let lens: BTreeMap<u64, u64> = store.listed(|file| match file.name {
        FileName::Index { id } => Some((id, file.len)),
        FileName::Segment { .. } => None,
    });
    // The heads are read only when there can be something to do.
    let small = lens.values().filter(|len| **len < LARGE).count();
    if small < 2 {
        return Ok(Vec::new());
    }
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
    let mut above = 0;
    for (below, many) in KINDS {
        let alike: Vec<&Item> = items
            .iter()
            .filter(|item| (above..below).contains(&item.len))
            .collect();
        above = below;
        let bytes: u64 = alike.iter().map(|item| item.len).sum();
        if alike.len() < 2 || (alike.len() < many && bytes < MUCH) {
            continue;
        }
        let mut sum = 0;
        let fits = alike.into_iter().take_while(|item| {
            sum += item.len;
            sum <= MOST
        });
        let mut chosen: Vec<Item> = fits.cloned().collect();
        while chosen.len() > 1 {
            if let Some(whole) = whole(&chosen, items) {
                return Some(whole);
            }
            chosen.pop();
        }
    }
    None
}

/// `chosen` in their order, with the files between them. `None` if that is too
/// much, or they have no order.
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
