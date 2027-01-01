//! The outcome of one task and the statements that carry it.
//!
//! In order of trust: exit codes and end reasons, the program's own status,
//! results of tests and builds, then the words on the screen it ended on. What
//! was not recorded is never filled in: an open task whose recording stops is
//! known up to there, and an end seen after a gap may be as old as the gap.

pub(super) mod credit;

use super::{
    By, Fact, Outcome,
    asking::{Question, Weight},
    check::{Draft, Screens},
    closing::{self, Admission},
    glance::{self, Glance},
    history::{End, History},
    marks::{Mark, What},
    naming,
    runs::{self, Kind},
    scope::Detail,
    source::Source,
    tally::Run,
    tasks::{Ending, Task},
    words,
};
use crate::model::{Moment, Place, Status};
use credit::Credit;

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
const MAX_FACTS: usize = 12;
/// Failures named in one row.
const FAILURES: usize = 2;
/// Messages before the last one that a row quotes.
const EARLIER: usize = 2;
/// Names of tests that failed, of one run.
const NAMES: usize = 2;

pub(super) struct Judged {
    pub outcome: Outcome,
    pub until: Moment,
    pub not_before: Option<Moment>,
    pub unknown_since: Option<Moment>,
    pub facts: Vec<Draft>,
    pub credit: Credit,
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
    /// What the agent said besides the first sentence. It comes last, for it is
    /// the first to go when a report is too long.
    more: Vec<Draft>,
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
    let screen = screens.at(at);
    let mut glance = match &screen {
        Some(screen) if queued => Glance::before_next(screen, cols),
        Some(screen) if naming::is_batch(&history.known.record.argv) => {
            Glance::of_batch(screen, cols)
        }
        Some(screen) => Glance::of(screen, cols),
        None => Glance::default(),
    };
    // Under a shell the error may be that of the command before.
    if let (Some(_), Some(said), Some(screen)) = (&task.program, &glance.failed, &screen)
        && let Some(before) = screens.at(task.from)
        && !glance::is_new(&before, screen, said)
    {
        glance.failed = None;
    }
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
        more: Vec::new(),
    };
    let outcome = case.outcome(ended);
    let credit = case.achievements(outcome);
    case.earlier();
    if let Some(end) = ended.filter(|_| matches!(task.end, Ending::Done | Ending::Idle)) {
        case.closed(end);
    }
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
    facts.extend(case.more);
    facts.truncate(MAX_FACTS);
    Judged {
        outcome,
        until,
        not_before,
        unknown_since,
        facts,
        credit,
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
            _ => self.task.ended_at.map_or(self.task.until, |place| place.at),
        }
    }

    /// The moment to open: when the words were drawn, not the end of a long
    /// silence after it.
    fn drawn(&self) -> Place {
        self.history.shown_before(self.at.at).unwrap_or(self.at)
    }

    /// Adds a fact in words that this task's last screen shows.
    fn say(&mut self, fact: Fact, quote: &str) {
        let draft = self.words(fact, quote);
        self.facts.push(draft);
    }

    fn words(&self, fact: Fact, quote: &str) -> Draft {
        Draft::new(fact)
            .shown(self.drawn(), quote)
            .shown(self.at, quote)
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
        let wanted = said
            .split_once(": ")
            .map_or(said.as_str(), |(_, what)| what);
        let ask = self.glance.asks.clone();
        // The program's message says what it wants; without one the dialog does.
        let fact = match &ask {
            // A question says more than `waiting for an answer`.
            Some(ask)
                if said.is_empty()
                    || status.kind.as_deref() == Some("question")
                        && !said.contains(&ask.question) =>
            {
                Fact::Asks {
                    question: ask.question.clone(),
                    choices: ask.choices.clone(),
                }
            }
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
            draft = draft.shown_with(asked, &ask.question, wanted).shown_with(
                self.at,
                &ask.question,
                wanted,
            );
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
        // A question that another turn followed was answered, and who closes a
        // terminal needs no answer any more.
        let closed = self.history.ended.as_ref().filter(|_| self.task.last);
        let closed = closed
            .is_some_and(|end| !matches!(end.reason.as_str(), "server_stop" | "host_shutdown"));
        let open = self.task.last && !closed;
        if open && self.asks() {
            return Outcome::Waits;
        }
        if self.trouble() {
            return Outcome::Failed;
        }
        let mut questions = self.glance.questions();
        questions.retain(|_| open);
        let words = quoted(&questions);
        // Its questions belong in front of the reader even when it failed.
        let more = |case: &mut Self| {
            case.closing(&words);
            // An offer of more work is no news under a failure.
            case.ask(&questions, Weight::Soft);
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
        let mut stopped: Option<(Draft, String)> = None;
        let decision = questions
            .first()
            .is_some_and(|one| one.weight == Weight::Decision);
        if let Some((what, text)) = admitted {
            // Tests that pass on the screen know better than words do.
            if what == Admission::Tests && self.task.tally.passing().is_some() {
                aside = Some(text);
            } else if decision {
                // It stopped for an answer, and says how far it came.
                let fact = Fact::SaidNotDone { text: text.clone() };
                let draft = self.words(fact, &text);
                stopped = Some((draft, text));
            } else {
                self.say(Fact::SaidNotDone { text: text.clone() }, &text);
                self.ask(&questions, Weight::Soft);
                let mut known = words;
                known.push(&text);
                self.closing(&known);
                return Outcome::Failed;
            }
        }
        if let Some(quote) = self.glance.interrupted.clone() {
            self.say(Fact::Interrupted, &quote);
            return Outcome::Stopped;
        }
        let waits = questions.first().is_some_and(|main| match main.weight {
            Weight::Decision => true,
            Weight::Soft => !self.achieved(),
            Weight::Offer => false,
        });
        if waits {
            self.ask(&questions, Weight::Offer);
            let mut known = words;
            if let Some((draft, text)) = &stopped {
                self.facts.push(draft.clone());
                known.push(text);
            }
            self.closing(&known);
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
            // Nothing says that somebody or something stopped it.
            return Outcome::Ended;
        }
        if !self.closing(&[]) && done {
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

    /// Adds what the program asks of the reader.
    fn ask(&mut self, questions: &[Question], least: Weight) {
        for one in questions.iter().filter(|one| one.weight >= least) {
            let fact = Fact::Asks {
                question: one.text.clone(),
                choices: one.choices.clone(),
            };
            self.say(fact, &one.text);
        }
    }

    /// Adds the program's closing words, if it had any besides `known`.
    fn closing(&mut self, known: &[&str]) -> bool {
        let passing = self.task.tally.passing();
        let counted = passing.is_some_and(|run| run.passed.is_some());
        let mut said = self.glance.said(known, counted).into_iter();
        if let Some(opening) = self.opening() {
            self.facts.push(opening);
        } else if let Some(first) = said.next() {
            self.say(
                Fact::Said {
                    text: first.clone(),
                },
                &first,
            );
        } else {
            return false;
        }
        for text in said {
            let draft = self.words(Fact::Said { text: text.clone() }, &text);
            self.more.push(draft);
        }
        true
    }

    /// What the agent said before the last screen: to each news of a helper, and,
    /// when it was cut short or waits in a dialog, at last.
    fn earlier(&mut self) {
        if !self.agent {
            return;
        }
        let mut before: Option<&Mark> = None;
        let mut said: Vec<&Mark> = Vec::new();
        for mark in self.task.marks.iter().filter_map(|at| self.marks.get(*at)) {
            match mark.what {
                What::Opening => before = Some(mark),
                What::Notice(_) => said.extend(before.take()),
                _ => {}
            }
        }
        let speaks = |draft: &Draft| {
            matches!(
                draft.fact,
                Fact::Said { .. } | Fact::SaidNotDone { .. } | Fact::Asks { .. }
            )
        };
        if !self.facts.iter().any(speaks) {
            said.extend(before);
        }
        let from = said.len().saturating_sub(EARLIER);
        let drafts = said[from..].iter().map(|mark| {
            let text = mark.quote.clone();
            self.marked(Fact::Said { text }, mark)
        });
        let drafts: Vec<Draft> = drafts.collect();
        self.more.extend(drafts);
    }

    /// The first sentence of the last message, where it has left the screen.
    fn opening(&self) -> Option<Draft> {
        let marks = self.task.marks.iter().rev();
        let mark = marks
            .filter_map(|at| self.marks.get(*at))
            .take_while(|_| self.glance.headless)
            .find(|mark| mark.what == What::Opening)?;
        let text = mark.quote.clone();
        Some(self.marked(Fact::Said { text }, mark))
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
            self.last_words();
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
        if self.agent && naming::is_batch(argv) && !self.glance.closing.is_empty() {
            return self.reported(end);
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

    /// Its work was over, and then its terminal went away.
    fn closed(&mut self, end: &End) {
        let fact = match end.code {
            Some(code) if end.reason.is_empty() || end.reason == "exited" => Fact::Exited { code },
            _ => Fact::Ended {
                signal: end.signal,
                reason: words::quote(&end.reason),
            },
        };
        let draft = Draft::new(fact).by(By::Program, end.place, None);
        self.more.push(draft);
    }

    /// What a program that failed said besides the error that is quoted with its
    /// exit code: why, and how far it had come.
    fn last_words(&mut self) {
        let Glance {
            error, cause, last, ..
        } = self.glance.clone();
        if let Some(said) = cause {
            self.say(Fact::Error { said: said.clone() }, &said);
        }
        let last = last.filter(|last| error.is_some_and(|error| error != *last));
        if let Some(text) = last.filter(|text| runs::summary(text).is_none()) {
            self.say(Fact::Said { text: text.clone() }, &text);
        }
    }

    /// An agent with one task printed its last message and ended. Its words say
    /// more than its exit code, which is 0 whatever it did.
    fn reported(&mut self, end: &End) -> Outcome {
        let exited = Draft::new(Fact::Exited { code: 0 }).by(By::Program, end.place, None);
        if let Failures::Stand(facts) = self.failures() {
            self.facts.extend(facts);
            self.closing(&[]);
            return Outcome::Failed;
        }
        if self.trouble() {
            return Outcome::Failed;
        }
        let admitted = self.glance.not_done();
        let admitted = admitted.map(|(what, text)| (what, words::quote(text)));
        let passes = self.task.tally.passing().is_some();
        if let Some((what, text)) = admitted
            && !(what == Admission::Tests && passes)
        {
            self.say(Fact::SaidNotDone { text: text.clone() }, &text);
            self.closing(&[&text]);
            return Outcome::Failed;
        }
        // Who started it reads the answer; without anybody it is the reader.
        let questions = self.glance.questions();
        let main = questions.first().map(|one| one.weight);
        let waits = main == Some(Weight::Decision) && self.history.known.record.parent.is_none();
        let words = quoted(&questions);
        if waits {
            self.ask(&questions, Weight::Offer);
            self.closing(&words);
            return Outcome::Waits;
        }
        self.facts.push(exited);
        self.closing(&[]);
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
}

/// The words of questions and of their choices, which need no second quote.
fn quoted(questions: &[Question]) -> Vec<&str> {
    let words = questions.iter().flat_map(|one| {
        let choices = one.choices.iter().map(String::as_str);
        std::iter::once(one.text.as_str()).chain(choices)
    });
    words.collect()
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
