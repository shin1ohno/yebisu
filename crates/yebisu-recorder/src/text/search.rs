//! A phrase in everything there is: index files, and what is in none of them yet.

use super::{Rest, cache, indexer::last_covered};
use crate::{
    Result,
    store::{
        TRIES, TextInfo, is_gone,
        reader::{Reader, Recorded},
    },
};
use std::{
    collections::HashMap,
    ops::ControlFlow,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
    thread,
};
use yebisu_recall::{
    index::{Builder, Hit, Hunt, IndexFile, Limits, Query, Source},
    model::{Moment, Origin, TerminalUid},
    normal,
    sync::FileName,
};

/// Unsealed blocks of index files that are kept during a search.
const CACHE: usize = 32 << 20;
/// Threads that search, and that read what is in no index file. Whatever runs on
/// the host matters more.
const THREADS: usize = 4;
/// How often the search goes on for lines in the place of those that were there
/// twice. A row is written two or three times at most.
const PAGES: usize = 8;
/// Rows of text that are shown of one place.
const ROWS: usize = 10_000;

type File = IndexFile<Box<dyn Source>>;

/// What was found, the best first.
#[derive(Debug)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// About how many more lines there are, and whether that was counted.
    pub more: (u64, bool),
    /// Files and terminals that do not read. There may be hits in them.
    pub unread: u32,
    /// From when on each terminal has a replay. Its text is kept for longer.
    replays: HashMap<TerminalUid, Moment>,
}

impl Found {
    /// Whether the place of a hit opens as a screen, and not as text only.
    pub fn replays(&self, hit: &Hit) -> bool {
        let from = self.replays.get(&hit.rank.uid);
        hit.origin.replays() && from.is_some_and(|from| *from <= hit.rank.at)
    }
}

/// Looks for `words`, for at most `most` lines. `None` when nothing is left of
/// them to look for: blanks, frames, `>` and `|` alone.
pub fn search(reader: &mut Reader, words: &str, most: usize, now: Moment) -> Result<Option<Found>> {
    let Some(mut query) = Query::new(words) else {
        return Ok(None);
    };
    let unread = AtomicU32::new(0);
    let cache = cache(CACHE);
    let mut tries = TRIES;
    let (infos, opened) = loop {
        let infos = reader.texts()?;
        let open = |info: &TextInfo| -> Result<File> {
            let (_, source) = reader.text(info.id)?.source(&cache)?;
            Ok(File::open(Box::new(source))?)
        };
        let opened: Vec<Result<File>> = infos.iter().map(open).collect();
        // Its text is in another file now.
        let is_gone = |file: &Result<File>| file.as_ref().is_err_and(is_gone);
        if tries == 0 || !opened.iter().any(is_gone) {
            break (infos, opened);
        }
        tries -= 1;
    };
    let covered = last_covered(&infos);
    let broken = opened.iter().filter(|file| file.is_err()).count();
    unread.fetch_add(u32::try_from(broken).unwrap_or(u32::MAX), Ordering::Relaxed);
    let mut files: Vec<File> = opened.into_iter().filter_map(Result::ok).collect();
    let (terminals, damaged) = reader.terminals()?;
    unread.fetch_add(
        u32::try_from(damaged.len()).unwrap_or(u32::MAX),
        Ordering::Relaxed,
    );
    files.extend(rests(&terminals, &covered, now, &unread));

    let listing = reader.listing()?;
    let mut lines = Lines::default();
    let mut limits = Limits::new(most);
    let (mut more, mut behind) = ((0, true), false);
    // What falls away makes room for others.
    for _ in 0..PAGES {
        let hunt = hunt(&files, query, &limits, behind);
        query = hunt.query().clone();
        more = hunt.more();
        for hit in hunt.hits() {
            // Its text may be on its way out of a file.
            if !listing.is_forgotten(hit.rank.uid) {
                lines.add(hit);
            }
        }
        if let Some(last) = hunt.hits().last() {
            limits.below = Some(last.rank);
            behind = !last.origin.replays();
        }
        if lines.hits.len() >= most || hunt.hits().len() < most {
            break;
        }
    }
    let mut hits = lines.hits;
    let over = hits.len().saturating_sub(most);
    hits.truncate(most);
    let mut from = HashMap::new();
    for file in listing.files() {
        if let FileName::Segment { uid, .. } = file.name {
            let first = from.entry(uid).or_insert(file.from);
            *first = file.from.min(*first);
        }
    }
    let known = terminals.iter().map(|one| one.uid);
    let replays = known.map(|uid| (uid, from.get(&uid).copied().unwrap_or_default()));
    Ok(Some(Found {
        hits,
        more: (more.0 + over as u64, more.1),
        unread: unread.into_inner(),
        replays: replays.collect(),
    }))
}

