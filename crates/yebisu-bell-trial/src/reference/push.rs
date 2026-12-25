//! Sends sealed pushes, one worker per device so that one slow device cannot
//! hold up another and the order per device stays.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use yebisu_bell_trial::Result;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::card::Card;
use yebisu_bell_trial::wire::frame::hex;
use yebisu_bell_trial::wire::keys::random;

use crate::devices::{Device, Devices};
use crate::mutant::Mutant;
use crate::record::Record;

mod request;

pub use request::Access;
use request::{Sender, request};

const WAITING: usize = 64;
const ATTEMPTS: u32 = 3;

#[derive(Clone)]
struct Job {
    kind: &'static str,
    card: Card,
    result: Option<String>,
    open: usize,
}

pub struct Pusher {
    shared: Arc<Shared>,
    workers: Mutex<BTreeMap<String, mpsc::Sender<Job>>>,
}

struct Shared {
    sender: Sender,
    devices: Arc<Devices>,
    record: Arc<Record>,
    mutant: Mutant,
}

/// What came back for one attempt, in the record's words.
struct Answer {
    status: &'static str,
    reason: Option<String>,
}

impl Answer {
    fn new(status: &'static str, reason: &str) -> Self {
        Self {
            status,
            reason: (!reason.is_empty()).then(|| reason.to_owned()),
        }
    }

    fn of_apple(status: u16, reason: &str) -> Self {
        let word = match status {
            200 => "accepted",
            410 => "gone",
            429 => "limited",
            _ => "rejected",
        };
        let reason = match (status, reason) {
            (200, _) => String::new(),
            (status, "") => format!("http{status}"),
            (_, reason) => reason.to_owned(),
        };
        Self::new(word, &reason)
    }
}

impl Pusher {
    pub fn new(access: Access, devices: Arc<Devices>, record: Arc<Record>, mutant: Mutant) -> Self {
        Self {
            shared: Arc::new(Shared {
                sender: Sender::new(access, mutant),
                devices,
                record,
                mutant,
            }),
            workers: Mutex::default(),
        }
    }

    pub async fn tell(&self, kind: &'static str, card: &Card, result: Option<&str>, open: usize) {
        for device in self.shared.devices.listening() {
            let job = Job {
                kind,
                card: card.clone(),
                result: result.map(str::to_owned),
                open,
            };
            let queue = self.queue(&device.id);
            // The worker ends only with the program.
            let _ = queue.send(job).await;
        }
    }

    fn queue(&self, device: &str) -> mpsc::Sender<Job> {
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        workers
            .entry(device.to_owned())
            .or_insert_with(|| {
                let (sender, inbox) = mpsc::channel(WAITING);
                tokio::spawn(work(self.shared.clone(), device.to_owned(), inbox));
                sender
            })
            .clone()
    }
}

async fn work(shared: Arc<Shared>, device: String, mut inbox: mpsc::Receiver<Job>) {
    // Later than any number an earlier start of the program can have used.
    let mut seq = if shared.mutant.is("restarts-seq") {
        0
    } else {
        unix_ms()
    };
    // Questions that this device may show.
    let mut told: BTreeSet<String> = BTreeSet::new();
    while let Some(job) = inbox.recv().await {
        if !shared.mutant.is("repeats-seq") {
            seq += 1;
        }
        let question = job.card.question.clone();
        if job.kind == "gone" && !told.contains(&question) {
            continue;
        }
        match push(&shared, &device, &job, seq).await {
            Ok(true) => {
                told.insert(question);
            }
            Ok(false) => {}
            Err(error) => eprintln!("push failed: {error}"),
        }
    }
}

impl Shared {
    fn sent(&self, push: &str, job: &Job, device: &str, attempt: u32) -> Result<()> {
        let line = json!({
            "push": push, "purpose": job.kind, "question": job.card.question,
            "device": device, "attempt": attempt,
        });
        self.record.write("push_sent", line)
    }

