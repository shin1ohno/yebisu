//! What the planner needs around it: readable payloads instead of sealed ones,
//! a record in memory, devices, questions, and a phone that keeps what it gets.

use crate::apns_support::{Apple, Seen, eventually, quick, sender_to, token};
use p256::ecdsa::SigningKey;
use serde_json::json;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;
use yebisu_bell::{
    Error, Result,
    apns::{Host, Priority, Push, PushType, Timing},
    clock::{SharedClock, SystemClock},
    push::{
        self, ActivityStep, ActivityView, Addressed, Fleet, LiveActivity, Pace, PushBodies,
        PushDevice, PushNews, PushRecord, Pushes, Running,
    },
};
use yebisu_bell_core::{
    card::{Card, Draft, Kind, Reply},
    desk::Closed,
    fleet::{Agent, AgentState, Host as Computer},
    id::{DeviceId, Epoch, EvidenceHash, HostId, PushId, QuestionId},
    record::{Event, PushPurpose, PushStatus},
    trust::PublicKey,
};

/// The title that must never show up outside a payload.
pub const SECRET_TITLE: &str = "rm -rf secret-project";

/// Stands in for `yebisu_bell_core::notice`: the same fields, in the open.
#[derive(Clone, Default)]
pub struct OpenBodies {
    /// Questions whose payload cannot be made.
    pub broken: Vec<QuestionId>,
}

impl PushBodies for OpenBodies {
    fn ask(&self, to: &Addressed<'_>, card: &Card, loud: bool) -> Result<Push> {
        if self.broken.contains(&card.question) {
            return Err(Error::Unsupported("test"));
        }
        let kind = if loud { "ask" } else { "ask_again" };
        Ok(alert(to, kind, card, &card.title))
    }

    fn gone(&self, to: &Addressed<'_>, card: &Card, reason: Closed) -> Result<Push> {
        let reason = serde_json::to_string(&reason).unwrap();
        Ok(alert(to, "gone", card, &reason))
    }

    fn farewell(&self, to: &Addressed<'_>, question: QuestionId, expires_ms: u64) -> Result<Push> {
        let body = json!({
            "type": "farewell", "seq": to.seq, "push": to.push, "question": question,
            "open": to.open,
        });
        Ok(Push {
            id: to.push,
            body: serde_json::to_vec(&body).unwrap(),
            push_type: PushType::Alert,
            priority: Priority::Now,
            collapse_id: Some(question.to_string()),
            expires_s: expires_ms / 1_000,
        })
    }

    fn activity(
        &self,
        to: &Addressed<'_>,
        step: ActivityStep,
        view: &ActivityView,
        urgent: bool,
    ) -> Result<Push> {
        let body = json!({
            "type": format!("{step:?}").to_lowercase(),
            "seq": to.seq,
            "question": view.card.as_ref().map(|card| card.question),
            "open": view.open,
            "working": view.fleet.total().working,
        });
        Ok(Push {
            id: to.push,
            body: serde_json::to_vec(&body).unwrap(),
            push_type: PushType::LiveActivity,
            priority: if urgent {
                Priority::Now
            } else {
                Priority::WhenConvenient
            },
            collapse_id: None,
            expires_s: to.now_ms / 1_000 + 900,
        })
    }
}

fn alert(to: &Addressed<'_>, kind: &str, card: &Card, text: &str) -> Push {
    let body = json!({
        "type": kind, "seq": to.seq, "push": to.push, "question": card.question,
        "open": to.open, "now_ms": to.now_ms, "text": text,
        "seal": to.seal.encoded(),
    });
    Push {
        id: to.push,
        body: serde_json::to_vec(&body).unwrap(),
        push_type: PushType::Alert,
        priority: Priority::Now,
        collapse_id: Some(card.question.to_string()),
        expires_s: card.expires_ms / 1_000,
    }
}

#[derive(Clone, Default)]
pub struct Memory {
    lines: Arc<Mutex<Vec<Event>>>,
    /// What one line costs, like a disk.
    pub cost: Duration,
}

impl PushRecord for Memory {
    async fn write(&self, event: Event) {
        if !self.cost.is_zero() {
            tokio::time::sleep(self.cost).await;
        }
        self.lines.lock().unwrap().push(event);
    }
}

/// One attempt, or one push that never left, put together from its two lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub push: PushId,
    pub device: DeviceId,
    pub purpose: PushPurpose,
    pub question: Option<QuestionId>,
    pub attempt: u8,
    pub status: PushStatus,
    pub reason: Option<String>,
}

pub fn statuses(attempts: &[Attempt]) -> Vec<(u8, PushStatus)> {
    attempts
        .iter()
        .map(|attempt| (attempt.attempt, attempt.status))
        .collect()
}

impl Memory {
    pub fn lines(&self) -> Vec<Event> {
        self.lines.lock().unwrap().clone()
    }

    /// Fails when a result has no `push_sent` before it.
    pub fn attempts(&self) -> Vec<Attempt> {
        let mut sent = HashMap::new();
        let mut attempts = Vec::new();
        for line in self.lines() {
            match line {
                Event::PushSent {
                    push,
                    purpose,
                    question,
                    device,
                    attempt,
                } => {
                    let new = sent.insert((push, attempt), (purpose, question, device));
                    assert_eq!(new, None, "one line for one attempt");
                }
                Event::PushResult {
                    push,
                    device,
                    attempt,
                    status,
                    reason,
                    ..
                } => {
                    let (purpose, question, to) = sent[&(push, attempt)];
                    assert_eq!(to, device);
                    attempts.push(Attempt {
                        push,
                        device,
                        purpose,
                        question,
                        attempt,
                        status,
                        reason,
                    });
                }
                other => panic!("the planner wrote {other:?}"),
            }
        }
        attempts
    }

