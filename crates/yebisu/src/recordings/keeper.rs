//! One thread that opens the store, deletes what must go, and tells the screens
//! what is new. It alone writes the mailboxes of [`State`] and [`Night`].
use super::{
    forgotten::{self, without},
    received,
    shared::{Parts, Shared, lock},
    state::{Absent, Control, Host, HostNight, HostState, Night, Shelf, Shown, State, Sync},
    store::{Shut, Store, catalog::Catalog},
    sync::plan::Period,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
    thread,
    time::Duration,
};
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    report::{Beside, FullReport, Report},
    segment::read_head,
    sync::{FileName, Health},
};

/// Between two tries to open the store.
const RETRY: Duration = Duration::from_secs(2);
/// Without news.
const LONGEST: Duration = Duration::from_secs(60);
/// The screens get at most this many states: one each.
const PACE: Duration = Duration::from_millis(30);

pub(super) fn start(shared: &Arc<Shared>) -> io::Result<()> {
    let shared = Arc::clone(shared);
    thread::Builder::new()
        .name("yebisu-rec-keep".into())
        .spawn(move || {
            if let Some(parts) = &shared.parts {
                Keeper::new(&shared, parts).run();
            }
        })?;
    Ok(())
}

/// What to do, taken out of the plan at once.
struct Tasks {
    wipe: bool,
    tidy: bool,
    remember: bool,
}

struct Keeper<'a> {
    shared: &'a Shared,
    parts: &'a Parts,
    shelf: Shelf,
    /// Per host: the shelf's revision, and what was built from it.
    terminals: BTreeMap<HostId, (u64, Vec<Shown>)>,
    absent: BTreeMap<HostId, Absent>,
    forgotten: BTreeMap<HostId, Vec<Shown>>,
    joined: Joined,
}

/// The reports the last joined one was made of.
#[derive(Default)]
struct Joined {
    of: Vec<(HostId, Arc<FullReport>)>,
    report: Arc<FullReport>,
}

impl Joined {
    fn is_of(&self, of: &[(HostId, Arc<FullReport>)]) -> bool {
        let pairs = self.of.iter().zip(of);
        let same = |((_, a), (_, b)): (&(_, Arc<_>), &(_, Arc<_>))| Arc::ptr_eq(a, b);
        self.of.len() == of.len() && pairs.into_iter().all(same)
    }
}

/// One host as the plan has it.
struct Seen {
    host: Host,
    sync: Sync,
    health: Option<Health>,
    controls: BTreeMap<TerminalUid, Control>,
    reported: u64,
}

impl<'a> Keeper<'a> {
    fn new(shared: &'a Shared, parts: &'a Parts) -> Self {
        Self {
            shared,
            parts,
            shelf: Shelf::Opening,
            terminals: BTreeMap::new(),
            absent: BTreeMap::new(),
            forgotten: BTreeMap::new(),
            joined: Joined::default(),
        }
    }

    fn run(&mut self) {
        self.open();
        self.publish();
        let mut kept = true;
        loop {
            let shut = self.shelf != Shelf::Open && self.shelf != Shelf::KeyLost;
            let longest = if shut || !kept { RETRY } else { LONGEST };
            let tasks = self.shared.wait(longest, |plan| {
                if plan.closed {
                    return Some(None);
                }
                // Nothing is deleted under a session that still writes.
                let strange = |line: &String| plan.hosts.iter().all(|one| one.host.target != *line);
                let tidy = plan.tidy && plan.ready && !plan.lines.iter().any(strange);
                let wipe = plan.wipe && plan.lines.is_empty();
                let remember = plan.remember && plan.ready;
                if !(plan.news || tidy || wipe || remember) {
                    return None;
                }
                plan.news = false;
                plan.tidy &= !tidy;
                plan.remember &= !remember;
                Some(Some(Tasks {
                    wipe,
                    tidy,
                    remember,
                }))
            });
            match tasks {
                Some(None) => {
                    // What the owner did in the last moment counts too.
                    if self.shared.plan(|plan| plan.remember) {
                        self.keep_recent();
                    }
                    self.keep_wishes();
                    return;
                }
                Some(Some(tasks)) => {
                    if tasks.wipe {
                        self.wipe();
                    }
                    if tasks.tidy {
                        self.tidy();
                    }
                    if tasks.remember {
                        self.keep_recent();
                    }
                    kept = self.keep_wishes();
                }
                None if shut => self.open(),
                None => {
                    if !kept {
                        kept = self.keep_wishes();
                    }
                    continue;
                }
            }
            self.publish();
            self.shared.wait(PACE, |plan| plan.closed.then_some(()));
        }
    }

