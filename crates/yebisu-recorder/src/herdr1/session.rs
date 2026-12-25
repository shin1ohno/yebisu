//! One server, watched by one thread: which of its panes changed, and when to
//! look again without costing the server anything a person could notice.
//! [`super::roster`] keeps the list of panes.

use super::{
    agent::Agents,
    api::{AgentInfo, Api, Reply, Revision, View},
    error::{Error, Result},
    find::Found,
    held::{self, Held},
    read::{Look, Seen},
    tape::Tape,
};
use crate::capture::Wanted;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, HostId, Moment};

/// How often the panes and agents are listed when nothing changes.
const LIST_EVERY: Duration = Duration::from_millis(500);
/// How often the foreground program of a busy pane is asked for.
const PROGRAM_EVERY: Duration = Duration::from_secs(5);
/// A server that refuses connections this long is not coming back with the
/// same programs.
const GONE_AFTER: Duration = Duration::from_secs(30);
/// Panes asked about at the same time. Each question is a short-lived thread in
/// the server.
const AT_ONCE: usize = 10;
/// The longest pause between two rounds, whatever they cost.
const LONGEST_PAUSE: Duration = Duration::from_secs(2);
/// Work of the server that may be saved up, so that a burst is followed at
/// full speed: half a minute at the default share.
const SAVED: Duration = Duration::from_secs(2);

/// How a server is watched.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Between two looks at a pane that changes; never below 250 ms.
    pub interval: Duration,
    /// The part of the time, in percent, this thread may wait for answers.
    /// The server works for about as long.
    pub share: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(250),
            share: 6,
        }
    }
}

/// A pane that is about to be looked at.
struct Planned<'a> {
    terminal: &'a str,
    pane_id: &'a str,
    view: View,
    asked: Moment,
    revision: u64,
    /// Reads of the program's output since the last look, as far as known.
    reads: u64,
}

/// Panes to look at: when their revision was asked for, and what it was.
pub(super) type Changed = BTreeMap<String, (Moment, u64)>;

pub struct Session {
    pub(super) host: HostId,
    pub(super) name: String,
    pub(super) api: Api,
    pub(super) tape: Tape,
    pub(super) wanted: Wanted,
    /// By terminal id: a pane's own id changes when it is moved, and is used
    /// again after a restart.
    pub(super) panes: BTreeMap<String, Held>,
    pub(super) agents: Agents,
    pub(super) workspaces: BTreeMap<String, String>,
    pub(super) names_due: Instant,
    /// The last moment the panes were listed: what is younger was seen from
    /// its start.
    pub(super) listed: Option<Moment>,
    pub(super) list_due: Instant,
    pace: Pace,
    /// When this round began: the next looks are planned from here, so that
    /// the time a round takes does not add up.
    round: Instant,
    /// Work the server may still be given, and the work it was given too much.
    credit: Duration,
    debt: Duration,
    /// Since when the server refuses connections.
    silent: Option<Instant>,
    /// Rounds that failed one after the other.
    failed: u32,
}

impl Session {
    pub fn new(host: HostId, found: &Found, pace: Pace, wanted: Wanted, tape: Tape) -> Self {
        let now = Instant::now();
        let pace = Pace {
            interval: pace.interval.max(Pace::default().interval),
            share: pace.share.clamp(1, 50),
        };
        Self {
            host,
            name: found.name(),
            api: Api::new(found.socket.clone()),
            tape,
            wanted,
            panes: BTreeMap::new(),
            agents: Agents::default(),
            workspaces: BTreeMap::new(),
            names_due: now,
            listed: None,
            list_due: now,
            pace,
            round: now,
            credit: SAVED,
            debt: Duration::ZERO,
            silent: None,
            failed: 0,
        }
    }

    pub fn panes(&self) -> usize {
        self.panes.len()
    }

    pub fn api(&self) -> &Api {
        &self.api
    }

    pub fn tape(&self) -> &Tape {
        &self.tape
    }

    /// One round, and how long to rest after it.
    pub fn round(&mut self) -> (Duration, Result<()>) {
        let started = Instant::now();
        self.round = started;
        self.api.settle();
        let (_, before) = self.api.cost();
        let result = self.look();
        match &result {
            Ok(()) => (self.silent, self.failed) = (None, 0),
            Err(error) => self.unanswered(error, started),
        }
        let (_, after) = self.api.cost();
        let rest = self.pay(after.saturating_sub(before), started.elapsed());
        // A server that restarts is back in a second; one that is gone or
        // stuck is asked less often.
        let again = self.pace.interval * self.failed.saturating_sub(4);
        (rest.max(again).min(LONGEST_PAUSE), result)
    }

