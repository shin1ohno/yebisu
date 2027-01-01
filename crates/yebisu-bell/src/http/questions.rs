//! What waits, the complete text of it, the answers, and what the devices saw.

use super::{
    app::App,
    fit,
    listener::Peer,
    places::Place,
    reply::{MAX_JSON, MAX_LONG, Refusal, Reply, json, parse},
};
use crate::{auth::Session, origin::Changes};
use axum::{
    Extension,
    body::Body,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    desk::Outcome,
    id::{QuestionId, RequestId},
    receipt::ReceiptBatch,
};

/// The longest a poll is held. Mobile networks drop quiet connections soon
/// after, and a revoked device is told at once anyway.
pub(super) const MAX_WAIT: Duration = Duration::from_secs(25);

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
        // Read after the state: a removal that it does not show yet is followed by
        // another revision.
        let watches = app.watches_of(&session.device);
        fit::state(state, watches.as_deref(), MAX_JSON)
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
        json(&reply, MAX_LONG)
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
        fit::changes(changes, MAX_LONG)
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
/// request. The status is 200 for every decision, refusals included. 504 means
/// that nobody knows: the answer may have been applied, or may still be. After
/// anything else nothing was decided. The same press may always be sent again,
/// because its origin decides it once.
pub(super) async fn answer(
    State(app): State<Arc<App>>,
    Extension(peer): Extension<Peer>,
    Extension(place): Extension<Place>,
    body: Body,
) -> Reply {
    let answer: Answer = parse(&app.body(body).await?).inspect_err(|_| app.strangers.another())?;
    let (request, question, device) = (answer.request, answer.question, answer.device);
    let outcome = match app.hub.signed(answer) {
        Ok(signed) => {
            // A copy proves nothing about who sent it: every host that got an
            // answer has its envelope.
            if app.hub.is_new(&signed) {
                app.proved(&device, &place);
            }
            app.hub.pass_on(signed).await?
        }
        Err(refused) => {
            // Still a decision, but one that strangers can ask for: a peer that
            // goes on like this is slowed down.
            let refusal = app.unsigned(peer);
            if refusal != Refusal::UNAUTHORIZED {
                app.strangers.another();
                return Err(refusal);
            }
            refused
        }
    };
    // These have no line of their own in the record.
    if matches!(outcome, Outcome::Unauthorized | Outcome::Malformed) {
        app.strangers.another();
    }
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
    let batch = ReceiptBatch::from_json(&app.body(body).await?).map_err(|_| Refusal::MALFORMED)?;
    let device = batch.device;
    let keys = app.devices.get(&device).map(|device| device.keys);
    let lines = keys.and_then(|keys| batch.accept(&app.hub.host(), &keys).ok());
    let Some(lines) = lines else {
        return Err(app.unsigned(peer));
    };
    app.proved(&device, &place);
    let accepted = lines.len();
    app.hub.receipts(device, lines).await?;
    json(
        &Acknowledged {
            v: 1,
            accepted,
            now_ms: app.clock.wall_ms(),
        },
        MAX_JSON,
    )
}
