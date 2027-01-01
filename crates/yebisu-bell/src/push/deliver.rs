//! Sends one push: its payload, its attempts and their lines in the record.

use super::{
    ActivityStep, ActivityView, Addressed, Pace, PushBodies, PushDevice, PushRecord, TokenKind,
    stop::Stop,
};
use crate::{
    Result,
    apns::{DeviceToken, Host, Push, Reply, Sender, Verdict},
    clock::SharedClock,
};
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;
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
    /// `None` while the owner has not given this hub a push key.
    pub(super) apns: Option<Arc<Sender>>,
    pub(super) record: R,
    pub(super) bodies: B,
    pub(super) clock: SharedClock,
    pub(super) pace: Pace,
}

#[derive(Clone, Debug)]
pub(super) enum Content {
    Ask(Arc<Card>),
    /// The same for a device that was alerted for it before.
    Again(Arc<Card>),
    Gone(Arc<Card>, Closed),
    /// The device was removed. Nothing of the card goes out.
    Farewell(Arc<Card>),
    Activity {
        step: ActivityStep,
        view: ActivityView,
        urgent: bool,
    },
}

impl Content {
    fn purpose(&self) -> PushPurpose {
        match self {
            Self::Ask(_) | Self::Again(_) => PushPurpose::Ask,
            Self::Gone(..) | Self::Farewell(_) => PushPurpose::Gone,
            Self::Activity { .. } => PushPurpose::Activity,
        }
    }

    fn question(&self) -> Option<QuestionId> {
        match self {
            Self::Ask(card) | Self::Again(card) | Self::Gone(card, _) | Self::Farewell(card) => {
                Some(card.question)
            }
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

/// Where one attempt goes, and what calls it back.
struct Way<'a> {
    apns: &'a Sender,
    token: &'a DeviceToken,
    environment: Host,
    stop: &'a Stop,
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
    /// Another round may succeed.
    pub(super) again: bool,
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
            again: false,
            token: TokenFate::Alive,
        }
    }

    fn after(reply: Reply, reached: bool, token: TokenFate) -> Self {
        Self {
            asked: true,
            reached,
            again: reply.may_work_later(),
            reply,
            token,
        }
    }

    /// Apple will not take this push, whatever this program repeats.
    pub(super) fn is_refusal(&self) -> bool {
        self.asked && matches!(self.reply.verdict, Verdict::Refused | Verdict::WrongClock)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TokenFate {
    Alive,
    Dead,
    /// Valid, but in this other environment.
    Elsewhere(Host),
    /// Not valid where the device says it is, and this key cannot be used to
    /// ask in the other environment.
    Unclear,
}

impl<R: PushRecord, B: PushBodies> Ways<R, B> {
    /// Sends until Apple answers for good, the attempts or the time are used up,
    /// or `stop` says that the push has lost its purpose.
    pub(super) async fn deliver(
        &self,
        delivery: &Delivery,
        attempts: u8,
        stop: &Stop,
    ) -> Delivered {
        let Some(token) = delivery.to.token(delivery.token) else {
            return self.unsent(delivery, PushStatus::Gone, "no_token").await;
        };
        let Some(apns) = &self.apns else {
            return self.unsent(delivery, PushStatus::Rejected, "no_key").await;
        };
        if stop.is_requested() {
            return self.unsent(delivery, PushStatus::Skipped, "closed").await;
        }
        let Ok(push) = self.push(delivery) else {
            return self.unsent(delivery, PushStatus::Rejected, "payload").await;
        };
        let started = Instant::now();
        let mut way = Way {
            apns,
            token,
            environment: delivery.to.environment,
            stop,
        };
        let mut reached = false;
        let mut first_bad: Option<Reply> = None;
        for attempt in 1..=self.pace.attempts {
            self.write(self.sent_line(delivery, attempt)).await;
            let left = self.pace.within.saturating_sub(started.elapsed());
            // Stops by itself when the question closed while the line was
            // written, or closes before the push has left.
            let reply = self.attempt(delivery, &way, &push, attempt, left).await;
            reached |= reply.may_have_arrived();
            if let Some(first) = first_bad {
                return second_opinion(first, reply, way.environment);
            }
            if reply.verdict == Verdict::BadToken {
                // An earlier attempt without an answer had the same bad token.
                reached = false;
                // Dead, or named with the wrong environment? The other one knows.
                let elsewhere = other(way.environment);
                if !apns.serves(elsewhere) {
                    return Delivered::after(reply, reached, TokenFate::Unclear);
                }
                if attempt < self.pace.attempts {
                    way.environment = elsewhere;
                    first_bad = Some(reply);
                    continue;
                }
                // No attempt left to ask it, so the next round does.
                return Delivered {
                    again: true,
                    ..Delivered::after(reply, reached, TokenFate::Alive)
                };
            }
            let pause = pause(&reply, attempt, self.pace.pause);
            let over = !reply.may_repeat()
                || attempt >= attempts
                || started.elapsed() + pause >= self.pace.within;
            if over || stopped(stop, pause).await {
                let token = match reply.verdict {
                    Verdict::Gone => TokenFate::Dead,
                    _ => TokenFate::Alive,
                };
                return Delivered::after(reply, reached, token);
            }
        }
        // Only a planner configured for no attempts at all gets here.
        self.unsent(delivery, PushStatus::Rejected, "attempts")
            .await
    }

    async fn attempt(
        &self,
        delivery: &Delivery,
        way: &Way<'_>,
        push: &Push,
        attempt: u8,
        limit: Duration,
    ) -> Reply {
        let began_ms = self.clock.mono_ms();
        let now_s = self.clock.wall_ms() / 1_000;
        let stop = way.stop.requested();
        let reply = way
            .apns
            .attempt(way.environment, way.token, push, now_s, limit, stop)
            .await;
        let took_ms = self.clock.mono_ms().saturating_sub(began_ms);
        // A token that both environments call bad is dead.
        let dead = reply.verdict == Verdict::BadToken && way.environment != delivery.to.environment;
        let status = if dead {
            PushStatus::Gone
        } else {
            reply.status()
        };
        let line = result_line(delivery, attempt, status, reply.reason.clone(), took_ms);
        self.write(line).await;
        reply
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
            Content::Ask(card) => self.bodies.ask(&to, card, true)?,
            Content::Again(card) => self.bodies.ask(&to, card, false)?,
            Content::Gone(card, reason) => self.bodies.gone(&to, card, *reason)?,
            Content::Farewell(card) => self.bodies.farewell(&to, card.question, card.expires_ms)?,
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
fn second_opinion(first: Reply, second: Reply, asked: Host) -> Delivered {
    let reached = second.may_have_arrived();
    match second.verdict {
        Verdict::Accepted => Delivered::after(second, reached, TokenFate::Elsewhere(asked)),
        Verdict::BadToken | Verdict::Gone => Delivered::after(second, reached, TokenFate::Dead),
        Verdict::Skipped => Delivered::after(second, reached, TokenFate::Alive),
        // A passing failure says nothing about the token: the next round asks
        // both again.
        _ if second.may_work_later() => Delivered::after(second, reached, TokenFate::Alive),
        // The key may be for one environment only, so this proves nothing.
        _ => Delivered::after(first, reached, TokenFate::Unclear),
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

/// Waits, and says whether the push lost its purpose meanwhile.
async fn stopped(stop: &Stop, pause: Duration) -> bool {
    tokio::select! {
        biased;
        () = stop.requested() => true,
        () = tokio::time::sleep(pause) => false,
    }
}