    /// Takes `work` from what the server may be given, and says how long to
    /// rest after a round that took `round`.
    pub(super) fn pay(&mut self, work: Duration, round: Duration) -> Duration {
        let share = self.pace.share;
        let rest = self.pace.interval.saturating_sub(round);
        let earned = (round + rest) * share / 100;
        let balance = self.credit + earned;
        let due = self.debt + work;
        self.credit = balance.saturating_sub(due).min(SAVED);
        self.debt = due.saturating_sub(balance);
        // The pause that pays the debt off, as far as one pause may.
        let extra = (self.debt * 100 / share).min(LONGEST_PAUSE.saturating_sub(rest));
        self.debt = self.debt.saturating_sub(extra * share / 100);
        rest + extra
    }

    fn unanswered(&mut self, error: &Error, now: Instant) {
        // Nothing is read from a pane before the list says whose it is.
        self.list_due = now;
        self.failed = self.failed.saturating_add(1).min(100);
        if !error.is_absence() {
            // Slow or strange, but there: its programs may well go on.
            self.silent = None;
            return;
        }
        let since = *self.silent.get_or_insert(now);
        if now.duration_since(since) >= GONE_AFTER {
            self.end_all("server stopped");
        }
    }

    fn look(&mut self) -> Result<()> {
        let mut changed = self.revisions()?;
        let all = Instant::now() >= self.list_due;
        if changed.is_empty() && !all {
            return Ok(());
        }
        let listed = self.tape.now();
        let panes = self.api.ask_panes()?;
        let agents = all.then(|| self.api.ask_agents()).transpose()?;
        let list = self.api.panes(panes)?;
        let agents = agents.map(|reply| self.api.agents(reply)).transpose()?;
        self.reconcile(&list, listed, &mut changed)?;
        if let Some(agents) = agents {
            self.say_agents(&agents);
            self.list_due = Instant::now() + LIST_EVERY;
        }
        let mut looks = Vec::new();
        for info in &list {
            let found = changed.remove(&info.terminal_id);
            // The list may have said that the owner excludes it by now.
            let Some(held) = self.panes.get_mut(&info.terminal_id) else {
                continue;
            };
            if !held.is_open(self.round) {
                continue;
            }
            if let (Some((asked, revision)), Some(scroll)) = (found, info.scroll) {
                let Ok(view) = View::try_from(scroll) else {
                    held.failed(self.round, self.pace.interval);
                    continue;
                };
                looks.push(Planned {
                    terminal: &info.terminal_id,
                    pane_id: &info.pane_id,
                    view,
                    asked,
                    revision,
                    reads: held
                        .revision
                        .map_or(u64::MAX, |last| revision.saturating_sub(last).div_ceil(2)),
                });
            }
        }
        for some in looks.chunks(AT_ONCE) {
            self.read(some)?;
        }
        Ok(())
    }

    fn say_agents(&mut self, agents: &[AgentInfo]) {
        let at = self.tape.now();
        for (terminal, event) in self.agents.look(agents) {
            let Some(held) = self.panes.get_mut(&terminal) else {
                continue;
            };
            if !held.is_open(Instant::now()) || !held.write(&mut self.tape, at, event) {
                self.agents.forget(&terminal);
            }
        }
    }

