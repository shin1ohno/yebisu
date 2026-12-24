//! Terminals and working trees, provided by whoever knows this host's
//! terminals. The origin only checks, bounds and relays: a slow terminal must
//! never delay an answer.

use super::{Changes, Input, Screen};
use crate::{Error, Result, source::AgentKey};
use std::{path::PathBuf, pin::Pin, sync::Arc, time::Duration};
use tokio::{
    sync::{Semaphore, mpsc, oneshot},
    task::JoinSet,
    time::timeout,
};
use yebisu_bell_core::text;

/// Requests for screens and changes at once. Long polls of a few open apps fit.
const AT_ONCE: usize = 32;
/// Inputs waiting to be typed, for all agents.
const TYPING: usize = 64;
/// The longest a screen request may wait for a change.
const MAX_WAIT: Duration = Duration::from_secs(30);
/// What a terminal or `git` may take on top of any wait.
const ANSWER_IN: Duration = Duration::from_secs(10);
const MAX_KEYS: usize = 64;
const MAX_KEY: usize = 32;
const MAX_TEXT: usize = 4_096;
const TOO_MANY: Error = Error::Unsupported("too many terminal requests at once; try again");

const TOO_SLOW: Error = Error::Unsupported("the terminal did not answer in time");

/// The result of a terminal request, for a trait that must stay object safe.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// Where an agent works: its terminal when a source knows it, and its folder
/// when the source of the question said so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub agent: Option<AgentKey>,
    pub folder: Option<PathBuf>,
}

/// What this host's terminals can do. A dropped future is an abandoned request.
pub trait Terminals: Send + Sync + 'static {
    /// The screen as soon as its revision is not `since`, or after `wait`.
    fn screen(&self, agent: AgentKey, since: Option<u64>, wait: Duration) -> Pending<'_, Screen>;

    /// Types once and never retries. Calls come one after another, in the order
    /// of the person's presses.
    fn input(&self, agent: AgentKey, input: Input) -> Pending<'_, ()>;

    /// The uncommitted changes of the working tree at `place`.
    fn changes(&self, place: Place) -> Pending<'_, Changes>;
}

struct Typed {
    agent: AgentKey,
    input: Input,
    reply: oneshot::Sender<Result<()>>,
}

/// Runs requests beside the owner task, each with a limit in number and time.
pub(super) struct Relay {
    terminals: Arc<dyn Terminals>,
    places: Arc<Semaphore>,
    typing: mpsc::Sender<Typed>,
    /// Dropped with the owner task, which ends every request.
    running: JoinSet<()>,
}

impl Relay {
    pub(super) fn new(terminals: Arc<dyn Terminals>) -> Self {
        let (typing, typed) = mpsc::channel(TYPING);
        let mut running = JoinSet::new();
        running.spawn(type_in_order(Arc::clone(&terminals), typed));
        Self {
            terminals,
            places: Arc::new(Semaphore::new(AT_ONCE)),
            typing,
            running,
        }
    }

    pub(super) fn screen(
        &mut self,
        agent: AgentKey,
        since: Option<u64>,
        wait_ms: u64,
        reply: oneshot::Sender<Result<Screen>>,
    ) {
        let wait = Duration::from_millis(wait_ms).min(MAX_WAIT);
        let terminals = Arc::clone(&self.terminals);
        self.start(wait + ANSWER_IN, reply, async move {
            terminals.screen(agent, since, wait).await
        });
    }

    pub(super) fn changes(&mut self, place: Place, reply: oneshot::Sender<Result<Changes>>) {
        let terminals = Arc::clone(&self.terminals);
        self.start(
            ANSWER_IN,
            reply,
            async move { terminals.changes(place).await },
        );
    }

    fn start<T: Send + 'static>(
        &mut self,
        limit: Duration,
        mut reply: oneshot::Sender<Result<T>>,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) {
        while self.running.try_join_next().is_some() {}
        let Ok(place) = Arc::clone(&self.places).try_acquire_owned() else {
            let _ = reply.send(Err(TOO_MANY));
            return;
        };
        self.running.spawn(async move {
            // A long poll whose app went away gives its place back at once.
            let result = tokio::select! {
                () = reply.closed() => return,
                result = timeout(limit, work) => result.unwrap_or(Err(TOO_SLOW)),
            };
            let _ = reply.send(result);
            drop(place);
        });
    }

    pub(super) fn input(
        &mut self,
        agent: AgentKey,
        input: Input,
        reply: oneshot::Sender<Result<()>>,
    ) {
        if let Err(error) = check(&input) {
            let _ = reply.send(Err(error));
            return;
        }
        let typed = Typed {
            agent,
            input,
            reply,
        };
        if let Err(refused) = self.typing.try_send(typed) {
            let _ = refused.into_inner().reply.send(Err(TOO_MANY));
        }
    }
}

/// One worker for all inputs, so keys arrive in the order they were pressed.
async fn type_in_order(terminals: Arc<dyn Terminals>, mut typed: mpsc::Receiver<Typed>) {
    while let Some(next) = typed.recv().await {
        // Nobody waits for it any more; typing it now would surprise.
        if next.reply.is_closed() {
            continue;
        }
        let result = timeout(ANSWER_IN, terminals.input(next.agent, next.input))
            .await
            .unwrap_or(Err(TOO_SLOW));
        let _ = next.reply.send(result);
    }
}

/// Text is text: control characters have names of their own among the keys.
fn check(input: &Input) -> Result<()> {
    let fits = match input {
        Input::Keys(keys) => {
            (1..=MAX_KEYS).contains(&keys.len())
                && keys.iter().all(|key| {
                    (1..=MAX_KEY).contains(&key.len()) && key.chars().all(text::is_plain)
                })
        }
        Input::Text(typed) => {
            (1..=MAX_TEXT).contains(&typed.len())
                && typed
                    .chars()
                    .all(|character| matches!(character, '\n' | '\t') || text::is_plain(character))
        }
    };
    fits.then_some(()).ok_or(Error::Unsupported(
        "this input is empty, too long or not plain",
    ))
}