    fn answered(
        &self,
        push: &str,
        device: &str,
        attempt: u32,
        answer: &Answer,
        took: Duration,
    ) -> Result<()> {
        let line = json!({
            "push": push, "device": device, "attempt": attempt, "status": answer.status,
            "reason": answer.reason, "took_ms": u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
        });
        self.record.write("push_result", line)
    }

    /// A push that cannot leave is in the record all the same.
    fn unsent(&self, push: &str, job: &Job, device: &Device) -> Result<()> {
        if job.kind != "ask" || self.mutant.is("hides-deaf-devices") {
            return Ok(());
        }
        let reason = if device.token_was_lost {
            "token_gone"
        } else if device.kind == "watch" {
            return Ok(());
        } else {
            "no_token"
        };
        self.sent(push, job, &device.id, 0)?;
        let answer = Answer::new("gone", reason);
        self.answered(push, &device.id, 0, &answer, Duration::ZERO)
    }
}

/// Returns whether the push may have arrived.
async fn push(shared: &Shared, id: &str, job: &Job, seq: u64) -> Result<bool> {
    let number: [u8; 16] = random()?;
    let name = hex(&number);
    if shared.mutant.is("invents-a-push") && job.kind == "gone" {
        let invented = hex(&random::<16>()?);
        shared.sent(&invented, job, id, 1)?;
        let answer = Answer::new("accepted", "");
        shared.answered(&invented, id, 1, &answer, Duration::ZERO)?;
    }
    let mut pause = Duration::from_millis(100);
    let mut maybe = false;
    for attempt in 1..=ATTEMPTS {
        // Looked up for every attempt: the device may be revoked or have a new
        // token by now.
        let Some(device) = shared.devices.listening().into_iter().find(|d| d.id == id) else {
            return Ok(maybe);
        };
        let Some(token) = device.token.clone() else {
            if attempt == 1 {
                shared.unsent(&name, job, &device)?;
            }
            return Ok(maybe);
        };
        shared.sent(&name, job, id, attempt)?;
        let request = request(&shared.sender, &token, &device.seal, job, seq, &number)?;
        let begin = Instant::now();
        let answer = shared.sender.exchange(request).await;
        let took = begin.elapsed();
        let (status, said) = match &answer {
            Ok((status, reason)) => (*status, Answer::of_apple(*status, reason)),
            Err(_) => (0, Answer::new("unreachable", "closed")),
        };
        shared.answered(&name, id, attempt, &said, took)?;
        maybe |= matches!(status, 0 | 200);
        match status {
            200 => return Ok(true),
            410 => {
                shared.devices.drop_token(id, &token)?;
                return Ok(maybe);
            }
            403 if said.reason.as_deref() == Some("ExpiredProviderToken") => {
                shared.sender.forget_token();
            }
            0 | 429 | 500..=599 if !shared.mutant.is("never-retries") => {
                tokio::time::sleep(pause).await;
                pause *= 2;
            }
            _ => return Ok(maybe),
        }
    }
    Ok(maybe)
}

/// The text before the seal is put on it.
fn plain(job: &Job, seq: u64, push: &str, brief: bool) -> Value {
    let ask = job.kind == "ask";
    let mut plain = json!({
        "v": 1, "push": push, "seq": seq, "type": job.kind,
        "card": (ask && !brief).then_some(&job.card), "question": job.card.question,
        "result": job.result, "open": job.open, "now_ms": unix_ms(),
    });
    if brief || !ask {
        let card = &job.card;
        let mut body: String = card
            .parts
            .iter()
            .map(|part| format!("【{}】{}\n", part.header, part.text))
            .collect();
        body.push_str(&card.body);
        let short: String = body.chars().take(400).collect();
        let more = if short.len() < body.len() { "…" } else { "" };
        plain["brief"] = json!({
            "title": card.title, "body": format!("{short}{more}"),
            "host_name": card.host_name, "agent": card.agent, "place": card.place,
        });
    }
    plain
}
