//! One phrase in many files: what to read next, and all hits in one order.
//!
//! The work is cut into [`Task`]s of a few milliseconds: looking up which units
//! of a file may hold the phrase, and reading some of them. Whatever can hold
//! the best hits comes first, across all files, and nothing is read that cannot
//! change the result. So the caller works in as many threads as it has, stops
//! between any two tasks, and shows what is there so far.

use super::{
    Hit, IndexFile, Query, Rank, Source,
    scan::{Candidate, Gained, Wanted, scan},
};
use crate::{Result, model::Moment};
use std::{
    cmp::Reverse,
    sync::{Arc, Weak},
};

/// Units that one task reads, a tenth of a millisecond each. The first tasks
/// are smaller: a common word is found at once, and what others read meanwhile
/// is read for nothing.
const FEWEST: usize = 4;
const MOST: usize = 32;

/// What one must know of a file before it is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Extent {
    /// The caller's name for the file. Of lines of one moment in two files, those
    /// in the file with the greater name go first.
    pub id: u64,
    /// The last moment of any line in it.
    pub last: Moment,
    /// Bytes of text, for the estimate of what files hold that were not opened.
    pub bytes: u64,
}

/// Which hits are wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How many at most.
    pub hits: usize,
    /// Only hits below this one: the last one shown, for the page after it. The
    /// files must have the names that they had then, and the query must be the one
    /// that [`Hunt::query`] gave at the end.
    pub below: Option<Rank>,
}

impl Limits {
    pub fn new(hits: usize) -> Self {
        Self { hits, below: None }
    }
}

/// What was found in one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// The best first.
    pub hits: Vec<Hit>,
    /// How many more lines hold the phrase, about; of a page, below its start.
    pub more: u64,
    /// `more` was counted, not estimated.
    pub exact: bool,
    /// The search went to its end. If not, better hits may be missing.
    pub complete: bool,
}

impl<S: Source> IndexFile<S> {
    /// Searches this file alone, until the hits are found or `cancel` says so,
    /// which is asked before every unit of text.
    pub fn search(
        &self,
        query: &Query,
        limits: &Limits,
        cancel: impl Fn() -> bool,
    ) -> Result<Found> {
        // Hits have the name 0 for this file.
        let mut hunt = Hunt::new(query.clone(), [self.extent(0)], limits);
        while !cancel()
            && let Some(task) = hunt.next_task()
        {
            hunt.done(task.run_until(self, &cancel)?);
        }
        let (more, exact) = hunt.more();
        Ok(Found {
            more,
            exact,
            complete: hunt.is_complete(),
            hits: hunt.hits,
        })
    }

    /// The file as a [`Hunt`] wants to know it.
    pub fn extent(&self, id: u64) -> Extent {
        Extent {
            id,
            last: self.span().map_or(Moment(0), |span| span.1),
            bytes: self.text_bytes(),
        }
    }
}

/// A search over many files.
///
/// ```ignore
/// let mut hunt = Hunt::new(query, extents, &Limits::new(50));
/// while let Some(task) = hunt.next_task() {
///     match task.run(&files[&task.file()]) {
///         Ok(done) => hunt.done(done),
///         Err(_) => hunt.failed(&task),
///     }
/// }
/// ```
///
/// With threads, each takes a task under a lock and runs it without one. When
/// there is no task but [`Self::is_running`], another one may come up. The hits
/// can be shown as soon as [`Self::is_complete`], or before. Tasks that still run
/// when the hunt is dropped end within a millisecond or two.
#[derive(Debug, Clone)]
pub struct Hunt {
    /// Tasks see by it whether anybody waits for them.
    waits: Arc<()>,
    query: Query,
    limits: Limits,
    /// What terminals showed goes before what session records say; if so, whether
    /// the page before this one ended with a record.
    terminals_first: Option<bool>,
    files: Vec<File>,
    waiting: Vec<Waiting>,
    /// Tasks that were given out, by number.
    running: Vec<(u64, Best)>,
    /// How many tasks and units were given out so far.
    tasks: u64,
    units: usize,
    hits: Vec<Hit>,
}

