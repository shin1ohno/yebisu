//! The hub: every origin's questions and agents in one place. It keeps no
//! question of its own. It shows what the origins report, passes an answer to
//! the origin the envelope names, and reports back what that origin decided.
//!
//! Each origin's events are followed in order by one task. What the devices
//! see is one [`State`] in a latest-state watch: a slow long poll skips to the
//! newest one. What must not be skipped, the start and the end of each
//! question, also goes to one consumer as [`HubEvent`]s, in order.
//!
//! - `fleet`: what all origins reported, and what is told of it;
//! - `answers`: presses on their way, and what their devices were told;
//! - `strangers`: devices that linked hosts do not know yet;
//! - `receipts`, `links`: lines for the record.

mod answers;
pub(crate) mod budget;
mod fleet;
mod links;
mod receipts;
mod strangers;

pub use answers::{DecidedPress, Signed};
pub use receipts::{REMEMBERED_RECEIPTS, ReceiptKey};

use crate::{
    Error, Result,
    auth::Age,
    clock::SharedClock,
    origin::{Changes, Input, OriginEvent, OriginHandle, Roster, Screen},
};
use answers::{DECISION, Presses};
use fleet::{Fleet, Now};
use receipts::Receipts;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::{Semaphore, mpsc, watch};
use yebisu_bell_core::{
    card::Card,
    desk::Closed,
    fleet::State,
    id::{DeviceId, HostId, QuestionId, RequestId},
    record::Event,
};

/// Events waiting for the consumer of [`Hub::new`]. When it is that far
/// behind, the hub stops reading its origins instead of dropping one.
const EVENTS: usize = 1_024;
/// Batches of receipts under way at once. They are written one after another.
const BATCHES: usize = 8;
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

/// What the push side must hear of, each once and in the order in which it
/// happened. A question also ends when its host is unlinked. A host that connects
/// reports its open questions again, so after a restart of the hub `Asked` can
/// name one the devices already know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubEvent {
    Asked {
        card: Box<Card>,
        /// How much later than now the devices are to be alerted.
        held: Duration,
        /// See [`crate::origin::OriginEvent::Asked`].
        repeats: Option<QuestionId>,
    },
    Closed {
        host: HostId,
        question: QuestionId,
        reason: Closed,
        /// The press that closed it, when a device did.
        by: Option<(DeviceId, RequestId)>,
    },
}

impl HubEvent {
    /// A question that the devices hear of at once.
    pub fn asked(card: Card) -> Self {
        Self::Asked {
            card: Box::new(card),
            held: Duration::ZERO,
            repeats: None,
        }
    }
}

struct Inner {
    host: HostId,
    roster: Roster,
    clock: SharedClock,
    record: SharedRecord,
    fleet: Mutex<Fleet>,
    /// For the limits of linked hosts.
    age: Mutex<Age>,
    presses: Mutex<Presses>,
    receipts: tokio::sync::Mutex<Receipts>,
    batches: Arc<Semaphore>,
    state: watch::Sender<Arc<State>>,
    events: mpsc::Sender<HubEvent>,
}

/// Shared by the phone-facing server, the push side and the links.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

/// One agent's terminal, found before anything is typed into it.
#[derive(Debug)]
pub struct Terminal {
    origin: OriginHandle,
    agent: String,
}

