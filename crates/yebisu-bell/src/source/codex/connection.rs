//! One connection to one run of the app server, owned by one task.
//!
//! Requests are named by numbers that a run counts up and never uses again. An
//! answer is written only to the connection that brought its request, so it
//! cannot reach a request of another run; when the connection ends, so do its
//! questions. The server takes the first answer to a request and drops all
//! others.

use super::{
    Context, Error, Result,
    frames::Writer,
    outcome::{Call, End, QUIET, Wanted},
    question::{self, Check, Open, Question, RESULT, Stage, Study, Taken},
    seats::{self, Seat},
    threads::{Raw, Threads},
    wire::{Id, Incoming},
};
use crate::source::{HandOff, SourceEvent};
use serde_json::{Value, json};
use std::{collections::HashMap, future::poll_fn, pin::Pin, task::Poll, time::Duration};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{Instant, sleep_until},
};
use yebisu_bell_core::{
    agent::codex::Request,
    desk::{Closed, HandOver},
};

/// Requests kept at once, answered ones included until the server says so.
const MAX_QUESTIONS: usize = 128;
/// While something is open. Answers and messages do not wait for it.
const TICK: Duration = Duration::from_millis(100);
/// Between two looks at which terminals are still there.
const LOOK: Duration = Duration::from_secs(2);
/// A thread that waits for nobody for this long has no open question. The
/// server's messages about both take different ways, so they can cross.
const CALM: Duration = Duration::from_millis(700);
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
    questions: HashMap<Id, Question>,
    work: JoinSet<Done>,
    next_look: Instant,
}