#[derive(Debug, Clone)]
struct File {
    extent: Extent,
    /// Units that may hold the phrase, once they were looked up.
    units: Option<u64>,
    /// What was found in units: in any, and before that in those alone that may
    /// have the signs too.
    all: Count,
    signed: Count,
    /// It could not be read.
    failed: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Count {
    /// Units that are done with, and those of them that were read.
    units: u64,
    read: u64,
    lines: u64,
}

/// Whether signs agree, whether it is of a terminal where those go first, and the
/// last moment: the best that can come of a task.
type Best = (bool, bool, Moment);

/// Work that nobody does yet.
#[derive(Debug, Clone)]
struct Waiting {
    best: Best,
    file: usize,
    work: Work,
}

#[derive(Debug, Clone)]
enum Work {
    LookUp,
    /// The best unit last.
    Read(Vec<Candidate>),
}

/// Some work on one file.
#[derive(Debug, Clone)]
pub struct Task {
    waits: Weak<()>,
    number: u64,
    query: Query,
    wanted: Wanted,
    /// It is of what goes first, and units of session records wait apart.
    first: bool,
    parts: bool,
    file: usize,
    id: u64,
    work: Work,
}

/// What came of a [`Task`].
#[derive(Debug)]
pub struct Done {
    number: u64,
    file: usize,
    agreeing: bool,
    first: bool,
    /// Units that may hold the phrase, and those that may have its signs too: of
    /// terminals, and of session records if those come behind.
    found: Option<[(Vec<Candidate>, Vec<Candidate>); 2]>,
    pub(super) gained: Gained,
}

impl Task {
    /// The name of the file to run it on.
    pub fn file(&self) -> u64 {
        self.id
    }

    /// Does the work, in a few milliseconds; in text that was made to be slow,
    /// in a few tens. It stops early once the [`Hunt`] is dropped.
    pub fn run(&self, file: &IndexFile<impl Source>) -> Result<Done> {
        self.run_until(file, &|| self.waits.strong_count() == 0)
    }

    fn run_until(&self, file: &IndexFile<impl Source>, stop: &dyn Fn() -> bool) -> Result<Done> {
        let mut done = Done {
            number: self.number,
            file: self.file,
            agreeing: self.wanted.agreeing,
            first: self.first,
            found: None,
            gained: Gained::default(),
        };
        match &self.work {
            Work::LookUp => {
                let (all, signed) = file.candidates(&self.query.0)?;
                let is_first = |(_, id): &Candidate| !self.parts || file.is_of_terminal(*id);
                let (all, later): (Vec<_>, Vec<_>) = all.into_iter().partition(is_first);
                let (signed, signed_later) = signed.into_iter().partition(is_first);
                done.found = Some([(all, signed), (later, signed_later)]);
            }
            Work::Read(units) => {
                let best: Vec<Candidate> = units.iter().rev().copied().collect();
                done.gained = scan(file, &self.query.0, self.wanted, &best, stop)?;
            }
        }
        Ok(done)
    }
}

impl Hunt {
    pub fn new(query: Query, files: impl IntoIterator<Item = Extent>, limits: &Limits) -> Self {
        let mut hunt = Self {
            waits: Arc::new(()),
            waiting: Vec::new(),
            query,
            limits: *limits,
            terminals_first: None,
            files: files.into_iter().map(File::new).collect(),
            running: Vec::new(),
            tasks: 0,
            units: 0,
            hits: Vec::new(),
        };
        hunt.begin();
        hunt
    }

    fn begin(&mut self) {
        // The page after a hit whose signs do not agree has none that do.
        let agreeing = self.limits.below.is_none_or(|below| below.agrees);
        let files = self.files.iter().enumerate();
        let look_up = files
            .filter(|(_, file)| !file.failed)
            .map(|(number, file)| Waiting {
                best: (
                    agreeing,
                    self.terminals_first != Some(true),
                    file.extent.last,
                ),
                file: number,
                work: Work::LookUp,
            });
        self.waiting = look_up.collect();
    }

    /// What to look for from now on, when nothing was found with the asterisk.
    /// Later pages have hits before them.
    fn plain(&self) -> Option<Query> {
        let is_over = self.hits.is_empty() && self.running.is_empty() && self.waiting.is_empty();
        self.query
            .plain()
            .filter(|_| is_over && self.limits.hits > 0 && self.limits.below.is_none())
    }

    /// Puts what terminals showed before what session records say, however old it is;
    /// signs that agree still go before both. `behind_record` says whether the hit that
    /// the page is to begin behind was one of a record.
    pub fn terminals_first(mut self, behind_record: bool) -> Self {
        self.terminals_first = Some(behind_record);
        self.begin();
        self
    }

