//! Which host is synced next, and what the owner wants from it. The UI thread
//! writes wishes in here, so nobody holds it for longer than a few lines.
use super::reporting::Reporting;
use crate::recordings::state::{Control, Host, Run, Sync, Why};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    sync::{Action, Health},
};

/// After a lost line, as the app's other links wait.
const BACKOFF: [u64; 6] = [1, 2, 5, 10, 30, 60];
/// Between two looks at a host whose recorder is not installed.
const NOT_INSTALLED: Duration = Duration::from_secs(600);
/// Between two looks at a host that waits its turn.
pub(crate) const ROUND: Duration = Duration::from_secs(20);
/// After something that will not pass in a minute.
const LONG: Duration = Duration::from_secs(900);
/// How long a terminal counts as in use after its last sign.
const IN_USE: Duration = Duration::from_millis(1500);
/// Requests the owner made that no host has answered.
pub(crate) const MAX_CONTROLS: usize = 64;
/// Recordings open at once: a player and a page or two.
const MAX_OPEN: usize = 8;

/// A period of a report, and which request it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Period {
    pub(crate) from: Moment,
    pub(crate) to: Moment,
    pub(crate) number: u64,
}

/// A recording somebody looks at, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Open {
    pub(crate) ticket: u64,
    pub(crate) uid: TerminalUid,
    pub(crate) at: Option<Moment>,
}

#[derive(Debug)]
pub(crate) struct Tracked {
    pub(crate) host: Host,
    /// It answered on the line it has, or on its last one.
    pub(super) answers: bool,
    pub(crate) sync: Sync,
    pub(crate) health: Option<Health>,
    /// When to try next; `None` until something changes.
    pub(crate) due: Option<Instant>,
    attempts: usize,
    /// Its last turn.
    pub(super) turn: Option<Instant>,
    pub(crate) wishes: VecDeque<(TerminalUid, Action)>,
    pub(crate) controls: BTreeMap<TerminalUid, Control>,
    pub(crate) reporting: Reporting,
    /// The owner wants files tried again that did not read.
    pub(crate) again: bool,
}

impl Tracked {
    fn new(host: Host, now: Instant) -> Self {
        Self {
            host,
            answers: false,
            sync: Sync::Off,
            health: None,
            due: Some(now),
            attempts: 0,
            turn: None,
            wishes: VecDeque::new(),
            controls: BTreeMap::new(),
            reporting: Reporting::default(),
            again: false,
        }
    }
}

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// It may go on at once: the app stopped it, or the line must be made anew.
    AtOnce,
    /// All is here; others may have the worker.
    Rest,
    /// Others may have the worker, and there is more to do.
    Turn,
    NotInstalled,
    Unreachable,
    Auth,
    Untrusted,
    Version,
    Damaged,
    Full,
    Disk,
    Locked,
}

#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub(crate) run: Run,
    pub(crate) selected: Option<String>,
    pub(crate) hosts: Vec<Tracked>,
    /// Which machine each saved host is, as far as one has answered.
    pub(super) ids: BTreeMap<String, HostId>,
    pub(crate) period: Option<Period>,
    pub(crate) open: Vec<Open>,
    tickets: u64,
    used: Option<Instant>,
    /// The store is open: before that no host is of use.
    pub(crate) ready: bool,
    /// Targets a worker has. One can be here that is no longer saved.
    pub(crate) lines: Vec<String>,
    /// The screens have something new to see.
    pub(crate) news: bool,
    pub(crate) closed: bool,
    /// Grows when every line must be made anew.
    pub(crate) epoch: u64,
    /// The saved hosts changed: recordings of removed ones are to go.
    pub(crate) tidy: bool,
    /// Delete everything first.
    pub(crate) wipe: bool,
    /// The recent queries changed.
    pub(crate) remember: bool,
    /// The host whose late report a worker waits for. One at a time: the other
    /// worker stays free for the rest.
    pub(crate) late: Option<String>,
}

impl Plan {
    /// The owner wants to see a period now, whatever was given up before.
    pub(crate) fn want_report(&mut self, from: Moment, to: Moment) {
        let number = self.period.map_or(0, |period| period.number) + 1;
        self.period = Some(Period { from, to, number });
        for one in &mut self.hosts {
            one.reporting.hurry();
        }
        self.news = true;
    }

