//! The hub: every origin's questions and agents in one place. It keeps no
//! question of its own. It shows what the origins report, passes an answer to
//! the origin the envelope names, and reports back what that origin decided.
//!
//! Each origin's events are followed in order by one task. What the devices
//! see is one [`State`] in a latest-state watch: a slow long poll skips to the
//! newest one. What must not be skipped, the start and the end of each
//! question, also goes to one consumer as [`HubEvent`]s, in order.

mod fleet;
mod receipts;

pub use receipts::{MAX_RECEIPTS, ReceiptKey};

use crate::{
    Error, Result,
    clock::SharedClock,
    origin::{Changes, Input, OriginEvent, OriginHandle, Roster, Screen},
};
use fleet::Fleet;
use receipts::Receipts;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::{Semaphore, mpsc, watch};
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    desk::{Closed, Outcome},
    fleet::State,
    framed,
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::Event,
};

/// Events waiting for the consumer of [`Hub::new`]. When it is that far
/// behind, the hub stops reading its origins instead of dropping one.
const EVENTS: usize = 1_024;
/// Answers under way at once.
const ANSWERS: usize = 64;
/// How long a device waits for a decision. A phone woken by a notification
/// gets about 30 seconds in all.
const DECISION: Duration = Duration::from_secs(20);
/// When the hub stops listening for a decision. The origin may still make it;
/// this only keeps an origin that hangs from using up every place.
const PATIENCE: Duration = Duration::from_secs(120);
/// What an origin gets to answer a request without a wait of its own.
const REPLY: Duration = Duration::from_secs(10);

/// Resolves when the lines are on disk.
pub type Written<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

/// The host record, as the hub needs it. Lines of one call are written
/// together and in order.
pub trait HubRecord: Send + Sync + 'static {
    fn write(&self, events: Vec<Event>) -> Written<'_>;
}

pub type SharedRecord = Arc<dyn HubRecord>;

/// What the push side must hear of, each once and in order per host. A host
/// that connects reports its open questions again, so after a restart of the
/// hub `Asked` can name a question the devices already know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubEvent {
    Asked(Box<Card>),
    Closed {
        host: HostId,
        question: QuestionId,
        reason: Closed,
        /// The press that closed it, when a device did.
        by: Option<(DeviceId, RequestId)>,
    },
}

struct Inner {
    host: HostId,
    roster: Roster,
    clock: SharedClock,
    record: SharedRecord,
    fleet: Mutex<Fleet>,
    receipts: tokio::sync::Mutex<Receipts>,
    state: watch::Sender<Arc<State>>,
    events: mpsc::Sender<HubEvent>,
    answers: Arc<Semaphore>,
}

/// Shared by the phone-facing server, the push side and the links.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

impl std::fmt::Debug for Hub {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Hub")
            .field("host", &self.0.host)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    /// `host` is this host, whose identity is also the hub's. The receiver must
    /// be read or dropped.
    pub fn new(
        host: HostId,
        roster: Roster,
        record: SharedRecord,
        clock: SharedClock,
    ) -> (Self, mpsc::Receiver<HubEvent>) {
        let (events, receiver) = mpsc::channel(EVENTS);
        let state = State {
            v: 1,
            // Starting at the clock keeps a revision of an earlier run from
            // looking current, which would leave a device with an old state.
            rev: clock.wall_ms(),
            now_ms: clock.wall_ms(),
            cards: Vec::new(),
            hosts: Vec::new(),
            recent: Vec::new(),
        };
        let hub = Self(Arc::new(Inner {
            host,
            roster,
            clock,
            record,
            fleet: Mutex::default(),
            receipts: tokio::sync::Mutex::default(),
            state: watch::Sender::new(Arc::new(state)),
            events,
            answers: Arc::new(Semaphore::new(ANSWERS)),
        }));
        (hub, receiver)
    }

    pub fn host(&self) -> HostId {
        self.0.host
    }

    /// Connects one origin, local or linked, and follows its events until the
    /// sender is dropped; the host is then shown as unreachable. An older
    /// connection of the same host ends. The first event must be a snapshot.
    pub fn attach(&self, handle: OriginHandle, events: mpsc::Receiver<OriginEvent>) -> Result<()> {
        let host = handle.host;
        let connection = lock(&self.0.fleet).connect(handle)?;
        let hub = self.clone();
        tokio::spawn(async move {
            hub.follow(host, connection, events).await;
        });
        Ok(())
    }

    /// Removes a host for good, when the owner unlinks it.
    pub fn detach(&self, host: &HostId) {
        let mut fleet = lock(&self.0.fleet);
        fleet.remove(host);
        self.publish(&fleet);
    }

    async fn follow(&self, host: HostId, connection: u64, mut events: mpsc::Receiver<OriginEvent>) {
        let linked = host != self.0.host;
        let mut up = false;
        while let Some(event) = events.recv().await {
            let applied = {
                let mut fleet = lock(&self.0.fleet);
                let applied = fleet.apply(&host, connection, event, self.0.clock.wall_ms());
                self.publish(&fleet);
                applied
            };
            // A host that breaks the rules is cut off, not half believed.
            let Some(notices) = applied else { break };
            if linked && !up {
                up = true;
                self.note(Event::LinkUp { host }).await;
            }
            for notice in notices {
                // Fails only when the consumer is gone, which nobody waits for.
                let _ = self.0.events.send(notice).await;
            }
        }
        let was_current = {
            let mut fleet = lock(&self.0.fleet);
            let was_current = fleet.disconnect(&host, connection);
            self.publish(&fleet);
            was_current
        };
        if linked && up && was_current {
            self.note(Event::LinkDown { host }).await;
        }
    }

