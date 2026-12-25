//! The outcome of one task and the statements that carry it.
//!
//! In order of trust: exit codes and end reasons, the program's own status,
//! results of tests and builds, then the words on the screen it ended on. What
//! was not recorded is never filled in: an open task whose recording stops is
//! known up to there, and an end seen after a gap may be as old as the gap.

use super::{
    By, Fact, Outcome,
    check::{Draft, Screens},
    closing::{self, Admission, Weight},
    glance::{self, Glance},
    history::{End, History},
    marks::{self, Mark, What},
    naming,
    runs::{self, Kind},
    source::Source,
    tally::Run,
    tasks::{Ending, Task},
    words,
};
use crate::model::{Moment, Place, Status};
use std::collections::{HashMap, HashSet};

/// Work without a change on the screen for this long is worth a mention.
const SILENT_MS: u64 = 30 * 60_000;
/// An agent that never reports is at rest when it has drawn nothing for this.
const REST_MS: u64 = 120_000;
/// A turn that follows within this time was waiting in the queue: the words of
/// the one before may still be on their way to the screen.
const QUEUED_MS: u64 = 2_000;
/// What is seen this soon after a gap may have come about inside it.
const AFTER_GAP_MS: u64 = 10_000;
/// Shorter gaps do not blur a time of day.
const BLUR_MS: u64 = 60_000;
/// Statements of one row.
const MAX_FACTS: usize = 6;
/// Commits and pull requests named in one row.
const NAMED: usize = 2;
/// Failures named in one row.
const FAILURES: usize = 2;

pub(super) struct Judged {
    pub outcome: Outcome,
    pub until: Moment,
    pub not_before: Option<Moment>,
    pub unknown_since: Option<Moment>,
    pub facts: Vec<Draft>,
    /// Commits by [`commit_key`], pull requests by [`request_key`].
    pub commits: Vec<u32>,
    pub pull_requests: Vec<String>,
    /// Commits whose id was not on the screen.
    pub unnamed: u32,
}

/// What a verdict looks at.
struct Case<'a> {
    history: &'a History,
    task: &'a Task,
    marks: &'a [Mark],
    /// Stretches without a recording, in order.
    blind: &'a [(Moment, Moment)],
    /// The last moment that is recorded.
    known: Moment,
    /// A coding agent did the work: its last words mean something.
    agent: bool,
    glance: Glance,
    /// The moment of the screen in `glance`.
    at: Place,
    facts: Vec<Draft>,
}

/// Judges a task. `next` is when the terminal's next task began.
pub(super) fn judge(
    history: &History,
    task: &Task,
    marks: &[Mark],
    next: Option<Moment>,
    blind: &[(Moment, Moment)],
    screens: &mut Screens<'_, impl Source>,
) -> Judged {
    let ended = history.ended.as_ref().filter(|_| task.last);
    let (at, queued) = last_screen(history, task, next, ended);
    let cols = history.width_at(at.at);
    let glance = screens
        .at(at)
        .map(|screen| {
            if queued {
                Glance::before_next(&screen, cols)
            } else {
                Glance::of(&screen, cols)
            }
        })
        .unwrap_or_default();
    let reported = !matches!(task.end, Ending::Returned | Ending::Silent);
    let mut case = Case {
        history,
        task,
        marks,
        blind,
        known: known_until(history, blind),
        agent: match &task.program {
            Some(program) => naming::is_agent(std::slice::from_ref(program)),
            None => reported || naming::is_agent(&history.known.record.argv),
        },
        glance,
        at,
        facts: Vec::new(),
    };
    let outcome = case.outcome(ended);
    let (commits, pull_requests, unnamed) = case.achievements(outcome);
    let until = case.until(outcome, ended);
    // It may have come about while nothing was recorded.
    let not_before = blind
        .iter()
        .filter(|_| outcome != Outcome::Working)
        .find(|(from, to)| {
            *from < until && until <= to.plus(AFTER_GAP_MS) && to.since(*from) >= BLUR_MS
        })
        .map(|(from, _)| (*from).max(task.from.at));
    let open = task.last && ended.is_none();
    let unknown_since = (open
        && matches!(outcome, Outcome::Working | Outcome::Waits)
        && history.to.since(case.known) >= BLUR_MS)
        .then_some(case.known);
    let mut facts = case.facts;
    facts.truncate(MAX_FACTS);
    Judged {
        outcome,
        until,
        not_before,
        unknown_since,
        facts,
        commits,
        pull_requests,
        unnamed,
    }
}