    /// Asks every pane that is due whether it changed. The revision is read
    /// before anything else of the pane, so a change during the look is found
    /// by the next one.
    fn revisions(&mut self) -> Result<Changed> {
        let started = self.round;
        // A round that comes a little early is not skipped.
        let soon = started + self.pace.interval / 8;
        let mut due: Vec<(&String, &mut Held)> = self
            .panes
            .iter_mut()
            .filter_map(|(terminal, held)| {
                (soon >= held.due && held.is_open(started)).then_some((terminal, held))
            })
            .collect();
        let mut changed = Changed::new();
        for some in due.chunks_mut(AT_ONCE) {
            let asked = self.tape.now();
            let replies: Vec<Reply<Revision>> = some
                .iter()
                .map(|(_, held)| self.api.ask_revision(held.pane_id(), held.row))
                .collect::<Result<_>>()?;
            for ((terminal, held), reply) in some.iter_mut().zip(replies) {
                match self.api.revision(reply) {
                    Ok(revision) if held.revision == Some(revision) => {
                        held.pane.unchanged(asked);
                        held.stood_still(started, self.pace.interval);
                    }
                    Ok(revision) => {
                        changed.insert((*terminal).clone(), (asked, revision));
                    }
                    // The history got shorter: that is a change, and the list
                    // finds out about it.
                    Err(Error::OutOfRange) => {
                        (held.row, held.revision) = (0, None);
                        self.list_due = started;
                    }
                    Err(Error::Gone) => self.list_due = started,
                    Err(error) if error.is_link() => return Err(error),
                    Err(_) => held.failed(started, self.pace.interval),
                }
            }
        }
        Ok(changed)
    }

    /// Looks at a few panes at once.
    fn read(&mut self, planned: &[Planned<'_>]) -> Result<()> {
        let mut likely: Vec<u16> = Vec::new();
        for cols in self.panes.values().filter_map(|held| held.columns.known()) {
            if likely.len() < 4 && !likely.contains(&cols) {
                likely.push(cols);
            }
        }
        let mut begun = Vec::new();
        for plan in planned {
            if let Some(held) = self.panes.get(plan.terminal) {
                let now = || self.tape.now();
                let look = self.look_at(plan, &likely, &now);
                begun.push((plan, look.begin(plan.view, &held.columns, &held.pane)?));
            }
        }
        for (plan, begun) in begun {
            // Taken out for the look, which asks the server on its own.
            let Some(mut held) = self.panes.remove(plan.terminal) else {
                continue;
            };
            let answer = self.look_at(plan, &likely, &|| self.tape.now()).finish(
                begun,
                &mut held.columns,
                &mut held.pane,
            );
            let result = self.write(plan, &mut held, answer);
            self.panes.insert(plan.terminal.to_owned(), held);
            result?;
        }
        Ok(())
    }

    fn look_at<'a>(
        &'a self,
        plan: &'a Planned<'_>,
        likely: &'a [u16],
        now: &'a dyn Fn() -> Moment,
    ) -> Look<'a> {
        Look {
            api: &self.api,
            pane_id: plan.pane_id,
            likely,
            asked: plan.asked,
            reads: plan.reads,
            now,
        }
    }

    fn write(&mut self, plan: &Planned<'_>, held: &mut Held, answer: Result<Seen>) -> Result<()> {
        let now = Instant::now();
        let seen = match answer {
            Ok(seen) => seen,
            Err(Error::Gone) => {
                self.list_due = now;
                return Ok(());
            }
            Err(error) if error.is_link() => return Err(error),
            Err(_) => {
                held.failed(self.round, self.pace.interval);
                return Ok(());
            }
        };
        // Without a revision the pane is looked at again whatever it does.
        held.revision = seen.complete.then_some(plan.revision);
        held.row = plan.view.above;
        held.moved(self.round, self.pace.interval);
        let at = self.tape.now();
        for event in seen.events {
            if !held.write(&mut self.tape, at, event) {
                self.agents.forget(plan.terminal);
                return Ok(());
            }
        }
        if now >= held.program_due {
            self.program(held)?;
        }
        Ok(())
    }

    fn program(&mut self, held: &mut Held) -> Result<()> {
        held.program_due = Instant::now() + PROGRAM_EVERY;
        let program = match self.api.program(held.pane_id()) {
            Ok(program) => program,
            Err(error) if error.is_link() => return Err(error),
            Err(_) => return Ok(()),
        };
        held.shell = program.shell_pid.or(held.shell);
        let foreground = held::foreground(&program);
        if held.foreground != foreground {
            held.foreground.clone_from(&foreground);
            let at = self.tape.now();
            held.write(
                &mut self.tape,
                at,
                Event::Foreground(foreground.map(Box::new)),
            );
        }
        Ok(())
    }

    /// The recorder stops; the panes go on.
    pub fn stop(&mut self) {
        let at = self.tape.now();
        for held in self.panes.values_mut() {
            if let Some(gap) = held.pane.settle() {
                held.write(&mut self.tape, at, gap);
            }
        }
    }
}
