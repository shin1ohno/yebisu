//! The thread that turns what one core sent into events, in order.

use super::{
    Shared, Sink,
    aside::Reads,
    terminal::{Desk, Tracked},
};
use crate::core::{
    link::{Channel, Core, Opening},
    queue::{Item, Popped, Queue},
    wire::{Attached, Change, Notice, Refusal, Terminal},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Event, Moment, TerminalUid};

/// How often terminals are looked after while something is about to happen, and
/// while nothing is. The queue should be empty then, but a busy one does not
/// put it off for longer than this.
const SOON: Duration = Duration::from_millis(4);
const LATER: Duration = Duration::from_millis(100);
/// Items that are older when they leave the queue say that this thread is
/// behind.
const BEHIND: u64 = 1000;
/// After the queue ran empty more is let come together: waking for every line a
/// program prints costs more than the work itself.
const REST: Duration = Duration::from_millis(10);
/// Screens are compared one after the other, at most this often: 300 terminals
/// in a minute.
const COMPARE: Duration = Duration::from_millis(200);

pub(super) struct Worker {
    shared: Arc<Shared>,
    queue: Arc<Queue>,
    sink: Box<dyn Sink>,
    core: Option<Arc<Core>>,
    /// The last core there was: its id, process and start.
    before: Option<(String, u32, Moment)>,
    /// When a connection ended, perhaps because this recorder stops.
    left: Option<Moment>,
    generation: u32,
    /// By address, until their end is recorded.
    terminals: BTreeMap<String, Tracked>,
    streams: HashMap<Channel, String>,
    /// Ended ones the core still lists.
    done: HashSet<TerminalUid>,
    reads: Reads,
    /// The moment of the last item worked through.
    reached: Moment,
    /// Terminals that no viewer may join now.
    aside: u64,
    ticked: Instant,
    pause: Duration,
    compared: Instant,
}

/// The terminal at `$address` and what it needs, as two separate borrows.
macro_rules! desk {
    ($worker:ident, $at:expr) => {
        &mut Desk {
            sink: &mut *$worker.sink,
            core: $worker.core.as_deref(),
            shared: &$worker.shared,
            at: $at,
            reads: &mut $worker.reads,
        }
    };
}

impl Worker {
    pub fn new(shared: Arc<Shared>, queue: Arc<Queue>, sink: Box<dyn Sink>) -> Self {
        Self {
            shared,
            queue,
            sink,
            core: None,
            before: None,
            left: None,
            generation: 0,
            terminals: BTreeMap::new(),
            streams: HashMap::new(),
            done: HashSet::new(),
            reads: Reads::new(),
            reached: Moment(0),
            aside: 0,
            ticked: Instant::now(),
            pause: LATER,
            compared: Instant::now(),
        }
    }

    pub fn run(mut self) {
        yield_to_programs();
        loop {
            match self.queue.pop(self.pause) {
                Popped::Item(item) => {
                    self.join_again();
                    self.work(item);
                }
                Popped::Idle => {}
                Popped::Closed => break,
            }
            // Two streams of a terminal can be compared once both are worked
            // through, which is just before the queue is empty.
            let empty = self.queue.waiting() == 0;
            let since = self.ticked.elapsed();
            if since >= LATER || (empty && since >= self.pause) {
                self.tick();
            }
            if empty {
                thread::sleep(REST.min(self.pause));
            }
        }
        // The next recorder finds an interruption of its own, but it cannot know
        // of one that is open now.
        let at = self.shared.now();
        for terminal in self.terminals.values_mut() {
            terminal.flush(desk!(self, at));
            terminal.last_look(desk!(self, at));
        }
    }

    /// Asks for new streams in place of those that were cut off, before everything
    /// that waits is worked off: what is printed until then is lost.
    fn join_again(&mut self) {
        for channel in self.queue.cut_off() {
            let at = self.shared.now();
            self.on(
                channel,
                |terminal, desk| terminal.join_again(desk, channel),
                at,
            );
        }
    }

