//! What the socket reader hands to the worker, in arrival order. The queue is
//! bounded in bytes and pushing never waits: a reader that waits lets the core
//! drop output, which costs far more than what does not fit here.

use super::{
    link::{Channel, Core, Opening, Reading},
    wire::{Attached, End, Notice, ReadText, Refusal, Terminal},
};
use crate::{Error, Result};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// Output that arrived within this time is one event.
const TOGETHER: u64 = 10;
const PIECE: usize = 64 << 10;
/// What an item costs besides its bytes.
const ITEM: usize = 128;

#[derive(Debug)]
pub(crate) enum Item {
    /// Connected, with everything the core knows; live terminals are being attached.
    Up {
        at: Moment,
        core: Arc<Core>,
        terminals: Vec<Terminal>,
    },
    Notice {
        at: Moment,
        notice: Box<Notice>,
    },
    Attached {
        at: Moment,
        address: String,
        opening: Opening,
        /// No later than when it was asked for.
        asked: Moment,
        result: Result<Box<Attached>, Refusal>,
    },
    Read {
        at: Moment,
        address: String,
        reading: Reading,
        result: Result<ReadText, Refusal>,
    },
    /// The answer to [`Core::listen`]: the program has printed something, or there
    /// is another reason not to wait any longer.
    Stirred {
        at: Moment,
        address: String,
        printed: bool,
    },
    Data {
        at: Moment,
        channel: Channel,
        bytes: Vec<u8>,
    },
    /// The size of what follows on this channel.
    Size {
        at: Moment,
        channel: Channel,
        cols: u16,
        rows: u16,
    },
    /// The stream is over; without an end when a viewer closed it.
    Closed {
        at: Moment,
        channel: Channel,
        end: Option<End>,
    },
    /// Nothing more is kept of this stream for want of room.
    Dropped {
        at: Moment,
        channel: Channel,
    },
    /// Of each of these streams everything has been read that the core had passed
    /// on before the moment.
    Heard {
        at: Moment,
        streams: Vec<(Channel, Moment)>,
    },
    /// The reader itself was held up since `from`, and output has piled up: what
    /// comes now may have been printed at any time since.
    Away {
        from: Moment,
    },
    /// The wall clock stepped back to `wall`; moments go on from the last one.
    Clock {
        at: Moment,
        wall: Moment,
    },
    /// The connection ended; `at` is when the core was last heard.
    Down {
        at: Moment,
    },
}

impl Item {
    /// When it was read from the socket.
    pub fn at(&self) -> Option<Moment> {
        match self {
            Self::Up { at, .. }
            | Self::Notice { at, .. }
            | Self::Attached { at, .. }
            | Self::Read { at, .. }
            | Self::Stirred { at, .. }
            | Self::Data { at, .. }
            | Self::Size { at, .. }
            | Self::Closed { at, .. }
            | Self::Dropped { at, .. }
            | Self::Heard { at, .. }
            | Self::Clock { at, .. }
            | Self::Down { at } => Some(*at),
            Self::Away { .. } => None,
        }
    }
}

pub(crate) enum Popped {
    Item(Item),
    Idle,
    Closed,
}

#[derive(Debug)]
pub(crate) struct Queue {
    state: Mutex<State>,
    ready: Condvar,
    limit: usize,
}

#[derive(Debug, Default)]
struct State {
    /// Each with what it counts against the limit.
    items: VecDeque<(usize, Item)>,
    /// How many items have left the queue: the number of the first one in it.
    taken: usize,
    /// The number of the first item behind the last fact. Output may join an
    /// item from there on, but never pass a fact.
    behind_facts: usize,
    bytes: usize,
    streams: HashMap<Channel, Waiting>,
    /// Streams of which nothing is kept any more, as [`Queue::cut_off`] tells.
    cut_off: Vec<Channel>,
    /// The worker sleeps and has to be woken.
    asleep: bool,
    closed: bool,
}

