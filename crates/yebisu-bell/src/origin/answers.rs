//! Answers in the owner task: decide, record, hand over once, report.

use super::{
    post::Turn,
    questions,
    task::{Owner, resolved},
};
use crate::source::{HandOff, Right};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Duration,
};
use tokio::{sync::oneshot, task::Id, time::timeout};
use yebisu_bell_core::{
    answer::Answer,
    desk::{Closed, Commit, Decision, HandOver, Outcome},
    framed,
    id::{DeviceId, Digest, QuestionId, RequestId},
    record::Event,
};

/// Presses whose decision is already in the record; the desk remembers as many.
const MAX_RECORDED: usize = 4_096;
/// Retries of one press that wait for its hand-over. One more gets no answer,
/// which its sender reads as `unknown`.
const MAX_WAITERS: usize = 64;

type Press = (DeviceId, RequestId);

/// What the owner task remembers about presses beside the desk.
#[derive(Default)]
pub(super) struct Presses {
    recorded: HashSet<Press>,
    order: VecDeque<Press>,
    waiting: HashMap<QuestionId, Vec<oneshot::Sender<Outcome>>>,
}

impl Presses {
    /// Marks a press as recorded; `false` when it already was. A copied
    /// envelope that is sent again and again must not fill the disk.
    pub(super) fn recorded(&mut self, device: DeviceId, request: RequestId) -> bool {
        let press = (device, request);
        if !self.recorded.insert(press) {
            return false;
        }
        self.order.push_back(press);
        while self.order.len() > MAX_RECORDED {
            if let Some(oldest) = self.order.pop_front() {
                self.recorded.remove(&oldest);
            }
        }
        true
    }

    fn wait(&mut self, question: QuestionId, reply: oneshot::Sender<Outcome>) {
        let waiting = self.waiting.entry(question).or_default();
        if waiting.len() < MAX_WAITERS {
            waiting.push(reply);
        }
    }

    fn reply(&mut self, question: &QuestionId, outcome: Outcome) {
        for reply in self.waiting.remove(question).unwrap_or_default() {
            let _ = reply.send(outcome);
        }
    }
}

impl Owner {
    pub(super) async fn answer(
        &mut self,
        answer: Answer,
        turn: Turn,
        reply: oneshot::Sender<Outcome>,
    ) {
        // Before the desk does it silently: an expiry has lines and an event.
        let now = self.expire().await;
        // The disk may have taken so long that the person gave up and thought
        // again. Then this answer must not win against the one they gave since.
        if !turn.take() {
            return;
        }
        let right = Right::of(&self.roster, &self.acts, answer.device);
        let keys = right.as_ref().map(Right::keys);
        match self.desk.decide(&answer, keys, now) {
            Decision::Commit(commit) => self.commit(&answer, commit, right, turn, reply).await,
            // The same press again, while its first copy is being handed over.
            Decision::InProgress => self.presses.wait(answer.question, reply),
            Decision::Final(outcome) => {
                // Whoever can reach the port can send these two. They stay out
                // of the record, or a stranger could fill the disk.
                let stranger = matches!(outcome, Outcome::Unauthorized | Outcome::Malformed);
                if !stranger && self.presses.recorded(answer.device, answer.request) {
                    let content = content(&answer);
                    self.journal
                        .note(vec![received(&answer), decided(&answer, content, outcome)])
                        .await;
                }
                let _ = reply.send(outcome);
            }
        }
    }