    fn work(&mut self, item: Item) {
        self.reached = item.at().unwrap_or(self.reached);
        match item {
            Item::Data {
                at,
                channel,
                bytes,
                sure,
            } => {
                self.on(
                    channel,
                    |terminal, desk| terminal.data(desk, channel, &bytes, sure),
                    at,
                );
            }
            Item::Settled { at } => {
                for terminal in self.terminals.values_mut() {
                    terminal.release(desk!(self, at));
                }
            }
            Item::Size {
                at,
                channel,
                cols,
                rows,
            } => {
                let is_main = |terminal: &Tracked| {
                    terminal.main.as_ref().is_some_and(|m| m.channel == channel)
                };
                self.on(
                    channel,
                    |terminal, desk| {
                        if is_main(terminal) {
                            terminal.resize(desk, cols, rows);
                        }
                    },
                    at,
                );
            }
            Item::Closed { at, channel, end } => {
                self.on(
                    channel,
                    |terminal, desk| terminal.closed(desk, channel, end),
                    at,
                );
                self.streams.remove(&channel);
            }
            Item::Dropped { at, channel } => {
                self.on(
                    channel,
                    |terminal, desk| terminal.dropped(desk, channel),
                    at,
                );
            }
            Item::Attached {
                at,
                address,
                opening,
                asked,
                result,
            } => self.attached(at, &address, opening, asked, result),
            Item::Heard { at, streams } => {
                for (channel, until) in streams {
                    self.on(
                        channel,
                        |terminal, desk| terminal.prove(desk, channel, until),
                        at,
                    );
                }
            }
            Item::Read {
                at,
                address,
                reading,
                result,
            } => {
                self.reads.open = self.reads.open.saturating_sub(1);
                self.with(
                    &address,
                    |terminal, desk| terminal.read(desk, reading, result),
                    at,
                );
            }
            Item::Stirred {
                at,
                address,
                printed,
            } => self.with(&address, |terminal, _| terminal.stirred(printed), at),
            Item::Notice { at, notice } => match *notice {
                Notice::Changed {
                    address,
                    change: Change::Created(listed),
                } if address == listed.address => self.created(at, &listed),
                Notice::Changed { address, change } => {
                    self.with(&address, |terminal, desk| terminal.change(desk, change), at);
                }
                Notice::Missed(snapshot) => self.list(at, &snapshot.terminals, false),
            },
            Item::Up {
                at,
                core,
                terminals,
            } => self.up(at, core, &terminals),
            Item::Away { from } => {
                for terminal in self.terminals.values_mut() {
                    terminal.away(from);
                }
            }
            Item::Clock { at, wall } => {
                for terminal in self.terminals.values_mut() {
                    terminal.put(desk!(self, at), Event::Clock(wall));
                }
            }
            // The recorder hung up itself. What comes from now on is missing
            // because it is not running, and the next one will say so.
            // It ends the last one itself, and misses nothing by that. When another
            // one follows, which was waiting in the queue, this was not the last.
            Item::Down { at } if self.shared.stopping() => self.left = Some(at),
            Item::Down { at } => self.down(at),
        }
    }

    fn down(&mut self, at: Moment) {
        self.core = None;
        self.streams.clear();
        self.reads.open = 0;
        for terminal in self.terminals.values_mut() {
            terminal.down(desk!(self, at));
        }
    }