/// What waits of one stream.
#[derive(Debug, Default)]
struct Waiting {
    bytes: usize,
    /// The number of its last item.
    last: usize,
}

impl Queue {
    pub fn new(limit: usize) -> Self {
        Self {
            state: Mutex::default(),
            ready: Condvar::new(),
            limit,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Terminal output; false when it was not taken. One stream may fill half
    /// of the queue, so that a program printing flat out costs only itself.
    pub fn push_data(&self, at: Moment, channel: Channel, bytes: &[u8]) -> bool {
        let mut guard = self.lock();
        let state = &mut *guard;
        let waiting = state.streams.entry(channel).or_default();
        let cost = bytes.len();
        if state.bytes + cost > self.limit || waiting.bytes + cost > self.limit / 2 {
            return false;
        }
        let last = waiting
            .last
            .checked_sub(state.taken)
            .filter(|_| waiting.bytes > 0 && waiting.last >= state.behind_facts)
            .and_then(|at| state.items.get_mut(at));
        let cost = match last {
            Some((
                counted,
                Item::Data {
                    at: first,
                    bytes: held,
                    ..
                },
            )) if held.len() + cost <= PIECE && at.since(*first) <= TOGETHER => {
                held.extend_from_slice(bytes);
                *counted += cost;
                cost
            }
            _ => {
                let cost = cost + ITEM;
                waiting.last = state.taken + state.items.len();
                let bytes = bytes.to_vec();
                let item = Item::Data { at, channel, bytes };
                state.items.push_back((cost, item));
                cost
            }
        };
        waiting.bytes += cost;
        state.bytes += cost;
        self.wake(guard);
        true
    }

    fn wake(&self, mut state: MutexGuard<'_, State>) {
        let asleep = std::mem::take(&mut state.asleep);
        drop(state);
        if asleep {
            self.ready.notify_one();
        }
    }

    /// Facts have a quarter of the limit to themselves. `size` is what the item
    /// took on the wire.
    pub fn push(&self, item: Item, size: usize) -> Result<()> {
        let mut state = self.lock();
        let cost = size + ITEM;
        // The worker must always learn that a connection ended.
        let ending = matches!(item, Item::Down { .. });
        if !ending && state.bytes + cost > self.limit + self.limit / 4 {
            return Err(Error::Overloaded);
        }
        if let Item::Dropped { channel, .. } = &item {
            state.cut_off.push(*channel);
        }
        state.bytes += cost;
        state.items.push_back((cost, item));
        state.behind_facts = state.taken + state.items.len();
        self.wake(state);
        Ok(())
    }

    pub fn pop(&self, wait: Duration) -> Popped {
        let until = Instant::now() + wait;
        let mut state = self.lock();
        loop {
            if let Some((cost, item)) = state.items.pop_front() {
                state.taken += 1;
                state.bytes -= cost;
                if let Item::Data { channel, .. } = &item
                    && let Some(waiting) = state.streams.get_mut(channel)
                {
                    waiting.bytes -= cost;
                    if waiting.bytes == 0 {
                        state.streams.remove(channel);
                    }
                }
                return Popped::Item(item);
            }
            if state.closed {
                return Popped::Closed;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Popped::Idle;
            }
            state.asleep = true;
            state = self
                .ready
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Streams that were cut off since the last call. Their [`Item::Dropped`] comes in
    /// its turn, which may be seconds from now.
    pub fn cut_off(&self) -> Vec<Channel> {
        std::mem::take(&mut self.lock().cut_off)
    }

    /// Bytes waiting for the worker.
    pub fn waiting(&self) -> usize {
        self.lock().bytes
    }

    /// Whether output of this stream still waits.
    pub fn holds(&self, channel: Channel) -> bool {
        self.lock().streams.contains_key(&channel)
    }

    /// Nothing more will come; what is queued is still handed out.
    pub fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
