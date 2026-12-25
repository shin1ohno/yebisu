//! What waits to be sent on one connection.
//!
//! Input is first in, first out, bounded, and never dropped: consecutive moves
//! and scroll steps are merged, and when the queue is full anyway the
//! connection ends. `RESYNC`, `ACK` and `ping` have a place of their own, where
//! only the newest counts, so a flood of input cannot hold them up and they
//! cannot fill the queue.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use yebisu_scene_wire::{
    ClientControl, Mods, Phase, ResyncReason,
    limits::{MAX_CONTROL_MESSAGE, MAX_POINT},
};

use crate::{Error, Fault, Result};

/// Input messages that may wait for the writer.
pub const MAX_WAITING_INPUT: usize = 256;

/// Text of one message, as JSON; the rest of the message fits beside it.
const MAX_TEXT_JSON: usize = MAX_CONTROL_MESSAGE - 128;
/// Messages one text may take, about 4 MiB: a larger one would fill the queue
/// by itself.
const MAX_PIECES: usize = MAX_WAITING_INPUT / 4;

/// The next thing to send.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Resync { epoch: u32, reason: ResyncReason },
    Ack { epoch: u32, frame: u32 },
    Ping(u32),
    Control(ClientControl),
}

#[derive(Debug, Default)]
struct Waiting {
    input: VecDeque<ClientControl>,
    resync: Option<(u32, ResyncReason)>,
    ack: Option<(u32, u32)>,
    ping: Option<u32>,
    /// Epoch and id of the newest acknowledged frame, sent or not.
    acknowledged: (u32, u32),
    /// Nothing can be sent any more; the connection ends then at the latest.
    unheard: Option<Instant>,
    over: Option<Fault>,
}

impl Waiting {
    fn is_open(&self) -> bool {
        self.over.is_none() && self.unheard.is_none()
    }
}