/// The screen on which a task ended, and whether the next one may already
/// stand on it.
fn last_screen(
    history: &History,
    task: &Task,
    next: Option<Moment>,
    ended: Option<&End>,
) -> (Place, bool) {
    let queued = next
        .filter(|next| {
            task.ended_at
                .is_some_and(|ended| next.since(ended.at) < QUEUED_MS)
        })
        .and_then(|next| history.place_at(next.plus(QUEUED_MS)));
    if let Some(place) = queued {
        return (place, true);
    }
    let after = next
        .into_iter()
        .chain(task.left.map(|place| place.at))
        .chain(ended.map(|end| end.place.at))
        .min();
    let at = match (&task.end, task.ended_at) {
        // What the program had drawn when it said so.
        (Ending::Done | Ending::Idle | Ending::Error(_), Some(place)) => {
            history.settled(place, after)
        }
        (Ending::Returned, Some(place)) => place,
        (Ending::Working(_), Some(place)) if ended.is_none() => task.left.unwrap_or(place),
        (_, Some(place)) if after.is_some() && ended.is_none() => history.settled(place, after),
        // Still open, or cut short: the last screen there is.
        _ => ended.map_or_else(|| history.last(), |end| end.place),
    };
    (at, false)
}

/// The end of the night, or the moment at which the recording stopped for good.
fn known_until(history: &History, blind: &[(Moment, Moment)]) -> Moment {
    if history.ended.is_some() {
        return history.to;
    }
    let mut known = history.to;
    for (from, to) in blind.iter().rev() {
        if to.plus(AFTER_GAP_MS) >= known {
            known = known.min(*from);
        }
    }
    known.max(history.last().at).min(history.to)
}

