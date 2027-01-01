//! One connection's questions, read and answered on a thread of its own
//! (the shape of `core/herdr_doc_sync.rs`): a core call can wait for
//! herdr-core's call timeout, so neither the UI thread nor the terminal's
//! worker makes one.
//!
//! The thread reads every slot once; afterwards a slot is read again on its
//! `doc` event, and in turn at every poll whatever the events do.
//!
//! An answer is read from a bounded queue in order. Right before the write
//! the slot is read once more and compared with what was drawn, the answer is
//! put on the device's disk, and the write itself names the drawn version, so
//! a question that changed at any moment gets nothing. No answer is sent a
//! second time.
use super::{
    Name, SLOTS,
    book::Book,
    journal::{self, Journal},
    ledger::{self, Boot, NotSent, Task, Wrote},
    model::Body,
    notice, parse, parse_name, slot_name,
};
use serde_json::Value;
use sheprd_core_client::{
    Core, CoreBackend, Error as CoreError,
    event::{Notice, TerminalChange},
    wire::Doc,
};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};

/// Answers waiting for the thread.
const QUEUE: usize = SLOTS as usize;
/// Documents read side by side: the first reading of a night's questions
/// takes a few round trips, not one for each.
const PARALLEL: usize = 8;
/// Slots a poll reads in turn although no event named them.
const SWEEP: u8 = 8;
/// How long one wait for events lasts: while the deck is open, and before.
const WAIT_OPEN: Duration = Duration::from_millis(50);
const WAIT: Duration = Duration::from_millis(250);

/// Every connection so far.
static LINKS: AtomicU64 = AtomicU64::new(1);

/// How a connection is read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    /// The deck's own connection: it is ended with this thread, and its
    /// terminals are listed here. Another's is only borrowed.
    pub(crate) owned: bool,
    /// The longest a slot goes unread while the deck is open, and before.
    pub(crate) poll_open: Duration,
    pub(crate) poll: Duration,
}

impl Plan {
    pub(crate) fn new(owned: bool) -> Self {
        Self {
            owned,
            poll_open: Duration::from_secs(5),
            poll: Duration::from_secs(30),
        }
    }
}

/// What the UI asks for, by the ledger's ticket.
#[derive(Clone, Copy, Debug)]
enum Order {
    Answer(u64),
    TakeBack(u64),
}

/// The orders of one thread. When it ends, for whatever reason and before
/// or after it was connected, those nobody obeyed are settled as not sent:
/// an answer that only its thread knew of would keep its question off the
/// deck for good.
struct Orders {
    queue: Receiver<Order>,
    ended: Arc<AtomicBool>,
    book: Book,
}

impl Drop for Orders {
    fn drop(&mut self) {
        // First, so that `Link::answer` refuses what comes after the drain.
        self.ended.store(true, Ordering::Release);
        while let Ok(order) = self.queue.try_recv() {
            if let Order::Answer(ticket) = order {
                self.book.refuse(ticket, NotSent::LinkLost);
            }
        }
    }
}

/// Why a reading ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It was connected, and then no longer.
    Lost,
    /// The host runs no session that could be read.
    NoSession,
    /// It could not be connected.
    Failed,
}

