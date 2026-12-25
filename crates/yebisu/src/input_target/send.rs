//! The way from the input core to the wire. A send names its terminal and
//! goes to that one or is refused; it never waits on the UI thread.
use super::{Drawn, Shown, Target, dest, refused};
use crate::{app::Smoke, terminal_view::TerminalView};
use sheprd_client::protocol::{ClientKeyKind, ClientPaneInputEvent};
use std::{collections::VecDeque, sync::Arc, time::Instant};
use yebisu_input::Why;

/// More than the input core holds back for one switch (`outbox::LIMIT`),
/// which it hands over at once when the switch is answered.
pub(crate) const QUEUE: usize = 4096 + 256;
/// What one message of a waiting batch carries at most.
const BATCH: usize = 64;
const BATCH_BYTES: usize = 64 * 1024;

pub(crate) struct Batch {
    pub target: Target,
    pub events: Vec<ClientPaneInputEvent>,
    bytes: usize,
}

/// Input for which the connection's own queue (64 messages) had no room, in
/// the order it was typed. Neighbours for one terminal share a message.
#[derive(Default)]
pub(crate) struct Backlog {
    batches: VecDeque<Batch>,
    events: usize,
}

impl Backlog {
    /// False when it is full: the event is refused, nothing else is lost.
    pub(crate) fn push(&mut self, target: &Target, event: ClientPaneInputEvent) -> bool {
        if self.events >= QUEUE {
            return false;
        }
        self.events += 1;
        let bytes = match &event {
            ClientPaneInputEvent::TextCommit(text) | ClientPaneInputEvent::Paste(text) => {
                text.len()
            }
            ClientPaneInputEvent::Key { .. } | ClientPaneInputEvent::Mouse { .. } => 0,
        };
        match self.batches.back_mut() {
            Some(last)
                if last.target == *target
                    && last.events.len() < BATCH
                    && last.bytes + bytes <= BATCH_BYTES =>
            {
                last.bytes += bytes;
                last.events.push(event);
            }
            _ => self.batches.push_back(Batch {
                target: target.clone(),
                events: vec![event],
                bytes,
            }),
        }
        true
    }
    pub(crate) fn front(&self) -> Option<&Batch> {
        self.batches.front()
    }
    pub(crate) fn pop(&mut self) -> Option<Batch> {
        let batch = self.batches.pop_front()?;
        self.events -= batch.events.len();
        Some(batch)
    }
}

/// Whether losing `event` loses something the person typed: a release or a
/// wheel step for a terminal that is gone does not.
pub(crate) fn typed(event: &ClientPaneInputEvent) -> bool {
    !matches!(
        event,
        ClientPaneInputEvent::Mouse { .. }
            | ClientPaneInputEvent::Key {
                kind: ClientKeyKind::Release,
                ..
            }
    )
}

impl TerminalView {
    pub(crate) fn send_input(
        &mut self,
        target: &Target,
        event: ClientPaneInputEvent,
    ) -> crate::Result<()> {
        match &self.core {
            Some(core) => core.send_to(target, event),
            None => self.link.send_to(target, event),
        }
    }
    /// A Herdr 2 worker counts what it had left when its session is given
    /// up, so its counts are read until it is gone.
    fn watch_refusals(&mut self) {
        if let Some(core) = &self.core
            && !self
                .refusals
                .iter()
                .any(|of| Arc::ptr_eq(of, &core.refused))
        {
            self.refusals.push(Arc::clone(&core.refused));
        }
    }
    pub(crate) fn take_refused(&mut self) -> Vec<(Why, u32)> {
        let mut all = self.link.refused.take();
        self.refusals.retain(|refused| {
            // Looked at first: the last count comes before the worker goes.
            let working = Arc::strong_count(refused) > 1;
            all.extend(refused.take());
            working
        });
        all
    }

    /// Whether this view has a connection or is getting one.
    pub(crate) fn connection_coming(&self) -> bool {
        !self.reconnect.suspended
            && match &self.core {
                Some(core) => !core.finished(),
                None => self.reconnect_pending || self.link.coming(),
            }
    }
}

impl Smoke {
    /// The terminal's part of the input core's world, from what is drawn.
    pub(crate) fn shown_terminal(&self) -> Shown {
        let view = &self.terminal;
        dest(
            &Drawn {
                live: &view.live,
                generation: view.link.generation,
                shown: view.open && !view.reconnect.suspended && self.shell.fit.too_small.is_none(),
                size: view.size,
                switch: &view.switch,
            },
            self.board
                .terminals(view)
                .skip(1)
                .map(|hidden| (&hidden.live, hidden.link.generation, &hidden.switch)),
        )
    }

    /// Hands `event` to the terminal it was typed for, whether or not that
    /// one is shown.
    pub(crate) fn send_input(
        &mut self,
        target: &Target,
        event: ClientPaneInputEvent,
    ) -> Result<(), Why> {
        self.board
            .terminals_mut(&mut self.terminal)
            .find(|view| view.link.current(target.generation))
            .ok_or(Why::TerminalGone)?
            .send_input(target, event)
            .map_err(|error| match error {
                crate::Error::InputQueue => Why::QueueFull,
                _ => Why::TerminalGone,
            })
    }

    /// Every poll: sends what waited for room, ends a switch nothing answers
    /// any more, and shows what the transport had to refuse.
    pub(crate) fn poll_input_transport(&mut self, now: Instant) {
        let mut refused = Vec::new();
        for view in self.board.terminals_mut(&mut self.terminal) {
            view.link.pump();
            view.watch_refusals();
            crate::board::expire_navigation(view, now);
            let coming = view.connection_coming();
            let generation = view.link.generation;
            view.switch.settle(&view.live, generation, coming, now);
            refused.extend(view.take_refused());
        }
        for (why, _) in refused {
            self.show_refused(why);
        }
    }

    /// Tells the person that something typed did not arrive, and why.
    pub(crate) fn show_refused(&mut self, why: Why) {
        crate::diagnostics::record(why.code());
        self.input_port.refused.count(why);
        self.show_unsent(refused::text(why).into());
    }

    /// Stays until the next key, whatever the terminal shows meanwhile.
    pub(crate) fn show_unsent(&mut self, text: String) {
        self.actions.key_status = Some(crate::actions::KeyStatus::new(
            text,
            &self.terminal,
            self.board.selection,
        ));
    }
}

#[cfg(all(test, unix))]
#[path = "view_tests.rs"]
mod tests;
