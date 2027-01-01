//! The results of a task's tests and builds, run by run. A failure stands until
//! a run passes that covers it; passing something else proves nothing about it.

use super::{
    command::Command,
    fold::Fold,
    runs::{self, Kind, Summary},
    scope::{Detail, Failure, Scope},
};
use crate::model::TerminalUid;
use std::sync::Arc;

/// Runs kept of each result. A hundred failures that stand say no more than
/// the newest of them.
const MAX_RUNS: usize = 32;
/// Commands of one group that a program folded into a line.
const MAX_GROUP: usize = 64;
/// Terminals that write into one task: its own, and those of its commands.
const MAX_WRITERS: usize = 256;

/// The results of a task's tests and builds so far. Several summaries can
/// belong to one run (cargo prints one per binary); a run failed when any of
/// them did.
#[derive(Debug, Clone, Default)]
pub(super) struct Tally {
    /// Failures that stand, oldest first.
    failing: Vec<Run>,
    passing: Vec<Run>,
    /// A command runs in the terminal that wrote it.
    writers: Vec<Writer>,
    commands: u32,
    /// The newest command that ran tests.
    tests: u32,
}

/// One run of tests, or one build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Run {
    pub kind: Kind,
    pub tool: &'static str,
    pub ok: bool,
    pub passed: Option<u32>,
    pub failed: Option<u32>,
    pub suites: u32,
    /// The line that says it best, as an index the caller gave.
    pub line: usize,
    /// The command that ran it once more, whose result nobody saw.
    pub again: Option<usize>,
    /// The passed tests on that line.
    best: Option<u32>,
    /// What still fails of it.
    failures: Vec<Failure>,
    scopes: Vec<Scope>,
    command: Option<u32>,
}

#[derive(Debug, Clone)]
struct Writer {
    uid: TerminalUid,
    now: Option<Now>,
    /// Commands since the last line that folded some.
    group: Vec<Now>,
    /// Names of failed tests whose summary has not come yet.
    names: Vec<Detail>,
    /// The run that the next summary may still belong to.
    open: Option<(Kind, &'static str)>,
    /// The directory the last `cd` went to.
    dir: Option<String>,
}

/// A command that is running, or was the last one.
#[derive(Debug, Clone)]
struct Now {
    command: Arc<Command>,
    number: u32,
    line: usize,
    /// It showed a result of its own.
    seen: bool,
    dir: Option<String>,
}

impl Tally {
    /// A command line was started: what follows is a new run.
    pub fn command(&mut self, uid: TerminalUid, command: &Arc<Command>, line: usize) {
        self.commands = self.commands.saturating_add(1);
        let number = self.commands;
        if command.starts.iter().any(|start| start.kind == Kind::Tests) {
            self.tests = number;
        }
        let writer = writer(&mut self.writers, uid);
        let now = Now {
            command: Arc::clone(command),
            number,
            line,
            seen: false,
            dir: writer.dir.clone(),
        };
        writer.open = None;
        writer.names.clear();
        writer.dir = command.dir.clone().or(writer.dir.take());
        if writer.group.len() == MAX_GROUP {
            writer.group.remove(0);
        }
        writer.group.push(now.clone());
        writer.now = Some(now);
        // Until its result is seen, whatever it runs again may pass now.
        for run in &mut self.failing {
            let covers = command.starts.iter().any(|start| {
                (start.kind == run.kind || run.kind == Kind::Build)
                    && start
                        .family
                        .is_none_or(|family| family == runs::family(run.tool))
                    && (start.scope.unknown
                        || run
                            .failures
                            .iter()
                            .all(|failure| start.scope.mends(&mut failure.clone())))
            });
            if covers {
                run.again = Some(line);
            }
        }
    }

    /// The name of something that failed. Tools print it before the summary,
    /// except for cargo's targets.
    pub fn detail(&mut self, uid: TerminalUid, detail: &Detail) {
        if matches!(detail, Detail::Target(_)) {
            let open = self.failing.last_mut().and_then(|run| {
                run.failures
                    .iter_mut()
                    .find(|failure| failure.is_open() && runs::family(run.tool) == "cargo")
            });
            if let Some(failure) = open {
                failure.add(detail);
            }
            return;
        }
        let names = &mut writer(&mut self.writers, uid).names;
        // One above what a failure keeps, so that it knows of more.
        if names.len() < 65 && !names.contains(detail) {
            names.push(detail.clone());
        }
    }