    fn open(&mut self) {
        let Parts {
            root,
            vault,
            disk,
            limit,
            reserve,
            ..
        } = self.parts;
        let store = match Store::open(root, &**vault, Arc::clone(disk), *limit) {
            Ok(store) => store.reserving(*reserve),
            Err(shut) => {
                self.shelf = match shut {
                    Shut::Locked => Shelf::Locked,
                    Shut::KeyLost => {
                        crate::diagnostics::record("recordings_key_lost");
                        Shelf::KeyLost
                    }
                    Shut::Failed(error) => {
                        if self.shelf != Shelf::Failed {
                            crate::diagnostics::record("recordings_open_failed");
                        }
                        tracing::warn!(%error, "recordings could not be opened");
                        Shelf::Failed
                    }
                };
                return;
            }
        };
        for id in store.ids() {
            // One that does not read is asked for again in the first session.
            if let Ok((at, json)) = store.load_report(id)
                && let Some(report) = received::from_slice(&json)
            {
                // The app may have ended between forgetting and this.
                let gone = store.with(id, |shelf| shelf.catalog.forgotten.clone());
                let rest = without(&report, &gone.unwrap_or_default());
                if let Some(rest) = &rest
                    && let Err(error) = forgotten::keep(&store, id, at, rest)
                {
                    tracing::warn!(%error, "a report could not be kept");
                }
                let report = Arc::new(rest.unwrap_or(report));
                lock(&self.shared.reports).insert(id, (at, report));
            }
        }
        for (id, name) in store.take_newer() {
            self.look_again(&store, id, &name);
        }
        // Lost ones are no loss worth telling.
        self.shared
            .set_recent(store.load_recent().unwrap_or_default());
        self.shelf = Shelf::Open;
        let targets = store.targets();
        self.shared.plan(|plan| plan.know(targets));
        self.shared.set_store(Some(Arc::new(store)));
    }

    /// Reads the start of a file that only a newer app could read. If that is
    /// still so, it is marked again.
    fn look_again(&self, store: &Store, id: HostId, name: &FileName) {
        match name {
            FileName::Index { id: text } => {
                let library = &self.shared.hunt.library;
                let _ = library.look(self.shared, store, id, *text);
            }
            FileName::Segment { .. } => {
                let read = store.open_file(id, name).and_then(|file| {
                    // The version is in the first bytes, and more is not needed.
                    let len = file.len().min(16);
                    let start = file.read_at(0, usize::try_from(len).unwrap_or(0))?;
                    match read_head(&start) {
                        Err(error @ yebisu_recall::Error::Version { .. }) => Err(error.into()),
                        _ => Ok(()),
                    }
                });
                if let Err(error) = read {
                    self.shared.unread(store, id, name, &error);
                }
            }
        }
    }

    /// Deletes everything, and begins anew. Every session has ended.
    fn wipe(&mut self) {
        self.shared.set_store(None);
        self.shared.hunt.library.clear();
        lock(&self.shared.reports).clear();
        self.terminals.clear();
        self.absent.clear();
        self.forgotten.clear();
        self.shelf = match Store::wipe(&self.parts.root, &*self.parts.disk) {
            Ok(()) => Shelf::Opening,
            Err(error) => {
                tracing::warn!(%error, "recordings could not be deleted");
                Shelf::Failed
            }
        };
        self.shared.change(|plan| plan.wipe = false);
        if self.shelf == Shelf::Opening {
            self.open();
        }
    }

    /// Deletes the recordings of hosts that are no longer saved.
    fn tidy(&mut self) {
        let Some(store) = self.shared.store() else {
            return;
        };
        // What the app holds can be empty because reading it failed; the file
        // itself decides.
        let Some(mut saved) = self.parts.connector.saved() else {
            return;
        };
        saved.extend(self.shared.plan(|plan| {
            let hosts = plan.hosts.iter();
            hosts.map(|one| one.host.target.clone()).collect::<Vec<_>>()
        }));
        if let Err(error) = store.keep_hosts(&saved) {
            tracing::warn!(%error, "a removed host's recordings could not be deleted");
        }
        self.shared.hunt.forget(self.shared, &store);
        let ids: BTreeSet<HostId> = store.ids().into_iter().collect();
        lock(&self.shared.reports).retain(|id, _| ids.contains(id));
        self.terminals.retain(|id, _| ids.contains(id));
        self.absent.retain(|id, _| ids.contains(id));
        self.forgotten.retain(|id, _| ids.contains(id));
    }

    fn keep_recent(&self) {
        if let Some(store) = self.shared.store()
            && let Err(error) = store.save_recent(&self.shared.recent())
        {
            tracing::warn!(%error, "the recent queries could not be kept");
        }
    }