    /// Takes in what the app knows. Returns whether anything changed.
    pub(crate) fn reconcile(&mut self, hosts: &[Host], selected: Option<&str>, run: Run) -> bool {
        let now = Instant::now();
        let same = self.hosts.iter().map(|one| &one.host).eq(hosts);
        if same && self.selected.as_deref() == selected && self.run == run {
            return false;
        }
        if !same {
            let mut before = std::mem::take(&mut self.hosts);
            for host in hosts {
                let known = before.iter().position(|one| one.host.target == host.target);
                let mut tracked = match known {
                    Some(at) => before.swap_remove(at),
                    None => Tracked::new(host.clone(), now),
                };
                tracked.host = host.clone();
                if tracked.twin().is_some() {
                    // Perhaps the other one is gone.
                    tracked.due = Some(now);
                }
                self.hosts.push(tracked);
            }
            self.tidy = true;
        }
        if run == Run::On && self.run != Run::On {
            // Back in front: whatever only had to wait is tried at once. The iPad
            // may be somewhere else by now, so nothing is known to answer.
            for one in &mut self.hosts {
                // One that still has its line does.
                one.answers &= self.lines.contains(&one.host.target);
                let is_selected = selected == Some(&one.host.target);
                if matches!(
                    one.sync,
                    Sync::Off | Sync::Locked | Sync::Waiting { until: Some(_), .. }
                ) || (is_selected && one.twin().is_some())
                {
                    one.due = Some(now);
                }
            }
        }
        self.selected = selected.map(str::to_owned);
        self.run = run;
        true
    }

    pub(crate) fn host(&mut self, target: &str) -> Option<&mut Tracked> {
        self.hosts.iter_mut().find(|one| one.host.target == target)
    }

    fn is_selected(&self, one: &Tracked) -> bool {
        self.selected.as_deref() == Some(&one.host.target)
    }

    /// Whether a host must not wait for its round: the owner wants something of
    /// it.
    fn is_wanted(&self, one: &Tracked) -> bool {
        let period = self.period.map_or(0, |period| period.number);
        !one.wishes.is_empty() || one.reporting.answered < period
    }

    /// The host to sync now, or how long to wait for one.
    pub(crate) fn next(&mut self, now: Instant) -> Result<String, Option<Duration>> {
        if self.run != Run::On || !self.ready {
            return Err(None);
        }
        let mut best: Option<(bool, bool, Option<Instant>, usize)> = None;
        let mut soon: Option<Instant> = None;
        for (at, one) in self.hosts.iter().enumerate() {
            if self.lines.contains(&one.host.target) {
                continue;
            }
            match one.due {
                Some(due) if due <= now => {
                    // The selected one, then the one that waited longest.
                    let rank = (!self.is_selected(one), !self.is_wanted(one), one.turn, at);
                    if best.is_none_or(|best| rank < best) {
                        best = Some(rank);
                    }
                }
                Some(due) => soon = Some(soon.map_or(due, |soon| soon.min(due))),
                None => {}
            }
        }
        let Some((.., at)) = best else {
            return Err(soon.map(|soon| soon.saturating_duration_since(now)));
        };
        let one = &mut self.hosts[at];
        one.turn = Some(now);
        one.answers = false;
        one.sync = Sync::Connecting;
        self.news = true;
        self.lines.push(one.host.target.clone());
        Ok(one.host.target.clone())
    }

    /// Whether another host needs the worker that is at `target` more: the
    /// selected one always, others when this one has nothing left to do, or
    /// had its turn.
    pub(crate) fn should_yield(&self, target: &str, idle: bool, turn: Duration) -> bool {
        let now = Instant::now();
        let mine = self.selected.as_deref() == Some(target);
        let waits = |one: &&Tracked| {
            !self.lines.contains(&one.host.target) && one.due.is_some_and(|due| due <= now)
        };
        let mut waiting = self.hosts.iter().filter(waits);
        // Else the other worker takes it.
        self.lines.len() >= super::WORKERS
            && !mine
            && waiting.any(|one| idle || self.is_selected(one) || turn > ROUND * 3)
    }

    /// Whether the selected host has waited for `grace` while both workers were
    /// at others: then even what must not be cut gives way.
    pub(crate) fn is_overdue(&self, grace: Duration) -> bool {
        let now = Instant::now();
        let waits = |one: &Tracked| {
            self.is_selected(one)
                && !self.lines.contains(&one.host.target)
                && one.due.is_some_and(|due| due + grace <= now)
        };
        self.lines.len() >= super::WORKERS && self.hosts.iter().any(waits)
    }

