//! The one owner of all questions. It handles one message after the other, so
//! no two answers can meet.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell_trial::Result;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::answer::Answer;
use yebisu_bell_trial::wire::card::Card;
use yebisu_bell_trial::wire::frame::{hex, sha256};
use yebisu_bell_trial::wire::keys::random;

use crate::answers::{is_authorised, is_well_formed, misfit, output};
use crate::cards::{Frame, card};
use crate::devices::Devices;
use crate::mutant::Mutant;
use crate::push::Pusher;
use crate::record::Record;

/// The line to one waiting hook process.
pub struct Link {
    /// What the hook has to print; dropped without a value to release it.
    pub decision: oneshot::Sender<String>,
    /// True once the hook has printed it.
    pub printed: oneshot::Receiver<bool>,
}

pub enum Message {
    Ask {
        event: Value,
        link: Link,
        id: oneshot::Sender<String>,
    },
    /// The hook process has gone.
    Gone(String),
    /// Another hook event of a session.
    Event(Value),
    Answer {
        body: Vec<u8>,
        verdict: oneshot::Sender<Value>,
    },
    State(oneshot::Sender<Vec<Card>>),
    Evidence(String, oneshot::Sender<Option<(Card, String)>>),
    Stop(oneshot::Sender<()>),
}

struct Question {
    card: Card,
    evidence: String,
    session: String,
    tool: String,
    input: Value,
    asked: Instant,
    /// `None` while open.
    closed: Option<&'static str>,
    link: Option<Link>,
    /// Allowed from a device; the report of the finished tool is due.
    runs: bool,
}

pub struct Origin {
    pub host: [u8; 32],
    pub name: String,
    pub lifetime: Duration,
    pub record: Arc<Record>,
    pub devices: Arc<Devices>,
    pub pusher: Arc<Pusher>,
    pub mutant: Mutant,
    questions: BTreeMap<String, Question>,
    requests: BTreeMap<String, Value>,
}

impl Origin {
    pub fn new(
        host: [u8; 32],
        name: String,
        lifetime: Duration,
        record: Arc<Record>,
        devices: Arc<Devices>,
        pusher: Arc<Pusher>,
        mutant: Mutant,
    ) -> Self {
        Self {
            host,
            name,
            lifetime,
            record,
            devices,
            pusher,
            mutant,
            questions: BTreeMap::new(),
            requests: BTreeMap::new(),
        }
    }