    /// Writes down what the owner asked and no host has answered: a wish to
    /// forget must outlive the app. False when the disk refused.
    fn keep_wishes(&self) -> bool {
        let Some(store) = self.shared.store() else {
            return true;
        };
        let targets = store.targets();
        let wishes: Vec<_> = self.shared.plan(|plan| {
            let hosts = plan.hosts.iter();
            let all = hosts.flat_map(|one| {
                let target = &one.host.target;
                one.wishes.iter().map(|wish| (target.clone(), *wish))
            });
            all.collect()
        });
        let mut kept = true;
        for (target, (uid, action)) in wishes {
            let Some(id) = targets.get(&target) else {
                continue;
            };
            store.learn(*id, |catalog| {
                // Answered in this very moment: then it is not to be asked again.
                // The session takes it out of the plan first and out of here after
                // that, so it is never written down behind its back.
                let waits = self.shared.plan(|plan| {
                    let one = plan.host(&target);
                    one.is_some_and(|one| one.wishes.contains(&(uid, action)))
                });
                waits && catalog.wish(uid, action)
            });
            if let Err(error) = store.flush(*id, false) {
                tracing::warn!(%error, "a wish could not be kept");
                kept = false;
            }
        }
        kept
    }

    fn publish(&mut self) {
        let store = self.shared.store();
        let (seen, period) = self.shared.plan(|plan| {
            let hosts = plan.hosts.iter().map(|one| Seen {
                host: one.host.clone(),
                sync: one.sync.clone(),
                health: one.health.clone(),
                controls: one.controls.clone(),
                reported: one.reporting.answered,
            });
            (hosts.collect::<Vec<_>>(), plan.period)
        });
        let targets = store.as_ref().map(|store| store.targets());
        let targets = targets.unwrap_or_default();
        let mut state = State {
            revision: 0,
            shelf: self.shelf,
            hosts: Vec::with_capacity(seen.len()),
            stored_bytes: store.as_ref().map_or(0, |store| store.stored()),
            limit_bytes: self.parts.limit,
        };
        for one in &seen {
            let id = targets.get(&one.host.target).copied();
            let mut host = HostState {
                target: one.host.target.clone(),
                name: one.host.name.clone(),
                id,
                sync: match self.shelf {
                    Shelf::Locked => Sync::Locked,
                    _ => one.sync.clone(),
                },
                health: one.health.clone(),
                last_synced: None,
                stored_bytes: 0,
                absent: Absent::default(),
                terminals: Arc::default(),
            };
            if let (Some(store), Some(id)) = (&store, id) {
                self.look(store, id);
                let known = store.with(id, |shelf| (shelf.catalog.complete_at, shelf.stored));
                (host.last_synced, host.stored_bytes) = known.unwrap_or_default();
                host.terminals = self.shown(id, one);
                host.absent = self.absent.get(&id).copied().unwrap_or_default();
            }
            state.hosts.push(host);
        }
        let before = self.shared.state();
        state.revision = before.revision;
        if state != *before {
            state.revision += 1;
            self.shared.set_state(state);
        }
        self.publish_night(&seen, &targets, period);
    }

    /// Reads a host's terminals anew if anything about them changed.
    fn look(&mut self, store: &Store, id: HostId) {
        let known = self.terminals.get(&id).map(|(revision, _)| *revision);
        let new = store.with(id, |shelf| {
            if known == Some(shelf.revision) {
                return None;
            }
            let terminals = shelf.catalog.terminals.iter();
            let shown = terminals.filter_map(|(uid, terminal)| {
                let items = terminal.segments.values();
                let card = terminal.card.clone().unwrap_or_default();
                Some(Shown {
                    uid: *uid,
                    name: card.name,
                    address: card.address,
                    program: card.program,
                    paused: card.paused,
                    origin: card.origin,
                    from: items.clone().map(|item| item.from).min()?,
                    to: items.clone().map(|item| item.to).max()?,
                    stored_bytes: items.clone().map(|item| item.stored).sum(),
                    offered_bytes: items.map(|item| item.len).sum(),
                    forgotten: false,
                    control: None,
                })
            });
            let shown: Vec<Shown> = shown.collect();
            let absent = absent(&shelf.catalog);
            let forgotten = shelf.catalog.forgotten.clone();
            Some((shelf.revision, shown, absent, forgotten))
        });
        let Some((revision, mut shown, absent, forgotten)) = new.flatten() else {
            return;
        };
        self.absent.insert(id, absent);
        shown.sort_by_key(|one| std::cmp::Reverse((one.to, one.uid)));
        let before = self.terminals.insert(id, (revision, shown));
        // Its name stays on the screen for as long as the app runs, so that the
        // owner sees what was forgotten. Nothing of it is on the disk.
        let gone = before.into_iter().flat_map(|(_, shown)| shown);
        let gone = gone.filter(|one| forgotten.contains(&one.uid));
        self.forgotten
            .entry(id)
            .or_default()
            .extend(gone.map(|one| Shown {
                stored_bytes: 0,
                offered_bytes: 0,
                forgotten: true,
                ..one
            }));
    }

