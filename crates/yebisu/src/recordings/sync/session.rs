//! One connection to one recorder, from the greeting until the app, the host or
//! the network ends it.
mod fetching;
mod reports;

use super::{
    client::{Answer, Client, Fault},
    link::Broken,
    plan::{After, Period},
    queue,
    reporting::Reports,
};
use crate::recordings::{
    shared::{RELIST, Shared, lock, now},
    state::{Control, Run, Step, Sync, Why},
    store::{Download, Listed, Shelf, Store},
};
use fetching::{Fetched, Line};
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    report::FullReport,
    sync::{Action, Ask, Change, FileName, Health, MAX_CHANGES, Refusal, Tell, VERSION},
};

/// Between two looks at the list while nothing else is to do. The host ends a
/// line that is silent for 120 seconds.
const POLL: Duration = Duration::from_secs(10);
/// Between two questions how the recorder is.
const HEALTH: Duration = Duration::from_secs(60);
/// Pages of one list: far more than the most files need.
const MAX_PAGES: usize = 2_000;

/// Syncs `target` until that ends.
pub(super) fn run(shared: &Shared, target: &str) -> After {
    let rest = || {
        shared.lines.fetch_sub(1, Ordering::AcqRel);
    };
    let (Some(store), Some(parts)) = (shared.store(), &shared.parts) else {
        rest();
        return After::Locked;
    };
    let connector = &parts.connector;
    // Before the key and the pins are read, so that a change after shows.
    let revisions = connector.revisions();
    let epoch = shared.plan(|plan| plan.epoch);
    let link = match connector.connect(target) {
        Ok(link) => link,
        Err(broken) => {
            rest();
            return after(&Fault::Broken(broken));
        }
    };
    let mut client = Client::new(link);
    let stop = || {
        let stopped = shared.plan(|plan| {
            let saved = plan.host(target).is_some();
            plan.closed || plan.run == Run::Off || plan.epoch != epoch || !saved
        });
        stopped || connector.revisions() != revisions
    };
    let ended = Session::open(shared, &store, target, &mut client, &stop)
        .and_then(|mut session| session.serve());
    client.stop();
    // The line is closed and every file is on the disk: the app may sleep.
    rest();
    let revoked = connector.revisions() != revisions;
    client.end();
    match ended {
        _ if revoked => {
            shared.change(super::plan::Plan::revoke);
            After::AtOnce
        }
        Ok(after) => after,
        Err(fault) => after(&fault),
    }
}

fn after(fault: &Fault) -> After {
    match fault {
        Fault::Broken(Broken::NotInstalled) => {
            crate::diagnostics::record("recordings_not_installed");
        }
        Fault::Damaged => crate::diagnostics::record("recordings_answer_refused"),
        Fault::Disk => crate::diagnostics::record("recordings_disk_refused"),
        _ => {}
    }
    match fault {
        Fault::Stopped => After::AtOnce,
        Fault::Broken(Broken::Unreachable) | Fault::Silent => After::Unreachable,
        Fault::Broken(Broken::NotInstalled) => After::NotInstalled,
        Fault::Broken(Broken::Auth) => After::Auth,
        Fault::Broken(Broken::Untrusted) => After::Untrusted,
        Fault::Version => After::Version,
        Fault::Damaged => After::Damaged,
        Fault::Disk => After::Disk,
    }
}

impl From<crate::Error> for Fault {
    fn from(error: crate::Error) -> Self {
        tracing::warn!(%error, "recordings: a host's answer was not taken");
        match error {
            crate::Error::Recording(yebisu_recall::Error::Io(_)) => Self::Disk,
            crate::Error::Recording(_) => Self::Damaged,
            _ => Self::Disk,
        }
    }
}

/// What the owner wants before anything else is fetched.
enum Wish {
    Control(TerminalUid, Action),
    Report(Period),
    Open(FileName),
}

struct Session<'a> {
    shared: &'a Shared,
    store: &'a Store,
    target: &'a str,
    client: &'a mut Client,
    stop: &'a dyn Fn() -> bool,
    id: HostId,
    /// The host's clock at the greeting, and when that was.
    host_now: (Moment, Instant),
    began: Instant,
    report: Option<Arc<FullReport>>,
    /// The host answered for its report on this line.
    is_reported: bool,
    /// When the list was last read to its end.
    listed: Instant,
    /// Files to fetch, the next one last, for the shelf of this revision.
    queue: Vec<FileName>,
    planned: Option<u64>,
    /// Something came up that may go before what is in the queue.
    is_stale: bool,
    /// The file that had to wait for something more urgent.
    begun: Option<Download<'a>>,
    line: Line,
    /// Bytes fetched of this queue, and of all in it.
    progress: (u64, u64),
    told: Instant,
    /// Files that somebody opened and that found no room.
    skip: BTreeSet<FileName>,
    learned: BTreeSet<TerminalUid>,
    full: bool,
}

