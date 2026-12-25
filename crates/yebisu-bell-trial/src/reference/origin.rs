//! The one owner of all questions. It handles one message after the other, so
//! no two answers can meet.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell_trial::Result;
use yebisu_bell_trial::book::unix_ms;
use yebisu_bell_trial::wire::card::Card;
use yebisu_bell_trial::wire::frame::{hex, sha256};
use yebisu_bell_trial::wire::keys::random;

use crate::cards::{Frame, card};
use crate::devices::Devices;
use crate::mutant::Mutant;
use crate::proof::{self, Seen};
use crate::push::Pusher;
use crate::record::Record;

mod decide;

pub use decide::Presses;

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
    State(oneshot::Sender<State>),
    Evidence(String, oneshot::Sender<Option<(Card, String)>>),
    Stop(oneshot::Sender<()>),
}

pub struct State {
    pub cards: Vec<Card>,
    pub agents: Vec<Value>,
}

struct Question {
    card: Card,
    evidence: String,
    session: String,
    tool: String,
    input: Value,
    suggestions: Value,
    transcript: PathBuf,
    /// The agent's number of the call, from the event before.
    call: String,
    asked: Instant,
    /// `None` while open.
    closed: Option<&'static str>,
    link: Option<Link>,
    /// Allowed from a device; the report of the finished tool is due.
    runs: bool,
    /// The request that was told `started`: who had allowed the call is not
    /// known before it has ended.
    unproven: Option<String>,
}

pub struct Settings {
    pub host: [u8; 32],
    pub name: String,
    pub lifetime: Duration,
    pub handover: Duration,
    pub high_risk: Vec<String>,
    pub mutant: Mutant,
}

pub struct Origin {
    settings: Settings,
    record: Arc<Record>,
    devices: Arc<Devices>,
    pusher: Arc<Pusher>,
    questions: BTreeMap<String, Question>,
    presses: Presses,
    /// Calls that were announced and not yet asked about.
    announced: Vec<Value>,
    /// Envelopes of strangers and broken ones, for `refused_unsigned`.
    refused: u64,
}

impl Origin {
    pub fn new(
        settings: Settings,
        presses: Presses,
        record: Arc<Record>,
        devices: Arc<Devices>,
        pusher: Arc<Pusher>,
    ) -> Self {
        Self {
            settings,
            record,
            devices,
            pusher,
            questions: BTreeMap::new(),
            presses,
            announced: Vec::new(),
            refused: 0,
        }
    }

    fn is(&self, name: &str) -> bool {
        self.settings.mutant.is(name)
    }

