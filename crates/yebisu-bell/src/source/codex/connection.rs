//! One connection to one run of the app server, owned by one task.
//!
//! Requests are named by numbers that a run counts up and never uses again. An
//! answer is written only to the connection that brought its request, so it
//! cannot reach a request of another run; when the connection ends, so do its
//! questions. The server takes the first answer to a request and drops all
//! others.
//!
//! `flow` has what happens to a question, `sight` whether a terminal shows it;
//! here is the talk with the server.

mod flow;
mod sight;

use super::{
    Context, Error, Result,
    frames::Writer,
    outcome::End,
    panes::Panes,
    question::{Check, Question, Stage, Study},
    seats::Seat,
    threads::{Raw, Threads},
    turns::Turns,
    wire::{Id, Incoming},
};
use crate::source::SourceEvent;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{Instant, sleep_until},
};
use yebisu_bell_core::desk::Closed;

/// Between two looks at the time limits, while an answer is on its way or a
/// thread is being joined, and otherwise. Answers and messages wait for neither.
const TICK: Duration = Duration::from_millis(100);
const SLOW_TICK: Duration = Duration::from_secs(1);
/// Threads asked about after connecting.
const MAX_LOADED: usize = 512;

/// Notices that say nothing this program uses, and that can be many.
const UNUSED: &[&str] = &[
    // keep-sorted start
    "account/rateLimits/updated",
    "item/agentMessage/delta",
    "item/commandExecution/outputDelta",
    "item/commandExecution/terminalInteraction",
    "item/fileChange/outputDelta",
    "item/mcpToolCall/progress",
    "item/plan/delta",
    "item/reasoning/summaryPartAdded",
    "item/reasoning/summaryTextDelta",
    "item/reasoning/textDelta",
    "mcpServer/startupStatus/updated",
    "rawResponseItem/completed",
    "thread/tokenUsage/updated",
    "turn/diff/updated",
    "turn/plan/updated",
    // keep-sorted end
];

/// What a call of this client was about.
enum Asked {
    Hello,
    Loaded { so_far: usize },
    Read(String),
    Join(String),
    Leave,
}

/// Work beside the owner task. Its result finds the question by its name.
enum Done {
    Studied(Id, Option<Box<Study>>),
    Checked(Id, Check),
    /// What the thread's file says.
    Said(Id, Option<bool>),
    Seats(Option<Vec<Seat>>, Instant),
}

pub(super) struct Connection {
    context: Context,
    writer: Writer,
    calls: HashMap<u64, Asked>,
    next_call: u64,
    threads: Threads,
    turns: Turns,
    panes: Panes,
    questions: HashMap<Id, Question>,
    work: JoinSet<Done>,
    next_look: Instant,
}

impl Connection {
    pub(super) fn new(context: Context, writer: Writer, turns: Turns) -> Self {
        Self {
            panes: Panes::new(&context),
            context,
            writer,
            calls: HashMap::new(),
            next_call: 1,
            threads: Threads::default(),
            turns,
            questions: HashMap::new(),
            work: JoinSet::new(),
            next_look: Instant::now(),
        }
    }

    /// Runs until the server is gone or nobody takes the events any more.
    pub(super) async fn run(mut self, mut messages: mpsc::Receiver<Incoming>) -> Result<()> {
        let ended = self.serve(&mut messages).await;
        let questions = std::mem::take(&mut self.questions);
        for mut question in questions.into_values() {
            if let Some(event) = question.give_up(Closed::Withdrawn) {
                self.tell(event).await;
            }
        }
        ended
    }