impl Case<'_> {
    fn outcome(&mut self, ended: Option<&End>) -> Outcome {
        // The order matters: a program that ended after its turn was over was
        // closed, not cut short.
        match (&self.task.end, ended) {
            (Ending::Done | Ending::Idle, _) => self.rested(),
            // Whoever closed it later did not cause the error.
            (Ending::Error(status), _) => self.error(status),
            (_, Some(end)) => self.ended(end),
            (Ending::Returned, None) => self.returned(),
            (Ending::Blocked(status), None) => {
                if self.task.last && self.task.left.is_none() {
                    self.blocked(status);
                    Outcome::Waits
                } else {
                    self.gone()
                }
            }
            (Ending::Working(status), None) => {
                if self.task.ended_at.is_some() {
                    self.gone()
                } else {
                    self.working(Some(status))
                }
            }
            (Ending::Silent, None) => self.silent(),
        }
    }

    fn until(&self, outcome: Outcome, ended: Option<&End>) -> Moment {
        match (outcome, ended) {
            (Outcome::Working, _) => self.known,
            (_, Some(end))
                if !matches!(
                    self.task.end,
                    Ending::Done | Ending::Idle | Ending::Error(_)
                ) =>
            {
                end.place.at
            }
            // Nobody reported it: since the question was drawn.
            (Outcome::Waits, None) if self.task.ended_at.is_none() => self
                .history
                .shown_before(self.history.to)
                .map_or(self.task.until, |place| place.at),
            _ => self
                .task
                .ended_at
                .map_or(self.task.until, |place| place.at),
        }
    }

    /// The moment to open: when the words were drawn, not the end of a long
    /// silence after it.
    fn drawn(&self) -> Place {
        self.history.shown_before(self.at.at).unwrap_or(self.at)
    }

    /// Adds a fact in words that this task's last screen shows.
    fn say(&mut self, fact: Fact, quote: &str) {
        let draft = Draft::new(fact)
            .shown(self.drawn(), quote)
            .shown(self.at, quote);
        self.facts.push(draft);
    }

    /// Where the program reported how it stands.
    fn reported_at(&self) -> Place {
        self.task
            .ended_at
            .or_else(|| self.history.reported_before(self.at.at))
            .unwrap_or(self.at)
    }

    fn blocked(&mut self, status: &Status) {
        let said = words::quote(&status.msg);
        // `approve Bash: npm publish`: the dialog shows what follows the colon.
        let wanted = said.split_once(": ").map_or(said.as_str(), |(_, what)| what);
        let ask = self.glance.asks.clone();
        // The program's message says what it wants; without one the dialog does.
        let fact = match &ask {
            Some(ask) if said.is_empty() => Fact::Asks {
                question: ask.question.clone(),
                choices: ask.choices.clone(),
            },
            _ => Fact::Blocked {
                kind: status.kind.as_deref().map(words::name),
                said: said.clone(),
            },
        };
        // Best is the moment it asked; the last screen shows the same.
        let asked = self
            .task
            .ended_at
            .map_or(self.at, |place| self.history.settled(place, None));
        let mut draft = Draft::new(fact);
        if let Some(ask) = &ask {
            draft = draft
                .shown_with(asked, &ask.question, wanted)
                .shown_with(self.at, &ask.question, wanted);
        }
        if !wanted.is_empty() {
            draft = draft.shown(asked, wanted).shown(self.at, wanted);
        }
        if let Some(ask) = &ask {
            draft = draft
                .shown(asked, &ask.question)
                .shown(self.at, &ask.question);
        }
        self.facts
            .push(draft.by(By::Status, self.reported_at(), None));
    }

    fn asks(&mut self) -> bool {
        let Some(ask) = self.glance.asks.clone() else {
            return false;
        };
        let quote = ask.question.clone();
        let fact = Fact::Asks {
            question: ask.question,
            choices: ask.choices,
        };
        self.say(fact, &quote);
        true
    }

    fn error(&mut self, status: &Status) -> Outcome {
        let trouble = self.glance.trouble.clone();
        let limit = glance::is_limit(&status.msg) || trouble.as_ref().is_some_and(|one| one.limit);
        let shown = trouble
            .map(|trouble| trouble.said)
            .or_else(|| self.glance.error.clone());
        let mut said = words::quote(&status.msg);
        if said.is_empty() {
            said = shown.clone().unwrap_or_default();
        }
        let fact = if limit {
            Fact::Limit { said: said.clone() }
        } else {
            Fact::Error { said: said.clone() }
        };
        let draft = Draft::new(fact)
            .shown(self.drawn(), &said)
            .shown(self.at, &said)
            .by(By::Status, self.reported_at(), shown);
        self.facts.push(draft);
        Outcome::Failed
    }

    /// A limit or an error of its service stopped the agent. Any other program
    /// may print such words and be well.
    fn trouble(&mut self) -> bool {
        let Some(trouble) = self.glance.trouble.clone().filter(|_| self.agent) else {
            return false;
        };
        let said = trouble.said.clone();
        let fact = if trouble.limit {
            Fact::Limit { said }
        } else {
            Fact::Error { said }
        };
        self.say(fact, &trouble.said);
        true
    }

    /// The program's work is over and it waits for its next task.
    fn rested(&mut self) -> Outcome {
        // A question that another turn followed was answered.
        let open = self.task.last;
        if open && self.asks() {
            return Outcome::Waits;
        }
        if self.trouble() {
            return Outcome::Failed;
        }
        let question = self.glance.question().filter(|_| open);
        let asked = question.as_ref().map(|question| Fact::Asks {
            question: question.text.clone(),
            choices: question.choices.clone(),
        });
        let words = question.as_ref().map_or("", |question| &question.text);
        // Its question belongs in front of the reader even when it failed.
        let more = |case: &mut Self| {
            case.closing(words);
            if let Some(fact) = asked.clone() {
                case.say(fact, words);
            }
        };
        let doubt = match self.failures() {
            Failures::None => Vec::new(),
            Failures::Doubted(facts) => facts,
            Failures::Stand(facts) => {
                // It called that done: both belong in front of the reader.
                self.facts.extend(facts);
                more(self);
                return Outcome::Failed;
            }
        };
        let admitted = self
            .glance
            .not_done()
            .map(|(what, text)| (what, words::quote(text)));
        let mut aside = None;
        if let Some((what, text)) = admitted {
            // Tests that pass on the screen know better than words do.
            if what == Admission::Tests && self.task.tally.passing().is_some() {
                aside = Some(text);
            } else {
                self.say(Fact::SaidNotDone { text: text.clone() }, &text);
                if let Some(fact) = asked {
                    self.say(fact, words);
                }
                return Outcome::Failed;
            }
        }
        if let Some(quote) = self.glance.interrupted.clone() {
            self.say(Fact::Interrupted, &quote);
            return Outcome::Stopped;
        }
        let waits = question
            .as_ref()
            .is_some_and(|question| match question.weight {
                Weight::Decision => true,
                Weight::Soft => !self.achieved(),
                Weight::Offer => false,
            });
        if waits && let Some(fact) = asked {
            self.say(fact, words);
            self.closing(words);
            self.facts.extend(doubt);
            return Outcome::Waits;
        }
        let done = self.task.end == Ending::Done;
        if !(done || self.achieved() || !self.glance.closing.is_empty()) {
            let by = if self.task.end == Ending::Idle {
                By::Status
            } else {
                By::Silence
            };
            let draft = Draft::new(Fact::Idle).by(by, self.reported_at(), None);
            self.facts.push(draft);
            return Outcome::Stopped;
        }
        if !self.closing("") && done {
            let draft = Draft::new(Fact::Done).by(By::Status, self.reported_at(), None);
            self.facts.push(draft);
        }
        if let Some(text) = aside {
            self.say(Fact::SaidNotDone { text: text.clone() }, &text);
        }
        self.facts.extend(doubt);
        if let Some(run) = self.task.tally.nothing_ran() {
            self.facts.extend(self.result(run));
        }
        Outcome::Finished
    }

    /// Adds the program's closing words, if it had any besides `but`.
    fn closing(&mut self, but: &str) -> bool {
        let text = self.glance.summary(but).map(words::quote);
        if let Some(text) = &text {
            self.say(Fact::Said { text: text.clone() }, text);
        }
        text.is_some()
    }

    /// The terminal's program ended before it called its work done.
    fn ended(&mut self, end: &End) -> Outcome {
        let argv = &self.history.known.record.argv;
        let by_itself = end.reason.is_empty() || end.reason == "exited";
        let in_a_turn = matches!(self.task.end, Ending::Working(_) | Ending::Blocked(_));
        let Some(code) = end.code.filter(|_| by_itself) else {
            let fact = Fact::Ended {
                signal: end.signal,
                reason: words::quote(&end.reason),
            };
            let draft = Draft::new(fact).by(By::Program, end.place, self.glance.last.clone());
            self.facts.push(draft);
            if let Ending::Blocked(status) = &self.task.end {
                self.blocked(status);
            }
            return Outcome::Stopped;
        };
        if naming::is_shell(argv) {
            // A shell exits with the code of its last command.
            return if in_a_turn {
                self.gone()
            } else {
                self.returned()
            };
        }
        if code != 0 {
            let context = self.glance.error.clone().or(self.glance.last.clone());
            let draft = Draft::new(Fact::Exited { code }).by(By::Program, end.place, context);
            self.facts.push(draft);
            self.facts.extend(self.failures().into_facts());
            return Outcome::Failed;
        }
        // Agents exit with 0 whenever a person leaves them.
        let busy = self.glance.busy || self.glance.asks.is_some();
        if self.agent && !naming::is_batch(argv) && (in_a_turn || busy) {
            let draft = Draft::new(Fact::Closed { code }).by(By::Program, end.place, None);
            self.facts.push(draft);
            match &self.task.end {
                Ending::Blocked(status) => self.blocked(status),
                _ => {
                    self.asks();
                }
            }
            self.facts.extend(self.failures().into_facts());
            return Outcome::Stopped;
        }
        let failures = self.failures();
        let stand = matches!(failures, Failures::Stand(_));
        if stand {
            self.facts.extend(failures.into_facts());
        } else if self.trouble() {
            return Outcome::Failed;
        }
        // The last line of a test run says little: often it is that of no test
        // at all. The result has a statement of its own.
        let last = self.glance.last.clone();
        let context = last.filter(|row| runs::summary(row).is_none());
        let draft = Draft::new(Fact::Exited { code }).by(By::Program, end.place, context);
        self.facts.push(draft);
        if stand {
            return Outcome::Failed;
        }
        if let Some(run) = self.task.tally.nothing_ran() {
            self.facts.extend(self.result(run));
        }
        Outcome::Finished
    }

    /// A program under a shell gave the prompt back.
    fn returned(&mut self) -> Outcome {
        if let Failures::Stand(facts) = self.failures() {
            self.facts.extend(facts);
            return Outcome::Failed;
        }
        if self.trouble() {
            return Outcome::Failed;
        }
        if self.achieved() {
            return Outcome::Finished;
        }
        if self.agent {
            if self.glance.busy || self.glance.asks.is_some() {
                return self.gone();
            }
            if !self.glance.closing.is_empty() {
                return self.rested();
            }
        }
        if let Some(said) = self.glance.failed.clone() {
            self.say(Fact::Error { said: said.clone() }, &said);
            return Outcome::Failed;
        }
        self.gave_back();
        Outcome::Ended
    }

    /// An agent under a shell was gone before its turn was over.
    fn gone(&mut self) -> Outcome {
        if let Failures::Stand(facts) = self.failures() {
            self.facts.extend(facts);
            return Outcome::Failed;
        }
        match self.glance.interrupted.clone() {
            Some(quote) => self.say(Fact::Interrupted, &quote),
            None => self.gave_back(),
        }
        if let Ending::Blocked(status) = &self.task.end {
            self.blocked(status);
        }
        Outcome::Stopped
    }

    fn gave_back(&mut self) {
        let place = self.task.ended_at.unwrap_or(self.at);
        let context = self.glance.last.clone();
        let draft = Draft::new(Fact::Returned).by(By::Program, place, context);
        self.facts.push(draft);
    }

    /// Since when the screen has not changed, how much of that is recorded, and
    /// whether that is all of it.
    fn quiet(&self) -> (Moment, u64, bool) {
        let since = self
            .history
            .shown_before(self.history.to)
            .map_or(self.task.from.at, |place| place.at);
        let unseen: u64 = self
            .blind
            .iter()
            .map(|(from, to)| (*to).min(self.known).since((*from).max(since)))
            .sum();
        let whole = self.known.since(since);
        (since, whole.saturating_sub(unseen), unseen == 0)
    }

    /// A program that never reported a status and still runs.
    fn silent(&mut self) -> Outcome {
        if self.asks() {
            return Outcome::Waits;
        }
        if self.agent && self.quiet().1 >= REST_MS && !self.glance.busy {
            return self.rested();
        }
        self.working(None)
    }

    fn working(&mut self, status: Option<&Status>) -> Outcome {
        // A dialog that the program did not report still needs an answer.
        if self.asks() {
            return Outcome::Waits;
        }
        let (since, quiet, whole) = self.quiet();
        if quiet >= REST_MS && self.trouble() {
            return Outcome::Failed;
        }
        let last = self.glance.last.clone();
        let doing = status
            .map(|status| words::quote(&status.msg))
            .filter(|doing| !doing.is_empty())
            .or_else(|| last.clone())
            .unwrap_or_default();
        let by = if status.is_some() {
            By::Status
        } else {
            By::Program
        };
        let draft = Draft::new(Fact::Working {
            doing: doing.clone(),
            progress: status.and_then(|status| status.progress),
        })
        .shown(self.drawn(), &doing)
        .shown(self.at, &doing)
        .by(by, self.drawn(), last.clone());
        self.facts.push(draft);
        if quiet >= SILENT_MS {
            let draft =
                Draft::new(Fact::Silent { since, whole }).by(By::Silence, self.drawn(), last);
            self.facts.push(draft);
        }
        Outcome::Working
    }

    /// The failures that nothing later made good, as statements.
    fn failures(&self) -> Failures {
        let runs: Vec<&Run> = self.task.tally.failing().take(FAILURES).collect();
        let mut facts = Vec::new();
        for run in &runs {
            facts.extend(self.result(run));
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
        // It ran them again, nobody saw the result, and it says that they pass:
        // the reader gets all three.
        let doubted = runs.iter().all(|run| run.again.is_some())
            && closing::claims_passing(&self.glance.closing);
        if doubted {
            Failures::Doubted(facts)
        } else {
            Failures::Stand(facts)
        }
    }

    fn result(&self, run: &Run) -> Option<Draft> {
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

    /// A statement a line makes. The line may have grown after it appeared,
    /// or have scrolled away with the output that brought it.
    fn marked(&self, fact: Fact, mark: &Mark) -> Draft {
        let mut draft = Draft::new(fact).shown(mark.shown.unwrap_or(mark.place), &mark.quote);
        if mark.place.uid == self.history.uid()
            && let Some(place) = self.history.place_at(mark.until)
            && place > mark.place
        {
            draft = draft.shown(place, &mark.quote);
        }
        draft.shown(self.at, &mark.quote)
    }

    /// Whether anything shows that the work came to something.
    fn achieved(&self) -> bool {
        let tally = &self.task.tally;
        tally.passing().is_some()
            || tally.built().is_some()
            || self
                .task_marks()
                .any(|mark| matches!(mark.what, What::Commit { .. } | What::PullRequest { .. }))
            || self.claims().next().is_some()
    }

    fn task_marks(&self) -> impl Iterator<Item = &Mark> {
        self.task.marks.iter().filter_map(|at| self.marks.get(*at))
    }

    /// Commits and pull requests that the closing words claim as their own.
    /// One that is only mentioned was made by somebody else.
    fn claims(&self) -> impl Iterator<Item = (Fact, String)> {
        self.glance
            .closing
            .iter()
            .flat_map(|paragraph| words::sentences(paragraph))
            .flat_map(|sentence| {
                let commit = marks::named_commit(sentence)
                    .filter(|_| closing::commits(sentence))
                    .map(|id| Fact::Commit {
                        id: id.to_owned(),
                        subject: String::new(),
                    });
                let request = marks::pull_request(sentence)
                    .filter(|_| closing::opens(sentence))
                    .map(|url| Fact::PullRequest { url, merged: false });
                [commit, request]
                    .into_iter()
                    .flatten()
                    .map(move |fact| (fact, words::quote(sentence)))
            })
    }

    /// Adds what the task brought about, the newest first, and returns all of
    /// its commits and pull requests.
    fn achievements(&mut self, outcome: Outcome) -> (Vec<u32>, Vec<String>, u32) {
        let mut commits: Vec<(Option<u32>, Named<'_>)> = Vec::new();
        let mut known: HashSet<u32> = HashSet::new();
        let mut requests: Vec<(String, Named<'_>)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for mark in self.task_marks() {
            match &mark.what {
                What::Commit { id, amends, .. } => {
                    // The commit before it is gone, unless another task made it.
                    let same = |(_, one): &mut (Option<u32>, Named<'_>)| {
                        one.mark
                            .is_some_and(|one| one.place.uid == mark.place.uid)
                    };
                    if *amends && let Some((old, _)) = commits.pop_if(same) {
                        old.map(|old| known.remove(&old));
                    }
                    let key = (!id.is_empty()).then(|| commit_key(id));
                    if key.is_none_or(|key| known.insert(key)) {
                        commits.push((key, Named::of(mark)));
                    }
                }
                What::PullRequest { url, merged } => {
                    let key = request_key(url);
                    match index.get(&key).and_then(|at| requests.get_mut(*at)) {
                        Some((_, one)) if *merged => one.merged = Some(mark),
                        Some(_) => {}
                        None => {
                            index.insert(key.clone(), requests.len());
                            requests.push((key, Named::of(mark)));
                        }
                    }
                }
                _ => {}
            }
        }
        let claims: Vec<(Fact, String)> = self.claims().collect();
        for (fact, quote) in &claims {
            let named = Named {
                mark: None,
                merged: None,
                claim: Some((fact, quote)),
            };
            match fact {
                Fact::Commit { id, .. } if known.insert(commit_key(id)) => {
                    // It is most likely the one whose id nobody saw yet.
                    let unnamed = commits.iter_mut().rev().find(|(key, _)| key.is_none());
                    let one = (Some(commit_key(id)), named);
                    match unnamed {
                        Some(commit) => *commit = one,
                        None => commits.push(one),
                    }
                }
                Fact::PullRequest { url, .. } if !index.contains_key(&request_key(url)) => {
                    index.insert(request_key(url), requests.len());
                    requests.push((request_key(url), named));
                }
                _ => {}
            }
        }
        let newest = |list: &mut dyn DoubleEndedIterator<Item = &Named<'_>>| -> Vec<Draft> {
            list.rev()
                .take(NAMED)
                .map(|named| self.named(named))
                .collect()
        };
        let mut facts = newest(&mut requests.iter().map(|(_, named)| named));
        facts.extend(newest(&mut commits.iter().map(|(_, named)| named)));
        let tally = &self.task.tally;
        let passing = tally.passing().and_then(|run| self.result(run));
        let built = tally
            .built()
            .filter(|_| passing.is_none() && outcome == Outcome::Finished)
            .and_then(|run| self.result(run));
        facts.extend(passing);
        facts.extend(built);
        let ids: Vec<u32> = commits.iter().filter_map(|(key, _)| *key).collect();
        let unnamed = u32::try_from(commits.len() - ids.len()).unwrap_or(u32::MAX);
        let keys = requests.into_iter().map(|(key, _)| key).collect();
        self.facts.extend(facts);
        if self.facts.is_empty() {
            self.gave_back();
        }
        (ids, keys, unnamed)
    }

    /// The statement about one commit or pull request.
    fn named(&self, named: &Named<'_>) -> Draft {
        if let Some((fact, quote)) = named.claim {
            return Draft::new(fact.clone())
                .shown(self.at, quote)
                .shown(self.drawn(), quote);
        }
        let fact = |what: Option<&What>, merged: bool| match what {
            Some(What::Commit { id, subject, .. }) => Fact::Commit {
                id: id.clone(),
                subject: subject.clone(),
            },
            Some(What::PullRequest { url, .. }) => Fact::PullRequest {
                url: url.clone(),
                merged,
            },
            _ => Fact::Other,
        };
        let what = named.mark.map(|mark| &mark.what);
        let merged = named
            .merged
            .or(named.mark.filter(|_| is_merged(what)));
        match (merged, named.mark) {
            (Some(mark), _) => self.marked(fact(what, true), mark),
            (None, Some(mark)) => self.marked(fact(what, false), mark),
            (None, None) => Draft::new(Fact::Other),
        }
    }
}

fn is_merged(what: Option<&What>) -> bool {
    matches!(what, Some(What::PullRequest { merged: true, .. }))
}

/// A commit or a pull request, by the line or the sentence that names it.
#[derive(Clone, Copy)]
struct Named<'a> {
    mark: Option<&'a Mark>,
    /// The line that says that it was merged.
    merged: Option<&'a Mark>,
    claim: Option<(&'a Fact, &'a String)>,
}

