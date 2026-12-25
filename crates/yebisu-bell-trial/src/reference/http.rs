//! The phone-facing calls.

use std::sync::Arc;
use std::time::{Duration, Instant};

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::frame::{hex, unb64, unhex};
use yebisu_bell_trial::wire::keys::{random, verify};
use yebisu_bell_trial::wire::receipt::{Clock, Receipt, signed_bytes};
use yebisu_bell_trial::{Error, Result};

use crate::devices::{Device, Devices};
use crate::mutant::Mutant;
use crate::origin::{Message, State};
use crate::record::Record;

const LONGEST: usize = 64 * 1024;

pub struct Hub {
    pub host: [u8; 32],
    pub name: String,
    pub epoch: String,
    pub devices: Arc<Devices>,
    pub record: Arc<Record>,
    pub origin: mpsc::Sender<Message>,
    /// Receipts already recorded, by device, push and event.
    pub receipts: std::sync::Mutex<std::collections::BTreeSet<(String, String, String)>>,
    pub mutant: Mutant,
}

type Answer = (u16, Value);

pub async fn serve(
    hub: Arc<Hub>,
    request: Request<Incoming>,
) -> std::result::Result<Response<Full<Bytes>>, std::convert::Infallible> {
    let (status, body) = hub.route(request).await.unwrap_or_else(|error| {
        eprintln!("call failed: {error}");
        refused(500, "internal")
    });
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    *response.status_mut() =
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Ok(response)
}

fn refused(status: u16, word: &str) -> Answer {
    (status, json!({ "v": 1, "error": word }))
}

fn done() -> Answer {
    (200, json!({ "v": 1, "now_ms": unix_ms() }))
}

impl Hub {
    async fn route(&self, request: Request<Incoming>) -> Result<Answer> {
        let (parts, body) = request.into_parts();
        let limit = if self.mutant.is("accepts-malformed") {
            LONGEST * 64
        } else {
            LONGEST
        };
        let Ok(body) = Limited::new(body, limit).collect().await else {
            if self.mutant.is("dies-of-long-bodies") {
                std::process::exit(9);
            }
            return Ok(refused(413, "too_large"));
        };
        let body = body.to_bytes();
        let path = parts.uri.path().to_owned();
        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        let method = &parts.method;
        // Calls without a session first.
        match (method, segments.as_slice()) {
            (&Method::GET, ["v1", "ping"]) => {
                return Ok((
                    200,
                    json!({ "v": 1, "hub": hex(&self.host), "now_ms": unix_ms() }),
                ));
            }
            (&Method::POST, ["v1", "answer"]) => return self.answer(body.to_vec()).await,
            (&Method::POST, ["v1", "receipts"]) => return self.receipts(&body),
            (&Method::POST, ["v1", "pair", "claim"]) => return self.claim(&json_of(&body)),
            (&Method::GET, ["v1", "pair", "claim", id]) => return Ok(self.claim_state(id)),
            (&Method::POST, ["v1", "session", "challenge"]) => {
                let body = json_of(&body);
                let device = body["device"].as_str().unwrap_or_default();
                let (challenge, nonce) = self.devices.challenge(device)?;
                let reply = json!({
                    "v": 1, "challenge": challenge, "nonce": nonce,
                    "expires_ms": unix_ms() + 60_000,
                });
                return Ok((200, reply));
            }
            (&Method::POST, ["v1", "session"]) => return self.session(&json_of(&body)),
            _ => {}
        }
        let bearer = parts
            .headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(|token| self.devices.session(token));
        let is_evidence = matches!(segments.as_slice(), ["v1", "questions", _]);
        let device = match bearer {
            Some(device) => device,
            None if self.mutant.is("needs-no-session") => String::new(),
            None if is_evidence && self.mutant.is("reads-without-session") => String::new(),
            None => return Ok(refused(401, "unauthorized")),
        };
        match (method, segments.as_slice()) {
            (&Method::GET, ["v1", "state"]) => {
                self.wait_for_news(parts.uri.query().unwrap_or_default(), &device)
                    .await;
                let state = self.state().await?;
                let host = json!({
                    "host": hex(&self.host), "name": self.name, "epoch": self.epoch,
                    "reachable": true, "agents": state.agents,
                });
                let reply = json!({
                    "v": 1, "rev": 1, "now_ms": unix_ms(), "cards": state.cards,
                    "hosts": [host], "recent": [],
                });
                Ok((200, reply))
            }
            (&Method::GET, ["v1", "questions", id]) => {
                let (reply, found) = oneshot::channel();
                self.tell(Message::Evidence((*id).to_owned(), reply))
                    .await?;
                let Some((card, evidence)) = found.await.map_err(|_| Error::Task)? else {
                    return Ok(refused(404, "not_found"));
                };
                let evidence = if self.mutant.is("cuts-the-evidence") {
                    evidence.chars().take(40).collect()
                } else {
                    evidence
                };
                let reply = json!({
                    "v": 1, "card": card, "evidence": evidence, "now_ms": unix_ms(),
                });
                Ok((200, reply))
            }
            (&Method::PUT, ["v1", "push"]) => {
                let token = json_of(&body)["alert"].as_str().map(str::to_owned);
                self.devices.set_token(&device, token)?;
                Ok(done())
            }
            (&Method::DELETE, ["v1", "devices", "self"]) => {
                self.revoke(&device)?;
                Ok(done())
            }
            (&Method::POST, ["v1", "agents", agent, "input"]) => {
                let state = self.state().await?;
                if !state.agents.iter().any(|known| known["id"] == *agent) {
                    return Ok(refused(404, "not_found"));
                }
                if self.mutant.is("types-without-presence") {
                    return Ok(done());
                }
                Ok(refused(403, "needs_presence"))
            }
            // Working trees, screens and elevations are not part of this.
            _ => Ok(refused(404, "not_found")),
        }
    }