    pub fn about(&self, question: QuestionId) -> Vec<Attempt> {
        self.attempts()
            .into_iter()
            .filter(|attempt| attempt.question == Some(question))
            .filter(|attempt| attempt.purpose != PushPurpose::Activity)
            .collect()
    }

    pub async fn until(&self, enough: impl Fn(&[Attempt]) -> bool) -> Vec<Attempt> {
        let mut known = usize::MAX;
        eventually(|| {
            // Put together only when there is something new.
            let lines = self.lines.lock().unwrap().len();
            if std::mem::replace(&mut known, lines) == lines {
                return None;
            }
            let attempts = self.attempts();
            enough(&attempts).then_some(attempts)
        })
        .await
    }
}

pub fn question(number: u16) -> QuestionId {
    let mut bytes = [9; 16];
    bytes[..2].copy_from_slice(&number.to_be_bytes());
    QuestionId::from_bytes(bytes)
}

pub fn card(number: u16) -> Arc<Card> {
    let now_ms = SystemClock::shared().wall_ms();
    let draft = Draft {
        question: question(number),
        host: HostId::from_bytes([1; 32]),
        host_name: "host".to_owned(),
        agent: "claude".to_owned(),
        place: "place".to_owned(),
        kind: Kind::Text,
        title: SECRET_TITLE.to_owned(),
        body: "body".to_owned(),
        parts: Vec::new(),
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes([0; 32]),
        asked_ms: now_ms,
        expires_ms: now_ms + 24 * 60 * 60 * 1_000,
    };
    Arc::new(draft.finish().unwrap())
}

/// Device `number` has the tokens `number`, `number + 0x10` and `number + 0x20`,
/// but only the alert token until a test says otherwise.
pub fn device(number: u8) -> PushDevice {
    let key = SigningKey::from_slice(&[number; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    PushDevice {
        device: DeviceId::from_bytes([number; 16]),
        environment: Host::Production,
        seal: PublicKey::from_point(point.as_bytes()).unwrap(),
        alert: Some(token(number)),
        activity_start: None,
        activity: None,
        registered_ms: 1,
    }
}

pub fn running(number: u8, since_ms: u64) -> Option<LiveActivity> {
    Some(LiveActivity {
        token: token(number + 0x20),
        since_ms,
    })
}

pub fn fleet(working: u32) -> Fleet {
    let agent = |number: u32| Agent {
        id: number.to_string(),
        name: "claude".to_owned(),
        place: "place".to_owned(),
        state: AgentState::Working,
        since_ms: 0,
        questions: Vec::new(),
        terminal: true,
    };
    let computer = Computer {
        host: HostId::from_bytes([1; 32]),
        name: "host".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        reachable: true,
        agents: (0..working).map(agent).collect(),
    };
    Fleet::new(Arc::new(vec![computer]))
}

/// The real rhythm, a hundred times faster where a test would have to wait.
pub fn hurry() -> Pace {
    Pace {
        within: Duration::from_secs(5),
        pause: Duration::from_millis(5),
        again: vec![Duration::from_millis(300)],
        activity_every: Duration::from_millis(400),
        activity_settle: Duration::from_millis(20),
        activity_gap: Duration::from_millis(50),
        activity_refresh: Duration::from_secs(60),
        ..Pace::default()
    }
}

/// A planner with its surroundings.
pub struct Hub {
    pub pushes: Pushes,
    pub news: tokio::sync::mpsc::Receiver<PushNews>,
    pub task: tokio::task::JoinHandle<()>,
    pub record: Memory,
    pub devices: watch::Sender<Arc<Vec<PushDevice>>>,
}

pub struct Setup {
    pub devices: Vec<PushDevice>,
    pub pace: Pace,
    pub timing: Timing,
    pub record: Memory,
    pub bodies: OpenBodies,
    pub clock: SharedClock,
}

impl Setup {
    pub fn of(devices: Vec<PushDevice>) -> Self {
        Self {
            devices,
            pace: hurry(),
            timing: quick(),
            record: Memory::default(),
            bodies: OpenBodies::default(),
            clock: SystemClock::shared(),
        }
    }

    pub fn start(self, apple: &Apple) -> Hub {
        self.start_at(apple.address)
    }

    /// With something between the hub and Apple.
    pub fn start_at(self, address: SocketAddr) -> Hub {
        let (devices, list) = watch::channel(Arc::new(self.devices));
        let apns = Arc::new(sender_to(address, self.timing));
        let Running { pushes, news, task } = push::start(
            apns,
            self.record.clone(),
            self.bodies,
            self.clock,
            list,
            self.pace,
        );
        Hub {
            pushes,
            news,
            task,
            record: self.record,
            devices,
        }
    }
}

impl Hub {
    pub async fn ask(&self, number: u16) {
        self.pushes
            .asked(card(number), Duration::ZERO)
            .await
            .unwrap();
    }

    pub async fn close(&self, number: u16) {
        let reason = Closed::Answered;
        self.pushes.closed(question(number), reason).await.unwrap();
    }

    pub async fn next_news(&mut self) -> PushNews {
        tokio::time::timeout(Duration::from_secs(10), self.news.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

/// The notices a device shows after applying `pushes` in the given order, by
/// the contract's rule: an older `seq` about the same question is ignored.
pub fn shown(pushes: &[Seen]) -> HashMap<String, String> {
    let mut newest: HashMap<String, (u64, String)> = HashMap::new();
    for push in pushes {
        let seq = push.body["seq"].as_u64().unwrap();
        let known = newest.entry(push.text("question").to_owned()).or_default();
        if seq > known.0 {
            *known = (seq, push.text("type").to_owned());
        }
    }
    newest
        .into_iter()
        .map(|(question, (_, kind))| (question, kind))
        .collect()
}