    /// A session of `target` is over.
    pub(crate) fn finished(&mut self, target: &str, after: After, clock: Moment) {
        let now = Instant::now();
        let run = self.run;
        self.lines.retain(|line| line != target);
        self.news = true;
        if self.late.as_deref() == Some(target) {
            self.late = None;
        }
        if self.host(target).is_none_or(|one| one.twin().is_some()) {
            return;
        }
        let is_away = after == After::Unreachable;
        if (is_away || matches!(after, After::NotInstalled | After::Auth | After::Untrusted))
            && self.fails(target, is_away)
        {
            return;
        }
        let Some(one) = self.host(target) else {
            return;
        };
        let until =
            |wait: Duration| Some(clock.plus(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)));
        let (due, sync) = match after {
            After::AtOnce | After::Turn => (Some(Duration::ZERO), Sync::Off),
            After::Rest => {
                one.attempts = 0;
                (Some(ROUND), Sync::UpToDate)
            }
            After::NotInstalled => (Some(NOT_INSTALLED), Sync::NotInstalled),
            After::Locked => (Some(Duration::from_secs(2)), Sync::Locked),
            // Only the owner can change these.
            After::Auth | After::Untrusted => {
                let why = if after == After::Auth {
                    Why::Auth
                } else {
                    Why::Untrusted
                };
                (None, Sync::Waiting { why, until: None })
            }
            After::Version | After::Full => {
                let why = if after == After::Full {
                    Why::Full
                } else {
                    Why::Version
                };
                let until = until(LONG);
                (Some(LONG), Sync::Waiting { why, until })
            }
            After::Unreachable | After::Damaged | After::Disk => {
                let wait = BACKOFF[one.attempts.min(BACKOFF.len() - 1)];
                one.attempts += 1;
                let wait = Duration::from_secs(wait);
                let why = match after {
                    After::Damaged => Why::Damaged,
                    After::Disk => Why::Disk,
                    _ => Why::Unreachable,
                };
                let until = until(wait);
                (Some(wait), Sync::Waiting { why, until })
            }
        };
        one.due = due.map(|wait| now + wait);
        // Off screen nothing waits for anything.
        one.sync = if run == Run::Off && matches!(sync, Sync::Waiting { until: Some(_), .. }) {
            Sync::Off
        } else {
            sync
        };
    }

    /// The host answered well.
    pub(crate) fn worked(&mut self, target: &str) {
        if let Some(one) = self.host(target) {
            one.attempts = 0;
        }
    }

    pub(crate) fn retry(&mut self, target: &str) {
        if let Some(one) = self.host(target) {
            one.due = Some(Instant::now());
            one.attempts = 0;
            one.again = true;
        }
    }

    /// The iPad's key or a pin changed: what waited for the owner is tried.
    pub(crate) fn revoke(&mut self) {
        self.epoch += 1;
        let now = Instant::now();
        for one in &mut self.hosts {
            if matches!(
                one.sync,
                Sync::Waiting {
                    why: Why::Auth | Why::Untrusted,
                    ..
                }
            ) {
                one.due = Some(now);
            }
        }
    }

    /// Opens a recording; the ticket closes it.
    pub(crate) fn open(&mut self, uid: TerminalUid) -> u64 {
        self.tickets += 1;
        let ticket = self.tickets;
        self.open.insert(
            0,
            Open {
                ticket,
                uid,
                at: None,
            },
        );
        self.open.truncate(MAX_OPEN);
        ticket
    }

    pub(crate) fn look_at(&mut self, ticket: u64, at: Moment) {
        if let Some(open) = self.open.iter_mut().find(|open| open.ticket == ticket) {
            open.at = Some(at);
        }
    }

    pub(crate) fn close(&mut self, ticket: u64) {
        self.open.retain(|open| open.ticket != ticket);
    }

    pub(crate) fn note_use(&mut self) {
        self.used = Some(Instant::now());
    }

    /// Somebody types into a terminal, or reads what it prints.
    pub(crate) fn in_use(&self) -> bool {
        self.used.is_some_and(|used| used.elapsed() < IN_USE)
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
