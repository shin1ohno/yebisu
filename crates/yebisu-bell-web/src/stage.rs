//! One host, one iPhone and one Apple Watch on a page. The host half calls the
//! same functions in the same order as the host program: understand the hook's
//! JSON, open the question, seal it to each device, decide the signed answer,
//! make the hook's reply. The device half opens the seal, checks the digest and
//! signs, as the apps do.

use crate::{
    Error, Result,
    storm::{self, Dice, Tally},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::{SecretKey, ecdsa::SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use yebisu_bell_core::{
    agent::claude,
    answer::{Answer, PartAnswer},
    ask::Stamp,
    card::Card,
    desk::{Closed, Decision, Desk, HandOver, Outcome},
    framed::sha256,
    id::{DeviceId, Epoch, HostId, QuestionId, RequestId},
    policy::Policy,
    record::{EndedBy, Event, Handed, Line},
    seal,
    trust::{DeviceKeys, Level, PublicKey, sign},
};

const LIFETIME_MS: u64 = 24 * 60 * 60 * 1_000;

/// A simulated device with its own keys.
#[derive(Clone, Debug)]
pub struct Device {
    pub id: DeviceId,
    keys: DeviceKeys,
    everyday: SigningKey,
    presence: Option<SigningKey>,
    seal: SecretKey,
}

impl Device {
    fn new(dice: &mut Dice, with_presence: bool) -> Result<Self> {
        let public = |key: &SigningKey| {
            PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes())
        };
        let everyday = signing(dice)?;
        let presence = with_presence.then(|| signing(dice)).transpose()?;
        Ok(Self {
            id: DeviceId::from_bytes(dice.bytes()),
            keys: DeviceKeys {
                everyday: public(&everyday)?,
                presence: presence.as_ref().map(public).transpose()?,
            },
            everyday,
            presence,
            seal: SecretKey::from(signing(dice)?),
        })
    }

    pub fn keys(&self) -> DeviceKeys {
        self.keys.clone()
    }

    pub fn sign(&self, level: Level, message: &[u8]) -> Result<String> {
        let key = match level {
            Level::Locked | Level::Unlocked => Some(&self.everyday),
            Level::Presence => self.presence.as_ref(),
        };
        key.map(|key| sign(key, message))
            .ok_or(Error::Stage("this device has no presence key"))
    }
}

fn signing(dice: &mut Dice) -> Result<SigningKey> {
    for _ in 0..8 {
        if let Ok(key) = SigningKey::from_slice(&dice.bytes::<32>()) {
            return Ok(key);
        }
    }
    Err(Error::Stage("no valid key from the random bytes"))
}

#[derive(Debug)]
struct Asked {
    card: Card,
    responder: claude::Responder,
}

struct Playing {
    desk: Desk,
    host: HostId,
    name: String,
    epoch: Epoch,
    started_ms: u64,
    seq: u64,
    phone: Device,
    watch: Device,
    stranger: Device,
    open: Option<Asked>,
    last: Option<Answer>,
}

#[derive(Default)]
pub struct Stage(Option<Playing>);

#[derive(Debug, Deserialize)]
struct Request {
    random: String,
    now_ms: u64,
    #[serde(flatten)]
    action: Action,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Action {
    Start {
        host: String,
    },
    Ask {
        payload: Value,
    },
    Press {
        device: String,
        surface: String,
        level: Level,
        question: QuestionId,
        #[serde(default)]
        choices: Vec<String>,
        #[serde(default)]
        text: Option<String>,
    },
    Terminal {
        question: QuestionId,
    },
    Replay,
    /// The question is replaced just before the answer to it arrives.
    Swap {
        question: QuestionId,
        choices: Vec<String>,
    },
    Stranger {
        question: QuestionId,
        choices: Vec<String>,
    },
    ForgeLevel {
        question: QuestionId,
        choices: Vec<String>,
    },
    Storm {
        steps: u32,
    },
}

#[derive(Debug, Default, Serialize)]
struct Reply {
    record: Vec<Line>,
    #[serde(skip_serializing_if = "Option::is_none")]
    card: Option<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    evidence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<Outcome>,
    /// What the waiting hook prints for the agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    stdout: Option<String>,
    /// Bytes of the sealed card as a push would carry it, before the envelope.
    #[serde(skip_serializing_if = "Option::is_none")]
    sealed_bytes: Option<usize>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    tally: Option<Tally>,
}

impl Stage {
    /// One JSON request, one JSON reply; an error is a reply with `error`.
    pub fn call(&mut self, request: &[u8]) -> String {
        self.answer(request)
            .and_then(|reply| Ok(serde_json::to_string(&reply)?))
            .unwrap_or_else(|error| json!({ "error": error.to_string() }).to_string())
    }

    fn answer(&mut self, request: &[u8]) -> Result<Reply> {
        let request: Request = serde_json::from_slice(request)?;
        let mut dice = Dice::new(sha256(request.random.as_bytes()));
        if let Action::Start { host } = request.action {
            let (playing, reply) = Playing::start(host, &mut dice, request.now_ms)?;
            self.0 = Some(playing);
            return Ok(reply);
        }
        let playing = self.0.as_mut().ok_or(Error::Stage("not started"))?;
        playing.act(request.action, &mut dice, request.now_ms)
    }
}

impl Playing {
    fn start(name: String, dice: &mut Dice, now_ms: u64) -> Result<(Self, Reply)> {
        let identity = signing(dice)?;
        let host = HostId::from_bytes(sha256(
            identity.verifying_key().to_sec1_point(false).as_bytes(),
        ));
        let mut playing = Self {
            desk: Desk::new(),
            host,
            name,
            epoch: Epoch::from_bytes(dice.bytes()),
            started_ms: now_ms,
            seq: 0,
            phone: Device::new(dice, true)?,
            watch: Device::new(dice, false)?,
            stranger: Device::new(dice, true)?,
            open: None,
            last: None,
        };
        let mut reply = Reply::default();
        playing.note(
            &mut reply,
            now_ms,
            Event::Start {
                host,
                version: env!("CARGO_PKG_VERSION").into(),
            },
        );
        for (device, kind) in [(playing.phone.id, "phone"), (playing.watch.id, "watch")] {
            playing.note(
                &mut reply,
                now_ms,
                Event::DevicePaired {
                    device,
                    kind: kind.into(),
                    by: None,
                },
            );
        }
        Ok((playing, reply))
    }

    fn note(&mut self, reply: &mut Reply, now_ms: u64, event: Event) {
        reply.record.push(Line {
            seq: self.seq,
            at_ms: now_ms,
            mono_ms: now_ms.saturating_sub(self.started_ms),
            epoch: self.epoch,
            event,
        });
        self.seq += 1;
    }

    fn act(&mut self, action: Action, dice: &mut Dice, now_ms: u64) -> Result<Reply> {
        let mut reply = Reply::default();
        match action {
            Action::Start { .. } => return Err(Error::Stage("already started")),
            Action::Ask { payload } => self.ask(&payload, dice, now_ms, &mut reply)?,
            Action::Press {
                device,
                surface,
                level,
                question,
                choices,
                text,
            } => {
                let device = if device == "watch" {
                    &self.watch
                } else {
                    &self.phone
                }
                .clone();
                let mut answer =
                    self.compose(&device, level, question, choices, text, dice, now_ms);
                answer.surface = surface;
                answer.signature = device.sign(level, &answer.signed_bytes())?;
                self.decide(answer, now_ms, &mut reply)?;
            }
            Action::Terminal { question } => {
                if self.desk.close(&question, Closed::AnsweredAtTerminal) {
                    self.open = None;
                    self.note(
                        &mut reply,
                        now_ms,
                        Event::Resolved {
                            question,
                            by: EndedBy::Terminal,
                            reason: Closed::AnsweredAtTerminal,
                        },
                    );
                }
            }
            Action::Replay => {
                let answer = self
                    .last
                    .clone()
                    .ok_or(Error::Stage("nothing was answered yet"))?;
                self.decide(answer, now_ms, &mut reply)?;
            }
            Action::Swap { question, choices } => {
                // Signed for what the person saw, delivered after the agent moved on.
                let device = self.phone.clone();
                let mut answer = self.compose(
                    &device,
                    Level::Unlocked,
                    question,
                    choices,
                    None,
                    dice,
                    now_ms,
                );
                answer.signature = device.sign(Level::Unlocked, &answer.signed_bytes())?;
                self.desk.close(&question, Closed::AnsweredAtTerminal);
                self.note(
                    &mut reply,
                    now_ms,
                    Event::Resolved {
                        question,
                        by: EndedBy::Terminal,
                        reason: Closed::AnsweredAtTerminal,
                    },
                );
                let same = json!({"tool_name":"Bash","cwd":"/home/sh1/yebisu","tool_input":{"command":"git push --force origin main","description":"差し替わった別のコマンド"}});
                self.ask(&same, dice, now_ms, &mut reply)?;
                self.decide(answer, now_ms, &mut reply)?;
            }
            Action::Stranger { question, choices } => {
                let device = self.stranger.clone();
                let mut answer = self.compose(
                    &device,
                    Level::Unlocked,
                    question,
                    choices,
                    None,
                    dice,
                    now_ms,
                );
                answer.signature = device.sign(Level::Unlocked, &answer.signed_bytes())?;
                self.decide(answer, now_ms, &mut reply)?;
            }
            Action::ForgeLevel { question, choices } => {
                let device = self.phone.clone();
                let mut answer = self.compose(
                    &device,
                    Level::Presence,
                    question,
                    choices,
                    None,
                    dice,
                    now_ms,
                );
                answer.signature = device.sign(Level::Unlocked, &answer.signed_bytes())?;
                self.decide(answer, now_ms, &mut reply)?;
            }
            Action::Storm { steps } => {
                reply.tally = Some(storm::run(
                    dice.bytes(),
                    steps.min(5_000),
                    &[&self.phone, &self.watch],
                    &self.stranger,
                )?);
            }
        }
        Ok(reply)
    }

    fn ask(
        &mut self,
        payload: &Value,
        dice: &mut Dice,
        now_ms: u64,
        reply: &mut Reply,
    ) -> Result<()> {
        if let Some(earlier) = self.open.take() {
            let question = earlier.card.question;
            if self.desk.close(&question, Closed::AnsweredAtTerminal) {
                self.note(
                    reply,
                    now_ms,
                    Event::Resolved {
                        question,
                        by: EndedBy::Terminal,
                        reason: Closed::AnsweredAtTerminal,
                    },
                );
            }
        }
        let mut hook = json!({"session_id":"page","hook_event_name":"PermissionRequest","permission_mode":"default"});
        if let (Some(hook), Some(payload)) = (hook.as_object_mut(), payload.as_object()) {
            hook.extend(payload.clone());
        }
        let payload = claude::Payload::parse(hook.to_string().as_bytes())?;
        let prepared = claude::prepare(&payload, &Policy::default())?;
        let evidence = prepared.ask.evidence.clone();
        let card = prepared.ask.into_card(Stamp {
            question: QuestionId::from_bytes(dice.bytes()),
            host: self.host,
            host_name: &self.name,
            asked_ms: now_ms,
            expires_ms: now_ms + LIFETIME_MS,
        })?;
        self.desk.open(card.clone(), now_ms + LIFETIME_MS)?;
        self.note(
            reply,
            now_ms,
            Event::Wait {
                question: card.question,
                host: self.host,
                agent: card.agent.clone(),
                source: "claude_hook".into(),
                kind: card.kind.name().into(),
                answerable: true,
                seen_ms: now_ms,
                expires_ms: card.expires_ms,
                held_ms: 0,
            },
        );
        // Through the seal and back, so the page shows what a device can open.
        let json = serde_json::to_vec(&card)?;
        let sealed = seal::seal(
            &self.phone.seal.public_key(),
            &json,
            seal::ALERT,
            &dice.bytes(),
        )?;
        let shown = Card::from_json(&seal::open(&self.phone.seal, &sealed, seal::ALERT)?)?;
        reply.sealed_bytes = Some(URL_SAFE_NO_PAD.encode(&sealed).len());
        reply.card = Some(shown);
        reply.evidence = Some(evidence);
        self.open = Some(Asked {
            card,
            responder: prepared.responder,
        });
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "the fields of one envelope")]
    fn compose(
        &self,
        device: &Device,
        level: Level,
        question: QuestionId,
        choices: Vec<String>,
        text: Option<String>,
        dice: &mut Dice,
        now_ms: u64,
    ) -> Answer {
        // A device signs the digest of the card it holds; for an old question
        // the page no longer has one, and any value must be refused.
        let digest = self
            .open
            .as_ref()
            .filter(|asked| asked.card.question == question)
            .map_or(yebisu_bell_core::id::Digest::from_bytes([0; 32]), |asked| {
                asked.card.digest
            });
        Answer {
            v: 1,
            device: device.id,
            level,
            question,
            host: self.host,
            digest,
            answers: if text.is_some() {
                Vec::new()
            } else {
                vec![PartAnswer {
                    choices,
                    text: None,
                }]
            },
            reply: text,
            request: RequestId::from_bytes(dice.bytes()),
            sent_ms: now_ms,
            surface: "notice".into(),
            signature: String::new(),
        }
    }

    fn decide(&mut self, answer: Answer, now_ms: u64, reply: &mut Reply) -> Result<()> {
        let keys = [&self.phone, &self.watch]
            .into_iter()
            .find(|device| device.id == answer.device)
            .map(Device::keys);
        let (question, device, request) = (answer.question, answer.device, answer.request);
        let content = RequestContent::of(&answer);
        self.note(
            reply,
            now_ms,
            Event::AnswerReceived {
                question,
                device,
                request,
                level: answer.level,
                surface: answer.surface.clone(),
                sent_ms: answer.sent_ms,
            },
        );
        let outcome = match self.desk.decide(&answer, keys.as_ref(), now_ms) {
            Decision::Final(outcome) => outcome,
            Decision::InProgress => {
                return Err(Error::Stage(
                    "nothing is handed over in the background here",
                ));
            }
            Decision::Commit(commit) => {
                self.note(
                    reply,
                    now_ms,
                    Event::Committed {
                        question,
                        device,
                        request,
                        content: content.0.clone(),
                    },
                );
                let asked = self
                    .open
                    .take()
                    .ok_or(Error::Stage("the question has no agent"))?;
                let end = match asked.responder.respond(&commit) {
                    Ok(stdout) => {
                        reply.stdout = Some(stdout);
                        HandOver::Applied
                    }
                    Err(_) => HandOver::Unknown,
                };
                self.note(
                    reply,
                    now_ms,
                    Event::HandedOver {
                        question,
                        request,
                        result: Handed::from(end),
                    },
                );
                self.last = Some(answer);
                self.desk.settle(&question, end).unwrap_or(Outcome::Unknown)
            }
        };
        self.note(
            reply,
            now_ms,
            Event::AnswerDecided {
                question,
                device,
                request,
                content: content.0,
                outcome,
            },
        );
        if outcome == Outcome::Applied && reply.stdout.is_some() {
            self.note(
                reply,
                now_ms,
                Event::Resolved {
                    question,
                    by: EndedBy::Device,
                    reason: Closed::Answered,
                },
            );
        }
        reply.outcome = Some(outcome);
        Ok(())
    }
}

/// The hash of an answer's signed bytes, as the record writes it.
struct RequestContent(String);

impl RequestContent {
    fn of(answer: &Answer) -> Self {
        Self(yebisu_bell_core::id::Digest::from_bytes(sha256(&answer.signed_bytes())).to_string())
    }
}
