//! Sends one push: its payload, its attempts and their lines in the record.

use super::{
    ActivityStep, ActivityView, Addressed, Pace, PushBodies, PushDevice, PushRecord, TokenKind,
};
use crate::{
    Result,
    apns::{DeviceToken, Host, Push, Reply, Sender, Verdict},
    clock::SharedClock,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::watch, time::Instant};
use yebisu_bell_core::{
    card::Card,
    desk::Closed,
    id::{PushId, QuestionId},
    record::{Event, PushPurpose, PushStatus},
};

/// The longest wait for one line of the record.
const RECORD_WAIT: Duration = Duration::from_secs(1);
/// What every delivery uses.
pub(super) struct Ways<R, B> {
    pub(super) apns: Arc<Sender>,
    pub(super) record: R,
    pub(super) bodies: B,
    pub(super) clock: SharedClock,
    pub(super) pace: Pace,
}

#[derive(Clone, Debug)]
pub(super) enum Content {
    Ask(Arc<Card>),
    Gone(Arc<Card>, Closed),
    Activity {
        step: ActivityStep,
        view: ActivityView,
        urgent: bool,
    },
}

impl Content {
    fn purpose(&self) -> PushPurpose {
        match self {
            Self::Ask(_) => PushPurpose::Ask,
            Self::Gone(..) => PushPurpose::Gone,
            Self::Activity { .. } => PushPurpose::Activity,
        }
    }

    fn question(&self) -> Option<QuestionId> {
        match self {
            Self::Ask(card) | Self::Gone(card, _) => Some(card.question),
            Self::Activity { view, .. } => view.card.as_ref().map(|card| card.question),
        }
    }
}

/// One push to one token of one device.
#[derive(Clone, Debug)]
pub(super) struct Delivery {
    pub(super) id: PushId,
    pub(super) to: Arc<PushDevice>,
    pub(super) token: TokenKind,
    pub(super) seq: u64,
    pub(super) open: u32,
    pub(super) content: Content,
}

/// How a push ended.
#[derive(Debug)]
pub(super) struct Delivered {
    /// What Apple said to the last attempt, or to the first when only that one
    /// went to the environment the device named.
    pub(super) reply: Reply,
    /// Apple was asked at all.
    pub(super) asked: bool,
    /// The device may have it.
    pub(super) reached: bool,
    pub(super) token: TokenFate,
}

impl Delivered {
    fn unasked(reason: &str) -> Self {
        Self {
            reply: Reply {
                verdict: Verdict::Refused,
                reason: Some(reason.to_owned()),
            },
            asked: false,
            reached: false,
            token: TokenFate::Alive,
        }
    }