impl<'a> Session<'a> {
    fn open(
        shared: &'a Shared,
        store: &'a Store,
        target: &'a str,
        client: &'a mut Client,
        stop: &'a dyn Fn() -> bool,
    ) -> Result<Self, Fault> {
        let (id, host_now, health) = greet(client, stop)?;
        let other = shared.change(|plan| {
            let other = plan.claim(target, id);
            plan.set_health(target, &health);
            other
        });
        // Also a second name stands for the recordings: they stay for as long as
        // one of the names is saved.
        store.bind(target, id)?;
        if other.is_some() {
            return Err(Fault::Stopped);
        }
        if shared.plan(|plan| {
            plan.host(target)
                .is_some_and(|one| std::mem::take(&mut one.again))
        }) {
            store.try_again(id);
        }
        // Written down before the app ended, and not answered yet.
        let wishes = store.with(id, |shelf| shelf.catalog.wishes.clone());
        shared.plan(|plan| {
            for (uid, action) in wishes.unwrap_or_default() {
                let one = plan.host(target);
                if one.is_some_and(|one| one.wishes.iter().all(|(of, _)| *of != uid)) {
                    plan.wish(target, uid, action);
                }
            }
        });
        let report = lock(&shared.reports)
            .get(&id)
            .map(|(_, one)| Arc::clone(one));
        let now = Instant::now();
        Ok(Self {
            shared,
            store,
            target,
            client,
            stop,
            id,
            host_now: (host_now, now),
            began: now,
            report,
            is_reported: false,
            listed: now,
            queue: Vec::new(),
            planned: None,
            is_stale: false,
            begun: None,
            line: Line::default(),
            progress: (0, 0),
            told: now,
            skip: BTreeSet::new(),
            learned: BTreeSet::new(),
            full: false,
        })
    }

    fn ask(&mut self, ask: &Ask) -> Result<Answer, Fault> {
        self.client.ask(ask, self.stop)
    }

    /// The host's clock now.
    fn host_now(&self) -> Moment {
        let since = self.host_now.1.elapsed().as_millis();
        self.host_now
            .0
            .plus(u64::try_from(since).unwrap_or(u64::MAX))
    }

    fn serve(&mut self) -> Result<After, Fault> {
        self.store.trim()?;
        self.first_report()?;
        self.list()?;
        let mut asked_health = Instant::now();
        loop {
            if (self.stop)() {
                self.store.flush(self.id, true)?;
                return Err(Fault::Stopped);
            }
            if let Some(wish) = self.wish() {
                self.grant(wish)?;
                continue;
            }
            // Not yet when this line began, if the last one was given up.
            self.first_report()?;
            self.plan_queue();
            let idle = self.queue.is_empty();
            if self.listed.elapsed() > if idle { POLL } else { self.relist() } {
                self.list()?;
                continue;
            }
            let turn = self.began.elapsed();
            if self
                .shared
                .plan(|plan| plan.should_yield(self.target, idle, turn))
            {
                self.store.flush(self.id, true)?;
                return Ok(if idle { After::Rest } else { After::Turn });
            }
            if let Some(name) = self.queue.pop() {
                match self.fetch(&name, false)? {
                    Fetched::Done => {}
                    Fetched::Later => self.queue.push(name),
                    Fetched::Gone => self.list()?,
                    Fetched::NoRoom => {
                        // Older files fit no better.
                        self.full = true;
                        self.queue.clear();
                    }
                }
                continue;
            }
            self.store.flush(self.id, false)?;
            self.say(self.resting_state());
            self.shared.plan(|plan| plan.worked(self.target));
            if let Some(period) = self.late_report() {
                self.ask_report(period, true)?;
                continue;
            }
            if asked_health.elapsed() > HEALTH {
                self.health()?;
                asked_health = Instant::now();
            }
            let left = POLL.saturating_sub(self.listed.elapsed());
            self.rest(left);
        }
    }

    /// Between two looks at the list while files are being fetched.
    fn relist(&self) -> Duration {
        let parts = self.shared.parts.as_ref();
        parts.map_or(RELIST, |parts| parts.relist)
    }

    /// Waits for something to do.
    fn rest(&self, longest: Duration) {
        // A report that was given up may be asked for again before that.
        let pause = self.reporting().waits();
        let longest = pause.map_or(longest, |pause| longest.min(pause));
        let until = Instant::now() + longest;
        let revision = self.store.with(self.id, |shelf| shelf.revision);
        while Instant::now() < until && !(self.stop)() && self.wish().is_none() {
            // A file that did not read was dropped, and must come again.
            if self.store.with(self.id, |shelf| shelf.revision) != revision {
                return;
            }
            // Key changes and other workers do not wake this one.
            let nap = (until - Instant::now().min(until)).min(Duration::from_millis(500));
            let is_needed = self.shared.wait(nap, |plan| {
                let own = plan.host(self.target);
                let wanted = own.is_none_or(|one| !one.wishes.is_empty());
                let gives_way = plan.should_yield(self.target, true, self.began.elapsed());
                (plan.closed || plan.run == Run::Off || wanted || gives_way).then_some(gives_way)
            });
            if is_needed == Some(true) {
                return;
            }
        }
    }