    pub fn push(&mut self, uid: TerminalUid, summary: &Summary, line: usize) {
        let family = runs::family(summary.tool);
        let writer = writer(&mut self.writers, uid);
        let same = writer.open == Some((summary.kind, family));
        writer.open = (!summary.last).then_some((summary.kind, family));
        let mut command = None;
        let mut scopes = Vec::new();
        if let Some(now) = &mut writer.now {
            // `cargo test` first says that it has built the tests.
            let starts = &now.command.starts;
            now.seen |= !summary.ok || starts.iter().any(|start| start.kind == summary.kind);
            command = Some(now.number);
            for start in &now.command.starts {
                if start.family.is_none_or(|of| of == family) {
                    let mut scope = start.scope.clone();
                    scope.maybe.clone_from(&now.dir);
                    scopes.push(scope);
                }
            }
        }
        if let (Some(now), Some(last)) = (&writer.now, writer.group.last_mut())
            && last.number == now.number
        {
            last.seen = now.seen;
        }
        if scopes.is_empty() {
            scopes.push(Scope::unknown());
        }
        let names = if summary.ok {
            Vec::new()
        } else {
            std::mem::take(&mut writer.names)
        };
        let failed_already = |run: &Run| run.command == command;
        // `make: *** [test] Error 1` repeats what the tests said before it.
        if !summary.ok && runs::is_wrapper(summary.tool) && self.failing.iter().any(failed_already)
        {
            return;
        }
        let mut run = match self.take_open(same, summary.kind, family, command) {
            Some(mut run) => {
                run.add(summary, line);
                run
            }
            None => Run::new(summary, line, scopes, command),
        };
        if !summary.ok {
            // Only cargo prints one summary per target, and `to rerun pass ...`
            // belongs to the one before it.
            let another = family == "cargo" && summary.failed.is_some();
            if run.failures.is_empty() || (another && run.failures.len() < MAX_RUNS) {
                let scope = match run.scopes.as_slice() {
                    [one] => one.clone(),
                    // Nobody can tell which of them it was.
                    _ => Scope::unknown(),
                };
                run.failures.push(Failure::new(scope));
            }
            if let Some(failure) = run.failures.last_mut() {
                names.iter().for_each(|name| failure.add(name));
            }
        }
        self.settle(run);
    }

    /// `Ran 3 shell commands · 1 failed`: all that is left of their output.
    /// Exit codes prove a result as well as a summary does.
    pub fn folded(&mut self, uid: TerminalUid, fold: &Fold, line: usize) {
        let writer = writer(&mut self.writers, uid);
        let mut group = std::mem::take(&mut writer.group);
        let failed = fold.failed;
        // With some that failed and some that did not, nobody can tell which.
        if failed > 0 && failed != fold.ran {
            return;
        }
        // Those that the line names, or counts apart, are not among the ones
        // that ran. All of them succeeded when none failed.
        if failed > 0 {
            group.retain(|now| {
                let named = !fold.commits.is_empty() && !now.command.commits.is_empty()
                    || !fold.requests.is_empty() && now.command.opens
                    || fold.shows && now.command.shows_only;
                !named
            });
        }
        let counted = match fold.ran as usize {
            ran if failed > 0 => ran,
            // How many files it read is not how many commands did that.
            _ if fold.shows => group.len(),
            ran => ran + fold.commits.len() + fold.requests.len(),
        };
        let skip = group.len().saturating_sub(counted);
        for now in group.into_iter().skip(skip).filter(|now| !now.seen) {
            for start in &now.command.starts {
                let ok = failed == 0;
                if (ok && !start.proven) || (!ok && !start.blamed) {
                    continue;
                }
                let Some(family) = start.family else {
                    // `just check` again: what it had shown to fail before
                    // works now, or still does not.
                    let again = |run: &Run| run.again == Some(now.line);
                    if ok {
                        self.failing.retain(|run| !again(run));
                    }
                    for run in self.failing.iter_mut().filter(|run| again(run)) {
                        run.again = None;
                    }
                    continue;
                };
                let summary = Summary::folded(start.kind, family, ok);
                let mut scope = start.scope.clone();
                scope.maybe.clone_from(&now.dir);
                let mut run = Run::new(&summary, line, vec![scope.clone()], Some(now.number));
                if !ok {
                    run.failures.push(Failure::new(scope));
                }
                self.settle(run);
            }
        }
    }