    pub async fn run(mut self, mut inbox: mpsc::Receiver<Message>) -> Result<()> {
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {
                message = inbox.recv() => match message {
                    None => return Ok(()),
                    Some(Message::Stop(done)) => {
                        self.stop().await?;
                        // Whoever asked may have gone; the record is complete.
                        let _ = done.send(());
                        return Ok(());
                    }
                    Some(message) => self.handle(message).await?,
                },
                _ = tick.tick() => {
                    self.expire().await?;
                    self.watch().await?;
                }
            }
        }
    }

    async fn stop(&mut self) -> Result<()> {
        for id in self.open_ones(|_| true) {
            self.close(&id, "withdrawn", "agent_gone").await?;
        }
        if self.refused > 0 {
            self.record
                .write("refused_unsigned", json!({ "count": self.refused }))?;
        }
        self.record.write("stop", json!({}))
    }

    async fn handle(&mut self, message: Message) -> Result<()> {
        match message {
            Message::Ask { event, link, id } => {
                let question = self.ask(event, link).await?;
                let _ = id.send(question);
            }
            Message::Gone(id) => {
                self.close(&id, "answered_at_terminal", "terminal").await?;
            }
            Message::Event(event) => self.event(event).await?,
            Message::Answer { body, verdict } => {
                let _ = verdict.send(self.answer(&body).await?);
            }
            Message::State(reply) => {
                let open = self.questions.values().filter(|q| q.closed.is_none());
                let _ = reply.send(State {
                    cards: open.map(|q| q.card.clone()).collect(),
                    agents: self.agents(),
                });
            }
            Message::Evidence(id, reply) => {
                let found = self.questions.get(&id).filter(|q| q.closed.is_none());
                let _ = reply.send(found.map(|q| (q.card.clone(), q.evidence.clone())));
            }
            Message::Stop(_) => {}
        }
        Ok(())
    }

    /// One agent per session that has ever asked.
    fn agents(&self) -> Vec<Value> {
        let mut agents: BTreeMap<&str, Value> = BTreeMap::new();
        for (id, question) in &self.questions {
            let agent = agents.entry(&question.session).or_insert_with(|| {
                json!({
                    "id": agent_of(&question.session), "name": "claude",
                    "place": question.card.place, "state": "working",
                    "since_ms": question.card.asked_ms, "questions": [], "terminal": true,
                })
            });
            if question.closed.is_none() {
                agent["state"] = json!("waiting");
                if let Some(questions) = agent["questions"].as_array_mut() {
                    questions.push(json!(id));
                }
            }
        }
        agents.into_values().collect()
    }

    async fn ask(&mut self, event: Value, link: Link) -> Result<String> {
        let input = event["tool_input"].clone();
        let id = if self.is("derives-the-question") {
            hex(&sha256(input.to_string().as_bytes())[..16])
        } else {
            hex(&random::<16>()?)
        };
        let now = unix_ms();
        let lifetime = u64::try_from(self.settings.lifetime.as_millis()).unwrap_or(u64::MAX);
        let host = hex(&self.settings.host);
        let frame = Frame {
            question: id.clone(),
            host: &host,
            host_name: &self.settings.name,
            high_risk: &self.settings.high_risk,
            asked_ms: now,
            expires_ms: now.saturating_add(lifetime),
        };
        let (card, evidence) = card(&event, frame, self.settings.mutant);
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        let mut line = json!({
            "question": id, "host": host, "agent": card.agent,
            "source": "claude_hook", "kind": card.kind, "answerable": true,
            "seen_ms": now, "expires_ms": card.expires_ms,
        });
        if self.is("forgets-when") {
            line["seen_ms"] = json!(now - 60_000);
        }
        if self.is("records-the-text") {
            line["title"] = json!(card.body);
        }
        if self.is("logs-the-text") {
            eprintln!("asked: {}", card.body);
        }
        self.record.write("wait", line)?;
        self.pusher.tell("ask", &card, None, self.open() + 1).await;
        let question = Question {
            card,
            evidence,
            session: text("session_id"),
            tool: text("tool_name"),
            suggestions: event["permission_suggestions"].clone(),
            transcript: text("transcript_path").into(),
            call: self.call_of(&event),
            input,
            asked: Instant::now(),
            closed: None,
            link: Some(link),
            runs: false,
            unproven: None,
        };
        self.questions.insert(id.clone(), question);
        Ok(id)
    }

    /// The number of the call that this question is about. The question itself
    /// does not carry it.
    fn call_of(&mut self, event: &Value) -> String {
        let is_it = |known: &Value| {
            ["session_id", "prompt_id", "tool_name", "tool_input"]
                .iter()
                .all(|name| known[name] == event[name])
        };
        let at = self.announced.iter().position(is_it);
        let known = at.map(|at| self.announced.remove(at)).unwrap_or_default();
        known["tool_use_id"].as_str().unwrap_or_default().to_owned()
    }

    fn open(&self) -> usize {
        self.open_ones(|_| true).len()
    }

    fn open_ones(&self, fits: impl Fn(&Question) -> bool) -> Vec<String> {
        self.questions
            .iter()
            .filter(|(_, question)| question.closed.is_none() && fits(question))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Ends a question that no answer ended.
    async fn close(&mut self, id: &str, reason: &'static str, by: &str) -> Result<()> {
        let is_deaf = self.is("ignores-the-terminal") && by == "terminal";
        let holds = self.is("holds-hooks");
        let Some(question) = self.questions.get_mut(id) else {
            return Ok(());
        };
        if question.closed.is_some() || is_deaf {
            return Ok(());
        }
        question.closed = Some(reason);
        if !holds {
            // Dropping the line releases the hook without a decision.
            question.link = None;
        }
        let card = question.card.clone();
        self.resolved(id, by, reason)?;
        self.gone(&card, reason).await;
        Ok(())
    }

    fn resolved(&self, id: &str, by: &str, reason: &str) -> Result<()> {
        let by = if self.is("wrong-cause") { "expiry" } else { by };
        let line = json!({ "question": id, "by": by, "reason": reason });
        self.record.write("resolved", line)
    }

    async fn gone(&self, card: &Card, reason: &str) {
        if !self.is("never-gone") {
            self.pusher
                .tell("gone", card, Some(reason), self.open())
                .await;
        }
    }

    async fn expire(&mut self) -> Result<()> {
        if self.is("never-expires") {
            return Ok(());
        }
        let lifetime = self.settings.lifetime;
        for id in self.open_ones(|question| question.asked.elapsed() >= lifetime) {
            self.close(&id, "expired", "expiry").await?;
        }
        Ok(())
    }

    /// Looks into the transcripts: the only sign of a call that was allowed at
    /// the terminal and goes on running.
    async fn watch(&mut self) -> Result<()> {
        if self.is("ignores-the-transcript") {
            return Ok(());
        }
        for id in self.open_ones(|question| !question.call.is_empty()) {
            let Some(question) = self.questions.get(&id) else {
                continue;
            };
            let seen = proof::look(&question.transcript, &question.call).await;
            if seen != Seen::Nothing {
                self.close(&id, "answered_at_terminal", "terminal").await?;
            }
        }
        Ok(())
    }

    async fn event(&mut self, event: Value) -> Result<()> {
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        let (session, call) = (text("session_id"), text("tool_use_id"));
        match text("hook_event_name").as_str() {
            "PreToolUse" => {
                self.announced.push(event);
                // Calls that never asked for permission.
                if self.announced.len() > 256 {
                    self.announced.remove(0);
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                self.finished(&event, &session, &call).await?;
            }
            "Stop" | "SubagentStop" | "Interrupt" => {
                for id in self.open_ones(|question| question.session == session) {
                    self.close(&id, "answered_at_terminal", "terminal").await?;
                }
            }
            "SessionEnd" => {
                for id in self.open_ones(|question| question.session == session) {
                    self.close(&id, "withdrawn", "agent_gone").await?;
                }
            }
            "UserPromptSubmit" if self.is("ends-with-a-prompt") => {
                for id in self.open_ones(|question| question.session == session) {
                    self.close(&id, "answered_at_terminal", "terminal").await?;
                }
            }
            // The dialog can still be open behind a new prompt.
            _ => {}
        }
        Ok(())
    }

    /// A report belongs to one call. It says nothing about another one of the
    /// same text that waits now.
    async fn finished(&mut self, event: &Value, session: &str, call: &str) -> Result<()> {
        let confuses = self.is("confuses-reports");
        let is_it = |question: &Question| {
            let is_twin = question.session == session
                && event["tool_name"] == question.tool.as_str()
                && event["tool_input"] == question.input;
            question.call == call || (confuses && is_twin)
        };
        let resumed: Vec<String> = self
            .questions
            .iter()
            .filter(|(_, question)| question.runs && question.call == call)
            .map(|(id, _)| id.clone())
            .collect();
        for id in self.open_ones(is_it) {
            self.close(&id, "answered_at_terminal", "terminal").await?;
        }
        for id in resumed {
            if let Some(question) = self.questions.get_mut(&id) {
                question.runs = false;
            }
            let line = json!({ "question": id, "seen_ms": unix_ms() });
            self.record.write("resumed", line)?;
        }
        self.proved(call).await
    }

    /// The call has ended, so the agent has named the decider.
    async fn proved(&mut self, call: &str) -> Result<()> {
        let claims = self.is("proves-for-itself");
        for (id, question) in &mut self.questions {
            if question.call != call {
                continue;
            }
            let Some(request) = question.unproven.take() else {
                continue;
            };
            let result = match proof::look(&question.transcript, call).await {
                Seen::Terminal if !claims => "lost",
                Seen::Hook | Seen::Terminal => "applied",
                Seen::Nothing | Seen::Started => continue,
            };
            let line = json!({ "question": id, "request": request, "result": result });
            self.record.write("proved", line)?;
        }
        Ok(())
    }
}

/// Opaque, and the same as long as the session lives.
fn agent_of(session: &str) -> String {
    hex(&sha256(session.as_bytes())[..16])
}