    fn resting_state(&self) -> Sync {
        let waiting = |why| Sync::Waiting { why, until: None };
        if self.full {
            waiting(Why::Full)
        } else {
            let useless = self.store.with(self.id, |shelf| {
                let items = || shelf.catalog.items().map(|(_, item)| item);
                let given_up = items().any(|item| !item.held() && item.is_given_up());
                (given_up, items().any(|item| item.newer))
            });
            match useless.unwrap_or_default() {
                (true, _) => waiting(Why::Damaged),
                (_, true) => waiting(Why::Newer),
                _ => Sync::UpToDate,
            }
        }
    }

    fn say(&self, sync: Sync) {
        self.shared.change(|plan| {
            let Some(one) = plan.host(self.target) else {
                return;
            };
            if one.sync != sync {
                if sync == Sync::UpToDate {
                    crate::diagnostics::record("recordings_synced");
                }
                one.sync = sync;
                plan.news = true;
            }
        });
    }

    fn wish(&self) -> Option<Wish> {
        wish(self.shared, self.store, self.target, self.id, &self.skip)
    }

    fn grant(&mut self, wish: Wish) -> Result<(), Fault> {
        match wish {
            Wish::Control(uid, action) => self.control(uid, action),
            Wish::Report(period) => self.ask_report(period, false),
            Wish::Open(name) => match self.fetch(&name, true)? {
                Fetched::Done | Fetched::Later => Ok(()),
                Fetched::Gone => self.list(),
                Fetched::NoRoom => {
                    self.skip.insert(name);
                    self.full = true;
                    Ok(())
                }
            },
        }
    }

    fn control(&mut self, uid: TerminalUid, action: Action) -> Result<(), Fault> {
        let answer = self.ask(&Ask::Control { action, uid })?;
        let step = match answer {
            Answer::Tell(Tell::Controlled {
                uid: of,
                action: done,
            }) if of == uid && done == action => Step::Done,
            // What the host does not have is forgotten there.
            Answer::Tell(Tell::Refused {
                why: Refusal::NotFound,
            }) if action == Action::Forget => Step::Done,
            Answer::Tell(Tell::Refused { why }) => Step::Refused(why),
            _ => return Err(Fault::Damaged),
        };
        // It is answered, so it must never be sent again: the owner may say
        // otherwise at the host. It leaves the plan first, for the keeper writes
        // down what is in there.
        let forgets = action == Action::Forget && step == Step::Done;
        if forgets {
            self.store.forget(self.id, uid)?;
        }
        self.shared
            .plan(|plan| plan.granted(self.target, uid, action));
        self.store.learn(self.id, |catalog| {
            let terminal = catalog.terminals.get_mut(&uid);
            let card = terminal.and_then(|terminal| terminal.card.as_mut());
            let is_paused = action == Action::Pause;
            let mut is_new = false;
            if let Some(card) = card.filter(|card| step == Step::Done && card.paused != is_paused) {
                card.paused = is_paused;
                is_new = true;
            }
            let is_same = catalog.wishes.get(&uid) == Some(&action);
            (is_same && catalog.wishes.remove(&uid).is_some()) || is_new
        });
        self.store.flush(self.id, false)?;
        if forgets {
            self.shared.forget(self.store, self.id, &[])?;
        }
        self.shared
            .change(|plan| plan.tell(self.target, uid, Control { action, step }));
        if step == Step::Done {
            // Which ones are paused now is the host's to say.
            self.health()?;
        }
        if forgets {
            // The index files that had its text are written anew by now, and the
            // report counts without it.
            self.list()?;
            self.renew_report()?;
        }
        Ok(())
    }

    fn health(&mut self) -> Result<(), Fault> {
        let (id, host_now, health) = greet(self.client, self.stop)?;
        if id != self.id {
            return Err(Fault::Damaged);
        }
        self.host_now = (host_now, Instant::now());
        self.shared
            .change(|plan| plan.set_health(self.target, &health));
        Ok(())
    }