    fn on(&mut self, channel: Channel, act: impl FnOnce(&mut Tracked, &mut Desk<'_>), at: Moment) {
        if let Some(address) = self.streams.get(&channel).cloned() {
            self.with(&address, act, at);
        }
    }

    fn with(&mut self, address: &str, act: impl FnOnce(&mut Tracked, &mut Desk<'_>), at: Moment) {
        let Some(terminal) = self.terminals.get_mut(address) else {
            return;
        };
        act(terminal, desk!(self, at));
        if terminal.end.is_some() {
            terminal.advance(desk!(self, at));
        }
        if terminal.is_restless() {
            self.pause = SOON;
        }
        if terminal.done {
            self.done.insert(terminal.uid);
            self.terminals.remove(address);
        }
    }

    fn attached(
        &mut self,
        at: Moment,
        address: &str,
        opening: Opening,
        asked: Moment,
        result: Result<Box<Attached>, Refusal>,
    ) {
        let generation = self.generation;
        let channel = result.as_ref().ok().map(|attached| Channel {
            generation,
            number: attached.channel,
        });
        if let Some(channel) = channel {
            if !self.terminals.contains_key(address) {
                if let Some(core) = &self.core {
                    // An error means that the stream has ended already.
                    let _ = core.link.leave(channel);
                }
                return;
            }
            self.streams.insert(channel, address.to_owned());
        }
        self.with(
            address,
            |terminal, desk| match opening {
                Opening::First | Opening::Again => {
                    terminal.attached(desk, generation, asked, result);
                }
                Opening::Check => terminal.attached_second(desk, channel, result),
            },
            at,
        );
    }

    fn up(&mut self, at: Moment, core: Arc<Core>, terminals: &[Terminal]) {
        self.shared
            .counters
            .connections
            .fetch_add(1, Ordering::Relaxed);
        if let Some(at) = self.left.take() {
            self.down(at);
        }
        self.generation = core.link.generation;
        self.reads.open = 0;
        if let Some((id, pid, started)) = &self.before {
            if *id != core.id {
                for mut terminal in std::mem::take(&mut self.terminals).into_values() {
                    terminal.abandoned(desk!(self, at));
                }
            }
            // The clock behind `started` may have been set meanwhile.
            if *pid != core.pid || started.0.abs_diff(core.started.0) > 1000 {
                for terminal in self.terminals.values_mut() {
                    terminal.core_restarted();
                }
            }
        }
        self.before = Some((core.id.clone(), core.pid, core.started));
        self.core = Some(core);
        self.list(at, terminals, true);
    }

    /// Everything the core knows. `asked`: the reader has asked for the streams.
    fn list(&mut self, at: Moment, terminals: &[Terminal], asked: bool) {
        let listed: HashMap<&str, Moment> = terminals
            .iter()
            .map(|terminal| (terminal.address.as_str(), terminal.created()))
            .collect();
        let gone: Vec<String> = self
            .terminals
            .values()
            .filter(|t| listed.get(t.address.as_str()) != Some(&t.created))
            .map(|terminal| terminal.address.clone())
            .collect();
        for address in gone {
            self.with(&address, |terminal, _| terminal.removed(), at);
            if listed.contains_key(address.as_str()) {
                // Another terminal has its address; it has to make room.
                self.terminals.remove(&address);
            }
        }
        let mut still = HashSet::new();
        for listed in terminals.iter().filter(|terminal| terminal.is_local()) {
            if !self.terminals.contains_key(&listed.address) {
                // One that has ended is recorded at the time it ran.
                let at = match listed.finished_ms {
                    Some(_) => listed.created().min(at),
                    None => at,
                };
                if let Some(uid) = self.track(at, listed, false) {
                    still.insert(uid);
                }
            }
            self.with(
                &listed.address,
                |terminal, desk| terminal.listed(desk, listed, asked),
                at,
            );
        }
        self.done.retain(|uid| still.contains(uid));
    }

    fn created(&mut self, at: Moment, listed: &Terminal) {
        if self.terminals.contains_key(&listed.address) {
            // Addresses are not used twice; whatever this is, it is another one.
            self.with(&listed.address, |terminal, _| terminal.removed(), at);
            self.terminals.remove(&listed.address);
        }
        self.track(at, listed, true);
        self.with(
            &listed.address,
            |terminal, desk| {
                terminal.know(desk, listed);
                terminal.sit_down(desk, listed, true);
            },
            at,
        );
    }

    /// Begins or resumes a recording. Returns its uid when it is complete already.
    fn track(&mut self, at: Moment, listed: &Terminal, prompt: bool) -> Option<TerminalUid> {
        let core = self.core.clone()?;
        let record = listed.record(&core.session.name, &core.id);
        if !(self.shared.wanted)(&record) {
            return None;
        }
        let uid = TerminalUid::new(
            self.shared.host,
            &core.id,
            &listed.address,
            listed.created(),
        );
        if self.done.contains(&uid) {
            return Some(uid);
        }
        let mut terminal = Tracked::new(uid, record, prompt);
        if !terminal.begin(desk!(self, at)) {
            self.done.insert(uid);
            return Some(uid);
        }
        self.terminals.insert(listed.address.clone(), terminal);
        None
    }

    fn tick(&mut self) {
        let at = self.shared.now();
        let every = self.shared.compare_every;
        let compares = self.compared.elapsed() > every.min(COMPARE)
            && self.terminals.values().all(|t| t.second.is_none());
        if compares
            && let Some(terminal) = self
                .terminals
                .values_mut()
                .filter(|terminal| terminal.is_due(every))
                .min_by_key(|terminal| (terminal.turned.is_none(), terminal.checked))
        {
            self.compared = Instant::now();
            terminal.check(desk!(self, at));
        }
        let queue = self.queue.clone();
        let late = queue.waiting() > 0 && at.since(self.reached) > BEHIND;
        for terminal in self.terminals.values_mut() {
            terminal.tick(desk!(self, at), &|channel| queue.holds(channel), late);
        }
        let ended = self.terminals.extract_if(.., |_, terminal| terminal.done);
        self.done.extend(ended.map(|(_, terminal)| terminal.uid));
        self.count_aside();
        let restless = self.terminals.values().any(Tracked::is_restless);
        self.pause = if restless { SOON } else { LATER };
        self.ticked = Instant::now();
    }
}

impl Worker {
    /// Tells the status how many terminals are only looked at.
    fn count_aside(&mut self) {
        let is_aside = |terminal: &&Tracked| terminal.aside.is_some();
        let now = self.terminals.values().filter(is_aside).count() as u64;
        let before = std::mem::replace(&mut self.aside, now);
        // Other workers count theirs in the same place; it wraps on its way.
        let more = now.wrapping_sub(before);
        let counter = &self.shared.counters.aside;
        counter.fetch_add(more, Ordering::Relaxed);
    }
}

/// The queue can wait, the terminals' programs should not: on a busy host this
/// thread is served after them. The reader stays as it is, or the core would
/// drop output.
fn yield_to_programs() {
    // Elsewhere this would change the whole process.
    #[cfg(target_os = "linux")]
    {
        // Without it the work is the same, only less polite.
        let _ = rustix::process::nice(10);
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