/// The running thread. Dropping it stops it without waiting: the UI thread
/// drops it. The thread then closes its reading in the book, which settles
/// every answer it had not begun as not sent.
pub(crate) struct Link {
    queue: SyncSender<Order>,
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    why: Arc<OnceLock<Ended>>,
    open: Arc<AtomicBool>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Link {
    /// Reads `connect`'s core into `book` until dropped or the link is lost.
    /// `ending` runs on the thread when it ends, whatever ended it.
    pub(crate) fn start(
        plan: Plan,
        book: Book,
        journal: Journal,
        connect: impl FnOnce() -> crate::Result<CoreBackend> + Send + 'static,
        ending: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (queue, orders) = mpsc::sync_channel(QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicBool::new(false));
        let (stopping, lively) = (stop.clone(), open.clone());
        let why = Arc::new(OnceLock::new());
        let told = why.clone();
        // Taken here, in the order the links were asked for and not in the
        // order their dials end.
        let link = LINKS.fetch_add(1, Ordering::Relaxed);
        let orders = Orders {
            queue: orders,
            ended: ended.clone(),
            book: book.clone(),
        };
        std::thread::Builder::new()
            .name("yebisu-ask".into())
            .spawn(move || {
                // Declared first, so dropped last: `ending` has run by then.
                let orders = orders;
                let connected = connect();
                let ended = match &connected {
                    Ok(_) => Ended::Lost,
                    Err(crate::Error::NoDefaultSession) => Ended::NoSession,
                    Err(_) => Ended::Failed,
                };
                match connected {
                    Ok(backend) => {
                        let boot = Boot {
                            core: backend.core().hello().core.id.clone(),
                            link,
                        };
                        let mut worker = Worker {
                            backend,
                            boot,
                            book,
                            journal,
                            plan,
                            orders: &orders,
                            stop: stopping,
                            open: lively,
                            dirty: BTreeSet::new(),
                            unread: (0..SLOTS).collect(),
                            next: 0,
                        };
                        worker.run();
                    }
                    Err(error) => tracing::warn!(%error, "answer deck connection"),
                }
                let _ = told.set(ended);
                ending();
            })?;
        Ok(Self {
            queue,
            stop,
            ended,
            why,
            open,
        })
    }

    /// Hands a queued answer over; false when the queue is full or the
    /// thread ended, and nothing will be written.
    pub(crate) fn answer(&self, ticket: u64) -> bool {
        // Asked again afterwards: the thread may have drained its queue
        // between the two. Then the ticket is refused twice, which is once.
        !self.ended() && self.queue.try_send(Order::Answer(ticket)).is_ok() && !self.ended()
    }

    /// Asks for an unconfirmed answer back.
    pub(crate) fn take_back(&self, ticket: u64) -> bool {
        !self.ended() && self.queue.try_send(Order::TakeBack(ticket)).is_ok()
    }

    /// Why it ended, once it did.
    pub(crate) fn why(&self) -> Option<Ended> {
        self.why.get().copied().filter(|_| self.ended())
    }

    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// While the deck is open its questions are read more often.
    pub(crate) fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::Release);
    }
}

struct Worker<'a> {
    backend: CoreBackend,
    boot: Boot,
    book: Book,
    journal: Journal,
    plan: Plan,
    orders: &'a Orders,
    stop: Arc<AtomicBool>,
    open: Arc<AtomicBool>,
    /// Documents to read again.
    dirty: BTreeSet<Name>,
    /// Slots that were never read on this connection.
    unread: BTreeSet<u8>,
    /// The next slot of the regular reading.
    next: u8,
}

/// Closes the reading and ends an owned connection, on a panic too.
struct Closing {
    book: Book,
    boot: Boot,
    owned: Option<CoreBackend>,
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(backend) = &self.owned {
            backend.core().disconnect();
        }
        self.book.close(&self.boot);
    }
}

