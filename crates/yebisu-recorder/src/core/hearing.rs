//! Until when a connection has brought everything: the proof on which the start
//! of every gap rests.
//!
//! A question is asked now and then. That its answer has come proves nothing yet:
//! the core sends answers before output that waits. But of the way it sends, in
//! the versions I know, three things follow for each stream that has credit left:
//!
//! - Two answers next to each other, the second asked for once the first was read,
//!   have nothing between them: the core works in one thread, so when it had sent
//!   the first it looked for more, and no stream had any.
//! - Streams with output take turns by their number. One that was passed over had
//!   none.
//! - A frame shorter than the longest was all that its stream had.
//!
//! What had been passed on before the question was asked is read then. While the
//! core drops the output of a viewer that is far behind, or withholds it, its
//! stream looks empty as well: see [`crate::capture`], where that is weighed.
//!
//! The same three tell of output whether an event may belong before it. A new size
//! is said on the stream of events, and the core passes it on before anything that
//! the program prints for it. When both wait, the turn decides which is sent first.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// Bytes a stream may bring before it is given more.
const WINDOW: usize = 256 << 10;
/// The most that one frame of output holds.
const CHUNK: usize = 16 << 10;
/// How often it is asked. A loss that comes later cannot be dated better.
pub(crate) const BEAT: Duration = Duration::from_secs(1);
/// Questions in one beat, one after the other, until every stream has its proof.
/// Where output comes in between it proves the rest before long, so more of them
/// would only cost the core time.
const MOST: u32 = 3;
/// What a program printed may be on its way to the core for as long: on a busy
/// host it is read late from the terminal. That much is taken off every proof.
const UNDER_WAY: u64 = 1_000;

pub(crate) struct Hearing {
    /// Bytes that may have been read of a stream without new credit for them.
    owed: usize,
    beat: Instant,
    /// Questions of this beat.
    asked: u32,
    /// When the question was asked that is not answered yet.
    open: Option<Moment>,
    /// When the last one was asked that is.
    answered: Option<Moment>,
    /// Nothing came after its answer.
    silent: bool,
    /// The stream whose turn it was last.
    turn: u32,
    /// The stream of events, and whether one may have waited when the core chose
    /// what came last.
    events: Option<(u32, Stream)>,
    waits: bool,
    /// Every stream has its proof of this beat.
    done: bool,
    streams: BTreeMap<u32, Stream>,
    found: Vec<(u32, Moment)>,
}

struct Stream {
    /// Marks between its output may cut a frame short.
    marked: bool,
    proven: bool,
    /// Bytes read since the last answered question was asked, and since the one
    /// after it.
    read: usize,
    later: usize,
}

impl Stream {
    fn new(marked: bool) -> Self {
        Self {
            marked,
            proven: false,
            // The word on it may have come after some of its output.
            read: WINDOW,
            later: WINDOW,
        }
    }

    fn brings(&mut self, bytes: usize) {
        self.read = self.read.saturating_add(bytes);
        self.later = self.later.saturating_add(bytes);
    }

    /// Whether the core may still send `more` bytes for certain.
    fn may(&self, owed: usize, more: usize) -> bool {
        self.read + more + owed < WINDOW
    }
}

/// What was passed on before this moment is not under way any more at `asked`.
pub(crate) fn allow(asked: Moment) -> Moment {
    Moment(asked.0.saturating_sub(UNDER_WAY))
}

impl Hearing {
    /// `owed`: at most so many bytes of a stream are read without new credit for
    /// them when a question is asked.
    pub fn new(owed: usize, now: Instant) -> Self {
        Self {
            owed,
            beat: now.checked_sub(BEAT).unwrap_or(now),
            asked: 0,
            open: None,
            answered: None,
            silent: false,
            turn: 0,
            events: None,
            waits: false,
            done: true,
            streams: BTreeMap::new(),
            found: Vec::new(),
        }
    }

    /// The core has said that it opened this stream.
    pub fn open(&mut self, channel: u32, marked: bool) {
        self.streams.insert(channel, Stream::new(marked));
        self.done = false;
    }