    /// Whether a hit is of what goes first.
    fn is_first(&self, hit: &Hit) -> bool {
        self.terminals_first.is_none() || hit.origin.replays()
    }

    /// Uses what an earlier search over some of the same files found: one that
    /// had nothing for a part of this phrase has nothing for this one.
    pub fn knowing(mut self, before: &Self) -> Self {
        if before.limits.below.is_none() && self.query.extends(&before.query) {
            let nothing = |file: &&File| file.lines() == Some((0, true));
            let empty: Vec<u64> = before
                .files
                .iter()
                .filter(nothing)
                .map(|file| file.extent.id)
                .collect();
            for file in &mut self.files {
                if empty.contains(&file.extent.id) {
                    file.units = Some(0);
                }
            }
            let files = &self.files;
            self.waiting.retain(|waiting| {
                files
                    .get(waiting.file)
                    .is_some_and(|file| file.units.is_none())
            });
        }
        self
    }

    /// What it looks for, which may have lost an asterisk since [`Self::new`].
    pub fn query(&self) -> &Query {
        &self.query
    }

    /// Whether anything that can come of such work is of use.
    fn is_useful(&self, best: Best) -> bool {
        let rank = |hit: &Hit| (hit.rank.agrees, self.is_first(hit), hit.rank.at);
        let last = self.hits.last().map(rank);
        let bar = last.filter(|_| self.hits.len() >= self.limits.hits);
        self.limits.hits > 0 && bar.is_none_or(|bar| best >= bar)
    }

    /// What to do next. `None` when nothing that waits can change the hits; if
    /// [`Self::is_running`], a task that runs may bring more to do.
    pub fn next_task(&mut self) -> Option<Task> {
        if let Some(plain) = self.plain() {
            self.query = plain;
            for file in &mut self.files {
                let failed = file.failed;
                *file = File::new(file.extent);
                file.failed = failed;
            }
            self.begin();
        }
        // The newest file answers most phrases, so it goes first, alone.
        let is_known = |file: &File| file.units.is_some() || file.failed;
        if !self.running.is_empty() && !self.files.iter().any(is_known) {
            return None;
        }
        let waiting = self.waiting.iter().enumerate();
        let best = waiting.max_by_key(|(_, waiting)| (waiting.best, Reverse(waiting.file)));
        let (at, _) = best.filter(|(_, waiting)| self.is_useful(waiting.best))?;
        let mut next = self.waiting.swap_remove(at);
        if let Work::Read(units) = &mut next.work {
            let mut rest = std::mem::take(units);
            let count = (self.units / 2).clamp(FEWEST, MOST);
            *units = rest.split_off(rest.len().saturating_sub(count));
            self.units += units.len();
            self.wait(next.file, (next.best.0, next.best.1), rest);
        }
        self.tasks += 1;
        self.running.push((self.tasks, next.best));
        let (agreeing, first, _) = next.best;
        let is_full = self.hits.len() >= self.limits.hits;
        let last = self
            .hits
            .last()
            .filter(|hit| is_full && self.is_first(hit) == first);
        // All records are below a terminal's hit.
        let is_behind = first || self.terminals_first != Some(false);
        let id = self.files.get(next.file).map_or(0, |file| file.extent.id);
        Some(Task {
            waits: Arc::downgrade(&self.waits),
            number: self.tasks,
            query: self.query.clone(),
            wanted: Wanted {
                hits: self.limits.hits,
                above: last.map(|hit| hit.rank),
                below: self.limits.below.filter(|_| is_behind),
                agreeing,
                file: id,
            },
            first,
            parts: self.terminals_first.is_some(),
            id,
            file: next.file,
            work: next.work,
        })
    }

    fn wait(&mut self, file: usize, (agreeing, first): (bool, bool), units: Vec<Candidate>) {
        // Whatever goes first was on the pages before one that begins behind a record.
        let below = self.limits.below.filter(|_| first);
        let is_over = self.terminals_first == Some(true);
        if is_over && below.is_some_and(|below| below.agrees == agreeing) {
            return;
        }
        if let Some((last, _)) = units.last() {
            self.waiting.push(Waiting {
                best: (agreeing, first, *last),
                file,
                work: Work::Read(units),
            });
        }
    }

