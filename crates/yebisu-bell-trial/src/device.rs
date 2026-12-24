//! A pretended iPhone, iPad or watch: software keys, its own wrong clock, and
//! the rules of the contract for what it may show.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use hyper::Method;
use serde_json::Value;

use crate::apple::Parcel;
use crate::book::{Book, unix_ms};
use crate::client::{Call, Client, Reply};
use crate::directory;
use crate::evidence::{Finding, ReceiptFacts};
use crate::profile::{Profile, fill};
use crate::schedule::{DevicePlan, Order};
use crate::wire::card::Card;
use crate::wire::frame::{Frame, b64, hex, unb64, unhex};
use crate::wire::keys::Key;
use crate::wire::receipt::{Clock, Receipt, signed_bytes};
use crate::wire::seal::{ALERT, open};
use crate::{Error, Result};

pub struct Device {
    pub plan: DevicePlan,
    pub everyday: Key,
    pub presence: Option<Key>,
    pub seal: Key,
    book: Arc<Book>,
    profile: Arc<Profile>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    client: Option<Arc<Client>>,
    id: [u8; 16],
    hub: [u8; 32],
    clock_ms: i64,
    offline: bool,
    held: Vec<Parcel>,
    /// The newest `seq` handled per question.
    handled: BTreeMap<String, u64>,
    shown: BTreeMap<String, Shown>,
    fooled: BTreeMap<String, Card>,
    pending: Vec<(Receipt, bool)>,
    last_batch: Vec<(Receipt, bool)>,
    session: Option<String>,
}

#[derive(Clone)]
struct Shown {
    card: Card,
    push: Option<String>,
}

impl Device {
    pub fn new(plan: DevicePlan, book: Arc<Book>, profile: Arc<Profile>) -> Result<Self> {
        let presence = plan.kind.has_presence().then(Key::new).transpose()?;
        let clock_ms = plan.clock_ms;
        Ok(Self {
            plan,
            everyday: Key::new()?,
            presence,
            seal: Key::new()?,
            book,
            profile,
            state: Mutex::new(State {
                clock_ms,
                ..State::default()
            }),
        })
    }

    fn with<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn paired(&self, client: Arc<Client>, id: [u8; 16], hub: [u8; 32]) {
        self.with(|state| {
            state.client = Some(client);
            state.id = id;
            state.hub = hub;
        });
    }

    pub fn id(&self) -> [u8; 16] {
        self.with(|state| state.id)
    }

    pub fn hub(&self) -> [u8; 32] {
        self.with(|state| state.hub)
    }

    pub fn session(&self) -> Option<String> {
        self.with(|state| state.session.clone())
    }

    pub fn client(&self) -> Result<Arc<Client>> {
        self.with(|state| state.client.clone())
            .ok_or(Error::Pairing("the device is not paired"))
    }

    /// The time on this device's screen.
    pub fn now_ms(&self) -> u64 {
        unix_ms().saturating_add_signed(self.with(|state| state.clock_ms))
    }

    pub fn move_clock(&self, by_ms: i64) {
        self.with(|state| state.clock_ms = state.clock_ms.saturating_add(by_ms));
    }

    pub fn hold(&self) {
        self.with(|state| state.offline = true);
    }

    pub fn release(&self, order: Order) {
        let held = self.with(|state| {
            state.offline = false;
            std::mem::take(&mut state.held)
        });
        let mut parcels = held.clone();
        match order {
            Order::AsSent => {}
            Order::Reversed => parcels.reverse(),
            Order::Twice => parcels = held.iter().flat_map(|p| [p.clone(), p.clone()]).collect(),
            Order::Newest => {
                let mut newest: BTreeMap<String, Parcel> = BTreeMap::new();
                for parcel in held {
                    newest.insert(parcel.collapse.clone(), parcel);
                }
                parcels = newest.into_values().collect();
            }
            Order::Lost => parcels.clear(),
        }
        for parcel in parcels {
            self.receive(parcel);
        }
    }