    /// For lines that describe what already happened. When the record cannot be
    /// written, the origins refuse to hand over answers; nothing more to do here.
    async fn note(&self, event: Event) {
        let _ = self.0.record.write(vec![event]).await;
    }

    fn publish(&self, fleet: &Fleet) {
        self.0.state.send_if_modified(|current| {
            let mut next = fleet.state();
            next.rev = current.rev;
            next.now_ms = current.now_ms;
            if next == **current {
                return false;
            }
            next.rev = current.rev.saturating_add(1);
            next.now_ms = self.0.clock.wall_ms();
            *current = Arc::new(next);
            true
        });
    }

    /// What the devices see. `now_ms` is the time of the last change; whoever
    /// sends it sets the current time.
    pub fn state(&self) -> watch::Receiver<Arc<State>> {
        self.0.state.subscribe()
    }

    /// Passes an answer to the host it names and waits for the decision.
    ///
    /// The signature is checked here only so that strangers cannot fill the
    /// record; the origin checks everything again and alone decides. Once this
    /// is called the answer goes through even if the device hangs up.
    pub async fn answer(&self, answer: Answer) -> Result<Outcome> {
        if answer.check().is_err() {
            return Ok(Outcome::Malformed);
        }
        let signed = self
            .0
            .roster
            .borrow()
            .get(&answer.device)
            .is_some_and(|keys| answer.verify(keys).is_ok());
        if !signed {
            return Ok(Outcome::Unauthorized);
        }
        let place = Arc::clone(&self.0.answers)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let hub = self.clone();
        let decision = tokio::spawn(async move {
            let _place = place;
            within(PATIENCE, hub.decide(answer)).await
        });
        match tokio::time::timeout(DECISION, decision).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(Error::Stopped("the answer task")),
            // The origin may still decide. It then remembers the outcome, and
            // the device learns it by sending the same press again.
            Err(_) => Err(Error::Undecided),
        }
    }

    async fn decide(&self, answer: Answer) -> Result<Outcome> {
        self.0
            .record
            .write(vec![Event::AnswerReceived {
                question: answer.question,
                device: answer.device,
                request: answer.request,
                level: answer.level,
                surface: answer.surface.clone(),
                sent_ms: answer.sent_ms,
            }])
            .await?;
        let handle = lock(&self.0.fleet).handle(&answer.host);
        let unreachable = Event::AnswerDecided {
            question: answer.question,
            device: answer.device,
            request: answer.request,
            content: hex(&framed::sha256(&answer.signed_bytes())),
            outcome: Outcome::HostUnreachable,
        };
        let outcome = match handle {
            Some(handle) => handle.answer(answer).await,
            None => Outcome::HostUnreachable,
        };
        if outcome == Outcome::HostUnreachable {
            // No origin saw it, so no origin writes it down.
            self.note(unreachable).await;
        }
        Ok(outcome)
    }

    /// An open question and the way to its host.
    pub fn question(&self, question: &QuestionId) -> Result<(Card, OriginHandle)> {
        lock(&self.0.fleet).question(question)
    }

    pub async fn evidence(&self, question: &QuestionId) -> Result<(Card, String)> {
        let (card, handle) = self.question(question)?;
        let evidence = within(REPLY, handle.evidence(*question)).await?;
        Ok((card, evidence))
    }

    pub async fn changes(&self, question: &QuestionId) -> Result<Changes> {
        let (_, handle) = self.question(question)?;
        within(REPLY, handle.changes(*question)).await
    }

    /// An agent's terminal. Agent identifiers are unique on their host only; a
    /// name two hosts share is refused unless `host` says which one is meant.
    pub async fn screen(
        &self,
        agent: &str,
        host: Option<HostId>,
        since: Option<u64>,
        wait: Duration,
    ) -> Result<Screen> {
        let handle = lock(&self.0.fleet).terminal(agent, host)?;
        let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        let screen = handle.screen(agent.to_owned(), since, wait_ms);
        within(wait.saturating_add(REPLY), screen).await
    }

    pub async fn input(&self, agent: &str, host: Option<HostId>, input: Input) -> Result<()> {
        let handle = lock(&self.0.fleet).terminal(agent, host)?;
        within(REPLY, handle.input(agent.to_owned(), input)).await
    }

    /// Writes what a device reported about its pushes. A receipt that is
    /// already in the record is left out, so a batch may be sent again.
    pub async fn receipts(&self, device: DeviceId, receipts: Vec<Event>) -> Result<()> {
        let hub = self.clone();
        // A task of its own, so a device that hangs up leaves no batch between
        // written and remembered. One batch at a time: a repeated one has to
        // wait for the end of the first before it can be called known.
        tokio::spawn(async move {
            let mut known = hub.0.receipts.lock().await;
            let new = known.unknown(device, receipts);
            if new.is_empty() {
                return Ok(());
            }
            let keys = Receipts::keys(&new);
            hub.0.record.write(new).await?;
            keys.into_iter().for_each(|key| known.remember(key));
            Ok(())
        })
        .await
        .map_err(|_| Error::Stopped("the receipts task"))?
    }

    /// Tells the hub about receipts of an earlier run, read from the record.
    pub async fn remember_receipts(&self, known: impl IntoIterator<Item = ReceiptKey>) {
        let mut receipts = self.0.receipts.lock().await;
        known.into_iter().for_each(|key| receipts.remember(key));
    }
}

async fn within<T>(limit: Duration, work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(limit, work)
        .await
        .unwrap_or(Err(Error::Undecided))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, byte| {
        // Writing to a string cannot fail.
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests;