    async fn serve(&mut self, messages: &mut mpsc::Receiver<Incoming>) -> Result<()> {
        let hello = json!({
            "clientInfo": {
                "name": "yebisu-bell",
                "title": "yebisu-bell",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "capabilities": {
                // Requests then say what else they would allow.
                "experimentalApi": true,
                "optOutNotificationMethods": UNUSED,
            },
        });
        self.call("initialize", hello, Asked::Hello).await?;
        let mut last = Instant::now();
        let mut servers = self.context.directory.subscribe();
        loop {
            let busy = !self.threads.is_empty() || !self.questions.is_empty();
            let sent = |question: &Question| matches!(question.stage, Stage::Sent(_));
            let hurry = self.threads.are_joining() || self.questions.values().any(sent);
            let tick = last + if hurry { TICK } else { SLOW_TICK };
            tokio::select! {
                // The end of a question before an answer to it.
                biased;
                message = messages.recv() => {
                    self.hear(message.ok_or(Error::Closed)?).await?;
                }
                Some(done) = self.work.join_next(), if !self.work.is_empty() => {
                    self.done(done.map_err(|_| Error::Broken)?).await?;
                }
                (id, taken) = flow::taken(&mut self.questions) => self.taken(&id, taken),
                () = self.context.events.closed() => return Ok(()),
                Ok(()) = servers.changed() => self.follow_terminals().await,
                () = sleep_until(tick), if busy => {
                    last = Instant::now();
                    self.tick().await?;
                }
            }
            // Not only with the clock: a thread that has begun to wait should
            // be joined at once.
            self.look_after_threads().await?;
        }
    }

    async fn call(&mut self, method: &str, params: Value, asked: Asked) -> Result<()> {
        let id = self.next_call;
        self.next_call += 1;
        self.calls.insert(id, asked);
        self.writer.call(id, method, params).await
    }

    /// Events wait when the origin is behind, so none is lost.
    async fn tell(&self, event: SourceEvent) {
        let _ = self.context.events.send(event).await;
    }

    async fn hear(&mut self, message: Incoming) -> Result<()> {
        match message {
            Incoming::Ping(payload) => self.writer.pong(&payload).await?,
            Incoming::Reply { call, result } => {
                if let Some(asked) = self.calls.remove(&call) {
                    self.replied(asked, result).await?;
                }
            }
            Incoming::Request { id, method, params } => {
                let thread = text(&params, "threadId").to_owned();
                let raw = Raw { id, method, params };
                if let Some(raw) = self.threads.hold(&thread, raw) {
                    self.asked(&thread, raw)?;
                }
            }
            Incoming::Notice { method, params } => self.notice(&method, &params).await,
        }
        Ok(())
    }

    async fn replied(&mut self, asked: Asked, result: Option<Value>) -> Result<()> {
        match (asked, result) {
            (Asked::Hello, Some(_)) => {
                self.writer.notify("initialized").await?;
                let first = Asked::Loaded { so_far: 0 };
                self.call("thread/loaded/list", json!({}), first).await?;
            }
            (Asked::Hello, None) => return Err(Error::Protocol("a refusal")),
            (Asked::Loaded { so_far }, Some(result)) => {
                let loaded = result.get("data").and_then(Value::as_array);
                let names: Vec<String> = loaded
                    .into_iter()
                    .flatten()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .take(MAX_LOADED - so_far)
                    .collect();
                let so_far = so_far + names.len();
                let more = text(&result, "nextCursor");
                self.turns.listed(&names, more.is_empty());
                for name in names {
                    let params = json!({ "threadId": name, "includeTurns": false });
                    self.call("thread/read", params, Asked::Read(name)).await?;
                }
                if !more.is_empty() && so_far < MAX_LOADED {
                    let params = json!({ "cursor": more });
                    let next = Asked::Loaded { so_far };
                    self.call("thread/loaded/list", params, next).await?;
                }
            }
            (Asked::Read(thread), Some(result)) => {
                if let Some(status) = result.pointer("/thread/status") {
                    self.turns.read(&thread, works(status));
                    // Its later notices say more than this.
                    if self.threads.get(&thread).is_none() {
                        self.threads.status(&thread, status);
                    }
                }
            }
            (Asked::Join(thread), result) => {
                for raw in self.threads.joined(&thread, result.as_ref()) {
                    self.asked(&thread, raw)?;
                }
            }
            (Asked::Loaded { .. } | Asked::Read(_), None) | (Asked::Leave, _) => {}
        }
        Ok(())
    }

    async fn notice(&mut self, method: &str, params: &Value) {
        let thread = text(params, "threadId");
        match method {
            "thread/status/changed" => {
                let Some(status) = params.get("status") else {
                    return;
                };
                let works = works(status);
                self.turns.status(thread, works, &self.context.seats);
                if !works {
                    self.context.kept.forget(thread);
                    self.panes.forget(thread);
                }
                if self.threads.status(thread, status) {
                    self.turns.closed(thread);
                    self.close_thread(thread).await;
                }
            }
            "thread/started" => {
                // A terminal has begun it (0.180.0).
                let about = params.get("thread").unwrap_or(&Value::Null);
                let parent = about.get("parentThreadId").and_then(Value::as_str);
                self.turns.started(text(about, "id"), parent);
            }
            // The server tells the thread's goal to all its clients whenever
            // one of them opens it (0.180.0), which is the only sign of that.
            "thread/goal/cleared" | "thread/goal/updated" => {
                if self.threads.goal(thread) {
                    self.turns.opened(thread);
                    // At once: it can close again at any moment.
                    self.next_look = Instant::now();
                    self.look();
                }
            }
            "thread/closed" | "thread/deleted" => {
                self.threads.remove(thread);
                self.turns.closed(thread);
                self.close_thread(thread).await;
            }
            "serverRequest/resolved" => {
                if let Some(id) = params.get("requestId").and_then(Id::new) {
                    self.resolved(&id).await;
                }
            }
            "item/started" | "item/completed" => {
                let Some(item) = params.get("item") else {
                    return;
                };
                let name = text(item, "id");
                if method == "item/started" {
                    if let Some(changes) = item.get("changes") {
                        self.threads.changes(thread, name, changes.clone());
                    }
                    return;
                }
                self.threads.change_ended(thread, name);
                if let Some(end) = End::of(text(item, "status")) {
                    self.item_ended(thread, name, end).await;
                }
            }
            "item/fileChange/patchUpdated" => {
                if let Some(changes) = params.get("changes") {
                    let item = text(params, "itemId");
                    self.threads.changes(thread, item, changes.clone());
                }
            }
            _ => {}
        }
    }

    async fn look_after_threads(&mut self) -> Result<()> {
        if self.threads.is_empty() {
            return Ok(());
        }
        let questions = self.questions.values();
        let asking: HashSet<&str> = questions
            .map(|question| &*question.request.thread)
            .collect();
        for (thread, (method, params)) in self.threads.due(&asking) {
            let asked = match method {
                "thread/resume" => Asked::Join(thread),
                _ => Asked::Leave,
            };
            self.call(method, params, asked).await?;
        }
        Ok(())
    }
}

/// Whether a thread is in a turn.
fn works(status: &Value) -> bool {
    text(status, "type") == "active"
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}