    /// The core has said that it sends events on this stream.
    pub fn open_events(&mut self, channel: u32) {
        self.events = Some((channel, Stream::new(false)));
        self.waits = true;
    }

    /// Whether everything that was read stands where it belongs: no event comes that
    /// the core had passed on before any of it.
    pub fn is_in_order(&self) -> bool {
        !self.waits
    }

    pub fn close(&mut self, channel: u32) {
        self.streams.remove(&channel);
        self.done = self.streams.values().all(|stream| stream.proven);
    }

    /// Whether the next question is due.
    pub fn is_due(&self, now: Instant) -> bool {
        let goes_on = !self.done && (1..MOST).contains(&self.asked);
        let begins = now.duration_since(self.beat) >= BEAT;
        self.open.is_none() && !self.streams.is_empty() && (begins || goes_on)
    }

    /// The next question is asked, `at` or a little later.
    pub fn ask(&mut self, now: Instant, at: Moment) {
        if now.duration_since(self.beat) >= BEAT {
            self.beat = now;
            self.asked = 0;
            // The last proofs are old by now.
            self.answered = None;
        }
        for stream in self.streams.values_mut() {
            stream.proven &= self.asked > 0;
            stream.later = 0;
        }
        if let Some((_, events)) = &mut self.events {
            events.later = 0;
        }
        self.done &= self.asked > 0;
        self.asked += 1;
        self.open = Some(at);
    }

    /// The answer to it is what the connection brings next.
    pub fn answer(&mut self) {
        if let (true, Some(at)) = (self.silent, self.answered) {
            self.prove(at, |_, _| true);
            self.waits &= !self.events_may(0);
        }
        self.answered = self.open.take();
        self.silent = true;
        let events = self.events.iter_mut().map(|(_, events)| events);
        for stream in self.streams.values_mut().chain(events) {
            stream.read = stream.later;
        }
    }

    fn events_may(&self, more: usize) -> bool {
        let events = self.events.as_ref();
        events.is_some_and(|(_, events)| events.may(self.owed, more))
    }

    /// Anything else that it brings, in order. `output`: so many bytes of output,
    /// `None` for a mark between them.
    pub fn stream(&mut self, channel: u32, output: Option<usize>) {
        self.silent = false;
        let before = std::mem::replace(&mut self.turn, channel);
        let owed = self.owed;
        let is_passed_over = |other: u32| {
            if before < channel {
                before < other && other < channel
            } else {
                other < channel || before < other
            }
        };
        if let Some((events, _)) = self.events {
            self.waits = !if channel == events {
                let len = output.unwrap_or(0);
                len < CHUNK && self.events_may(len)
            } else {
                is_passed_over(events) && self.events_may(0)
            };
        }
        if let Some(at) = self.answered.filter(|_| !self.done) {
            self.prove(at, |other, _| is_passed_over(other));
            if let Some(len) = output {
                self.prove(at, |other, stream| {
                    other == channel && !stream.marked && len < CHUNK && stream.may(owed, len)
                });
            }
        }
        let events = self.events.as_mut();
        let events = events.filter(|(events, _)| *events == channel);
        let stream = events.map(|(_, events)| events);
        if let Some(stream) = stream.or(self.streams.get_mut(&channel)) {
            stream.brings(output.unwrap_or(0));
        }
    }

    /// Something that is on no stream: an answer to another question, the end of
    /// a stream.
    pub fn other(&mut self) {
        self.silent = false;
    }

    fn prove(&mut self, at: Moment, holds: impl Fn(u32, &Stream) -> bool) {
        let owed = self.owed;
        for (channel, stream) in &mut self.streams {
            if !stream.proven && stream.may(owed, 0) && holds(*channel, stream) {
                stream.proven = true;
                self.found.push((*channel, allow(at)));
            }
        }
        self.done = self.streams.values().all(|stream| stream.proven);
    }

    /// Streams of which everything was read that had been passed on before the
    /// moment.
    pub fn take(&mut self) -> Vec<(u32, Moment)> {
        std::mem::take(&mut self.found)
    }
}

#[cfg(test)]
#[path = "hearing_tests.rs"]
mod tests;