impl Worker<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.backend.core().is_lost()
    }

    fn run(&mut self) {
        // A dial that took so long that its link was given up, or another
        // one reads in its place, touches nothing of it.
        if self.stopped() || !self.book.open(self.boot.clone()) {
            if self.plan.owned {
                self.backend.core().disconnect();
            }
            return;
        }
        let _closing = Closing {
            book: self.book.clone(),
            boot: self.boot.clone(),
            owned: self.plan.owned.then(|| self.backend.clone()),
        };
        // Before the first reading, so no change after it goes unheard.
        let mut events = self.backend.core().subscribe().ok();
        let mut terminals_due = true;
        self.dirty.extend((0..SLOTS).map(Name::Slot));
        self.read_dirty();
        self.fence();
        let mut polled = Instant::now();
        let mut fence_due = false;
        while !self.stopped() {
            self.obey_all();
            let open = self.open.load(Ordering::Acquire);
            let period = if open {
                self.plan.poll_open
            } else {
                self.plan.poll
            };
            if polled.elapsed() >= period {
                polled = Instant::now();
                terminals_due = true;
                fence_due = true;
                self.poll_due(events.is_some());
                if events.is_none() {
                    events = self.backend.core().subscribe().ok();
                }
            }
            if self.plan.owned && std::mem::take(&mut terminals_due) {
                self.read_terminals();
            }
            self.read_dirty();
            if std::mem::take(&mut fence_due) {
                self.fence();
            }
            self.book.tick(Instant::now());
            let wait = if open { WAIT_OPEN } else { WAIT };
            match events.as_mut().map(|events| events.next(wait)) {
                Some(Ok(notices)) => {
                    for notice in &notices {
                        terminals_due |= self.news(notice);
                    }
                }
                // Polled from now on; opened again at the next poll.
                Some(Err(_)) => events = None,
                None => {
                    if let Ok(order) = self.orders.queue.recv_timeout(wait) {
                        self.obey(order);
                    }
                }
            }
        }
    }

    /// What the regular reading reads: slots no read has reached yet, those
    /// an answer waits on, a few others in turn, and everything known while
    /// no event can tell of a change.
    fn poll_due(&mut self, events: bool) {
        self.dirty
            .extend(self.unread.iter().copied().map(Name::Slot));
        self.dirty
            .extend(self.book.watched().into_iter().map(Name::Slot));
        if !events {
            self.dirty
                .extend(self.book.held().into_iter().map(Name::Slot));
        }
        for _ in 0..SWEEP {
            self.dirty.insert(Name::Slot(self.next));
            self.next = (self.next + 1) % SLOTS;
        }
    }

    /// Notes what `notice` makes stale; true when terminals changed.
    fn news(&mut self, notice: &Notice) -> bool {
        match notice {
            Notice::Doc {
                name,
                machine: None,
                version,
                ..
            } => {
                if let Some(name) = parse_name(name) {
                    let held = match name {
                        Name::Slot(slot) => self.book.version(slot),
                        Name::Recommendation(_) => None,
                    };
                    if held.is_none_or(|held| *version > held) {
                        self.dirty.insert(name);
                    }
                }
                false
            }
            Notice::Missed { .. } => {
                self.dirty.extend((0..SLOTS).map(Name::Slot));
                true
            }
            Notice::Event(event) => matches!(
                event.change,
                TerminalChange::Status { .. }
                    | TerminalChange::Finished(_)
                    | TerminalChange::Lost(_)
                    | TerminalChange::Removed
            ),
            Notice::Doc { .. } | Notice::Heartbeat { .. } => false,
        }
    }

    fn read_terminals(&mut self) {
        // A failed list only skips this poll.
        if let Ok(list) = self.backend.core().list(false) {
            let blocked =
                notice::from_terminals(crate::shell::herdr2_frame::HERDR2_SESSION, &list.terminals);
            self.book.blocked(&self.boot, blocked);
        }
    }

    /// Reads what is due, a few documents at a time; an answer never waits
    /// for more than one batch.
    fn read_dirty(&mut self) {
        while !self.dirty.is_empty() && !self.stopped() {
            self.obey_all();
            let batch = (0..PARALLEL)
                .map_while(|_| self.dirty.pop_first())
                .collect::<Vec<_>>();
            let began = Instant::now();
            let read = read_side_by_side(self.backend.core(), &batch);
            for (name, doc) in batch.into_iter().zip(read) {
                match doc {
                    Ok(doc) => self.take(name, &doc, began),
                    // Read again at the next poll, or on the next event.
                    Err(error) => tracing::info!(%error, "answer deck read"),
                }
            }
        }
    }

    fn take(&mut self, name: Name, doc: &Doc, began: Instant) {
        match name {
            Name::Slot(number) => {
                let slot = parse::slot(&doc.value, doc.version);
                self.book.slot(&self.boot, number, slot, began);
                if self.unread.remove(&number) && self.unread.is_empty() {
                    self.book.loaded(&self.boot);
                }
                if self.book.wants_recommendation(number) {
                    self.dirty.insert(Name::Recommendation(number));
                }
            }
            Name::Recommendation(number) => {
                let recommendation = parse::recommendation(&doc.value)
                    .inspect_err(|error| tracing::info!(%error, "recommendation"))
                    .unwrap_or_default();
                self.book.recommendation(&self.boot, number, recommendation);
            }
        }
    }

    fn obey_all(&mut self) {
        while !self.stopped()
            && let Ok(order) = self.orders.queue.try_recv()
        {
            self.obey(order);
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::Answer(ticket) => self.answer(ticket),
            Order::TakeBack(ticket) => self.take_back(ticket),
        }
    }

    /// One answer, start to end: never sent again, whatever happens.
    fn answer(&mut self, ticket: u64) {
        let Some(task) = self.book.begin(ticket, &self.boot) else {
            return;
        };
        let slot = task.drawn.slot;
        let wrote = self.write(&task);
        tracing::info!(slot, ?wrote, "answer");
        self.book.wrote(ticket, wrote);
        self.dirty.insert(Name::Slot(slot));
    }

    /// Reads slot `number` into the book.
    fn read(&mut self, number: u8) -> Result<super::model::Slot, CoreError> {
        let began = Instant::now();
        let doc = self.backend.core().doc_get(&slot_name(number))?;
        let slot = parse::slot(&doc.value, doc.version);
        self.book.slot(&self.boot, number, slot.clone(), began);
        Ok(slot)
    }

    fn write(&mut self, task: &Task) -> Wrote {
        let drawn = &task.drawn;
        match self.read(drawn.slot) {
            Ok(slot) if drawn.holds(&self.boot, &slot) => {}
            Ok(_) => return Wrote::Conflict,
            Err(CoreError::Lost) => return Wrote::Nothing(NotSent::LinkLost),
            Err(_) => return Wrote::Nothing(NotSent::ReadFailed),
        }
        let row = journal::answer(&task.answer_id, drawn, &task.reply.choice, super::now_ms());
        if !self.journal.commit(row) {
            return Wrote::Nothing(NotSent::Record);
        }
        match self.set(drawn.slot, &ledger::document(task), drawn.version) {
            Set::Done => Wrote::Accepted,
            Set::Conflict => {
                // Before the outcome is told, so both are drawn together.
                let _ = self.read(drawn.slot);
                Wrote::Conflict
            }
            Set::Refused => Wrote::Nothing(NotSent::Refused),
            Set::Busy => Wrote::Nothing(NotSent::Busy),
            Set::Unknown => Wrote::Unknown,
        }
    }

    fn set(&self, number: u8, value: &Value, version: u64) -> Set {
        let core = self.backend.core();
        match core.doc_set(&slot_name(number), value, version) {
            Ok(_) => Set::Done,
            Err(CoreError::Refused {
                kind: Some(kind), ..
            }) if kind == "conflict" => Set::Conflict,
            // The core or this client refused before anything was written.
            Err(CoreError::Refused { .. } | CoreError::Frame(_) | CoreError::Json(_)) => {
                Set::Refused
            }
            Err(CoreError::Busy) => Set::Busy,
            // Sent, and no answer to it was read.
            Err(_) => Set::Unknown,
        }
    }

    /// Writes the question over an answer nobody took, if it is still this
    /// very answer that stands in the slot.
    fn take_back(&mut self, ticket: u64) {
        let Some((number, question, answer_id)) = self.book.begin_take_back(ticket) else {
            return;
        };
        self.dirty.insert(Name::Slot(number));
        let taken = match self.backend.core().doc_get(&slot_name(number)) {
            Ok(doc) => {
                let slot = parse::slot(&doc.value, doc.version);
                let own = matches!(&slot.body, Body::Answered(answered)
                    if answered.answer_id.as_deref() == Some(answer_id.as_str()));
                if own {
                    self.set(number, &question, doc.version)
                } else {
                    Set::Conflict
                }
            }
            Err(_) => Set::Refused,
        };
        tracing::info!(slot = number, ?taken, "take back");
        if taken == Set::Done {
            // The question is on the deck before its answer is off it.
            let _ = self.read(number);
        }
        if taken != Set::Unknown {
            self.book.took_back(ticket, taken == Set::Done);
        }
    }

    /// Settles the writes whose connection ended without a reply. What was
    /// sent may still arrive, so the same question is written over the
    /// version just read: after that the old write can only be refused.
    fn fence(&mut self) {
        for (ticket, drawn) in self.book.to_fence(&self.boot) {
            if self.stopped() {
                return;
            }
            // The reading itself settles every other content of the slot.
            let Ok(slot) = self.read(drawn.slot) else {
                continue;
            };
            let Some(card) = slot.card().filter(|_| drawn.same_card(&slot)) else {
                continue;
            };
            let question = parse::open_document(&card.id, &card.raw);
            let fenced = self.set(drawn.slot, &question, slot.version);
            tracing::info!(slot = drawn.slot, ?fenced, "fence");
            if fenced == Set::Done {
                // The new version is on the card before it can be answered.
                let _ = self.read(drawn.slot);
                self.book.fenced(ticket);
            }
        }
    }
}

/// How one `doc.set` ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Done,
    /// The slot was at another version: nothing was written.
    Conflict,
    /// Nothing was written.
    Refused,
    Busy,
    /// No reply was read: written or not, nobody knows.
    Unknown,
}

/// Reads each document of `batch`, side by side when there are several.
fn read_side_by_side(core: &Core, batch: &[Name]) -> Vec<Result<Doc, CoreError>> {
    if let [name] = batch {
        return vec![core.doc_get(&name.document())];
    }
    std::thread::scope(|scope| {
        let readers = batch
            .iter()
            .map(|name| {
                std::thread::Builder::new()
                    .name("yebisu-ask-read".into())
                    .spawn_scoped(scope, move || core.doc_get(&name.document()))
            })
            .collect::<Vec<_>>();
        readers
            .into_iter()
            .zip(batch)
            .map(|(reader, name)| match reader.map(|reader| reader.join()) {
                Ok(Ok(doc)) => doc,
                // No thread for it, or it panicked: read it here.
                _ => core.doc_get(&name.document()),
            })
            .collect()
    })
}

#[cfg(all(test, unix))]
#[path = "worker_live_tests.rs"]
mod live_tests;
#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