    /// Takes in what came of a task.
    pub fn done(&mut self, done: Done) {
        self.running.retain(|(number, _)| *number != done.number);
        let Some(file) = self.files.get_mut(done.file) else {
            return;
        };
        let is_lost = file.failed;
        let is_signed = self.query.has_signs();
        let count = if is_signed && done.agreeing {
            &mut file.signed
        } else {
            &mut file.all
        };
        count.units += done.gained.units;
        count.read += done.gained.units - done.gained.skipped;
        count.lines += done.gained.lines;
        if let Some(found) = done.found {
            file.units = Some(found.iter().map(|(all, _)| all.len() as u64).sum());
            for ((all, signed), first) in found.into_iter().zip([true, false]) {
                if !is_signed {
                    self.wait(done.file, (true, first), all);
                    continue;
                }
                if done.agreeing {
                    self.wait(done.file, (true, first), signed);
                }
                self.wait(done.file, (false, first), all);
            }
        }
        if !is_lost {
            let left = done.gained.left.into_iter().rev().collect();
            self.wait(done.file, (done.agreeing, done.first), left);
        }
        if !done.gained.hits.is_empty() {
            let mut hits = std::mem::take(&mut self.hits);
            hits.extend(done.gained.hits);
            hits.sort_by_key(|hit| Reverse((hit.rank.agrees, self.is_first(hit), hit.rank)));
            self.hits = hits;
            self.hits.truncate(self.limits.hits);
        }
    }

    /// Says that the task failed: its file is left out from now on. The search is
    /// then complete only if the file could not have changed the hits.
    pub fn failed(&mut self, task: &Task) {
        self.running.retain(|(number, _)| *number != task.number);
        if let Some(file) = self.files.get_mut(task.file) {
            file.failed = true;
        }
        self.waiting.retain(|waiting| waiting.file != task.file);
    }

    /// Whether a task was given out whose result can still change the hits, or
    /// bring more to do.
    pub fn is_running(&self) -> bool {
        self.running.iter().any(|(_, best)| self.is_useful(*best))
    }

    /// The best hits so far, the best first.
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// Whether [`Self::hits`] is final. Tasks may still run, for nothing.
    pub fn is_complete(&self) -> bool {
        let is_useful = |waiting: &Waiting| self.is_useful(waiting.best);
        let is_lost = |file: &File| file.failed && self.is_useful((true, true, file.extent.last));
        !self.is_running()
            && !self.waiting.iter().any(is_useful)
            && !self.files.iter().any(is_lost)
            && self.plain().is_none()
    }

    /// About how many more lines hold the phrase, and whether that was counted.
    /// Files that were not opened are taken to be like the others.
    pub fn more(&self) -> (u64, bool) {
        let (mut lines, mut bytes, mut unseen) = (0, 0, 0);
        let mut is_exact = true;
        for file in &self.files {
            match file.lines() {
                Some((count, exact)) => {
                    lines += count;
                    bytes += file.extent.bytes;
                    is_exact &= exact;
                }
                None => {
                    unseen += file.extent.bytes;
                    is_exact = false;
                }
            }
        }
        let guess = u128::from(lines) * u128::from(unseen) / u128::from(bytes.max(1));
        let all = lines.saturating_add(u64::try_from(guess).unwrap_or(u64::MAX));
        (all.saturating_sub(self.hits.len() as u64), is_exact)
    }
}

impl File {
    fn new(extent: Extent) -> Self {
        Self {
            extent,
            units: None,
            all: Count::default(),
            signed: Count::default(),
            failed: false,
        }
    }

    /// How many lines hold the phrase, and whether that was counted; `None` when
    /// nothing is known. Units that were not read are taken to be like those
    /// that were.
    fn lines(&self) -> Option<(u64, bool)> {
        let units = self.units.filter(|_| !self.failed)?;
        if self.all.units >= units {
            return Some((self.all.lines, true));
        }
        let known = if self.all.read > 0 {
            self.all
        } else {
            self.signed
        };
        let left = u128::from(units.saturating_sub(known.units));
        let guess = (u128::from(known.lines) * left).checked_div(u128::from(known.read))?;
        let guess = u64::try_from(guess).unwrap_or(u64::MAX);
        Some((known.lines.saturating_add(guess), false))
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "hunt_tests.rs"]
mod tests;