impl<'a> Named<'a> {
    fn of(mark: &'a Mark) -> Self {
        Self {
            mark: Some(mark),
            merged: None,
            claim: None,
        }
    }
}

enum Failures {
    None,
    /// Run again without a visible result, and said to pass.
    Doubted(Vec<Draft>),
    Stand(Vec<Draft>),
}

impl Failures {
    fn into_facts(self) -> Vec<Draft> {
        match self {
            Self::None => Vec::new(),
            Self::Doubted(facts) | Self::Stand(facts) => facts,
        }
    }
}

/// A commit by the first seven digits of its id, the shortest that git prints.
/// It shortens an id differently from one command to the next.
pub(super) fn commit_key(id: &str) -> u32 {
    id.get(..7)
        .and_then(|start| u32::from_str_radix(start, 16).ok())
        .unwrap_or_default()
}

/// `https://github.com/a/b/pull/12` and gh's `a/b#12` are the same.
pub(super) fn request_key(name: &str) -> String {
    let parts = name
        .rsplit_once('#')
        .or_else(|| name.split_once("/pull/"))
        .or_else(|| name.split_once("/-/merge_requests/"))
        .or_else(|| name.split_once("/merge_requests/"));
    let Some((repository, number)) = parts else {
        return name.to_owned();
    };
    let mut path = repository.rsplit('/');
    let project = path.next().unwrap_or_default();
    let owner = path.next().unwrap_or_default();
    format!("{owner}/{project}#{number}").to_lowercase()
}

#[cfg(test)]
#[path = "verdict_tests.rs"]
mod tests;