/// Hits, one for each line. Words that are written twice at one place are one
/// appearance: a sentence in a frame is there with the frame and without it.
#[derive(Default)]
struct Lines {
    hits: Vec<Hit>,
    /// Where the hit of a line is.
    seen: HashMap<(TerminalUid, Moment, u64, String), usize>,
}

impl Lines {
    fn add(&mut self, hit: &Hit) {
        let mut folded = String::new();
        normal::fold(&hit.text, &mut folded);
        let place = (hit.rank.uid, hit.rank.at, hit.rank.seq, folded);
        let before = *self.seen.entry(place).or_insert(self.hits.len());
        match self.hits.get_mut(before) {
            // What reads better is without the frame.
            Some(before) if hit.text.len() < before.text.len() => {
                before.text.clone_from(&hit.text);
                before.found = hit.found.clone();
            }
            Some(_) => {}
            None => self.hits.push(hit.clone()),
        }
    }
}

/// What is in no index file, as files in memory.
fn rests(
    terminals: &[Recorded],
    covered: &HashMap<TerminalUid, (u32, Option<Moment>)>,
    now: Moment,
    unread: &AtomicU32,
) -> Vec<File> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let work = || {
        while let Some(terminal) = terminals.get(next.fetch_add(1, Ordering::Relaxed)) {
            let rest = Rest::new(terminal, covered.get(&terminal.uid).copied());
            match index(&rest, terminal.meta.record.origin, now) {
                Ok(None) => {}
                Ok(Some(file)) => lock(&found).push(file),
                Err(_) => drop(unread.fetch_add(1, Ordering::Relaxed)),
            }
        }
    };
    thread::scope(|scope| {
        for _ in 1..THREADS.min(terminals.len()) {
            scope.spawn(work);
        }
        work();
    });
    found.into_inner().unwrap_or_else(PoisonError::into_inner)
}

fn index(rest: &Rest<'_>, origin: Origin, now: Moment) -> Result<Option<File>> {
    let mut builder = Builder::new()?;
    let mut pushed = Ok(());
    rest.lines(now, &|| true, &mut |line| {
        if pushed.is_ok() {
            pushed = builder.push(origin, &line);
        }
    })?;
    pushed?;
    if builder.is_empty() {
        return Ok(None);
    }
    let content: Box<dyn Source> = Box::new(builder.finish()?);
    Ok(Some(File::open(content)?))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Terminals go before the session records that say the same: they open as they were.
/// `behind` says whether the page before this one ended with a record.
fn hunt(files: &[File], query: Query, limits: &Limits, behind: bool) -> Hunt {
    let extents = files.iter().zip(0..).map(|(file, id)| file.extent(id));
    let hunt = Mutex::new(Hunt::new(query, extents, limits).terminals_first(behind));
    let ready = Condvar::new();
    let work = || {
        let mut now = lock(&hunt);
        loop {
            match now.next_task() {
                Some(task) => {
                    drop(now);
                    let file = usize::try_from(task.file()).ok();
                    let file = file.and_then(|file| files.get(file));
                    let done = file.and_then(|file| task.run(file).ok());
                    now = lock(&hunt);
                    match done {
                        Some(done) => now.done(done),
                        None => now.failed(&task),
                    }
                    ready.notify_all();
                }
                None if now.is_running() => {
                    now = ready.wait(now).unwrap_or_else(PoisonError::into_inner);
                }
                None => return,
            }
        }
    };
    thread::scope(|scope| {
        for _ in 1..THREADS {
            scope.spawn(work);
        }
        work();
    });
    hunt.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// The text at a place of which no screen is left: of a session record, or of a
/// terminal whose replay is over its days. Without a number, all of that moment.
pub fn text_at(
    reader: &Reader,
    uid: TerminalUid,
    at: Moment,
    seq: Option<u64>,
) -> Result<Vec<String>> {
    let cache = cache(CACHE);
    let mut found: Vec<String> = Vec::new();
    for info in reader.texts()? {
        let holds = info.covers.iter().any(|cover| cover.uid == uid);
        if !holds || at < info.from || at > info.to {
            continue;
        }
        let (_, source) = reader.text(info.id)?.source(&cache)?;
        File::open(Box::new(source))?.lines(uid, at, at, |line| {
            if seq.is_none_or(|seq| seq == line.place.seq) && !found.contains(&line.text) {
                found.push(line.text);
            }
            match found.len() < ROWS {
                true => ControlFlow::Continue(()),
                false => ControlFlow::Break(()),
            }
        })?;
    }
    Ok(found)
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