    /// Reads the list of changes to its end. What is gone or forgotten has left
    /// the disk when this returns.
    fn list(&mut self) -> Result<(), Fault> {
        // Terminals that a list from nothing does not name again. The host may
        // have forgotten them and lost what it says about that.
        let mut lost = None;
        for _ in 0..MAX_PAGES {
            let after = self.store.with(self.id, |shelf| shelf.catalog.cursor);
            let after = after.flatten();
            let answer = self.ask(&Ask::List { after })?;
            let (changes, next, more, reset, named) = match answer {
                Answer::Tell(Tell::Changes {
                    changes,
                    next,
                    more,
                    reset,
                    named,
                }) => (changes, next, more, reset, named),
                Answer::Tell(Tell::Refused { .. }) => {
                    return Err(Fault::Broken(Broken::Unreachable));
                }
                _ => return Err(Fault::Damaged),
            };
            let goes_on = reset || after.is_none_or(|after| next > after);
            // A host that does not know the cursor it just gave would begin anew
            // for ever.
            let circles = reset && lost.is_some();
            if changes.len() > MAX_CHANGES || (more && !goes_on) || circles {
                return Err(Fault::Damaged);
            }
            if reset || after.is_none() {
                lost.get_or_insert_with(Vec::new);
            }
            if changes.is_empty() && !more && !reset && after == Some(next) {
                let at = now();
                self.store.looked(self.id, at);
                self.listed = Instant::now();
                self.touch();
                return self.settle();
            }
            let leaves = |change: &Change| !matches!(change, Change::Added(_));
            let leaves = reset || changes.iter().any(leaves);
            let page = Listed {
                changes,
                next,
                more,
                // From nothing, whatever is here must be named again.
                reset: reset || after.is_none(),
                named,
            };
            self.is_stale |= !page.changes.is_empty();
            let went = self.store.apply(self.id, page, now())?;
            if let Some(lost) = &mut lost {
                lost.extend(went);
            }
            if leaves || (lost.is_some() && !more) {
                let lost = lost.as_deref().unwrap_or_default();
                self.shared.forget(self.store, self.id, lost)?;
            }
            self.touch();
            if !more {
                self.listed = Instant::now();
                if let Some(report) = self.report.clone() {
                    self.store
                        .learn(self.id, |catalog| catalog.learn_from(&report));
                }
                return self.settle();
            }
        }
        Err(Fault::Damaged)
    }

    /// Lets index files go whose text is here merged, and names that no text
    /// here has.
    fn settle(&mut self) -> Result<(), Fault> {
        let is_open = |shelf: &Shelf| shelf.catalog.merged.is_empty() && !shelf.catalog.has_names();
        if self.store.with(self.id, is_open) != Some(false) {
            return Ok(());
        }
        let library = &self.shared.hunt.library;
        let Some(known) = library.uids(self.shared, self.store, self.id) else {
            return Ok(());
        };
        self.store
            .learn(self.id, |catalog| catalog.keep_names(&known));
        if self.store.settle(self.id)? {
            self.shared.forget(self.store, self.id, &[])?;
            self.touch();
        }
        Ok(())
    }

    /// The screens have something new, at most ten times a second.
    fn touch(&mut self) {
        self.told = Instant::now();
        self.shared.touch();
    }
}

/// What the owner waits for, the most urgent first.
fn wish(
    shared: &Shared,
    store: &Store,
    target: &str,
    id: HostId,
    skip: &BTreeSet<FileName>,
) -> Option<Wish> {
    let (control, period, open) = shared.plan(|plan| {
        let period = plan.period;
        let open = plan.open.clone();
        let one = plan.host(target)?;
        let reporting = one.reporting;
        let is_open = reporting.when == Reports::First && reporting.may_ask();
        let period = period.filter(|period| is_open && reporting.answered < period.number);
        Some((one.wishes.front().copied(), period, open))
    })?;
    if let Some((uid, action)) = control {
        return Some(Wish::Control(uid, action));
    }
    if let Some(period) = period {
        return Some(Wish::Report(period));
    }
    let find = |shelf: &Shelf| {
        open.iter().find_map(|open| {
            let terminal = shelf.catalog.terminals.get(&open.uid)?;
            queue::opened(terminal, open.uid, open.at, skip)
        })
    };
    store.with(id, find).flatten().map(Wish::Open)
}

fn greet(client: &mut Client, stop: &dyn Fn() -> bool) -> Result<(HostId, Moment, Health), Fault> {
    match client.ask(&Ask::Hello { version: VERSION }, stop)? {
        // The host answers with the version both speak.
        Answer::Tell(Tell::Hello {
            version,
            host,
            now,
            health,
            ..
        }) => {
            if version == VERSION {
                Ok((host, now, health))
            } else {
                Err(Fault::Version)
            }
        }
        Answer::Tell(Tell::Refused {
            why: Refusal::Version,
        }) => Err(Fault::Version),
        Answer::Tell(Tell::Refused { .. }) => Err(Fault::Broken(Broken::Unreachable)),
        _ => Err(Fault::Damaged),
    }
}