    /// The desk has accepted the answer and takes no other for this question.
    /// The commit reaches the disk before the answer can reach the agent, so a
    /// crash in between is seen as `unknown` and never as unanswered.
    async fn commit(
        &mut self,
        answer: &Answer,
        commit: Commit,
        right: Option<Right>,
        turn: Turn,
        reply: oneshot::Sender<Outcome>,
    ) {
        let question = commit.question;
        let content = content(answer);
        self.presses.recorded(commit.device, commit.request);
        let lines = vec![
            received(answer),
            Event::Committed {
                question,
                device: commit.device,
                request: commit.request,
                content: content.clone(),
            },
        ];
        if self.journal.require(lines).await.is_err() {
            // Not handed over and never will be. `unknown` is the one result
            // that sends the person to the terminal, where the agent still asks.
            self.desk.settle(&question, HandOver::Unknown);
            self.journal
                .note(vec![
                    received(answer),
                    decided(answer, content, Outcome::Unknown),
                    resolved(question, Closed::Withdrawn),
                ])
                .await;
            let _ = reply.send(Outcome::Unknown);
            self.forget_live(
                question,
                Closed::Withdrawn,
                Some((answer.device, answer.request)),
                false,
            );
            return;
        }
        // The commit itself may have waited longer than anybody does. What came
        // too late, or for nobody, stays with the agent, which asks at its
        // terminal. The person hears `unknown`, which sends them there.
        let too_late = turn.is_over() || reply.is_closed();
        // Its device may have been removed during the same wait. The owner was
        // told that it can answer nothing more.
        let right = right.filter(|right| !too_late && right.holds());
        self.presses.wait(question, reply);
        let channel = self.questions.get_mut(&question).and_then(|live| {
            live.press = Some(questions::Press {
                device: commit.device,
                request: commit.request,
                content,
            });
            right.as_ref().and_then(|_| live.channel.take())
        });
        let Some(right) = right else {
            return self.settled(question, HandOver::Unknown).await;
        };
        let handing = hand_over(channel, commit, right, self.limits.hand_over);
        let id = self.handing.spawn(handing).id();
        self.handing_to.insert(id, question);
    }

    /// A hand-over has ended, one way or another.
    pub(super) async fn handed(&mut self, id: Id, result: HandOver) {
        if let Some(question) = self.handing_to.remove(&id) {
            self.settled(question, result).await;
        }
    }

    /// The end of a committed question.
    async fn settled(&mut self, question: QuestionId, result: HandOver) {
        let Some(live) = self.questions.get_mut(&question) else {
            return;
        };
        let Some(press) = live.press.clone() else {
            return;
        };
        let (resumed, proved) = (live.resumed, live.proved);
        let Some(outcome) = self.desk.settle(&question, result) else {
            return;
        };
        let reason = self.desk.closed(&question).unwrap_or(Closed::Withdrawn);
        let mut lines = vec![
            Event::HandedOver {
                question,
                request: press.request,
                result: result.into(),
            },
            Event::AnswerDecided {
                question,
                device: press.device,
                request: press.request,
                content: press.content,
                outcome,
            },
            resolved(question, reason),
        ];
        if let Some(seen) = resumed {
            let seen_ms = self.wall_at(seen);
            lines.push(Event::Resumed { question, seen_ms });
        }
        let started = result == HandOver::Started;
        match proved.filter(|_| started) {
            Some(result) => lines.push(Event::Proved {
                question,
                request: press.request,
                result,
            }),
            None if started => self.questions.started(question, press.request),
            None => {}
        }
        self.journal.note(lines).await;
        self.presses.reply(&question, outcome);
        // At the terminal somebody was faster: then no press closed it.
        let by = (result != HandOver::Lost).then_some((press.device, press.request));
        self.forget_live(question, reason, by, started);
    }
}

/// Hands one answer to one source, once. It runs beside the owner task, so a
/// slow agent delays nobody else's answer.
async fn hand_over(
    channel: Option<oneshot::Sender<HandOff>>,
    commit: Commit,
    right: Right,
    limit: Duration,
) -> HandOver {
    let Some(channel) = channel else {
        return HandOver::Lost;
    };
    let (done, result) = oneshot::channel();
    let hand_off = HandOff {
        commit,
        right,
        done,
    };
    if channel.send(hand_off).is_err() {
        // The agent went on before it could see the answer.
        return HandOver::Lost;
    }
    match timeout(limit, result).await {
        Ok(Ok(result)) => result,
        // Taken, but its end is not known: the agent may have the answer.
        Ok(Err(_)) | Err(_) => HandOver::Unknown,
    }
}

fn content(answer: &Answer) -> String {
    Digest::from_bytes(framed::sha256(&answer.signed_bytes())).to_string()
}

fn received(answer: &Answer) -> Event {
    Event::AnswerReceived {
        question: answer.question,
        device: answer.device,
        request: answer.request,
        level: answer.level,
        surface: answer.surface.clone(),
        sent_ms: answer.sent_ms,
    }
}

fn decided(answer: &Answer, content: String, outcome: Outcome) -> Event {
    Event::AnswerDecided {
        question: answer.question,
        device: answer.device,
        request: answer.request,
        content,
        outcome,
    }
}