    /// Apple will not take this push, whatever this program repeats.
    pub(super) fn is_refusal(&self) -> bool {
        self.asked
            && matches!(
                self.reply.verdict,
                Verdict::Refused | Verdict::BadToken | Verdict::WrongClock
            )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TokenFate {
    Alive,
    Dead,
    /// Valid, but in this other environment.
    Elsewhere(Host),
}

impl<R: PushRecord, B: PushBodies> Ways<R, B> {
    /// Sends until Apple answers for good, the attempts or the time are used up,
    /// or `stop` says that the push has lost its purpose.
    pub(super) async fn deliver(
        &self,
        delivery: &Delivery,
        attempts: u8,
        mut stop: watch::Receiver<bool>,
    ) -> Delivered {
        let Some(token) = delivery.to.token(delivery.token) else {
            return self.unsent(delivery, PushStatus::Gone, "no_token").await;
        };
        if *stop.borrow() {
            return self.unsent(delivery, PushStatus::Skipped, "closed").await;
        }
        let Ok(push) = self.push(delivery) else {
            return self.unsent(delivery, PushStatus::Rejected, "payload").await;
        };
        let started = Instant::now();
        let mut environment = delivery.to.environment;
        let mut reached = false;
        let mut first_bad: Option<Reply> = None;
        for attempt in 1..=self.pace.attempts {
            self.write(self.sent_line(delivery, attempt)).await;
            if *stop.borrow() {
                // Closed while the line was written: the last moment to stop.
                return self.skipped(delivery, attempt, reached).await;
            }
            let left = self.pace.within.saturating_sub(started.elapsed());
            let reply = self
                .attempt(delivery, environment, token, &push, attempt, left)
                .await;
            reached |= reply.may_have_arrived();
            if let Some(first) = first_bad {
                return second_opinion(first, &reply, environment);
            }
            if reply.verdict == Verdict::BadToken && attempt < self.pace.attempts {
                // Dead, or named with the wrong environment? The other one knows.
                environment = other(environment);
                first_bad = Some(reply);
                continue;
            }
            let pause = pause(&reply, attempt, self.pace.pause);
            let over = !reply.may_repeat()
                || attempt >= attempts
                || started.elapsed() + pause >= self.pace.within;
            if over || stopped(&mut stop, pause).await {
                let token = match reply.verdict {
                    Verdict::Gone => TokenFate::Dead,
                    _ => TokenFate::Alive,
                };
                return Delivered {
                    reply,
                    asked: true,
                    reached,
                    token,
                };
            }
        }
        // Only a planner configured for no attempts at all gets here.
        self.unsent(delivery, PushStatus::Rejected, "attempts")
            .await
    }

    async fn attempt(
        &self,
        delivery: &Delivery,
        environment: Host,
        token: &DeviceToken,
        push: &Push,
        attempt: u8,
        limit: Duration,
    ) -> Reply {
        let began_ms = self.clock.mono_ms();
        let now_s = self.clock.wall_ms() / 1_000;
        let reply = self
            .apns
            .attempt(environment, token, push, now_s, limit)
            .await;
        let took_ms = self.clock.mono_ms().saturating_sub(began_ms);
        // A token that both environments call bad is dead.
        let dead = reply.verdict == Verdict::BadToken && environment != delivery.to.environment;
        let status = if dead {
            PushStatus::Gone
        } else {
            reply.status()
        };
        let line = result_line(delivery, attempt, status, reply.reason.clone(), took_ms);
        self.write(line).await;
        reply
    }

    async fn skipped(&self, delivery: &Delivery, attempt: u8, reached: bool) -> Delivered {
        let status = PushStatus::Skipped;
        let line = result_line(delivery, attempt, status, Some("closed".to_owned()), 0);
        self.write(line).await;
        Delivered {
            reached,
            ..Delivered::unasked("closed")
        }
    }

    /// Records a push that never left this host.
    pub(super) async fn unsent(
        &self,
        delivery: &Delivery,
        status: PushStatus,
        reason: &str,
    ) -> Delivered {
        self.write(self.sent_line(delivery, 0)).await;
        let line = result_line(delivery, 0, status, Some(reason.to_owned()), 0);
        self.write(line).await;
        Delivered::unasked(reason)
    }

    async fn write(&self, line: Event) {
        // A stalled disk must not hold back a question.
        let _ = tokio::time::timeout(RECORD_WAIT, self.record.write(line)).await;
    }

    fn sent_line(&self, delivery: &Delivery, attempt: u8) -> Event {
        Event::PushSent {
            push: delivery.id,
            purpose: delivery.content.purpose(),
            question: delivery.content.question(),
            device: delivery.to.device,
            attempt,
        }
    }

    /// Under the identifier of the record, whatever the builder says.
    fn push(&self, delivery: &Delivery) -> Result<Push> {
        let to = Addressed {
            seal: &delivery.to.seal,
            push: delivery.id,
            seq: delivery.seq,
            open: delivery.open,
            now_ms: self.clock.wall_ms(),
        };
        let push = match &delivery.content {
            Content::Ask(card) => self.bodies.ask(&to, card)?,
            Content::Gone(card, reason) => self.bodies.gone(&to, card, *reason)?,
            Content::Activity { step, view, urgent } => {
                self.bodies.activity(&to, *step, view, *urgent)?
            }
        };
        Ok(Push {
            id: delivery.id,
            ..push
        })
    }
}

fn result_line(
    delivery: &Delivery,
    attempt: u8,
    status: PushStatus,
    reason: Option<String>,
    took_ms: u64,
) -> Event {
    Event::PushResult {
        push: delivery.id,
        device: delivery.to.device,
        attempt,
        status,
        reason,
        took_ms,
    }
}

const fn other(environment: Host) -> Host {
    match environment {
        Host::Production => Host::Sandbox,
        Host::Sandbox => Host::Production,
    }
}

/// What a bad token in one environment means, after asking the other one.
fn second_opinion(first: Reply, second: &Reply, asked: Host) -> Delivered {
    let (reply, token) = match second.verdict {
        Verdict::Accepted => (second.clone(), TokenFate::Elsewhere(asked)),
        Verdict::BadToken | Verdict::Gone => (second.clone(), TokenFate::Dead),
        // The key may be for one environment only, so this proves nothing.
        _ => (first, TokenFate::Alive),
    };
    Delivered {
        reply,
        asked: true,
        reached: second.may_have_arrived(),
        token,
    }
}

/// The time before the next attempt, in units that add up to less than the ten
/// seconds even after three attempts without an answer.
fn pause(reply: &Reply, attempt: u8, unit: Duration) -> Duration {
    let units = match (reply.verdict, attempt) {
        (Verdict::StaleKey, _) => 0,
        (Verdict::Limited, 1) => 10,
        (Verdict::Limited, _) => 25,
        (Verdict::Down, 1) => 5,
        (Verdict::Down, _) => 15,
        (_, 1) => 1,
        _ => 7,
    };
    unit * units
}

/// Waits, and says whether the push lost its purpose meanwhile. That includes
/// the planner having dropped the device.
async fn stopped(stop: &mut watch::Receiver<bool>, pause: Duration) -> bool {
    tokio::select! {
        biased;
        _ = stop.wait_for(|stop| *stop) => true,
        () = tokio::time::sleep(pause) => false,
    }
}