/// Shared by the UI, the reader and the writer of one connection. No lock is
/// held while anything blocks.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    waiting: Mutex<Waiting>,
    writer: Condvar,
    supervisor: Condvar,
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues all of `controls` or none.
    pub fn push(&self, controls: impl IntoIterator<Item = ClientControl>) -> Result<()> {
        let mut new: Vec<_> = controls.into_iter().collect();
        for control in &new {
            control.verify()?;
        }
        let mut waiting = self.lock();
        if !waiting.is_open() {
            return Err(Error::Offline);
        }
        if let Some(first) = new.first()
            && waiting
                .input
                .back_mut()
                .is_some_and(|last| merge(last, first))
        {
            new.remove(0);
        }
        if waiting.input.len() + new.len() > MAX_WAITING_INPUT {
            self.end_locked(&mut waiting, Fault::Stuck);
            return Err(Error::Full(MAX_WAITING_INPUT));
        }
        waiting.input.extend(new);
        self.writer.notify_one();
        Ok(())
    }

    /// `ACK` also covers every earlier frame, so only the newest is kept.
    pub fn acknowledge(&self, epoch: u32, frame: u32) {
        let mut waiting = self.lock();
        if (epoch, frame) > waiting.acknowledged {
            waiting.acknowledged = (epoch, frame);
            waiting.ack = Some((epoch, frame));
            self.writer.notify_one();
        }
    }

    pub fn acknowledged(&self) -> (u32, u32) {
        self.lock().acknowledged
    }

    pub fn resync(&self, epoch: u32, reason: ResyncReason) {
        self.lock().resync = Some((epoch, reason));
        self.writer.notify_one();
    }

    pub fn ping(&self, n: u32) {
        self.lock().ping = Some(n);
        self.writer.notify_one();
    }

    /// The next item; blocks. `None` once the connection is over: what still
    /// waits then is lost with it.
    pub fn next(&self) -> Option<Item> {
        let mut waiting = self.lock();
        loop {
            if waiting.over.is_some() {
                return None;
            }
            if let Some(item) = waiting.pop() {
                return Some(item);
            }
            waiting = self
                .writer
                .wait(waiting)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The host takes nothing any more. It may have said why, so the reader
    /// goes on to the end of the stream, or until `until`.
    pub fn unheard(&self, until: Instant) {
        let mut waiting = self.lock();
        waiting.unheard.get_or_insert(until);
        waiting.input.clear();
        self.supervisor.notify_all();
    }

    /// Ends the connection. The first reason stays.
    pub fn end(&self, fault: Fault) {
        self.end_locked(&mut self.lock(), fault);
    }

    fn end_locked(&self, waiting: &mut Waiting, fault: Fault) {
        waiting.over.get_or_insert(fault);
        waiting.input.clear();
        self.writer.notify_all();
        self.supervisor.notify_all();
    }

    pub fn over(&self) -> Option<Fault> {
        self.lock().over
    }

    pub fn is_open(&self) -> bool {
        self.lock().is_open()
    }

    /// Blocks until the connection is over or it is `until`.
    pub fn wait_over(&self, until: Instant) -> Option<Fault> {
        let mut waiting = self.lock();
        while waiting.over.is_none() {
            let now = Instant::now();
            let last = waiting.unheard;
            if last.is_some_and(|last| now >= last) {
                self.end_locked(&mut waiting, Fault::Lost);
                break;
            }
            let until = last.map_or(until, |last| last.min(until));
            let left = until.checked_duration_since(now)?;
            let woken = self.supervisor.wait_timeout(waiting, left);
            waiting = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
        waiting.over
    }
}

impl Waiting {
    fn pop(&mut self) -> Option<Item> {
        if let Some((epoch, reason)) = self.resync.take() {
            return Some(Item::Resync { epoch, reason });
        }
        if let Some((epoch, frame)) = self.ack.take() {
            return Some(Item::Ack { epoch, frame });
        }
        if let Some(n) = self.ping.take() {
            return Some(Item::Ping(n));
        }
        self.input.pop_front().map(Item::Control)
    }
}

/// Adds `next` to the `last` one waiting, if nothing is lost by it.
fn merge(last: &mut ClientControl, next: &ClientControl) -> bool {
    use ClientControl::{Move, Resize, Scroll};
    match (last, next) {
        (
            Move {
                win,
                x,
                y,
                button,
                mods,
            },
            Move {
                win: next_win,
                x: next_x,
                y: next_y,
                button: next_button,
                mods: next_mods,
            },
        ) if (*win, *button, *mods) == (*next_win, *next_button, *next_mods) => {
            (*x, *y) = (*next_x, *next_y);
            true
        }
        (last @ Scroll { .. }, next @ Scroll { .. }) => merge_scroll(last, next),
        // Each size costs the host a whole picture; only the newest is wanted.
        (last @ Resize { .. }, next @ Resize { .. }) => {
            *last = next.clone();
            true
        }
        _ => false,
    }
}

/// Steps of one gesture add up. Its first and last step stay as they are.
fn merge_scroll(last: &mut ClientControl, next: &ClientControl) -> bool {
    type Same = (u32, Phase, Mods);
    let (
        ClientControl::Scroll {
            win,
            x,
            y,
            dx,
            dy,
            phase,
            mods,
        },
        &ClientControl::Scroll {
            win: next_win,
            x: next_x,
            y: next_y,
            dx: next_dx,
            dy: next_dy,
            phase: next_phase,
            mods: next_mods,
        },
    ) = (last, next)
    else {
        return false;
    };
    let same: Same = (*win, *phase, *mods);
    let middle = matches!(next_phase, Phase::Moved | Phase::Momentum);
    let sum = [*dx + next_dx, *dy + next_dy];
    let fits = sum.iter().all(|delta| delta.abs() <= MAX_POINT);
    if same != (next_win, next_phase, next_mods) || !middle || !fits {
        return false;
    }
    [*dx, *dy] = sum;
    (*x, *y) = (next_x, next_y);
    true
}

/// The sending end of one connection. What the person does on a picture goes
/// to the connection that the picture came from, so nothing reaches a host
/// process that was started since.
#[derive(Clone, Debug)]
pub struct Uplink {
    outbox: Arc<Outbox>,
    connection: u64,
}

impl Uplink {
    pub(crate) fn new(outbox: Arc<Outbox>, connection: u64) -> Self {
        Self { outbox, connection }
    }

    /// Queues one message without blocking. [`Error::Full`] means that the
    /// connection ends; every other error leaves it as it was.
    pub fn send(&self, control: ClientControl) -> Result<()> {
        match control {
            ClientControl::Hello { .. }
            | ClientControl::Resize { .. }
            | ClientControl::Appearance { .. }
            | ClientControl::Ping { .. }
            | ClientControl::Unknown => Err(Error::Reserved),
            control => self.outbox.push([control]),
        }
    }

    /// Queues finished text of an input method. Any text fits: a long one
    /// takes several messages, cut between characters, and goes in whole or not
    /// at all.
    pub fn commit(&self, win: u32, text: &str) -> Result<()> {
        self.text(text, |text| ClientControl::Commit { win, text })
    }

    /// Queues what the person pasted, in the same way. The host's clipboard
    /// then holds the last part of a long text.
    pub fn paste(&self, win: u32, text: &str) -> Result<()> {
        self.text(text, |text| ClientControl::Paste { win, text })
    }

    fn text(&self, text: &str, message: impl Fn(String) -> ClientControl) -> Result<()> {
        if pieces(text, MAX_TEXT_JSON).nth(MAX_PIECES).is_some() {
            return Err(Error::TooLong(text.len()));
        }
        let pieces = pieces(text, MAX_TEXT_JSON).map(str::to_owned);
        self.outbox.push(pieces.map(message))
    }

    /// Whether this connection still stands and takes messages.
    pub fn is_open(&self) -> bool {
        self.outbox.is_open()
    }

    /// Counts the connections of a [`Link`](crate::Link), from 1.
    pub fn connection(&self) -> u64 {
        self.connection
    }

    pub(crate) fn acknowledge(&self, epoch: u32, frame: u32) {
        self.outbox.acknowledge(epoch, frame);
    }

    pub(crate) fn end(&self, fault: Fault) {
        self.outbox.end(fault);
    }

    pub(crate) fn push(&self, control: ClientControl) -> Result<()> {
        self.outbox.push([control])
    }
}

/// `text` in parts whose JSON form has at most `max` bytes; `max` is at least
/// one character.
fn pieces(text: &str, max: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut room = max;
        let end = rest
            .char_indices()
            .find(|(_, next)| match room.checked_sub(json_bytes(*next)) {
                Some(left) => {
                    room = left;
                    false
                }
                None => true,
            })
            .map_or(rest.len(), |(at, _)| at);
        let (piece, left) = rest.split_at_checked(end).unwrap_or((rest, ""));
        rest = left;
        Some(piece)
    })
}

/// What a character takes inside a JSON string.
fn json_bytes(character: char) -> usize {
    match character {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '\0'..='\u{1f}' => 6,
        _ => character.len_utf8(),
    }
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
