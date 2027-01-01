//! The threads that search. All of them work on the newest query. Its index
//! files are searched as `yebisu_recall::index` says: in tasks of a few
//! milliseconds, what can hold the best hits first. Segments that no index file
//! covers are searched beside them, the newest first.
use super::{
    Found, Hit, MAX_HITS, Scope,
    file::{Query, Text},
    library::{Library, Volume},
};
use crate::recordings::{
    shared::{Shared, lock},
    store::{Shelf, Store, catalog::Card},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Condvar, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::{
    index::{self, Limits, Rank, Task},
    model::{HostId, Moment, Origin, TerminalUid},
    normal,
    sync::FileName,
};

/// Threads: a few cores stay free for the screen.
const MOST: usize = 4;
/// Between two answers to the same query.
const PACE: Duration = Duration::from_millis(40);
/// How long a thread sleeps without a query, and without a task while others
/// still have one.
const LONGEST: Duration = Duration::from_secs(5);
const NAP: Duration = Duration::from_millis(20);
/// Times that hits which may not be shown are made up for by others.
const PAGES: usize = 20;

/// What the UI thread holds of the search.
#[derive(Default)]
pub(crate) struct Hunt {
    job: Mutex<Option<Arc<Job>>>,
    turn: Condvar,
    started: AtomicBool,
    pub(crate) library: Library,
}

/// One query.
struct Job {
    generation: u64,
    query: Option<Query>,
    scope: Scope,
    asked: Instant,
    /// An answer to the same query is shown already, and stays until this one is
    /// whole.
    quiet: bool,
    /// The files to search, by their number; made by the first thread that comes.
    files: OnceLock<BTreeMap<u64, Volume>>,
    /// The query before this one: a file that had nothing for a part of these
    /// words has nothing for them, whatever the search was narrowed to.
    before: Mutex<Option<Arc<Job>>>,
    cancelled: AtomicBool,
    gathered: Mutex<Gathered>,
    /// Told after every task.
    turn: Condvar,
}

#[derive(Default)]
struct Gathered {
    /// The search over the index files, or over what is below its first hits.
    hunt: Option<index::Hunt>,
    pages: usize,
    /// The one that began at the top, for the next query.
    first: Option<index::Hunt>,
    /// Segments to search, the newest last, and those that a thread searches.
    segments: Vec<u64>,
    running: usize,
    /// A thread reads a segment from the disk: that is done one at a time.
    reading: bool,
    /// Hits of segments and of earlier pages.
    kept: Vec<index::Hit>,
    more: bool,
    /// Files that did not open for the list, and those that did not read since.
    damaged: u32,
    broken: BTreeSet<u64>,
    told: Option<Instant>,
    complete: bool,
}

/// What a thread does next.
enum Next {
    /// Searches a segment, which has to be read from the disk or not.
    Segment(u64, bool),
    Index(Box<Task>),
    /// Others are at work, which may lead to more.
    Wait,
    Over,
}

/// What a thread brings back.
enum Brought {
    Task(index::Done),
    Segment(index::Found),
}

impl Job {
    fn new(generation: u64, query: Option<Query>, scope: Scope, asked: Instant) -> Self {
        Self {
            generation,
            query,
            scope,
            asked,
            quiet: false,
            files: OnceLock::new(),
            before: Mutex::default(),
            cancelled: AtomicBool::new(false),
            gathered: Mutex::default(),
            turn: Condvar::new(),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.turn.notify_all();
    }

    /// Takes the place of `before`, which ends.
    fn follow(&self, before: Arc<Self>) {
        before.cancel();
        // One that never began knows only what the one before it did.
        let known = if before.files.get().is_some() {
            Some(before)
        } else {
            lock(&before.before).take()
        };
        *lock(&self.before) = known;
    }

    /// Lines come by when they were first shown, but one that was still there
    /// counts. Nothing of a forgotten terminal does, whatever file has it still.
    fn wants(&self, hit: &index::Hit, store: &Store) -> bool {
        self.scope.from.is_none_or(|from| hit.until >= from) && !store.is_forgotten(hit.rank.uid)
    }
}

impl Gathered {
    /// The best hits so far, the best first.
    fn hits(&self, job: &Job, store: &Store) -> Vec<index::Hit> {
        let indexed = self.hunt.iter().flat_map(index::Hunt::hits);
        let wanted = indexed.filter(|hit| job.wants(hit, store));
        let mut hits: Vec<_> = wanted.chain(&self.kept).cloned().collect();
        hits.sort_by_key(|hit| Reverse(hit.rank));
        hits
    }

    /// Takes in what a segment has.
    fn keep(&mut self, job: &Job, store: &Store, found: index::Found) {
        self.more |= found.more > 0;
        let hits = found.hits.into_iter();
        self.kept.extend(hits.filter(|hit| job.wants(hit, store)));
        self.kept.sort_by_key(|hit| Reverse(hit.rank));
        self.more |= self.kept.len() > MAX_HITS;
        self.kept.truncate(MAX_HITS);
    }

    /// No segment that ended before this can change the hits.
    fn bar(&self) -> Option<Moment> {
        let indexed = self.hunt.iter().flat_map(index::Hunt::hits);
        let mut ranks: Vec<Rank> = indexed.chain(&self.kept).map(|hit| hit.rank).collect();
        if ranks.len() < MAX_HITS {
            return None;
        }
        ranks.sort_unstable_by_key(|rank| Reverse(*rank));
        let last = ranks.get(MAX_HITS - 1).filter(|rank| rank.agrees);
        last.map(|rank| rank.at)
    }

    fn next(&mut self, files: &BTreeMap<u64, Volume>, library: &Library) -> Next {
        if !self.segments.is_empty() {
            let bar = self.bar();
            let before = self.segments.len();
            self.segments.retain(|id| {
                let volume = files.get(id);
                volume.is_some_and(|one| bar.is_none_or(|bar| one.to >= bar))
            });
            self.more |= self.segments.len() < before;
            let is_open = |id: &u64| files.get(id).is_some_and(|volume| library.has(volume));
            let open = self.segments.iter().rposition(is_open);
            let last = self.segments.len().checked_sub(1);
            let next = open.or(last.filter(|_| !self.reading));
            if let Some(at) = next {
                let reads = open.is_none();
                self.reading |= reads;
                self.running += 1;
                return Next::Segment(self.segments.remove(at), reads);
            }
        }
        let hunt = self.hunt.as_mut();
        if let Some(task) = hunt.and_then(index::Hunt::next_task) {
            return Next::Index(Box::new(task));
        }
        let is_running = self.hunt.as_ref().is_some_and(index::Hunt::is_running);
        if is_running || self.running > 0 || !self.segments.is_empty() {
            Next::Wait
        } else {
            Next::Over
        }
    }

    /// The hits of the index files are all here. If some may not be shown, looks
    /// for others below them.
    fn turn_page(
        &mut self,
        job: &Job,
        store: &Store,
        query: &Query,
        files: &BTreeMap<u64, Volume>,
    ) -> bool {
        let Some(hunt) = &self.hunt else {
            return false;
        };
        let wanted = hunt.hits().iter().filter(|hit| job.wants(hit, store));
        let wanted: Vec<index::Hit> = wanted.cloned().collect();
        let is_full = hunt.hits().len() >= MAX_HITS;
        let last = hunt.hits().last().map(|hit| hit.rank);
        let Some(last) = last.filter(|_| is_full && wanted.len() < MAX_HITS) else {
            return false;
        };
        if self.pages >= PAGES {
            return false;
        }
        let below = match (wanted.is_empty(), job.scope.from) {
            // All that comes now is older still, but for lines without the signs
            // that were typed: they come after all that have them.
            (true, Some(_)) if last.agrees && query.index.has_signs() => Rank {
                agrees: false,
                at: Moment(u64::MAX),
                uid: TerminalUid([u8::MAX; 16]),
                file: u64::MAX,
                line: u64::MAX,
                seq: u64::MAX,
            },
            (true, Some(_)) => return false,
            _ => last,
        };
        self.kept.extend(wanted);
        self.pages += 1;
        let limits = Limits {
            below: Some(below),
            ..Limits::new(MAX_HITS)
        };
        let next = index::Hunt::new(hunt.query().clone(), self.extents(files), &limits);
        let before = self.hunt.replace(next);
        self.first = self.first.take().or(before);
        true
    }

    fn extents(&self, files: &BTreeMap<u64, Volume>) -> Vec<index::Extent> {
        let whole = files.values().filter(|one| {
            matches!(one.name, FileName::Index { .. }) && !self.broken.contains(&one.id)
        });
        whole.map(Volume::extent).collect()
    }
}

impl Hunt {
    /// Never blocks: the threads hold the lock for a moment only.
    pub(crate) fn search(shared: &Arc<Shared>, query: &str, scope: Scope, generation: u64) {
        let hunt = &shared.hunt;
        let job = Job::new(generation, Query::new(query), scope, Instant::now());
        // Blanks, frames and signs count for nothing: nothing has them.
        let is_answered = job.query.is_none() && !query.is_empty();
        {
            let mut current = lock(&hunt.job);
            if let Some(before) = current.take() {
                job.follow(before);
            }
            *current = Some(Arc::new(job));
            if is_answered {
                *lock(&shared.found) = Some(Arc::new(Found::nothing(generation)));
            }
        }
        if is_answered {
            shared.news.tell();
        }
        hunt.turn.notify_all();
        if shared.parts.is_some() && !hunt.started.swap(true, Ordering::AcqRel) {
            start(shared);
        }
    }

    /// The files changed under a search, or after it: it begins anew.
    fn again(&self, job: &Arc<Job>) {
        let quiet = job.quiet || lock(&job.gathered).complete;
        let asked = if quiet { Instant::now() } else { job.asked };
        let mut current = lock(&self.job);
        if current.as_ref().is_some_and(|now| Arc::ptr_eq(now, job)) {
            job.cancel();
            let query = job.query.clone();
            let new = Job {
                quiet,
                ..Job::new(job.generation, query, job.scope.clone(), asked)
            };
            *current = Some(Arc::new(new));
            drop(current);
            self.turn.notify_all();
        }
    }

    pub(crate) fn wake(&self) {
        self.turn.notify_all();
    }

    /// Nothing of what was forgotten stays in memory, nor in the answer that the
    /// screen has.
    pub(crate) fn forget(&self, shared: &Shared, store: &Store) {
        self.library.tidy(store);
        // A search that runs may hold hits of it already.
        let job = lock(&self.job).clone();
        if let Some(job) = job.filter(|job| job.query.is_some()) {
            self.again(&job);
        }
        let targets = store.targets();
        let stays = |hit: &&Hit| targets.contains_key(&*hit.target) && !store.is_forgotten(hit.uid);
        // The screen takes the answer in every frame, and the store may be busy:
        // nothing waits for that with the answer locked.
        loop {
            let before = lock(&shared.found).clone();
            let Some(before) = before else {
                return;
            };
            let kept: Arc<[Hit]> = before.hits.iter().filter(stays).cloned().collect();
            if kept.len() == before.hits.len() {
                return;
            }
            let mut found = lock(&shared.found);
            // Else a newer one came meanwhile, which may have them too.
            if found.as_ref().is_some_and(|now| Arc::ptr_eq(now, &before)) {
                *found = Some(Arc::new(Found {
                    hits: kept,
                    ..(*before).clone()
                }));
                drop(found);
                shared.news.tell();
                return;
            }
        }
    }
}

fn start(shared: &Arc<Shared>) {
    let cores = thread::available_parallelism().map_or(2, usize::from);
    for number in 0..cores.saturating_sub(1).clamp(2, MOST) {
        let shared = Arc::clone(shared);
        let started = thread::Builder::new()
            .name(format!("yebisu-rec-find-{number}"))
            .spawn(move || work(&shared, number == 0));
        if let Err(error) = started {
            tracing::warn!(kind = ?error.kind(), "a search thread did not start");
        }
    }
}

fn work(shared: &Shared, warms: bool) {
    let hunt = &shared.hunt;
    // The job this thread has nothing left to do for.
    let mut over: Option<Arc<Job>> = None;
    loop {
        let job = {
            let current = lock(&hunt.job);
            let new = |job: &Option<Arc<Job>>| match (job, &over) {
                (Some(job), Some(over)) => !Arc::ptr_eq(job, over),
                (job, _) => job.is_some(),
            };
            if new(&current) {
                current.clone()
            } else {
                let turn = hunt.turn.wait_timeout(current, LONGEST);
                let current = turn.unwrap_or_else(PoisonError::into_inner).0;
                current.clone().filter(|_| new(&current))
            }
        };
        if shared.is_closed() {
            return;
        }
        let Some(job) = job else {
            continue;
        };
        let Some(store) = shared.store() else {
            // It is being opened, or the iPad is locked: the query waits.
            thread::sleep(PACE);
            continue;
        };
        if let Some(query) = &job.query {
            search(shared, &store, &job, query);
        }
        if warms {
            warm(shared, &store, &job);
        }
        over = Some(job);
    }
}

/// Opens every index file, and reads the newest text that none has into memory,
/// while nobody waits.
fn warm(shared: &Shared, store: &Store, job: &Job) {
    let library = &shared.hunt.library;
    for volume in library.volumes(shared, store).all.iter() {
        let stop = job.cancelled.load(Ordering::Acquire) || shared.is_off();
        if stop || library.is_full() {
            return;
        }
        // One that does not read was dropped, and is fetched again.
        let _ = library.get(shared, store, volume);
    }
}

/// The files to search, known to the job from then on.
fn plan(shared: &Shared, store: &Store, job: &Job, query: &Query) -> BTreeMap<u64, Volume> {
    let host = job
        .scope
        .target
        .as_deref()
        .map(|target| store.targets().get(target).copied());
    let volumes = shared.hunt.library.volumes(shared, store);
    let asked = volumes.all.iter().filter(|one| {
        host.is_none_or(|host| host == Some(one.host))
            && job.scope.from.is_none_or(|from| one.to >= from)
    });
    let segments = asked.clone().rev().filter_map(|one| {
        let is_segment = matches!(one.name, FileName::Segment { .. });
        is_segment.then_some(one.id)
    });
    let segments: Vec<u64> = segments.collect();
    let files: BTreeMap<u64, Volume> = asked.map(|one| (one.id, one.clone())).collect();
    // On its own: the UI thread may wait for this lock, and must not wait for
    // the search before this one.
    let before = lock(&job.before).take();
    let mut gathered = lock(&job.gathered);
    let limits = Limits::new(MAX_HITS);
    let mut hunt = index::Hunt::new(query.index.clone(), gathered.extents(&files), &limits);
    if let Some(before) = before {
        let before = lock(&before.gathered);
        if let Some(known) = before.first.as_ref().or(before.hunt.as_ref()) {
            hunt = hunt.knowing(known);
        }
    }
    gathered.hunt = Some(hunt);
    gathered.segments = segments;
    gathered.damaged = volumes.damaged;
    files
}

fn search(shared: &Shared, store: &Store, job: &Arc<Job>, query: &Query) {
    let cancelled = || job.cancelled.load(Ordering::Acquire) || shared.is_closed();
    let library = &shared.hunt.library;
    let files = job.files.get_or_init(|| plan(shared, store, job, query));
    loop {
        let next = {
            let mut gathered = lock(&job.gathered);
            loop {
                if cancelled() || gathered.complete {
                    return;
                }
                match gathered.next(files, library) {
                    Next::Wait => {
                        let turn = job.turn.wait_timeout(gathered, NAP);
                        gathered = turn.unwrap_or_else(PoisonError::into_inner).0;
                    }
                    Next::Over if gathered.turn_page(job, store, query, files) => {
                        job.turn.notify_all();
                    }
                    Next::Over => {
                        gathered.complete = true;
                        publish(shared, store, job, &mut gathered);
                        job.turn.notify_all();
                        return;
                    }
                    next => break next,
                }
            }
        };
        let id = match &next {
            Next::Segment(id, _) => *id,
            Next::Index(task) => task.file(),
            Next::Wait | Next::Over => return,
        };
        let Some(volume) = files.get(&id) else {
            return;
        };
        let text = library.get(shared, store, volume);
        let done = text.and_then(|text| match (&next, &*text) {
            (Next::Index(task), Text::Index(file)) => Ok(Brought::Task(task.run(file)?)),
            (_, Text::Lines(lines)) => {
                let limits = Limits::new(MAX_HITS);
                Ok(Brought::Segment(lines.search(query, &limits, &cancelled)))
            }
            // A number names the same file for ever.
            _ => Ok(Brought::Segment(index::Found::default())),
        });
        if let Err(error) = &done {
            library.failed(shared, store, volume.host, &volume.name, error);
            if !store.lists(volume.host, &volume.name) {
                // The host merged it into another one, which has the text.
                shared.hunt.again(job);
                return;
            }
        }
        if cancelled() {
            return;
        }
        let mut gathered = lock(&job.gathered);
        if let Next::Segment(_, reads) = next {
            gathered.running -= 1;
            gathered.reading &= !reads;
        }
        match done {
            Ok(Brought::Task(done)) => {
                if let Some(hunt) = &mut gathered.hunt {
                    hunt.done(done);
                }
            }
            Ok(Brought::Segment(found)) => gathered.keep(job, store, found),
            Err(_) => {
                gathered.broken.insert(id);
                if let (Next::Index(task), Some(hunt)) = (&next, &mut gathered.hunt) {
                    hunt.failed(task);
                }
            }
        }
        // It comes without a hit too, so that the screen knows of the search.
        let due = gathered.told.unwrap_or(job.asked).elapsed() > PACE;
        if due && !job.quiet {
            publish(shared, store, job, &mut gathered);
        }
        job.turn.notify_all();
    }
}

fn is_record(origin: Origin) -> bool {
    matches!(origin, Origin::ClaudeRecord | Origin::CodexRecord)
}

fn publish(shared: &Shared, store: &Store, job: &Job, gathered: &mut Gathered) {
    gathered.told = Some(Instant::now());
    let mut best = gathered.hits(job, store);
    let hunted = gathered.hunt.as_ref().map_or(0, |hunt| hunt.more().0);
    let more = gathered.more || hunted > 0 || best.len() > MAX_HITS;
    let is_full = best.len() >= MAX_HITS;
    best.truncate(MAX_HITS);
    let broken = u32::try_from(gathered.broken.len()).unwrap_or(u32::MAX);
    let found = Found {
        generation: job.generation,
        hits: Names::new(shared, store).hits(&best).into(),
        complete: gathered.complete,
        more: is_full && more,
        damaged: gathered.damaged.saturating_add(broken),
        took: job.asked.elapsed(),
    };
    // An older query that was cancelled a moment ago must not come last.
    let current = lock(&shared.hunt.job);
    let is_current = |now: &Arc<Job>| std::ptr::eq(&raw const **now, job);
    if current.as_ref().is_some_and(is_current) {
        *lock(&shared.found) = Some(Arc::new(found));
        drop(current);
        shared.news.tell();
    }
}

/// What hits need to know of hosts and terminals.
struct Names<'a> {
    shared: &'a Shared,
    store: &'a Store,
    targets: BTreeMap<HostId, Arc<str>>,
    known: BTreeMap<TerminalUid, Named>,
}

/// One terminal.
#[derive(Default)]
struct Named {
    target: Arc<str>,
    name: Arc<str>,
    program: Arc<str>,
    /// When there is replay, here or on the host.
    replay: Vec<(Moment, Moment)>,
}

impl<'a> Names<'a> {
    fn new(shared: &'a Shared, store: &'a Store) -> Self {
        let mut targets = BTreeMap::new();
        for (target, id) in store.targets() {
            targets.entry(id).or_insert_with(|| target.into());
        }
        Self {
            shared,
            store,
            targets,
            known: BTreeMap::new(),
        }
    }

    fn named(&mut self, uid: TerminalUid) -> &Named {
        self.known.entry(uid).or_insert_with(|| {
            // An imported record is only in index files.
            let library = &self.shared.hunt.library;
            let host = self.store.find(uid).or_else(|| library.host_of(uid));
            let Some(host) = host else {
                return Named::default();
            };
            let read = |shelf: &Shelf| {
                let segments = shelf.catalog.terminals.get(&uid);
                let segments = segments.into_iter().flat_map(|one| one.segments.values());
                let replay = segments.map(|item| (item.from, item.to)).collect();
                (shelf.catalog.card(uid).cloned(), replay)
            };
            let (card, replay): (Option<Card>, _) = self.store.with(host, read).unwrap_or_default();
            let card = card.unwrap_or_default();
            Named {
                target: self.targets.get(&host).cloned().unwrap_or_default(),
                name: card.name.into(),
                program: card.program.into(),
                replay,
            }
        })
    }

    /// The hits in the order in which they are shown.
    fn hits(&mut self, found: &[index::Hit]) -> Vec<Hit> {
        struct Ranked<'a> {
            hit: &'a index::Hit,
            folded: String,
        }
        let ranked = found.iter().map(|hit| {
            let mut folded = String::new();
            normal::fold(&hit.text, &mut folded);
            Ranked { hit, folded }
        });
        let mut ranked: Vec<Ranked<'_>> = ranked.collect();
        // The same words of a terminal, when a record of its agent has them too.
        let mut shown: BTreeMap<String, Moment> = BTreeMap::new();
        if ranked.iter().any(|one| is_record(one.hit.origin)) {
            for one in ranked.iter().filter(|one| !is_record(one.hit.origin)) {
                let at = shown.entry(one.folded.clone()).or_insert(one.hit.rank.at);
                *at = (*at).max(one.hit.rank.at);
            }
        }
        ranked.sort_by_cached_key(|one| {
            let rank = one.hit.rank;
            let record = is_record(one.hit.origin);
            let twin = shown.get(&one.folded).filter(|_| record);
            let at = twin.map_or(rank.at, |shown| rank.at.min(*shown));
            let newest = Reverse((at, !record, rank.seq, rank.line));
            (!rank.agrees, newest, rank.uid)
        });
        let mut hits: Vec<Hit> = Vec::with_capacity(ranked.len());
        // The same words of one moment are one place. A sentence in a frame is
        // written with the frame and without it, and a line is in two files
        // while the host merges them.
        let mut listed = BTreeMap::new();
        for Ranked { hit, folded } in ranked {
            let rank = hit.rank;
            let place = (rank.uid, rank.at, rank.seq, folded);
            let before = *listed.entry(place).or_insert(hits.len());
            if let Some(before) = hits.get_mut(before) {
                // What reads better is without the frame.
                if hit.text.len() < before.text.len() {
                    before.text = hit.text.as_str().into();
                    before.range = hit.found.clone();
                }
                continue;
            }
            let named = self.named(rank.uid);
            let has_replay = |(from, to): &(Moment, Moment)| (*from..=*to).contains(&rank.at);
            hits.push(Hit {
                target: Arc::clone(&named.target),
                uid: rank.uid,
                name: Arc::clone(&named.name),
                program: Arc::clone(&named.program),
                origin: hit.origin,
                at: rank.at,
                seq: rank.seq,
                until: hit.until,
                text: hit.text.as_str().into(),
                range: hit.found.clone(),
                replayable: !is_record(hit.origin) && named.replay.iter().any(has_replay),
            });
        }
        hits
    }
}
