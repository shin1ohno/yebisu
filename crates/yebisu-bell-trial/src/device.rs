//! A pretended iPhone, iPad or watch: software keys, its own wrong clock, and
//! the rules of the contract for what it may show.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use hyper::Method;
use serde_json::{Value, json};

use crate::apple::Parcel;
use crate::book::{Book, unix_ms};
use crate::client::{Call, Client, Reply};
use crate::directory;
use crate::evidence::{Finding, ReceiptFacts, Span};
use crate::schedule::{DevicePlan, Kind, Order};
use crate::wire::card::Card;
use crate::wire::frame::{Frame, b64, hex, unb64};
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
    /// Identifiers of agents in the last state, those with a terminal first.
    agents: Vec<String>,
}

#[derive(Clone)]
struct Shown {
    card: Card,
    push: Option<String>,
}

impl Device {
    pub fn new(plan: DevicePlan, book: Arc<Book>) -> Result<Self> {
        let presence = plan.kind.has_presence().then(Key::new).transpose()?;
        let clock_ms = plan.clock_ms;
        Ok(Self {
            plan,
            everyday: Key::new()?,
            presence,
            seal: Key::new()?,
            book,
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
        let plain = open(&self.seal, ALERT, &parcel.sealed)
            .and_then(|plain| serde_json::from_slice::<Value>(&plain).ok())
            .filter(|plain| plain["push"] == parcel.push.as_str());
        let Some(plain) = plain else {
            self.receipt(&parcel.push, None, "received", parcel.real);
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
        let question = text("question");
        let seq = plain["seq"].as_u64().unwrap_or_default();
        let card: Option<Card> = serde_json::from_value(plain["card"].clone()).ok();
        let is_good = card.as_ref().is_none_or(Card::is_genuine);
        let named = is_good.then_some(question.as_str());
        self.receipt(&parcel.push, named, "received", parcel.real);
        let first = self.with(|state| {
            let newest = state.handled.entry(question.clone()).or_default();
            let is_new = seq > *newest;
            *newest = seq.max(*newest);
            is_new
        });
        // Without a card, as after a `brief`, the app loads it when it opens.
        let Some(card) = card.filter(|_| is_good) else {
            return;
        };
        if !parcel.real {
            self.with(|state| state.fooled.insert(question, card));
        } else if first && text("type") == "ask" {
            let push = Some(parcel.push);
            self.with(|state| state.shown.insert(question, Shown { card, push }));
        }
    }

    /// `question` is `None` when the push did not open.
    fn receipt(&self, push: &str, question: Option<&str>, event: &str, real: bool) {
        let surface = match (event, self.plan.kind) {
            ("received", _) => "extension",
            (_, Kind::Watch) => "watch_app",
            _ => "app",
        };
        let receipt = Receipt {
            push: push.to_owned(),
            question: question.map(str::to_owned),
            event: event.to_owned(),
            at_ms: self.now_ms(),
            opened: question.is_some(),
            surface: surface.to_owned(),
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

    /// The app showed this question, or a person answered it there. One that
    /// the device knows only from the state has no push and gets no receipt.
    pub fn note(&self, question: &str, event: &str) {
        let push = self.with(|state| {
            state
                .shown
                .get(question)
                .and_then(|shown| shown.push.clone())
        });
        if let Some(push) = push {
            self.receipt(&push, Some(question), event, true);
        }
    }

    /// Opens a session: challenge, signature, token.
    pub async fn open_session(&self, key: &Key) -> Result<Option<String>> {
        let challenge = self.challenge().await?;
        let reply = self.answer_challenge(key, &challenge).await?;
        Ok(reply
            .json()
            .filter(|_| reply.is_success())
            .and_then(|body| body["token"].as_str().map(str::to_owned)))
    }

    pub async fn challenge(&self) -> Result<Challenge> {
        let body = serde_json::to_vec(&json!({ "device": hex(&self.id()) }))?;
        let call = Call::post("/v1/session/challenge", body);
        let reply = self.client()?.patient(call).await?;
        let body = reply.json().unwrap_or_default();
        let text = |name: &str| body[name].as_str().map(str::to_owned);
        text("challenge")
            .zip(text("nonce").and_then(|nonce| unb64(&nonce)))
            .map(|(name, nonce)| Challenge { name, nonce })
            .ok_or(Error::Shape("the session challenge"))
    }

    pub async fn answer_challenge(&self, key: &Key, challenge: &Challenge) -> Result<Reply> {
        let frame = Frame::new("yebisu-bell-session-v1")
            .bytes(&self.hub())
            .bytes(&self.id())
            .bytes(&challenge.nonce);
        let body = json!({
            "challenge": challenge.name, "signature": b64(&key.sign(&frame.done())),
        });
        let call = Call::post("/v1/session", serde_json::to_vec(&body)?);
        self.client()?.patient(call).await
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

    pub async fn register_push(&self, alert: &str) -> Result<()> {
        let token = self.bearer().await?;
        let body = json!({ "environment": "production", "alert": alert });
        let call = Call::send(Method::PUT, "/v1/push", serde_json::to_vec(&body)?);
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
        self.agents(&state);
        let cards: Vec<Card> = serde_json::from_value(state["cards"].clone())
            .map_err(|_| Error::Shape("the cards of GET /v1/state"))?;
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

    /// The agents of the last state, for typing into one of them.
    fn agents(&self, state: &Value) {
        let mut found = Vec::new();
        collect_agents(state, &mut found);
        self.with(|state| state.agents = found);
    }

    pub fn known_agent(&self) -> Option<String> {
        self.with(|state| state.agents.first().cloned())
    }

    async fn compare_clocks(&self) -> Result<Clock> {
        let sent_ms = self.now_ms();
        let begin = std::time::Instant::now();
        let reply = self.client()?.call(Call::get("/v1/ping")).await?;
        let round_trip_ms = u64::try_from(begin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let hub_ms = reply.json().and_then(|body| body["now_ms"].as_u64());
        Ok(Clock {
            sent_ms,
            hub_ms: hub_ms.ok_or(Error::Shape("GET /v1/ping"))?,
            round_trip_ms,
        })
    }

    async fn state(&self, token: &str) -> Result<Reply> {
        let call = Call::get("/v1/state").bearer(Some(token));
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
        let clock = self.compare_clocks().await?;
        let from = self.book.now();
        // Written by hand so that the signed array stands in the body exactly
        // as it was hashed.
        let body = format!(
            "{{\"v\":1,\"device\":\"{}\",\"receipts\":{receipts},\"clock\":{},\
             \"signature\":\"{signature}\"}}",
            hex(&device),
            serde_json::to_string(&clock)?
        );
        let call = Call::post("/v1/receipts", body.into_bytes());
        let reply = self.client()?.patient(call).await?;
        let sent = Span {
            from,
            to: self.book.now(),
        };
        let acknowledged = reply.is_success();
        self.book.with(|evidence| {
            for (receipt, real) in &batch {
                evidence.receipts.push(ReceiptFacts {
                    device: self.plan.name.clone(),
                    push: receipt.push.clone(),
                    question: receipt.question.clone().unwrap_or_default(),
                    event: receipt.event.clone(),
                    device_ms: receipt.at_ms,
                    opened: receipt.opened,
                    surface: receipt.surface.clone(),
                    offset_ms: clock.offset_ms(),
                    error_ms: clock.error_ms(),
                    sent,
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

/// A nonce to sign, and the name it goes by.
pub struct Challenge {
    name: String,
    nonce: Vec<u8>,
}

/// The agents of a state, wherever its hosts list them.
fn collect_agents(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            let agents = fields.get("agents").and_then(Value::as_array);
            for agent in agents.into_iter().flatten() {
                if let Some(id) = agent["id"].as_str() {
                    let has_terminal = agent["terminal"] == true;
                    let at = if has_terminal { 0 } else { found.len() };
                    found.insert(at, id.to_owned());
                }
            }
            for item in fields.values() {
                collect_agents(item, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_agents(item, found)),
        _ => {}
    }
}
