//! What waits, the complete text of it, the answers, and what the devices saw.

use super::{
    app::App,
    fit,
    listener::Peer,
    places::Place,
    reply::{MAX_JSON, Refusal, Reply, json, parse},
};
use crate::{auth::Session, hub::MAX_RECEIPTS, origin::Changes};
use axum::{
    Extension,
    body::Body,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::value::RawValue;
use std::{sync::Arc, time::Duration};
use yebisu_bell_core::{
    answer::Answer,
    ask::MAX_EVIDENCE,
    card::Card,
    framed::{Framed, RECEIPT, sha256},
    id::{DeviceId, PushId, QuestionId, RequestId},
    record::{Event, Seen},
};

/// The longest a poll is held. Mobile networks drop quiet connections soon
/// after, and a revoked device is told at once anyway.
pub(super) const MAX_WAIT: Duration = Duration::from_secs(25);
/// JSON may write a line feed or a quote of the evidence as two bytes.
const MAX_EVIDENCE_REPLY: usize = 2 * MAX_EVIDENCE + MAX_JSON;
const MAX_SURFACE: usize = 16;

#[derive(Deserialize)]
pub(super) struct Poll {
    since: Option<u64>,
    #[serde(default)]
    wait: u64,
}

impl Poll {
    pub(super) fn since(&self) -> Option<u64> {
        self.since
    }

    pub(super) fn wait(&self) -> Duration {
        Duration::from_secs(self.wait).min(MAX_WAIT)
    }
}

/// `GET /v1/state?since=REV&wait=SECONDS`: at once when the device knows
/// another revision, or none; otherwise with the next change or after `wait`.
/// A state larger than a reply may be says `"cut": true`. It then has the newest
/// questions and the oldest, and one that is missing has not ended for that.
pub(super) async fn state(
    State(app): State<Arc<App>>,
    Query(poll): Query<Poll>,
    session: Session,
) -> Reply {
    let work = async {
        let mut states = app.hub.state();
        let news = states.wait_for(|state| Some(state.rev) != poll.since());
        let _ = tokio::time::timeout(poll.wait(), news).await;
        let mut state = (**states.borrow()).clone();
        state.now_ms = app.clock.wall_ms();
        fit::state(state, MAX_JSON)
    };
    app.guarded(&session, work).await
}

#[derive(Serialize)]
struct Evidence {
    v: u8,
    card: Card,
    evidence: String,
    now_ms: u64,
}

fn question_id(text: &str) -> Result<QuestionId, Refusal> {
    QuestionId::parse(text).map_err(|_| Refusal::NOT_FOUND)
}

/// `GET /v1/questions/{question}`: an open question and all of what it is about.
/// The device compares the hash with the one in the card.
pub(super) async fn evidence(
    State(app): State<Arc<App>>,
    Path(question): Path<String>,
    session: Session,
) -> Reply {
    let work = async {
        let (card, evidence) = app.hub.evidence(&question_id(&question)?).await?;
        let reply = Evidence {
            v: 1,
            card,
            evidence,
            now_ms: app.clock.wall_ms(),
        };
        json(&reply, MAX_EVIDENCE_REPLY)
    };
    app.guarded(&session, work).await
}

/// `GET /v1/questions/{question}/changes`: the working tree of the agent's
/// folder, cut to size when it is large.
pub(super) async fn changes(
    State(app): State<Arc<App>>,
    Path(question): Path<String>,
    session: Session,
) -> Reply {
    let work = async {
        let changes: Changes = app.hub.changes(&question_id(&question)?).await?;
        fit::changes(changes, MAX_JSON)
    };
    app.guarded(&session, work).await
}

#[derive(Serialize)]
struct Decided {
    v: u8,
    request: RequestId,
    question: QuestionId,
    result: serde_json::Value,
    detail: serde_json::Value,
    now_ms: u64,
}

/// `POST /v1/answer`. The envelope proves itself, so a device answers with one
/// request. The status is 200 for every decision, refusals included; anything
/// else means that nothing was decided and the same press may be sent again.
pub(super) async fn answer(
    State(app): State<Arc<App>>,
    Extension(peer): Extension<Peer>,
    Extension(place): Extension<Place>,
    body: Body,
) -> Reply {
    let answer: Answer = parse(&app.body(body).await?)?;
    let (request, question, device) = (answer.request, answer.question, answer.device);
    let outcome = match app.hub.signed(answer) {
        Ok(signed) => {
            app.proved(&device, &place);
            app.hub.pass_on(signed).await?
        }
        Err(refused) => {
            // Still a decision, but one that strangers can ask for: a peer that
            // goes on like this is slowed down.
            let refusal = app.unsigned(peer);
            if refusal != Refusal::UNAUTHORIZED {
                return Err(refusal);
            }
            refused
        }
    };
    let mut parts = serde_json::to_value(outcome).unwrap_or_default();
    json(
        &Decided {
            v: 1,
            request,
            question,
            result: parts["result"].take(),
            detail: parts["detail"].take(),
            now_ms: app.clock.wall_ms(),
        },
        MAX_JSON,
    )
}

#[derive(Deserialize)]
struct Batch<'a> {
    v: u8,
    device: DeviceId,
    #[serde(borrow)]
    receipts: &'a RawValue,
    clock: ClockSample,
    signature: String,
}

