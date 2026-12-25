//! What happens to the questions of a [`Connection`]: from a request to the
//! event for the origin, and from an accepted answer to its outcome.

use super::{
    super::{
        Error, Result,
        outcome::{Call, End, QUIET, Wanted},
        question::{self, Check, Open, Question, RESULT, Stage, Study, Taken},
        seats,
        threads::Raw,
        wire::Id,
    },
    Connection, Done,
};
use crate::source::{HandOff, SourceEvent};
use std::{collections::HashMap, future::poll_fn, pin::Pin, task::Poll, time::Duration};
use tokio::time::Instant;
use yebisu_bell_core::{
    agent::codex::Request,
    desk::{Closed, HandOver},
};

/// Requests kept at once, answered ones included until the server says so.
const MAX_QUESTIONS: usize = 128;
/// Between two looks at which terminals are still there. Another one comes right
/// before an answer leaves.
const LOOK: Duration = Duration::from_secs(5);
/// A thread that waits for nobody for this long has no open question. The
/// server's messages about both take different ways, so they can cross.
const CALM: Duration = Duration::from_millis(700);

impl Connection {
    /// A request that waits for somebody.
    pub(super) fn asked(&mut self, thread: &str, raw: Raw) -> Result<()> {
        // What this program does not know is left to the terminal, without a
        // word: any reply would close the prompt there.
        let Ok(Some(request)) = Request::parse(&raw.method, &raw.params) else {
            return Ok(());
        };
        if let Some(known) = self.questions.get(&raw.id) {
            // Joining a thread again brings its open requests again.
            let same = known.thread == request.thread
                && known.turn == request.turn
                && known.item == request.item;
            return if same {
                Ok(())
            } else {
                Err(Error::Protocol("one name for two requests"))
            };
        }
        if request.thread != thread || self.questions.len() >= MAX_QUESTIONS {
            return Ok(());
        }
        let about = self.threads.get(thread);
        let changes = about
            .and_then(|thread| thread.change(&request.item))
            .cloned();
        let home = about.map(|thread| thread.home.clone()).unwrap_or_default();
        let question = Question {
            id: raw.id.clone(),
            thread: request.thread.clone(),
            turn: request.turn.clone(),
            item: request.item.clone(),
            call: Call::of(&raw.params),
            episode: self.context.episode(),
            seen_mono_ms: self.context.clock.mono_ms(),
            stage: Stage::Studied,
            resolved: None,
        };
        self.questions.insert(raw.id.clone(), question);
        let context = self.context.clone();
        let thread = thread.to_owned();
        self.work.spawn(async move {
            let study = question::study(context, request, thread, home, changes).await;
            Done::Studied(raw.id, study.map(Box::new))
        });
        Ok(())
    }

    pub(super) async fn done(&mut self, done: Done) -> Result<()> {
        match done {
            Done::Studied(id, study) => self.studied(&id, study).await,
            Done::Checked(id, check) => self.checked(id, check).await?,
            Done::Said(id, said) => {
                let result = match said {
                    Some(true) => HandOver::Applied,
                    Some(false) => HandOver::Lost,
                    None => HandOver::Unknown,
                };
                self.settle(&id, result).await;
            }
            Done::Seats(now, asked) => {
                // Without a word from the system, the next look decides.
                let Some(now) = now else { return Ok(()) };
                self.end_where(Closed::Withdrawn, |question| {
                    let Stage::Open(open) = &question.stage else {
                        return false;
                    };
                    open.since <= asked
                        && !open.seats.is_empty()
                        && !seats::all_there(&open.seats, &now)
                })
                .await;
            }
        }
        Ok(())
    }

    async fn studied(&mut self, id: &Id, study: Option<Box<Study>>) {
        if let Some(question) = self.questions.get_mut(id)
            && matches!(question.stage, Stage::Studied)
        {
            question.stage = study.map_or(Stage::Over, Stage::Ready);
        }
        self.announce().await;
    }

