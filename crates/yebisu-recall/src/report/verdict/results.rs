//! What the runs of tests and builds say about a task: the failures that stand, and
//! the builds that went well although a shell tells nothing.

use super::{
    super::{
        Fact, closing,
        marks::{Mark, What},
        runs::Kind,
        scope::Detail,
        tally::Run,
        words,
    },
    Case, Draft,
};

/// Failures named in one row.
const FAILURES: usize = 2;
/// Names of tests that failed, of one run.
const NAMES: usize = 2;

impl Case<'_> {
    /// A shell tells no exit code, but `make` and its like never fail without a word.
    /// When all that one printed was recorded, and no error is in it, it built.
    pub(super) fn built(&mut self) -> bool {
        let Some(run) = self.task.run.as_ref().filter(|_| !self.hides_errors) else {
            return false;
        };
        let only_builds =
            !run.starts.is_empty() && run.starts.iter().all(|start| start.kind == Kind::Build);
        let (from, until) = (self.task.from.at, self.task.until);
        let printed = self.history.shown_before(until);
        let printed = printed.is_some_and(|place| place.at > from);
        let whole = self
            .blind
            .iter()
            .all(|(gap, end)| *end <= from || *gap >= until);
        let last = self.glance.last.clone();
        let Some(last) = last.filter(|_| only_builds && printed && whole) else {
            return false;
        };
        let tool = self.task.program.clone().unwrap_or_default();
        let fact = Fact::Build {
            tool: words::name(&tool),
            ok: true,
            errors: None,
        };
        self.say(fact, &last);
        true
    }

    /// The failures that nothing later made good, as statements.
    pub(super) fn failures(&self) -> Failures {
        let runs: Vec<&Run> = self.task.tally.failing().take(FAILURES).collect();
        let mut facts = Vec::new();
        for run in &runs {
            facts.extend(self.result(run));
            facts.extend(self.failed_names(run));
            if let Some(mark) = run.again.and_then(|line| self.marks.get(line))
                && let What::Command(command) = &mark.what
            {
                let command = words::name(&command.line);
                facts.push(self.marked(Fact::RanAgain { command }, mark));
            }
        }
        if facts.is_empty() {
            return Failures::None;
        }
        // It ran them again, nobody saw the result, and it says that they pass; or it
        // says that they failed before its work. The reader gets all of it.
        let doubted = runs.iter().all(|run| run.again.is_some())
            && closing::claims_passing(&self.glance.closing)
            || self.glance.not_done().is_none() && closing::explains_failure(&self.glance.closing);
        if doubted {
            Failures::Doubted(facts)
        } else {
            Failures::Stand(facts)
        }
    }

    /// The lines in which the tools named what failed, above the line that counts.
    fn failed_names(&self, run: &Run) -> Vec<Draft> {
        let Some(counted) = self.marks.get(run.line) else {
            return Vec::new();
        };
        let mut names: Vec<(&Detail, &Mark)> = Vec::new();
        for mark in self.marks[..run.line].iter().rev() {
            if mark.place.uid != counted.place.uid {
                continue;
            }
            match &mark.what {
                What::Failed(name @ (Detail::Test(_) | Detail::Path(_))) => {
                    if mark.quote != counted.quote && !names.iter().any(|(known, _)| *known == name)
                    {
                        names.push((name, mark));
                    }
                }
                What::Command(_) | What::Run(_) | What::Folded(_) => break,
                _ => {}
            }
            if names.len() == NAMES {
                break;
            }
        }
        let names = names.into_iter().rev();
        names
            .map(|(_, mark)| {
                let said = mark.quote.clone();
                self.marked(Fact::Error { said }, mark)
            })
            .collect()
    }

    pub(super) fn result(&self, run: &Run) -> Option<Draft> {
        let mark = self.marks.get(run.line)?;
        let tool = run.tool.to_owned();
        let fact = match run.kind {
            Kind::Tests => Fact::Tests {
                tool,
                ok: run.ok,
                passed: run.passed,
                failed: run.failed.filter(|_| !run.ok),
                suites: run.suites,
            },
            Kind::Build => Fact::Build {
                tool,
                ok: run.ok,
                errors: run.failed.filter(|_| !run.ok),
            },
        };
        Some(self.marked(fact, mark))
    }
}

/// Whether a program was typed with its output sent away, so that an error of it
/// would be on no screen. When nobody can see how it was typed, that is not known.
pub(super) fn is_sent_away(screen: &[String], program: &str) -> bool {
    let typed = screen.iter().rev().find_map(|row| {
        let signs = ["$ ", "% ", "# ", "❯ ", "> "];
        let (_, typed) = signs.iter().find_map(|sign| row.split_once(sign))?;
        typed.contains(program).then_some(typed)
    });
    typed.is_none_or(|typed| typed.contains('>'))
}

pub(super) enum Failures {
    None,
    /// Run again without a visible result, and said to pass.
    Doubted(Vec<Draft>),
    Stand(Vec<Draft>),
}

impl Failures {
    pub fn into_facts(self) -> Vec<Draft> {
        match self {
            Self::None => Vec::new(),
            Self::Doubted(facts) | Self::Stand(facts) => facts,
        }
    }
}