    /// Takes out the run that a summary goes on with.
    fn take_open(
        &mut self,
        same: bool,
        kind: Kind,
        family: &str,
        command: Option<u32>,
    ) -> Option<Run> {
        if !same {
            return None;
        }
        let of = |run: &Run| {
            run.kind == kind && runs::family(run.tool) == family && run.command == command
        };
        // The newer of the two lists' last ones: one of them was pushed last.
        let passing = self.passing.last().filter(|run| of(run));
        let failing = self.failing.last().filter(|run| of(run));
        let from_failing = match (passing, failing) {
            (Some(passing), Some(failing)) => failing.line > passing.line,
            (passing, _) => passing.is_none(),
        };
        if from_failing {
            failing?;
            self.failing.pop()
        } else {
            self.passing.pop()
        }
    }

    /// Puts a run away, and takes out of the failures what it changes.
    fn settle(&mut self, run: Run) {
        if run.ok {
            self.failing.retain_mut(|failed| !run.mends(failed));
            // The newest result of the same tests is the one that counts.
            self.passing
                .retain(|other| !(other.is_like(&run) && other.scopes == run.scopes));
            self.passing.push(run);
        } else {
            self.failing.retain(|other| !run.replaces(other));
            self.passing.retain(|other| !run.disproves(other));
            self.failing.push(run);
        }
        for list in [&mut self.failing, &mut self.passing] {
            if list.len() > MAX_RUNS {
                list.remove(0);
            }
        }
    }

    /// The failures that nothing later made good: tests first, then the
    /// newest.
    pub fn failing(&self) -> impl Iterator<Item = &Run> {
        let of = |kind| {
            self.failing
                .iter()
                .rev()
                .filter(move |run| run.kind == kind)
                // Its silence says that it worked.
                .filter(|run| !(runs::is_quiet(run.tool) && run.again.is_some()))
        };
        of(Kind::Tests).chain(of(Kind::Build))
    }

    /// The last tests that passed; a run of all of them says more than one of
    /// a few.
    pub fn passing(&self) -> Option<&Run> {
        let tests = || {
            self.passing
                .iter()
                .rev()
                .filter(|run| run.kind == Kind::Tests && !run.ran_nothing())
        };
        tests()
            .find(|run| run.scopes.iter().any(Scope::is_whole))
            .or_else(|| tests().next())
    }

    /// Whether tests ran again after this run, and nothing tells how many passed.
    pub fn is_outdated(&self, run: &Run) -> bool {
        run.command.is_some_and(|command| command < self.tests)
    }

    pub fn built(&self) -> Option<&Run> {
        self.passing
            .iter()
            .rev()
            .find(|run| run.kind == Kind::Build)
    }

    /// A run of tests that ran none, when there was no other.
    pub fn nothing_ran(&self) -> Option<&Run> {
        let tests = || self.passing.iter().rev().filter(|r| r.kind == Kind::Tests);
        tests()
            .next()
            .filter(|_| tests().all(Run::ran_nothing) && self.failing().next().is_none())
    }