/// One comparison of the clocks: the device sent a request at `sent_ms`, the
/// hub's reply said `hub_ms`, and it was there after `round_trip_ms`.
#[derive(Deserialize)]
struct ClockSample {
    sent_ms: u64,
    hub_ms: u64,
    round_trip_ms: u64,
}

impl ClockSample {
    /// What to add to the device's time to get the hub's. The hub replied at
    /// some moment of the round trip; its middle is the best guess.
    fn offset_ms(&self) -> Option<i64> {
        let middle = i128::from(self.sent_ms) + i128::from(self.round_trip_ms / 2);
        i64::try_from(i128::from(self.hub_ms) - middle).ok()
    }

    /// The most that guess can be wrong.
    const fn error_ms(&self) -> u64 {
        self.round_trip_ms.div_ceil(2)
    }
}

#[derive(Deserialize)]
struct Receipt {
    push: PushId,
    #[serde(default)]
    question: Option<QuestionId>,
    event: Seen,
    at_ms: u64,
    opened: bool,
    surface: String,
}

#[derive(Serialize)]
struct Acknowledged {
    v: u8,
    accepted: usize,
    now_ms: u64,
}

/// `POST /v1/receipts`. Status 200 means that every receipt of the batch is in
/// the record, and the device may forget them.
pub(super) async fn receipts(
    State(app): State<Arc<App>>,
    Extension(peer): Extension<Peer>,
    Extension(place): Extension<Place>,
    body: Body,
) -> Reply {
    let body = app.body(body).await?;
    let batch: Batch<'_> = serde_json::from_slice(&body).map_err(|_| Refusal::MALFORMED)?;
    let raw = batch.receipts.get().as_bytes();
    let signed = Framed::new(RECEIPT)
        .bytes(app.hub.host().as_bytes())
        .bytes(batch.device.as_bytes())
        .bytes(&sha256(raw))
        .finish();
    let known = app.devices.get(&batch.device).is_some_and(|device| {
        device
            .keys
            .everyday
            .verify(&signed, &batch.signature)
            .is_ok()
    });
    if !known {
        return Err(app.unsigned(peer));
    }
    app.proved(&batch.device, &place);
    // Counted before anything is kept of them.
    let count = parse::<Vec<IgnoredAny>>(raw)?.len();
    if batch.v != 1 || count > MAX_RECEIPTS {
        return Err(Refusal::MALFORMED);
    }
    let receipts: Vec<Receipt> = parse(raw)?;
    let plain = |surface: &str| {
        (1..=MAX_SURFACE).contains(&surface.len())
            && surface
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
    };
    if !receipts.iter().all(|receipt| plain(&receipt.surface)) {
        return Err(Refusal::MALFORMED);
    }
    let offset_ms = batch.clock.offset_ms().ok_or(Refusal::MALFORMED)?;
    let error_ms = batch.clock.error_ms();
    let lines = receipts
        .into_iter()
        .map(|receipt| Event::Receipt {
            push: receipt.push,
            question: receipt.question,
            device: batch.device,
            seen: receipt.event,
            device_ms: receipt.at_ms,
            offset_ms,
            error_ms,
            opened: receipt.opened,
            surface: receipt.surface,
        })
        .collect();
    app.hub.receipts(batch.device, lines).await?;
    json(
        &Acknowledged {
            v: 1,
            accepted: count,
            now_ms: app.clock.wall_ms(),
        },
        MAX_JSON,
    )
}
