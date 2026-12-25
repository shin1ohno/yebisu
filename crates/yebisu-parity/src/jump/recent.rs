//! The terminals opened last, newest first.
use crate::{Error, Result};
use serde_json::{Value, json};
use std::collections::VecDeque;

/// The most terminals kept.
pub const RECENT: usize = 64;

/// The longest host, session or address kept, in bytes.
const NAME_BYTES: usize = 512;
/// How many entries of a saved list are read.
const READ: usize = RECENT * 4;
/// The latest time taken from a clock or a file, far past any real one. A
/// wrong time then still leaves room for the ones after it.
const LATEST_MS: u64 = 1 << 53;
const VERSION: u64 = 1;
const WHAT: &str = "recent terminals";

/// One terminal that was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    /// The host it is on.
    pub host: String,
    /// The Herdr 2 session, or the Herdr 1 boot: pane ids do not outlive it.
    pub session: String,
    /// Its address on that host, or its pane id.
    pub address: String,
    /// When it was last opened, in milliseconds. No two entries of a list
    /// have the same time, and none has 0.
    pub at_ms: u64,
}

impl Recent {
    fn is(&self, host: &str, session: &str, address: &str) -> bool {
        self.address == address && self.session == session && self.host == host
    }
}

/// The last `RECENT` terminals opened on this device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recents {
    items: VecDeque<Recent>,
}

impl Recents {
    /// Puts a terminal first. A clock that was set back does not change the
    /// order: the new time is then just after the newest one.
    pub fn note(&mut self, host: &str, session: &str, address: &str, now_ms: u64) -> Result<()> {
        if !usable(host, session, address) {
            return Err(Error::Invalid("terminal"));
        }
        let after = self.items.front().map(|item| item.at_ms.saturating_add(1));
        self.forget(host, session, address);
        self.items.truncate(RECENT - 1);
        self.items.push_front(Recent {
            host: host.to_owned(),
            session: session.to_owned(),
            address: address.to_owned(),
            at_ms: now_ms.min(LATEST_MS).max(after.unwrap_or(1)),
        });
        Ok(())
    }

    /// When a terminal was last opened; 0 when it is not in the list.
    pub fn last_used(&self, host: &str, session: &str, address: &str) -> u64 {
        self.items
            .iter()
            .find(|item| item.is(host, session, address))
            .map_or(0, |item| item.at_ms)
    }

    /// The terminals, the last opened first.
    pub fn iter(&self) -> impl Iterator<Item = &Recent> {
        self.items.iter()
    }

    /// Drops one terminal, for example a closed one.
    pub fn forget(&mut self, host: &str, session: &str, address: &str) {
        self.items.retain(|item| !item.is(host, session, address));
    }

    /// Drops every terminal of a deleted host.
    pub fn forget_host(&mut self, host: &str) {
        self.items.retain(|item| item.host != host);
    }

    /// The list as the iPad's file keeps it.
    pub fn to_json(&self) -> Value {
        let terminals: Vec<Value> = self
            .items
            .iter()
            .map(|item| {
                json!({
                    "host": item.host,
                    "session": item.session,
                    "address": item.address,
                    "at_ms": item.at_ms,
                })
            })
            .collect();
        json!({"version": VERSION, "terminals": terminals})
    }

    /// Reads `to_json`'s form. Entries that cannot be read are left out.
    pub fn from_json(value: &Value) -> Result<Self> {
        let version = value.get("version").and_then(Value::as_u64);
        match version.ok_or(Error::Invalid(WHAT))? {
            VERSION => {}
            newer if newer > VERSION => return Err(Error::NewerVersion),
            _ => return Err(Error::Invalid(WHAT)),
        }
        let terminals = value
            .get("terminals")
            .and_then(Value::as_array)
            .ok_or(Error::Invalid(WHAT))?;
        let mut entries: Vec<Recent> = terminals.iter().take(READ).filter_map(read).collect();
        entries.sort_by_key(|item| std::cmp::Reverse(item.at_ms));
        let mut items: VecDeque<Recent> = VecDeque::new();
        for item in entries {
            let known = |old: &Recent| old.is(&item.host, &item.session, &item.address);
            if items.len() < RECENT && !items.iter().any(known) {
                items.push_back(item);
            }
        }
        // The times alone must tell the order, from the oldest on.
        let mut least = 1;
        for item in items.iter_mut().rev() {
            item.at_ms = item.at_ms.min(LATEST_MS).max(least);
            least = item.at_ms + 1;
        }
        Ok(Self { items })
    }
}

fn read(entry: &Value) -> Option<Recent> {
    let text = |key: &str| entry.get(key)?.as_str();
    let (host, session, address) = (text("host")?, text("session")?, text("address")?);
    usable(host, session, address).then_some(Recent {
        host: host.to_owned(),
        session: session.to_owned(),
        address: address.to_owned(),
        at_ms: entry.get("at_ms")?.as_u64()?,
    })
}

fn usable(host: &str, session: &str, address: &str) -> bool {
    !host.is_empty()
        && !address.is_empty()
        && [host, session, address]
            .iter()
            .all(|name| name.len() <= NAME_BYTES)
}