    /// Tells every question that no earlier one stands in front of.
    async fn announce(&mut self) {
        loop {
            let first = self
                .questions
                .values_mut()
                .filter(|question| matches!(question.stage, Stage::Studied | Stage::Ready(_)))
                .min_by_key(|question| question.episode);
            let Some(question) = first else { return };
            let study = match std::mem::replace(&mut question.stage, Stage::Over) {
                Stage::Ready(study) => study,
                other => {
                    question.stage = other;
                    return;
                }
            };
            let home = self.threads.get(&question.thread);
            let folder = home.map(|thread| thread.home.folder.clone());
            let folder = folder.unwrap_or_default();
            let (events, open) = study.open(question.episode, question.seen_mono_ms, folder);
            question.stage = Stage::Open(Box::new(open));
            for event in events {
                self.tell(event).await;
            }
        }
    }

    /// The origin has accepted an answer, or has given the question up.
    pub(super) fn taken(&mut self, id: &Id, taken: Option<HandOff>) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        let Stage::Open(open) = std::mem::replace(&mut question.stage, Stage::Over) else {
            return;
        };
        let Some(HandOff { commit, done }) = taken else {
            return;
        };
        let result = open.responder.respond(&commit).ok();
        let wanted = result
            .as_ref()
            .and_then(|result| Wanted::of(question.call, result));
        let (Some(result), Some(wanted)) = (result, wanted) else {
            // The agent never gets it, and its prompt is still open.
            let _ = done.send(HandOver::Unknown);
            return;
        };
        let Open { seats, claims, .. } = *open;
        question.stage = Stage::Checked(Taken {
            done,
            result,
            wanted,
            until: Instant::now() + RESULT,
            _claims: claims,
        });
        let about = self.threads.get(&question.thread);
        let file = about.and_then(|thread| thread.home.file.clone());
        let (look, home) = (self.context.seats.clone(), self.context.home.clone());
        let id = id.clone();
        self.work.spawn(async move {
            Done::Checked(id, question::check(look, seats, file, home).await)
        });
    }

    async fn checked(&mut self, id: Id, check: Check) -> Result<()> {
        let Some(question) = self.questions.get_mut(&id) else {
            return Ok(());
        };
        if !check.shown {
            if matches!(question.stage, Stage::Checked(_)) {
                question.give_up(Closed::Withdrawn);
            }
            return Ok(());
        }
        let taken = match std::mem::replace(&mut question.stage, Stage::Over) {
            Stage::Checked(taken) => taken,
            other => {
                question.stage = other;
                return Ok(());
            }
        };
        let sent = self.writer.answer(&id, &taken.result).await;
        if let (Wanted::Said(answers), Some(mark), Ok(())) = (&taken.wanted, check.mark, &sent) {
            let (item, answers, until) = (question.item.clone(), answers.clone(), taken.until);
            let id = id.clone();
            self.work
                .spawn(async move { Done::Said(id, mark.says(item, answers, until).await) });
        }
        // Also after an error: the server may have got it.
        question.stage = Stage::Sent(taken);
        sent
    }

    /// The server says that a request was answered.
    pub(super) async fn resolved(&mut self, id: &Id) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        question.resolved = Some(Instant::now());
        if matches!(question.stage, Stage::Sent(_)) {
            return;
        }
        let ended = question.give_up(Closed::AnsweredAtTerminal);
        self.questions.remove(id);
        if let Some(event) = ended {
            self.tell(event).await;
        }
        // One that was not told yet may have stood in front of others.
        self.announce().await;
    }

    pub(super) async fn item_ended(&mut self, thread: &str, item: &str, end: End) {
        let about = |question: &&Question| question.thread == thread && question.item == item;
        let mut questions = self.questions.values().filter(about);
        let judged = questions.find_map(|question| {
            let Stage::Sent(taken) = &question.stage else {
                return None;
            };
            Some((question.id.clone(), taken.wanted.judge(end)?))
        });
        if let Some((id, result)) = judged {
            self.settle(&id, result).await;
        }
    }

    /// The end of an answer that was sent.
    async fn settle(&mut self, id: &Id, result: HandOver) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        let taken = match std::mem::replace(&mut question.stage, Stage::Over) {
            Stage::Sent(taken) => taken,
            other => {
                question.stage = other;
                return;
            }
        };
        let _ = taken.done.send(result);
        // The request is over, so the agent works again, whoever answered it, and
        // has done so since the server said that it is over.
        let since = question.resolved.map(|at| at.elapsed().as_millis());
        let since = since.map_or(0, |age| u64::try_from(age).unwrap_or(u64::MAX));
        let seen = self.context.clock.mono_ms().saturating_sub(since);
        let went_on = (question.resolved.is_some() || result == HandOver::Applied)
            .then(|| question.went_on(seen));
        if question.resolved.is_some() {
            self.questions.remove(id);
        }
        if let Some(event) = went_on.filter(|_| result != HandOver::Lost) {
            self.tell(event).await;
        }
    }

    pub(super) async fn close_thread(&mut self, thread: &str) {
        self.end_where(Closed::Withdrawn, |question| question.thread == thread)
            .await;
        self.questions
            .retain(|_, question| question.thread != thread);
        self.announce().await;
    }

    /// Ends the questions that `over` picks, for every device.
    async fn end_where(&mut self, how: Closed, over: impl Fn(&Question) -> bool) {
        let ended: Vec<SourceEvent> = self
            .questions
            .values_mut()
            .filter(|question| over(question))
            .filter_map(|question| question.give_up(how))
            .collect();
        for event in ended {
            self.tell(event).await;
        }
    }

    pub(super) async fn tick(&mut self) -> Result<()> {
        let now = Instant::now();
        let quiet = |question: &Question| question.resolved.is_some_and(|at| now >= at + QUIET);
        let settled: Vec<(Id, HandOver)> = self
            .questions
            .values()
            .filter_map(|question| {
                let Stage::Sent(taken) = &question.stage else {
                    return None;
                };
                let result = if quiet(question) {
                    taken.wanted.after_quiet()
                } else {
                    None
                };
                let result = result.or_else(|| (now >= taken.until).then_some(HandOver::Unknown));
                Some((question.id.clone(), result?))
            })
            .collect();
        for (id, result) in settled {
            self.settle(&id, result).await;
        }
        // A request that ended without a word, should there ever be one.
        let calm: Vec<Id> = self
            .questions
            .values()
            .filter(|question| !matches!(question.stage, Stage::Sent(_)))
            .filter(|question| {
                let thread = self.threads.get(&question.thread);
                thread.is_none_or(|thread| thread.is_calm(CALM))
            })
            .map(|question| question.id.clone())
            .collect();
        for id in calm {
            self.resolved(&id).await;
        }
        let shown = |question: &Question| match &question.stage {
            Stage::Open(open) => !open.seats.is_empty(),
            _ => false,
        };
        if now >= self.next_look && self.questions.values().any(shown) {
            self.next_look = now + LOOK;
            let look = self.context.seats.clone();
            self.work
                .spawn(async move { Done::Seats(look().await, now) });
        }
        Ok(())
    }
}

/// The next question whose origin has sent an answer, or has let go of it.
pub(super) async fn taken(questions: &mut HashMap<Id, Question>) -> (Id, Option<HandOff>) {
    poll_fn(|context| {
        for question in questions.values_mut() {
            let Stage::Open(open) = &mut question.stage else {
                continue;
            };
            let Some(answer) = &mut open.answer else {
                continue;
            };
            if let Poll::Ready(taken) = Pin::new(answer).poll(context) {
                // It must not be asked again.
                open.answer = None;
                return Poll::Ready((question.id.clone(), taken.ok()));
            }
        }
        Poll::Pending
    })
    .await
}
