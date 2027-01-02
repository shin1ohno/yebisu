//! Which hosts take part: how many links yebisu dialed, to practice hosts and to
//! others, and what each practice host said of itself when it answered. A real
//! host is counted and never described, except the prepared one.
use super::{core, state, with};
use crate::{
    device_check::{practice, prepared},
    terminal_view::TerminalView,
};
use serde_json::json;
use std::collections::BTreeMap;
use yebisu_check::event::{Event, Kind};

#[derive(Default)]
pub(super) struct Hosts {
    practice: u64,
    prepared: u64,
    other: u64,
    /// The counts as they were recorded last.
    told: Option<[u64; 3]>,
    /// The link whose greeting was recorded last, by host.
    greeted: BTreeMap<String, u64>,
}

impl Hosts {
    /// A session begins: it wants to know all of it, but not what was dialed
    /// before.
    pub(super) fn afresh(&mut self) {
        *self = Self::default();
    }
}

/// yebisu dials `address` now.
pub(crate) fn dialed(address: &str) {
    with(|state| {
        if practice::name(address).is_some() {
            state.hosts.practice += 1;
        } else if prepared::name(address).is_some() {
            state.hosts.prepared += 1;
        } else {
            state.hosts.other += 1;
        }
        state.tell_dials();
    });
}

impl super::State {
    fn tell_dials(&mut self) {
        const KEYS: [&str; 3] = ["dialed.practice", "dialed.prepared", "dialed.other"];
        let now = [self.hosts.practice, self.hosts.prepared, self.hosts.other];
        if self.hosts.told == Some(now) {
            return;
        }
        let old = self.hosts.told.replace(now);
        for (index, (key, now)) in KEYS.into_iter().zip(now).enumerate() {
            // A session without a prepared host has nothing to say about one.
            let silent = key == "dialed.prepared" && now == 0;
            if !silent && old.is_none_or(|old| old[index] != now) {
                self.emit(Event::Screen {
                    key: key.into(),
                    value: json!(now),
                });
            }
        }
    }
}

/// The greeting of every practice host that is connected, once for each link.
pub(super) fn greetings<'a>(terminals: impl Iterator<Item = &'a TerminalView>) {
    let found: Vec<(String, u64, Kind, core::Greeting)> = terminals
        .filter(|terminal| terminal.live.connected)
        .filter_map(|terminal| {
            let host = prepared::named(&terminal.reconnect.target)?;
            let generation = terminal.link.generation;
            let greeting = core::greeting(generation)?;
            Some((host.to_owned(), generation, state::kind(terminal), greeting))
        })
        .collect();
    with(|state| {
        state.tell_dials();
        for (host, generation, kind, greeting) in found {
            if state.hosts.greeted.get(&host) == Some(&generation) {
                continue;
            }
            state.hosts.greeted.insert(host.clone(), generation);
            state.emit(Event::Hello {
                host,
                kind,
                version: greeting.version,
                generation: greeting.generation,
                codecs: greeting.codecs,
                methods: greeting.methods,
            });
        }
    });
}