    async fn state(&self) -> Result<State> {
        let (reply, state) = oneshot::channel();
        self.tell(Message::State(reply)).await?;
        state.await.map_err(|_| Error::Task)
    }

    /// The state has one revision here, so a poll that knows it waits for its
    /// time or for the end of its session.
    async fn wait_for_news(&self, query: &str, device: &str) {
        let value = |name: &str| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
                .and_then(|value| value.parse::<u64>().ok())
        };
        if value("since") != Some(1) {
            return;
        }
        let limit = Duration::from_secs(value("wait").unwrap_or_default().min(25));
        let begin = Instant::now();
        while begin.elapsed() < limit
            && (self.devices.get(device).is_some() || self.mutant.is("keeps-long-polls"))
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn tell(&self, message: Message) -> Result<()> {
        self.origin.send(message).await.map_err(|_| Error::Task)
    }

    async fn answer(&self, body: Vec<u8>) -> Result<Answer> {
        let (reply, verdict) = oneshot::channel();
        self.tell(Message::Answer {
            body,
            verdict: reply,
        })
        .await?;
        let verdict = verdict.await.map_err(|_| Error::Task)?;
        if verdict["result"] == "malformed" {
            return Ok(refused(400, "malformed"));
        }
        Ok((200, verdict))
    }

    pub fn revoke(&self, device: &str) -> Result<bool> {
        let found = self.devices.revoke(device)?;
        if found {
            self.record
                .write("device_revoked", json!({ "device": device }))?;
        }
        Ok(found)
    }

    fn claim(&self, body: &Value) -> Result<Answer> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let (Some(token), Some(name), Some(kind), Some(everyday), Some(seal)) = (
            text(&body["token"]),
            text(&body["name"]),
            text(&body["kind"]),
            text(&body["keys"]["everyday"]),
            text(&body["seal"]),
        ) else {
            return Ok(refused(400, "malformed"));
        };
        let device = Device {
            id: hex(&random::<16>()?),
            name,
            kind,
            everyday,
            presence: text(&body["keys"]["presence"]),
            seal,
            token: None,
            token_was_lost: false,
            revoked: false,
        };
        Ok(match self.devices.claim(&token, device)? {
            Some(claim) => (
                200,
                json!({
                    "v": 1, "claim": claim.id, "code": claim.code, "nonce": claim.nonce,
                    "expires_ms": unix_ms() + 120_000,
                }),
            ),
            None => refused(403, "pairing_invalid"),
        })
    }

    fn claim_state(&self, id: &str) -> Answer {
        match self.devices.claimed(Some(id)) {
            Some(claim) if claim.state == "approved" => (
                200,
                json!({
                    "v": 1, "state": "approved", "device": claim.device.id,
                    "hub": hex(&self.host), "addresses": [],
                    "hosts": [{ "host": hex(&self.host), "name": self.name }],
                }),
            ),
            Some(claim) => (200, json!({ "v": 1, "state": claim.state })),
            None => refused(404, "not_found"),
        }
    }

    fn session(&self, body: &Value) -> Result<Answer> {
        let text = |name: &str| body[name].as_str().unwrap_or_default();
        let token = self
            .devices
            .open_session(&self.host, text("challenge"), text("signature"))?;
        Ok(match token {
            Some(token) => (
                200,
                json!({
                    "v": 1, "token": token, "expires_ms": unix_ms() + 43_200_000,
                    "addresses": [],
                }),
            ),
            None => refused(401, "unauthorized"),
        })
    }

    fn receipts(&self, body: &[u8]) -> Result<Answer> {
        let text = String::from_utf8_lossy(body);
        let parsed = json_of(body);
        let device = parsed["device"].as_str().unwrap_or_default().to_owned();
        // The signature covers the array as it stands in the body. Receipts
        // hold no brackets, so its end is the first one.
        let array = text
            .split_once("\"receipts\":")
            .and_then(|(_, rest)| Some(&rest[..=rest.find(']')?]));
        let genuine = || {
            let bytes = signed_bytes(&self.host, &unhex(&device)?, array?.as_bytes());
            let key = unb64(&self.devices.get(&device)?.everyday)?;
            Some(verify(&key, &bytes, &unb64(parsed["signature"].as_str()?)?))
        };
        if genuine() != Some(true) && !self.mutant.is("believes-any-receipt") {
            return Ok(refused(401, "unauthorized"));
        }
        let Ok(receipts) = serde_json::from_value::<Vec<Receipt>>(parsed["receipts"].clone())
        else {
            return Ok(refused(400, "malformed"));
        };
        let Ok(clock) = serde_json::from_value::<Clock>(parsed["clock"].clone()) else {
            return Ok(refused(400, "malformed"));
        };
        let offset = if self.mutant.is("ignores-offsets") {
            0
        } else {
            clock.offset_ms()
        };
        let accepted = receipts.len();
        for receipt in receipts {
            let key = (device.clone(), receipt.push.clone(), receipt.event.clone());
            let is_new = self
                .receipts
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key);
            if is_new || self.mutant.is("records-receipts-twice") {
                let line = json!({
                    "push": receipt.push, "question": receipt.question, "device": device,
                    "seen": receipt.event, "device_ms": receipt.at_ms, "offset_ms": offset,
                    "error_ms": clock.error_ms(), "opened": receipt.opened,
                    "surface": receipt.surface,
                });
                self.record.write("receipt", line)?;
            }
        }
        Ok((
            200,
            json!({ "v": 1, "accepted": accepted, "now_ms": unix_ms() }),
        ))
    }
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or_default()
}