impl Terminal {
    /// After an error the keys may have been typed all the same.
    pub async fn input(self, device: DeviceId, input: Input) -> Result<()> {
        within(REPLY, self.origin.input(device, self.agent, input)).await
    }
}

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
            age: Mutex::new(Age::new(&*clock)),
            clock,
            record,
            fleet: Mutex::new(Fleet::new(host)),
            presses: Mutex::default(),
            receipts: tokio::sync::Mutex::default(),
            batches: Arc::new(Semaphore::new(BATCHES)),
            state: watch::Sender::new(Arc::new(state)),
            events,
        }));
        (hub, receiver)
    }

    fn now(&self) -> Now {
        let clock = &self.0.clock;
        Now {
            wall_ms: clock.wall_ms(),
            age_ms: lock(&self.0.age).now(&**clock),
        }
    }

    pub fn host(&self) -> HostId {
        self.0.host
    }

    /// Connects one origin, local or linked, and follows its events until the
    /// sender is dropped; the host is then shown as unreachable. An older
    /// connection of the same host ends. The first event must be a snapshot.
    pub fn attach(&self, handle: OriginHandle, events: mpsc::Receiver<OriginEvent>) -> Result<()> {
        self.attach_as(handle, events, None)
    }

    /// The same for a linked host, which has only the `name` that the owner's
    /// list gives it, and may not ask without end.
    pub(crate) fn attach_linked(
        &self,
        handle: OriginHandle,
        events: mpsc::Receiver<OriginEvent>,
        name: String,
    ) -> Result<()> {
        self.attach_as(handle, events, Some(name))
    }

    fn attach_as(
        &self,
        handle: OriginHandle,
        events: mpsc::Receiver<OriginEvent>,
        name: Option<String>,
    ) -> Result<()> {
        let (host, now) = (handle.host, self.now());
        let connection = self.change(|fleet| fleet.connect(handle, name, now))?;
        let hub = self.clone();
        tokio::spawn(async move {
            hub.follow(host, connection, events).await;
        });
        Ok(())
    }

    /// Removes a host for good, when the owner unlinks it. Its questions end.
    pub fn detach(&self, host: &HostId) {
        let now = self.now();
        self.change(|fleet| fleet.remove(host, now));
        let hub = self.clone();
        tokio::spawn(async move { hub.tell().await });
    }

    /// Keeps a linked host out for a while that wants too much. Its connection
    /// has to end by itself.
    pub(crate) fn put_out(&self, host: &HostId) {
        let now = self.now();
        lock(&self.0.fleet).put_out(host, now);
    }

    /// Whether a linked host is kept out at the moment.
    pub(crate) fn is_out(&self, host: &HostId) -> bool {
        let now = self.now();
        lock(&self.0.fleet).is_out(host, now)
    }

    async fn follow(&self, host: HostId, connection: u64, mut events: mpsc::Receiver<OriginEvent>) {
        while let Some(event) = events.recv().await {
            let now = self.now();
            let applied = self.change(|fleet| fleet.apply(&host, connection, event, now));
            self.tell().await;
            if applied.is_none() {
                break;
            }
        }
        let now = self.now();
        self.change(|fleet| fleet.disconnect(&host, connection, now));
    }

    /// Changes the fleet and lets everybody know who only needs the latest state.
    fn change<T>(&self, change: impl FnOnce(&mut Fleet) -> T) -> T {
        let mut fleet = lock(&self.0.fleet);
        let result = change(&mut fleet);
        self.publish(&fleet);
        if fleet.links.wants_writer() {
            let hub = self.clone();
            tokio::spawn(async move { hub.write_links().await });
        }
        result
    }

    /// Tells the push side all news so far. Whoever made news waits here before it
    /// makes more, so a slow consumer holds the origins back.
    async fn tell(&self) {
        while lock(&self.0.fleet).has_news() {
            // Room comes first, because then the news go from one queue to the
            // other in one step, and no other connection gets between the two.
            let room = self.0.events.reserve().await;
            let mut fleet = lock(&self.0.fleet);
            let news = fleet.next_news();
            // Without a consumer they are dropped. Nobody waits for them then.
            if let (Ok(room), Some(news)) = (room, news) {
                room.send(news);
            }
        }
    }

    async fn write_links(&self) {
        loop {
            let lines = lock(&self.0.fleet).links.next();
            if lines.is_empty() {
                return;
            }
            // When the record cannot be written, the origins refuse to hand
            // over answers; nothing more to do here.
            let _ = self.0.record.write(lines).await;
        }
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

    /// Something that only the replies of some devices show has changed: whoever
    /// waits for news gets the state once more.
    pub(crate) fn stir(&self) {
        self.0.state.send_modify(|current| {
            let mut next = State::clone(current);
            next.rev = next.rev.saturating_add(1);
            next.now_ms = self.0.clock.wall_ms();
            *current = Arc::new(next);
        });
    }

    /// What the devices see. `now_ms` is the time of the last change; whoever
    /// sends it sets the current time.
    pub fn state(&self) -> watch::Receiver<Arc<State>> {
        self.0.state.subscribe()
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

    /// The way to an agent's terminal. After an error nothing was typed.
    pub fn terminal(&self, agent: &str, host: Option<HostId>) -> Result<Terminal> {
        Ok(Terminal {
            origin: lock(&self.0.fleet).terminal(agent, host)?,
            agent: agent.to_owned(),
        })
    }

    /// Writes what a device reported about its pushes. A receipt that is
    /// already in the record is left out, so a batch may be sent again.
    pub async fn receipts(&self, device: DeviceId, receipts: Vec<Event>) -> Result<()> {
        let place = Arc::clone(&self.0.batches)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let hub = self.clone();
        // A task of its own, so a device that hangs up leaves no batch between
        // written and remembered. One batch at a time: a repeated one has to
        // wait for the end of the first before it can be called known.
        let written = tokio::spawn(async move {
            let _place = place;
            let mut known = hub.0.receipts.lock().await;
            let new = known.unknown(device, receipts);
            if new.is_empty() {
                return Ok(());
            }
            let keys = Receipts::keys(&new);
            hub.0.record.write(new).await?;
            keys.into_iter().for_each(|key| known.remember(key));
            Ok(())
        });
        let written = async {
            written
                .await
                .map_err(|_| Error::Stopped("the receipts task"))?
        };
        within(DECISION, written).await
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

#[cfg(test)]
mod tests;