    /// Whether runs of this task make good what failed in the one before.
    pub fn mends(&self, before: &Self) -> bool {
        before.failing().any(|failed| {
            let mut failed = failed.clone();
            failed.command = None;
            self.passing.iter().any(|run| run.mends(&mut failed))
        })
    }
}

fn writer(writers: &mut Vec<Writer>, uid: TerminalUid) -> &mut Writer {
    let at = match writers.iter().rposition(|writer| writer.uid == uid) {
        Some(at) => at,
        None => {
            // The task's own terminal stays; its oldest command has ended.
            if writers.len() == MAX_WRITERS {
                writers.remove(1);
            }
            writers.push(Writer {
                uid,
                now: None,
                group: Vec::new(),
                names: Vec::new(),
                open: None,
                dir: None,
            });
            writers.len() - 1
        }
    };
    &mut writers[at]
}

impl Run {
    fn new(summary: &Summary, line: usize, scopes: Vec<Scope>, command: Option<u32>) -> Self {
        Self {
            kind: summary.kind,
            tool: summary.tool,
            ok: summary.ok,
            passed: summary.passed,
            failed: summary.failed,
            suites: 1,
            line,
            again: None,
            best: summary.passed,
            failures: Vec::new(),
            scopes,
            command,
        }
    }

    fn add(&mut self, summary: &Summary, line: usize) {
        // The line to show: the first that failed, else the one with most.
        let better = match (self.ok, summary.ok) {
            (true, false) => true,
            (false, false) => self.failed.is_none() && summary.failed.is_some(),
            (true, true) => summary.passed > self.best,
            (false, true) => false,
        };
        if better {
            self.line = line;
            self.best = summary.passed;
        }
        self.ok &= summary.ok;
        let sum = |a: Option<u32>, b: Option<u32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.saturating_add(b)),
            (a, b) => a.or(b),
        };
        self.passed = sum(self.passed, summary.passed);
        self.failed = sum(self.failed, summary.failed);
        if summary.passed.is_some() || summary.tool == "go" {
            self.suites = self.suites.saturating_add(1);
        }
    }

    /// A filter that matches no test passes, and says nothing.
    pub fn ran_nothing(&self) -> bool {
        self.kind == Kind::Tests && self.ok && self.passed == Some(0)
    }

    /// Whether the two are about the same thing.
    fn is_like(&self, other: &Self) -> bool {
        self.kind == other.kind && runs::family(self.tool) == runs::family(other.tool)
    }

    fn total(&self) -> Option<u32> {
        Some(self.passed?.saturating_add(self.failed.unwrap_or(0)))
    }

    /// Takes away from an earlier failure what this run shows to work, and
    /// tells whether nothing is left of it.
    fn mends(&self, failed: &mut Self) -> bool {
        // `cargo test -p a; cargo test -p b`: the second run does not repeat
        // the first. A single run that shows another result was started again;
        // a command that looks just like the one before may not be a new line.
        let same_command =
            self.scopes.len() > 1 && self.command.is_some() && self.command == failed.command;
        let related = runs::family(self.tool) == runs::family(failed.tool)
            // Tests that pass show that what failed to build before does now.
            && (self.kind == failed.kind || failed.kind == Kind::Build);
        if !self.ok || self.ran_nothing() || same_command || !related {
            return false;
        }
        // Without the command lines the numbers have to do: fewer tests than
        // had run before are not all of them.
        let as_many = match (self.total(), failed.total()) {
            (Some(now), Some(before)) => now >= before,
            _ => true,
        };
        failed.failures.retain_mut(|failure| {
            !self.scopes.iter().any(|scope| {
                if scope.unknown || (failure.scope.unknown && failure.is_open()) {
                    as_many
                } else {
                    scope.mends(failure)
                }
            })
        });
        failed.failures.is_empty()
    }

    /// A later run of the same tests that failed as well.
    fn replaces(&self, earlier: &Self) -> bool {
        let related = self.is_like(earlier)
            || (earlier.kind == Kind::Build
                && runs::family(self.tool) == runs::family(earlier.tool));
        related
            && earlier.failures.iter().all(|failure| {
                self.scopes.iter().any(|scope| {
                    scope.unknown || failure.scope.unknown || scope.mends(&mut failure.clone())
                })
            })
    }

    /// Whether this failure contradicts an earlier success.
    fn disproves(&self, earlier: &Self) -> bool {
        self.is_like(earlier)
            && earlier.scopes.iter().any(|scope| {
                scope.unknown
                    || self
                        .failures
                        .iter()
                        .any(|failure| scope.mends(&mut failure.clone()))
            })
    }
}

#[cfg(test)]
#[path = "tally_tests.rs"]
mod tests;
