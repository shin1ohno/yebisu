//! One event of one machine that is connected under two saved addresses
//! arrives on both connections (herdr-app#1987). It is told once. The later
//! copy waits as a spare, for the case that the first one's connection ends
//! before the event is shown. Only two addresses of one account count
//! (`hosts::accounts`): no other host can silence an event by repeating it.
use crate::notifications::{Context, Event, LIMIT, MAX_AGE};
use std::{collections::VecDeque, time::Instant};

struct Heard {
    event: Event,
    /// The connections that told it.
    from: Vec<Context>,
}

#[derive(Default)]
pub(super) struct Repeats {
    heard: VecDeque<Heard>,
    spares: VecDeque<(Event, Context)>,
}

fn matches(
    (a, a_from): (&Event, &Context),
    (b, b_from): (&Event, &Context),
    same: &impl Fn(&str, &str) -> bool,
) -> bool {
    a.same(b) && a_from.herdr == b_from.herdr && same(&a_from.host, &b_from.host)
}

impl Repeats {
    fn expire(&mut self, now: Instant) {
        let fresh = |event: &Event| now.saturating_duration_since(event.received) < MAX_AGE;
        self.heard.retain(|heard| fresh(&heard.event));
        self.spares.retain(|(event, _)| fresh(event));
    }

    /// The event if it is new; one that another route already told is kept
    /// as its spare.
    pub(super) fn first(
        &mut self,
        event: Event,
        target: Context,
        same: impl Fn(&str, &str) -> bool,
        now: Instant,
    ) -> Option<(Event, Context)> {
        self.expire(now);
        let told = self.heard.iter_mut().find(|heard| {
            heard.from.iter().all(|from| from.host != target.host)
                && heard
                    .from
                    .iter()
                    .any(|from| matches((&heard.event, from), (&event, &target), &same))
        });
        if let Some(heard) = told {
            heard.from.push(target.clone());
            if self.spares.len() >= LIMIT {
                self.spares.pop_front();
            }
            self.spares.push_back((event, target));
            return None;
        }
        if self.heard.len() >= LIMIT {
            self.heard.pop_front();
        }
        self.heard.push_back(Heard {
            event: event.clone(),
            from: vec![target.clone()],
        });
        Some((event, target))
    }

    /// Another route's copy of an event whose own connection ended.
    pub(super) fn spare(
        &mut self,
        event: &Event,
        target: &Context,
        same: impl Fn(&str, &str) -> bool,
    ) -> Option<(Event, Context)> {
        let index = self
            .spares
            .iter()
            .position(|(spare, from)| matches((spare, from), (event, target), &same))?;
        self.spares.remove(index)
    }

    pub(super) fn clear_spares(&mut self) {
        self.spares.clear();
    }
}