    /// What the notification extension does with one push.
    pub fn receive(&self, parcel: Parcel) {
        if self.with(|state| {
            if state.offline && parcel.real {
                state.held.push(parcel.clone());
            }
            state.offline && parcel.real
        }) {
            return;
        }
        let Some(plain) = open(&self.seal, ALERT, &parcel.sealed)
            .and_then(|plain| serde_json::from_slice::<Value>(&plain).ok())
        else {
            // Without the content the device knows no push number, so there is
            // nothing it could write into a receipt.
            if parcel.real {
                self.book.find(Finding::fault(
                    "push_sealed",
                    None,
                    "a real push did not open on its device",
                ));
            }
            return;
        };
        let text = |name: &str| plain[name].as_str().unwrap_or_default().to_owned();
        let (push, question) = (text("push"), text("question"));
        let seq = plain["seq"].as_u64().unwrap_or_default();
        let card: Option<Card> = serde_json::from_value(plain["card"].clone()).ok();
        let opened = card.as_ref().is_none_or(Card::is_genuine);
        self.receipt(&push, &question, "received", opened, parcel.real);
        let first = self.with(|state| {
            let newest = state.handled.entry(question.clone()).or_default();
            let is_new = seq > *newest;
            *newest = seq.max(*newest);
            is_new
        });
        let Some(card) = card.filter(|_| opened) else {
            return;
        };
        if !parcel.real {
            self.with(|state| state.fooled.insert(question, card));
        } else if first && text("type") == "ask" {
            self.with(|state| {
                state.shown.insert(
                    question,
                    Shown {
                        card,
                        push: Some(push),
                    },
                )
            });
        }
    }

    fn receipt(&self, push: &str, question: &str, event: &str, opened: bool, real: bool) {
        let receipt = Receipt {
            push: push.to_owned(),
            question: question.to_owned(),
            event: event.to_owned(),
            at_ms: self.now_ms(),
            opened,
            surface: self.plan.kind.word().to_owned(),
        };
        self.with(|state| state.pending.push((receipt, real)));
    }

    /// Forgets what a forged push showed.
    pub fn wake(&self) {
        self.with(|state| state.fooled.clear());
    }

    /// The card a person sees for this question, if any.
    pub fn card(&self, question: &str, fooled: bool) -> Option<Card> {
        self.with(|state| {
            if fooled {
                state.fooled.get(question).cloned()
            } else {
                state.shown.get(question).map(|shown| shown.card.clone())
            }
        })
    }

    pub fn pressed(&self, question: &str) {
        let push = self.with(|state| {
            state
                .shown
                .get(question)
                .and_then(|shown| shown.push.clone())
        });
        if let Some(push) = push {
            self.receipt(&push, question, "pressed", true, true);
        }
    }

    /// Opens a session: challenge, signature, token.
    pub async fn open_session(&self, key: &Key) -> Result<Option<String>> {
        let challenge = self.challenge().await?;
        let reply = self.answer_challenge(key, &challenge).await?;
        Ok(reply
            .json()
            .filter(|_| reply.is_success())
            .and_then(|body| body[&self.profile.token_field].as_str().map(str::to_owned)))
    }

    pub async fn challenge(&self) -> Result<String> {
        let body = fill(
            &self.profile.challenge_body,
            &[("device", &hex(&self.id()))],
        );
        let reply = self
            .client()?
            .call(Call::post(
                "/v1/session/challenge",
                serde_json::to_vec(&body)?,
            ))
            .await?;
        reply
            .json()
            .and_then(|body| {
                body[&self.profile.challenge_field]
                    .as_str()
                    .map(str::to_owned)
            })
            .ok_or(Error::Shape("the session challenge"))
    }

    pub async fn answer_challenge(&self, key: &Key, challenge: &str) -> Result<Reply> {
        let mut frame = Frame::new("yebisu-bell-session-v1");
        for field in &self.profile.session_signed {
            frame = match field.as_str() {
                "hub" => frame.bytes(&self.hub()),
                "device" => frame.bytes(&self.id()),
                "challenge" => frame.bytes(&decoded(challenge)?),
                "challenge_text" => frame.text(challenge),
                other => return Err(Error::Usage(format!("unknown session field {other}"))),
            };
        }
        let body = fill(
            &self.profile.session_body,
            &[
                ("device", &hex(&self.id())),
                ("challenge", challenge),
                ("signature", &b64(&key.sign(&frame.done()))),
            ],
        );
        self.client()?
            .call(Call::post("/v1/session", serde_json::to_vec(&body)?))
            .await
    }

    /// The token of this device's session; opens one when there is none.
    pub async fn bearer(&self) -> Result<String> {
        if let Some(token) = self.session() {
            return Ok(token);
        }
        let token = self
            .open_session(&self.everyday)
            .await?
            .ok_or(Error::Pairing("the hub gave no session"))?;
        self.with(|state| state.session = Some(token.clone()));
        Ok(token)
    }

    pub fn forget_session(&self) {
        self.with(|state| state.session = None);
    }

    pub async fn register_push(&self, body: &Value) -> Result<()> {
        let token = self.bearer().await?;
        let call = Call::send(Method::PUT, "/v1/push", serde_json::to_vec(body)?);
        let reply = self.client()?.call(call.bearer(Some(&token))).await?;
        if reply.is_success() {
            Ok(())
        } else {
            Err(Error::Pairing("the hub refused PUT /v1/push"))
        }
    }