    pub async fn run(mut self, mut inbox: mpsc::Receiver<Message>) -> Result<()> {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                message = inbox.recv() => match message {
                    None => return Ok(()),
                    Some(Message::Stop(done)) => {
                        self.expire(true).await?;
                        self.record.write("stop", json!({}))?;
                        // Whoever asked may have gone; the record is complete.
                        let _ = done.send(());
                        return Ok(());
                    }
                    Some(message) => self.handle(message).await?,
                },
                _ = tick.tick() => self.expire(false).await?,
            }
        }
    }

    async fn handle(&mut self, message: Message) -> Result<()> {
        match message {
            Message::Ask { event, link, id } => {
                let question = self.ask(event, link).await?;
                let _ = id.send(question);
            }
            Message::Gone(id) => {
                self.close(&id, "answered_at_terminal", "agent_gone")
                    .await?;
            }
            Message::Event(event) => self.event(&event).await?,
            Message::Answer { body, verdict } => {
                let _ = verdict.send(self.answer(&body).await?);
            }
            Message::State(reply) => {
                let open = self.questions.values().filter(|q| q.closed.is_none());
                let _ = reply.send(open.map(|q| q.card.clone()).collect());
            }
            Message::Evidence(id, reply) => {
                let found = self.questions.get(&id);
                let _ = reply.send(found.map(|q| (q.card.clone(), q.evidence.clone())));
            }
            Message::Stop(_) => {}
        }
        Ok(())
    }

    async fn ask(&mut self, event: Value, link: Link) -> Result<String> {
        let input = event["tool_input"].clone();
        let id = if self.mutant.is("derives-the-question") {
            hex(&sha256(input.to_string().as_bytes())[..16])
        } else {
            hex(&random::<16>()?)
        };
        let now = unix_ms();
        let lifetime = u64::try_from(self.lifetime.as_millis()).unwrap_or(u64::MAX);
        let host = hex(&self.host);
        let frame = Frame {
            question: id.clone(),
            host: &host,
            host_name: &self.name,
            asked_ms: now,
            expires_ms: now.saturating_add(lifetime),
        };
        let (card, evidence) = card(&event, frame, self.mutant);
        let mut line = json!({ "question": id, "source": "hook", "detected_ms": now });
        if self.mutant.is("records-the-text") {
            line["title"] = json!(card.body);
        }
        if self.mutant.is("logs-the-text") {
            eprintln!("asked: {}", card.body);
        }
        self.record.write("wait", line)?;
        self.pusher.tell("ask", &card, None, self.open()).await;
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        self.questions.insert(
            id.clone(),
            Question {
                card,
                evidence,
                session: text("session_id"),
                tool: text("tool_name"),
                input,
                asked: Instant::now(),
                closed: None,
                link: Some(link),
                runs: false,
            },
        );
        Ok(id)
    }

    fn open(&self) -> usize {
        self.questions
            .values()
            .filter(|q| q.closed.is_none())
            .count()
    }

    /// Ends a question that no answer ended.
    async fn close(&mut self, id: &str, reason: &'static str, by: &str) -> Result<()> {
        let Some(question) = self.questions.get_mut(id) else {
            return Ok(());
        };
        if question.closed.is_some() || self.mutant.is("ignores-the-terminal") && by != "expiry" {
            return Ok(());
        }
        question.closed = Some(reason);
        if !self.mutant.is("holds-hooks") {
            // Dropping the line releases the hook without a decision.
            question.link = None;
        }
        let card = question.card.clone();
        self.record
            .write("resolved", json!({ "question": id, "by": by }))?;
        self.gone(&card, reason).await;
        Ok(())
    }

    async fn gone(&self, card: &Card, reason: &str) {
        if !self.mutant.is("never-gone") {
            self.pusher
                .tell("gone", card, Some(reason), self.open())
                .await;
        }
    }

    async fn expire(&mut self, all: bool) -> Result<()> {
        if self.mutant.is("never-expires") {
            return Ok(());
        }
        let over: Vec<String> = self
            .questions
            .iter()
            .filter(|(_, q)| q.closed.is_none() && (all || q.asked.elapsed() >= self.lifetime))
            .map(|(id, _)| id.clone())
            .collect();
        for id in over {
            self.close(&id, "expired", "expiry").await?;
        }
        Ok(())
    }

    /// Signs that a session went on: its open questions were answered at the
    /// terminal, and an answered one is working again.
    async fn event(&mut self, event: &Value) -> Result<()> {
        let session = event["session_id"].as_str().unwrap_or_default();
        let name = event["hook_event_name"].as_str().unwrap_or_default();
        let same = |q: &Question| {
            q.session == session
                && (name != "PostToolUse"
                    || (event["tool_name"] == q.tool.as_str() && event["tool_input"] == q.input))
        };
        let resumed: Vec<String> = self
            .questions
            .iter()
            .filter(|(_, q)| same(q) && q.runs && name == "PostToolUse")
            .map(|(id, _)| id.clone())
            .collect();
        // One report belongs to one tool call. With an answered call waiting
        // for its report, it says nothing about an open one of the same text.
        let explained = !resumed.is_empty() && !self.mutant.is("confuses-reports");
        for id in resumed.into_iter().take(1) {
            if let Some(question) = self.questions.get_mut(&id) {
                question.runs = false;
            }
            self.record.write("resumed", json!({ "question": id }))?;
        }
        if explained {
            return Ok(());
        }
        let ended: Vec<String> = self
            .questions
            .iter()
            .filter(|(_, q)| same(q) && q.closed.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ended {
            self.close(&id, "answered_at_terminal", "terminal").await?;
        }
        Ok(())
    }

    async fn answer(&mut self, body: &[u8]) -> Result<Value> {
        let parsed = serde_json::from_slice::<Answer>(body).ok();
        let trusting = self.mutant.is("accepts-malformed");
        let Some(answer) = parsed.filter(|answer| trusting || is_well_formed(answer)) else {
            return Ok(json!({ "v": 1, "result": "malformed", "now_ms": unix_ms() }));
        };
        let ids = json!({
            "device": answer.device, "question": answer.question, "request": answer.request,
        });
        let (result, detail) = self.decide(&answer, &ids).await?;
        // A request of a stranger must not use up a device's request number.
        let keep = result != "unauthorized" || self.mutant.is("remembers-refusals");
        let verdict = match self.requests.get(&answer.request) {
            Some(known) if result == "(recorded)" => known.clone(),
            _ => json!({
                "v": 1, "request": answer.request, "question": answer.question,
                "result": result, "detail": detail, "now_ms": unix_ms(),
            }),
        };
        if keep {
            self.requests
                .insert(answer.request.clone(), verdict.clone());
        }
        if result != "(recorded)" {
            let mut line = ids;
            line["result"] = json!(result);
            line["detail"] = json!(detail);
            self.record.write("answer_decided", line)?;
        }
        Ok(verdict)
    }

    /// Steps 2 to 8.
    async fn decide(
        &mut self,
        answer: &Answer,
        ids: &Value,
    ) -> Result<(&'static str, Option<&'static str>)> {
        let mutant = self.mutant;
        let known = self.requests.contains_key(&answer.request) && !mutant.is("forgets-requests");
        if known && mutant.is("remembers-refusals") {
            return Ok(("(recorded)", None));
        }
        let device = self.devices.get(&answer.device);
        if !is_authorised(answer, device.as_ref(), mutant) {
            self.record.write("answer_received", ids.clone())?;
            return Ok(("unauthorized", None));
        }
        if known {
            return Ok(("(recorded)", None));
        }
        self.record.write("answer_received", ids.clone())?;
        if answer.host != hex(&self.host) {
            return Ok(("host_unreachable", None));
        }
        if mutant.is("trusts-the-clock") && answer.sent_ms + 60_000 < unix_ms() {
            return Ok(("closed", Some("expired")));
        }
        let mut id = answer.question.clone();
        match self.questions.get(&id).map(|question| question.closed) {
            None => return Ok(("closed", Some("unknown_question"))),
            Some(None) => {}
            Some(Some(reason)) => {
                // The fault this whole design exists to prevent: an old answer
                // goes to whatever the agent asks now.
                let session = &self.questions[&id].session;
                let next = self
                    .questions
                    .iter()
                    .find(|(_, q)| q.closed.is_none() && q.session == *session);
                match next {
                    Some((next, _)) if mutant.is("accepts-stale") => id = next.clone(),
                    _ if mutant.is("both-win") && reason == "answered" => {
                        return Ok(("applied", None));
                    }
                    _ => return Ok(("closed", Some(reason))),
                }
            }
        }
        if mutant.is("wrong-agent") {
            let other = self
                .questions
                .iter()
                .find(|(other, q)| q.closed.is_none() && **other != id);
            if let Some((other, _)) = other {
                id = other.clone();
            }
        }
        let Some(question) = self.questions.get_mut(&id) else {
            return Ok(("closed", Some("unknown_question")));
        };
        let lenient =
            mutant.is("ignores-digest") || mutant.is("accepts-stale") || mutant.is("wrong-agent");
        if answer.digest != question.card.digest && !lenient {
            return Ok(("changed", None));
        }
        if let Some(refusal) = misfit(&question.card, answer, mutant) {
            return Ok((refusal, None));
        }
        let text = output(
            &question.tool,
            &question.input,
            &question.card,
            answer,
            mutant,
        );
        let link = question.link.take();
        question.closed = Some("answered");
        // A denied tool never runs, so no report of it will come.
        let allows = text.contains("\"behavior\":\"allow\"");
        let card = question.card.clone();
        let result = self.hand_over(&id, link, text).await?;
        if let Some(question) = self.questions.get_mut(&id) {
            question.runs = allows && result == "applied";
            if result == "lost" {
                question.closed = Some("answered_at_terminal");
            }
        }
        let by = if result == "lost" {
            "agent_gone"
        } else {
            "device"
        };
        let by = if mutant.is("wrong-cause") {
            "terminal"
        } else {
            by
        };
        self.record
            .write("resolved", json!({ "question": id, "by": by }))?;
        self.gone(&card, "answered").await;
        Ok((result, None))
    }

    async fn hand_over(
        &mut self,
        id: &str,
        link: Option<Link>,
        text: String,
    ) -> Result<&'static str> {
        let line = json!({ "question": id });
        let late = self.mutant.is("commits-late");
        if !late {
            self.record.write("committed", line.clone())?;
        }
        let handed = link.and_then(|link| link.decision.send(text).ok().map(|()| link.printed));
        let result = match handed {
            None => "lost",
            Some(printed) => {
                let printed = tokio::time::timeout(Duration::from_secs(1), printed).await;
                if matches!(printed, Ok(Ok(true))) {
                    "applied"
                } else {
                    "unknown"
                }
            }
        };
        if late {
            tokio::time::sleep(Duration::from_millis(200)).await;
            self.record.write("committed", line.clone())?;
        }
        let result = if self.mutant.is("claims-applied") {
            "applied"
        } else {
            result
        };
        self.record.write(result, line)?;
        Ok(result)
    }
}
