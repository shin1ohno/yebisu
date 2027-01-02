//! The switches of terminal the person asked for: what is typed after one is
//! for the terminal that answers it.
use super::{Target, dest::place};
use crate::{live::Live, terminal::InputTarget};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// One counter for every view, so an answer of one never counts for another.
static NEXT: AtomicU64 = AtomicU64::new(1);
/// How long a Herdr 1 host may take to show what was asked for. Herdr's own
/// client gives it the same time (`ACTIVATION_TIMEOUT`).
const PROJECTION: Duration = Duration::from_secs(5);
/// The same for the Herdr 2 worker, which waits up to 10 s for an attach.
const COMMAND: Duration = Duration::from_secs(12);

/// What answers a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Until {
    /// Herdr 1: the projection that shows the request's result
    /// (`board::finish_navigation`).
    Projection,
    /// Herdr 2: what the worker published after this command.
    Command(u64),
    /// Another host or space: the first terminal its connection names.
    Frame,
    /// Herdr 1: nothing yet. The request waits for the reader (`kept.rs`),
    /// and what answers it is known once it is sent.
    Sent,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    id: u64,
    until: Until,
    deadline: Option<Instant>,
}

/// What a view was asked for and has not shown, oldest first, and what was
/// answered since the input core last heard of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Switch {
    asked: Vec<Asked>,
    answered: Vec<(u64, Target)>,
    newest: Option<u64>,
    #[cfg(test)]
    told: Vec<(u64, Target)>,
}

impl Switch {
    /// An older switch keeps its own answer: what was typed for it does not
    /// wait for the newer one.
    pub(crate) fn ask(&mut self, until: Until, now: Instant) -> u64 {
        let limit = match until {
            Until::Projection => Some(PROJECTION),
            Until::Command(_) => Some(COMMAND),
            // Bounded by the dial.
            Until::Frame | Until::Sent => None,
        };
        let deadline = limit.and_then(|limit| now.checked_add(limit));
        // What was typed for a request that waited is for its answer.
        if matches!(until, Until::Projection | Until::Sent)
            && let Some(unsent) = self
                .asked
                .iter_mut()
                .find(|asked| asked.until == Until::Sent)
        {
            (unsent.until, unsent.deadline) = (until, deadline);
            return unsent.id;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.newest = Some(id);
        self.asked.push(Asked {
            id,
            until,
            deadline,
        });
        id
    }
    /// The newest switch not answered yet: the view shows its result next.
    pub(crate) fn asked(&self) -> Option<u64> {
        self.asked.last().map(|asked| asked.id)
    }
    /// The last switch asked for here, over or not.
    pub(crate) fn newest(&self) -> Option<u64> {
        self.newest
    }
    /// Every switch not answered yet.
    pub(crate) fn waits(&self) -> impl Iterator<Item = u64> + '_ {
        self.asked.iter().map(|asked| asked.id)
    }
    pub(crate) fn answers(&self) -> &[(u64, Target)] {
        &self.answered
    }
    /// The input core has taken the answers.
    pub(crate) fn forget_answers(&mut self) {
        #[cfg(test)]
        self.told.extend_from_slice(&self.answered);
        self.answered.clear();
    }
    /// Where request `id` led, however long ago.
    #[cfg(test)]
    pub(crate) fn led_to(&self, id: u64) -> Option<&Target> {
        let all = self.told.iter().chain(&self.answered);
        all.rev().find(|(of, _)| *of == id).map(|(_, to)| to)
    }

    fn first(&self, until: Until) -> Option<&Asked> {
        self.asked.iter().find(|asked| asked.until == until)
    }
    /// Whether a Herdr 1 request waits for its projection. A view has one at
    /// a time.
    pub(crate) fn awaits_projection(&self) -> bool {
        self.first(Until::Projection).is_some()
    }
    /// Whether that request had its time.
    pub(crate) fn projection_expired(&self, now: Instant) -> bool {
        self.first(Until::Projection)
            .is_some_and(|asked| asked.expired(now))
    }
    /// `shown` is what the request led to; `None`: it did not happen, and
    /// what was typed for it has no terminal.
    pub(crate) fn end_projection(&mut self, shown: Option<Target>) {
        if let Some(id) = self.first(Until::Projection).map(|asked| asked.id) {
            self.end(id, shown);
        }
    }
    /// The same for request `id`, if it waits still and is not sent after all.
    pub(crate) fn end_unsent(&mut self, id: u64, shown: Option<Target>) {
        if self.first(Until::Sent).is_some_and(|asked| asked.id == id) {
            self.end(id, shown);
        }
    }
    fn end(&mut self, id: u64, shown: Option<Target>) {
        self.asked.retain(|asked| asked.id != id);
        self.answered.extend(shown.map(|target| (id, target)));
    }
    /// The request that waits leads to another view, which answers it.
    pub(crate) fn take_unsent(&mut self) -> Option<Asked> {
        let at = self.asked.iter().position(|a| a.until == Until::Sent)?;
        Some(self.asked.remove(at))
    }
    pub(crate) fn resume(&mut self, unsent: Option<Asked>) {
        self.asked.extend(unsent);
    }

    /// The connection a request was made on is gone. A switch to another
    /// host waits for whatever connection the view gets.
    pub(crate) fn disconnected(&mut self) {
        self.asked.retain(|asked| asked.until == Until::Frame);
    }
    /// Ends the wait of each switch that `live`, the state drawn from now on,
    /// answers or that nothing can answer any more. `coming`: the view has a
    /// connection or is dialing one. A projection is judged by
    /// `board::finish_navigation`.
    pub(crate) fn settle(&mut self, live: &Live, generation: u64, coming: bool, now: Instant) {
        let answered = &mut self.answered;
        self.asked.retain(|asked| {
            let shown = match asked.until {
                Until::Projection | Until::Sent => return true,
                Until::Command(serial) if live.core.answered >= serial => {
                    let led = live.core.led.iter().find(|(of, _)| *of == serial);
                    live.snapshot
                        .as_ref()
                        .zip(led)
                        .map(|(s, (_, pane))| Target {
                            generation,
                            boot: s.boot_id.clone(),
                            target: InputTarget::Pane(pane.clone()),
                        })
                }
                // Before its first state the worker still dials.
                Until::Command(_) if coming && !(live.core.published && asked.expired(now)) => {
                    return true;
                }
                Until::Command(_) => None,
                Until::Frame => {
                    let shown = place(live, generation).map(|(target, _)| target);
                    // Herdr 1 connects first and names its terminals after.
                    let empty = live.connected && (live.snapshot.is_some() || live.core.published);
                    if shown.is_none() && coming && !empty {
                        return true;
                    }
                    shown
                }
            };
            answered.extend(shown.map(|target| (asked.id, target)));
            false
        });
    }
}

impl Asked {
    fn expired(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }
}

#[cfg(test)]
#[path = "switch_tests.rs"]
mod tests;
