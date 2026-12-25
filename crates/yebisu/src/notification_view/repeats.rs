//! One event of one machine that is connected under two saved addresses
//! arrives on both connections (herdr-app#1987). It is told once. The later
//! copy waits as a spare, for the case that the first one's connection ends
//! before the event is shown. Only two addresses of one account count
//! (`hosts::accounts`): no other host can silence an event by repeating it,
//! nor push one out of this memory by telling many: each host has its own
//! `LIMIT`, and one saved under a single address takes no place.
use crate::{
    hosts::accounts::Accounts,
    notifications::{Context, Event, LIMIT, MAX_AGE},
};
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
    accounts: &Accounts,
) -> bool {
    a.same(b) && a_from.herdr == b_from.herdr && accounts.same(&a_from.host, &b_from.host)
}

/// Makes room for one more entry of `host` by dropping its own oldest.
fn make_room<T>(entries: &mut VecDeque<T>, host: &str, of: impl Fn(&T) -> Option<&Context>) {
    let theirs = |entry: &T| of(entry).is_some_and(|from| from.host == host);
    if entries.iter().filter(|entry| theirs(entry)).count() >= LIMIT
        && let Some(oldest) = entries.iter().position(theirs)
    {
        entries.remove(oldest);
    }
}

impl Repeats {
    fn expire(&mut self, now: Instant) {
        let fresh = |event: &Event| now.saturating_duration_since(event.received) < MAX_AGE;
        self.heard.retain(|heard| fresh(&heard.event));
        self.spares.retain(|(event, _)| fresh(event));
    }

    /// The event if it is new; one that another route already told is kept
    /// as its spare. `dialed` is `Link::trust` of the connection.
    pub(super) fn first(
        &mut self,
        event: Event,
        target: Context,
        (accounts, dialed): (&Accounts, Option<u64>),
        now: Instant,
    ) -> Option<(Event, Context)> {
        self.expire(now);
        if !accounts.several(&target.host, dialed) {
            return Some((event, target));
        }
        let told = self.heard.iter_mut().find(|heard| {
            heard.from.iter().all(|from| from.host != target.host)
                && heard
                    .from
                    .iter()
                    .any(|from| matches((&heard.event, from), (&event, &target), accounts))
        });
        if let Some(heard) = told {
            heard.from.push(target.clone());
            make_room(&mut self.spares, &target.host, |(_, from)| Some(from));
            self.spares.push_back((event, target));
            return None;
        }
        make_room(&mut self.heard, &target.host, |heard| heard.from.first());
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
        accounts: &Accounts,
    ) -> Option<(Event, Context)> {
        let index = self
            .spares
            .iter()
            .position(|(spare, from)| matches((spare, from), (event, target), accounts))?;
        self.spares.remove(index)
    }

    pub(super) fn clear_spares(&mut self) {
        self.spares.clear();
    }
}