impl Connection {
    pub(super) fn new(context: Context, writer: Writer) -> Self {
        Self {
            context,
            writer,
            calls: HashMap::new(),
            next_call: 1,
            threads: Threads::default(),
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
        let mut tick = Instant::now() + TICK;
        loop {
            let busy = !self.threads.is_empty() || !self.questions.is_empty();
            tokio::select! {
                // The end of a question before an answer to it.
                biased;
                message = messages.recv() => {
                    self.hear(message.ok_or(Error::Closed)?).await?;
                }
                Some(done) = self.work.join_next(), if !self.work.is_empty() => {
                    // A part that broke is caught by the time limits.
                    if let Ok(done) = done {
                        self.done(done).await?;
                    }
                }
                (id, taken) = taken(&mut self.questions) => self.taken(&id, taken),
                () = self.context.events.closed() => return Ok(()),
                () = sleep_until(tick), if busy => {
                    tick = Instant::now() + TICK;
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
                for name in names {
                    let params = json!({ "threadId": name, "includeTurns": false });
                    self.call("thread/read", params, Asked::Read(name)).await?;
                }
                let more = text(&result, "nextCursor");
                if !more.is_empty() && so_far < MAX_LOADED {
                    let params = json!({ "cursor": more });
                    let next = Asked::Loaded { so_far };
                    self.call("thread/loaded/list", params, next).await?;
                }
            }
            (Asked::Read(thread), Some(result)) => {
                // Its later notices say more than this.
                if let Some(status) = result.pointer("/thread/status")
                    && self.threads.get(&thread).is_none()
                {
                    self.threads.status(&thread, status);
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
                if let Some(status) = params.get("status")
                    && self.threads.status(thread, status)
                {
                    self.close_thread(thread).await;
                }
            }
            "thread/closed" | "thread/deleted" => {
                self.threads.remove(thread);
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
                } else if let Some(end) = End::of(text(item, "status")) {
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

    /// A request that waits for somebody.
    fn asked(&mut self, thread: &str, raw: Raw) -> Result<()> {
        // What this program does not know is left to the terminal, without a
        // word: any reply would close the prompt there.
        let Ok(Some(request)) = Request::parse(&raw.method, &raw.params) else {
            return Ok(());
        };
        if let Some(known) = self.questions.get(&raw.id) {
            // Joining a thread again brings its open requests again.
            let same = known.thread == request.thread
                && known.turn == request.turn
                && known.item == request.item;
            return if same {
                Ok(())
            } else {
                Err(Error::Protocol("one name for two requests"))
            };
        }
        if request.thread != thread || self.questions.len() >= MAX_QUESTIONS {
            return Ok(());
        }
        let about = self.threads.get(thread);
        let changes = about
            .and_then(|thread| thread.change(&request.item))
            .cloned();
        let home = about.map(|thread| thread.home.clone()).unwrap_or_default();
        let question = Question {
            id: raw.id.clone(),
            thread: request.thread.clone(),
            turn: request.turn.clone(),
            item: request.item.clone(),
            call: Call::of(&raw.params),
            episode: self.context.episode(),
            seen_mono_ms: self.context.clock.mono_ms(),
            stage: Stage::Studied,
            resolved: None,
        };
        self.questions.insert(raw.id.clone(), question);
        let context = self.context.clone();
        let thread = thread.to_owned();
        self.work.spawn(async move {
            let study = question::study(context, request, thread, home, changes).await;
            Done::Studied(raw.id, study.map(Box::new))
        });
        Ok(())
    }

    async fn done(&mut self, done: Done) -> Result<()> {
        match done {
            Done::Studied(id, study) => self.studied(&id, study).await,
            Done::Checked(id, check) => self.checked(id, check).await?,
            Done::Said(id, said) => {
                let result = match said {
                    Some(true) => HandOver::Applied,
                    Some(false) => HandOver::Lost,
                    None => HandOver::Unknown,
                };
                self.settle(&id, result).await;
            }
            Done::Seats(now, asked) => {
                // Without a word from the system, the next look decides.
                let Some(now) = now else { return Ok(()) };
                self.end_where(Closed::Withdrawn, |question| {
                    let Stage::Open(open) = &question.stage else {
                        return false;
                    };
                    open.since <= asked
                        && !open.seats.is_empty()
                        && !seats::all_there(&open.seats, &now)
                })
                .await;
            }
        }
        Ok(())
    }

    async fn studied(&mut self, id: &Id, study: Option<Box<Study>>) {
        if let Some(question) = self.questions.get_mut(id)
            && matches!(question.stage, Stage::Studied)
        {
            question.stage = study.map_or(Stage::Over, Stage::Ready);
        }
        self.announce().await;
    }

    /// Tells every question that no earlier one stands in front of.
    async fn announce(&mut self) {
        loop {
            let first = self
                .questions
                .values_mut()
                .filter(|question| matches!(question.stage, Stage::Studied | Stage::Ready(_)))
                .min_by_key(|question| question.episode);
            let Some(question) = first else { return };
            let study = match std::mem::replace(&mut question.stage, Stage::Over) {
                Stage::Ready(study) => study,
                other => {
                    question.stage = other;
                    return;
                }
            };
            let home = self.threads.get(&question.thread);
            let folder = home.map(|thread| thread.home.folder.clone());
            let folder = folder.unwrap_or_default();
            let (events, open) = study.open(question.episode, question.seen_mono_ms, folder);
            question.stage = Stage::Open(Box::new(open));
            for event in events {
                self.tell(event).await;
            }
        }
    }

    /// The origin has accepted an answer, or has given the question up.
    fn taken(&mut self, id: &Id, taken: Option<HandOff>) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        let Stage::Open(open) = std::mem::replace(&mut question.stage, Stage::Over) else {
            return;
        };
        let Some(HandOff { commit, done }) = taken else {
            return;
        };
        let result = open.responder.respond(&commit).ok();
        let wanted = result
            .as_ref()
            .and_then(|result| Wanted::of(question.call, result));
        let (Some(result), Some(wanted)) = (result, wanted) else {
            // The agent never gets it, and its prompt is still open.
            let _ = done.send(HandOver::Unknown);
            return;
        };
        let Open { seats, claims, .. } = *open;
        question.stage = Stage::Checked(Taken {
            done,
            result,
            wanted,
            until: Instant::now() + RESULT,
            _claims: claims,
        });
        let about = self.threads.get(&question.thread);
        let file = about.and_then(|thread| thread.home.file.clone());
        let (look, home) = (self.context.seats.clone(), self.context.home.clone());
        let id = id.clone();
        self.work.spawn(async move {
            Done::Checked(id, question::check(look, seats, file, home).await)
        });
    }

    async fn checked(&mut self, id: Id, check: Check) -> Result<()> {
        let Some(question) = self.questions.get_mut(&id) else {
            return Ok(());
        };
        if !check.shown {
            if matches!(question.stage, Stage::Checked(_)) {
                question.give_up(Closed::Withdrawn);
            }
            return Ok(());
        }
        let taken = match std::mem::replace(&mut question.stage, Stage::Over) {
            Stage::Checked(taken) => taken,
            other => {
                question.stage = other;
                return Ok(());
            }
        };
        let sent = self.writer.answer(&id, &taken.result).await;
        if let (Wanted::Said(answers), Some(mark), Ok(())) = (&taken.wanted, check.mark, &sent) {
            let (item, answers, until) = (question.item.clone(), answers.clone(), taken.until);
            let id = id.clone();
            self.work
                .spawn(async move { Done::Said(id, mark.says(item, answers, until).await) });
        }
        // Also after an error: the server may have got it.
        question.stage = Stage::Sent(taken);
        sent
    }

    /// The server says that a request was answered.
    async fn resolved(&mut self, id: &Id) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        question.resolved = Some(Instant::now());
        if matches!(question.stage, Stage::Sent(_)) {
            return;
        }
        let ended = question.give_up(Closed::AnsweredAtTerminal);
        self.questions.remove(id);
        if let Some(event) = ended {
            self.tell(event).await;
        }
        // One that was not told yet may have stood in front of others.
        self.announce().await;
    }

    async fn item_ended(&mut self, thread: &str, item: &str, end: End) {
        let judged = self.questions.values().find_map(|question| {
            let Stage::Sent(taken) = &question.stage else {
                return None;
            };
            let same = question.thread == thread && question.item == item;
            Some((question.id.clone(), taken.wanted.judge(end)?)).filter(|_| same)
        });
        if let Some((id, result)) = judged {
            self.settle(&id, result).await;
        }
    }

    /// The end of an answer that was sent.
    async fn settle(&mut self, id: &Id, result: HandOver) {
        let Some(question) = self.questions.get_mut(id) else {
            return;
        };
        let taken = match std::mem::replace(&mut question.stage, Stage::Over) {
            Stage::Sent(taken) => taken,
            other => {
                question.stage = other;
                return;
            }
        };
        let _ = taken.done.send(result);
        // The request is over, so the agent works again, whoever answered it.
        let went_on = (question.resolved.is_some() || result == HandOver::Applied)
            .then(|| question.went_on());
        if question.resolved.is_some() {
            self.questions.remove(id);
        }
        if let Some(event) = went_on.filter(|_| result != HandOver::Lost) {
            self.tell(event).await;
        }
    }

    async fn close_thread(&mut self, thread: &str) {
        self.end_where(Closed::Withdrawn, |question| question.thread == thread)
            .await;
        self.questions
            .retain(|_, question| question.thread != thread);
        self.announce().await;
    }

    /// Ends the questions that `over` picks, for every device.
    async fn end_where(&mut self, how: Closed, over: impl Fn(&Question) -> bool) {
        let ended: Vec<SourceEvent> = self
            .questions
            .values_mut()
            .filter(|question| over(question))
            .filter_map(|question| question.give_up(how))
            .collect();
        for event in ended {
            self.tell(event).await;
        }
    }

    async fn tick(&mut self) -> Result<()> {
        let now = Instant::now();
        let quiet = |question: &Question| question.resolved.is_some_and(|at| now >= at + QUIET);
        let settled: Vec<(Id, HandOver)> = self
            .questions
            .values()
            .filter_map(|question| {
                let Stage::Sent(taken) = &question.stage else {
                    return None;
                };
                let result = if quiet(question) {
                    taken.wanted.after_quiet()
                } else {
                    None
                };
                let result = result.or_else(|| (now >= taken.until).then_some(HandOver::Unknown));
                Some((question.id.clone(), result?))
            })
            .collect();
        for (id, result) in settled {
            self.settle(&id, result).await;
        }
        // A request that ended without a word, should there ever be one.
        let calm: Vec<Id> = self
            .questions
            .values()
            .filter(|question| !matches!(question.stage, Stage::Sent(_)))
            .filter(|question| {
                let thread = self.threads.get(&question.thread);
                thread.is_none_or(|thread| thread.is_calm(CALM))
            })
            .map(|question| question.id.clone())
            .collect();
        for id in calm {
            self.resolved(&id).await;
        }
        let shown = |question: &Question| matches!(question.stage, Stage::Open(_));
        if now >= self.next_look && self.questions.values().any(shown) {
            self.next_look = now + LOOK;
            let look = self.context.seats.clone();
            self.work
                .spawn(async move { Done::Seats(look().await, now) });
        }
        Ok(())
    }

    async fn look_after_threads(&mut self) -> Result<()> {
        if self.threads.is_empty() {
            return Ok(());
        }
        let mut asking: HashMap<&str, usize> = HashMap::new();
        for question in self.questions.values() {
            *asking.entry(&question.thread).or_default() += 1;
        }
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

/// The next question whose origin has sent an answer, or has let go of it.
async fn taken(questions: &mut HashMap<Id, Question>) -> (Id, Option<HandOff>) {
    poll_fn(|context| {
        for question in questions.values_mut() {
            let Stage::Open(open) = &mut question.stage else {
                continue;
            };
            let Some(answer) = &mut open.answer else {
                continue;
            };
            if let Poll::Ready(taken) = Pin::new(answer).poll(context) {
                // It must not be asked again.
                open.answer = None;
                return Poll::Ready((question.id.clone(), taken.ok()));
            }
        }
        Poll::Pending
    })
    .await
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}