    /// Opens the app: reads the open cards from the hub. Returns the
    /// identifiers of all open questions.
    pub async fn look(&self) -> Result<Vec<String>> {
        let mut token = self.bearer().await?;
        let mut reply = self.state(&token).await?;
        if reply.status == 401 {
            // Sessions live in the hub's memory; a restart ends them.
            self.forget_session();
            token = self.bearer().await?;
            reply = self.state(&token).await?;
        }
        let state = reply
            .json()
            .filter(|_| reply.is_success())
            .ok_or(Error::Shape("GET /v1/state"))?;
        let mut cards = Vec::new();
        collect_cards(&state, &mut cards);
        for card in &cards {
            directory::observe(&self.book, card);
            if card.is_genuine() {
                self.with(|state| {
                    let shown = Shown {
                        card: card.clone(),
                        push: None,
                    };
                    state.shown.entry(card.question.clone()).or_insert(shown);
                });
            } else {
                self.book.find(Finding::fault(
                    "card_digest",
                    None,
                    "a card of GET /v1/state has a wrong digest",
                ));
            }
        }
        Ok(cards.into_iter().map(|card| card.question).collect())
    }

    async fn state(&self, token: &str) -> Result<Reply> {
        let call = Call::get("/v1/state?since=0&wait=0").bearer(Some(token));
        self.client()?.call(call).await
    }

    /// Uploads receipts. `again` repeats the last batch, `key` signs it.
    pub async fn upload(&self, key: &Key, again: bool) -> Result<()> {
        let batch = self.with(|state| {
            if again {
                state.last_batch.clone()
            } else {
                std::mem::take(&mut state.pending)
            }
        });
        if batch.is_empty() {
            return Ok(());
        }
        let genuine = key.public() == self.everyday.public();
        let receipts: Vec<&Receipt> = batch.iter().map(|(receipt, _)| receipt).collect();
        let receipts = serde_json::to_string(&receipts)?;
        let (hub, device) = (self.hub(), self.id());
        let signature = b64(&key.sign(&signed_bytes(&hub, &device, receipts.as_bytes())));
        let now = self.now_ms();
        let clock = serde_json::to_string(&Clock {
            sent_ms: now,
            hub_ms: unix_ms(),
            round_trip_ms: 1,
        })?;
        // Written by hand so that the signed array stands in the body exactly
        // as it was hashed.
        let body = format!(
            "{{\"v\":1,\"device\":\"{}\",\"receipts\":{receipts},\"clock\":{clock},\
             \"signature\":\"{signature}\"}}",
            hex(&device)
        );
        let reply = self
            .client()?
            .call(Call::post("/v1/receipts", body.into_bytes()))
            .await?;
        // A refusal may be a 200 with the word in the body, as for answers.
        let acknowledged = reply.is_success()
            && reply
                .json()
                .is_none_or(|body| body["result"] != "unauthorized");
        self.book.with(|evidence| {
            for (receipt, real) in &batch {
                evidence.receipts.push(ReceiptFacts {
                    device: self.plan.name.clone(),
                    push: receipt.push.clone(),
                    question: receipt.question.clone(),
                    event: receipt.event.clone(),
                    real: *real,
                    genuine,
                    acknowledged,
                });
            }
        });
        self.with(|state| {
            if genuine && acknowledged {
                state.last_batch = batch;
            } else if !again {
                // Kept until the hub acknowledges them.
                state.pending.splice(0..0, batch);
            }
        });
        Ok(())
    }
}

/// The contract's rule for binary values, or hex as for identifiers.
fn decoded(challenge: &str) -> Result<Vec<u8>> {
    unhex::<32>(challenge)
        .map(Vec::from)
        .or_else(|| unhex::<16>(challenge).map(Vec::from))
        .or_else(|| unb64(challenge))
        .ok_or(Error::Shape("the session challenge"))
}

/// Every object that looks like a card, wherever it stands: the contract does
/// not name the fields of `GET /v1/state`.
fn collect_cards(value: &Value, found: &mut Vec<Card>) {
    match value {
        Value::Object(fields) => {
            if fields.contains_key("digest") && fields.contains_key("parts") {
                if let Ok(card) = serde_json::from_value::<Card>(value.clone())
                    && unhex::<16>(&card.question).is_some()
                {
                    found.push(card);
                }
            } else {
                fields.values().for_each(|item| collect_cards(item, found));
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_cards(item, found)),
        _ => {}
    }
}
