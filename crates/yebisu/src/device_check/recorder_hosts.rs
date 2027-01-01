//! Which hosts take part: how many links yebisu dialed, to practice hosts and to
//! others, and what each practice host said of itself when it answered. A real
//! host is counted and never described.
use super::{core, state, with};
use crate::{device_check::practice, terminal_view::TerminalView};
use serde_json::json;
use std::collections::BTreeMap;
use yebisu_check::event::{Event, Kind};

#[derive(Default)]
pub(super) struct Hosts {
    practice: u64,
    other: u64,
    /// The counts as they were recorded last.
    told: Option<(u64, u64)>,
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
        } else {
            state.hosts.other += 1;
        }
        state.tell_dials();
    });
}

impl super::State {
    fn tell_dials(&mut self) {
        let now = (self.hosts.practice, self.hosts.other);
        if self.hosts.told == Some(now) {
            return;
        }
        let old = self.hosts.told.replace(now);
        for (key, before, now) in [
            ("dialed.practice", old.map(|old| old.0), now.0),
            ("dialed.other", old.map(|old| old.1), now.1),
        ] {
            if before != Some(now) {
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
            let host = practice::name(&terminal.reconnect.target)?;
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