    fn shown(&self, id: HostId, seen: &Seen) -> Arc<[Shown]> {
        let shown = self.terminals.get(&id).map(|(_, shown)| shown);
        let gone = self.forgotten.get(&id);
        let all = shown.into_iter().chain(gone).flatten();
        // The host knows better than the recording, which may be of yesterday.
        // One that has more paused than it names leaves it to the recording.
        let health = seen.health.as_ref();
        let paused = health.filter(|one| one.paused_terminals.len() == one.paused as usize);
        all.map(|one| Shown {
            control: seen.controls.get(&one.uid).copied(),
            paused: paused.map_or(one.paused, |health| {
                health.paused_terminals.contains(&one.uid)
            }),
            ..one.clone()
        })
        .collect()
    }

    fn publish_night(
        &mut self,
        seen: &[Seen],
        targets: &BTreeMap<String, HostId>,
        period: Option<Period>,
    ) {
        let reports = lock(&self.shared.reports).clone();
        let mut of = Vec::new();
        let mut hosts = Vec::new();
        for one in seen {
            let id = targets.get(&one.host.target);
            // The same machine under a second name is not reported twice.
            let received = id.filter(|id| of.iter().all(|(known, _)| known != *id));
            let received = received.and_then(|id| Some((id, reports.get(id)?)));
            if let Some((id, (_, report))) = received {
                of.push((*id, Arc::clone(report)));
            }
            let never = matches!(one.sync, Sync::NotInstalled)
                || matches!(&one.sync, Sync::Waiting { until: None, .. } if !one.sync.is_live());
            hosts.push(HostNight {
                target: one.host.target.clone(),
                name: one.host.name.clone(),
                report: received.map(|(_, (_, report))| Arc::clone(report)),
                received_at: received.map(|(_, (at, _))| *at),
                asking: !never && period.is_some_and(|period| one.reported < period.number),
            });
        }
        let newest = hosts.iter().filter_map(|host| host.report.as_ref());
        let newest = newest.max_by_key(|report| report.to);
        let Some((from, to)) = period
            .map(|period| (period.from, period.to))
            .or_else(|| newest.map(|report| (report.from, report.to)))
        else {
            return;
        };
        if !self.joined.is_of(&of) {
            let mut beside = Beside::default();
            for (_, full) in &of {
                beside.join(full.beside.clone());
            }
            let all = of.iter().map(|(_, full)| full.report.clone());
            let report = Report::joined(all);
            self.joined = Joined {
                report: Arc::new(FullReport { report, beside }),
                of,
            };
        }
        let mut night = Night {
            revision: 0,
            from,
            to,
            joined: Arc::clone(&self.joined.report),
            hosts,
        };
        let before = self.shared.night();
        if let Some(before) = &before {
            night.revision = before.revision;
            if night == **before {
                return;
            }
        }
        night.revision += 1;
        self.shared.set_night(night);
    }
}

/// Replay this much older than the newest one is not fetched unasked.
const DAY_MS: u64 = 24 * 3600 * 1000;

/// What the search lacks of a host: index files, and replay that is newer than
/// all of them, for nothing else has its text.
fn absent(catalog: &Catalog) -> Absent {
    let mut absent = Absent::default();
    let texts = catalog.texts.iter();
    let texts = texts.filter(|(id, _)| !catalog.merged.contains(id));
    let mut indexed = Moment(0);
    for (_, item) in texts {
        indexed = indexed.max(item.to);
        absent.newer += u32::from(item.newer);
        absent.unread += u32::from(!item.held() && item.is_given_up());
        if item.is_wanted() {
            absent.bytes += item.len - item.stored.min(item.len);
        }
    }
    let segments = catalog.terminals.values();
    let segments = segments.flat_map(|terminal| terminal.segments.values());
    let newest = segments.clone().map(|item| item.to).max();
    let since = Moment(newest.map_or(0, |newest| newest.0.saturating_sub(DAY_MS)));
    let late = segments.filter(|item| item.from >= indexed && item.to >= since);
    for item in late.filter(|item| item.is_wanted()) {
        absent.bytes += item.len - item.stored.min(item.len);
    }
    absent
}

#[cfg(test)]
#[path = "keeper_tests.rs"]
mod tests;
