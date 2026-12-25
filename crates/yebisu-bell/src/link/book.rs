//! The hub's list of linked hosts, in `links.json`, and the one join code that
//! may be open. A host that is not in the list is not let in, so a host is
//! unlinked the moment [`Book::remove`] returns.

use super::{Why, code::SECRET};
use crate::{
    Error, Result,
    auth::Age,
    clock::SharedClock,
    paths::{self, StateDir},
    random,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::watch;
use yebisu_bell_core::{card::MAX_NAME, fleet::MAX_HOSTS, framed::sha256, id::HostId, text};

const FILE: &str = "links.json";
const MAX_FILE: usize = 64 * 1024;
/// Time to get to the other host and paste the code there.
pub(crate) const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);

/// A linked host as the hub remembers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Satellite {
    pub host: HostId,
    pub name: String,
    pub joined_ms: u64,
}

/// A linked host, for the person at the hub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linked {
    #[serde(flatten)]
    pub satellite: Satellite,
    pub connected: bool,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    v: u8,
    hosts: Vec<Satellite>,
}

struct Open {
    /// SHA-256 of the token.
    token: [u8; 32],
    until_ms: u64,
}

struct Live {
    hosts: Vec<Satellite>,
    code: Option<Open>,
    age: Age,
}

/// Who may dial in.
pub(crate) type Hosts = watch::Receiver<Arc<BTreeSet<HostId>>>;

pub(crate) struct Book {
    state: StateDir,
    clock: SharedClock,
    live: Mutex<Live>,
    /// Held while writing, so the last writer writes the newest list.
    disk: Mutex<()>,
    hosts: watch::Sender<Arc<BTreeSet<HostId>>>,
    /// The host that used the last code.
    joined: watch::Sender<Option<Satellite>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn names(hosts: &[Satellite]) -> Arc<BTreeSet<HostId>> {
    Arc::new(hosts.iter().map(|known| known.host).collect())
}

/// A name for a list; the other host chose it.
pub(super) fn plain(name: &str) -> String {
    text::cut(&text::clean_line(name), MAX_NAME).0
}

impl Book {
    /// Blocks on the disk.
    pub(crate) fn load(state: &StateDir, clock: SharedClock) -> Result<Self> {
        let hosts = match state.read(FILE, MAX_FILE)? {
            None => Vec::new(),
            Some(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
                Ok(Stored { v: 1, hosts }) => hosts,
                // Going on without the list would look as if the owner had
                // unlinked every host.
                Ok(_) | Err(_) => return Err(unreadable(state.path())),
            },
        };
        Ok(Self {
            state: state.clone(),
            hosts: watch::Sender::new(names(&hosts)),
            live: Mutex::new(Live {
                hosts,
                code: None,
                age: Age::new(&*clock),
            }),
            clock,
            disk: Mutex::default(),
            joined: watch::Sender::new(None),
        })
    }

    pub(crate) fn list(&self) -> Vec<Satellite> {
        lock(&self.live).hosts.clone()
    }

    pub(crate) fn hosts(&self) -> Hosts {
        self.hosts.subscribe()
    }

    pub(super) fn knows(&self, host: &HostId) -> bool {
        self.hosts.borrow().contains(host)
    }

    /// Opens a join code. An older one stops working.
    pub(crate) fn open(&self) -> Result<[u8; SECRET]> {
        let token = random::bytes()?;
        let mut live = lock(&self.live);
        let now = live.age.now(&*self.clock);
        live.code = Some(Open {
            token: sha256(&token),
            until_ms: now.saturating_add(crate::origin::task::millis(CODE_LIFETIME)),
        });
        self.joined.send_replace(None);
        Ok(token)
    }

    /// Nobody can use the open code any more.
    pub(crate) fn close(&self) {
        lock(&self.live).code = None;
    }

    /// Tells who used the code that was opened last.
    pub(crate) fn joined(&self) -> watch::Receiver<Option<Satellite>> {
        self.joined.subscribe()
    }

    /// Enters a host that has proved its identity and brings the token of the
    /// open code. The first try uses the code up. Blocks on the disk.
    pub(super) fn enter(&self, token: &[u8; SECRET], new: Satellite) -> Result<(), Why> {
        let again = {
            let mut live = lock(&self.live);
            let now = live.age.now(&*self.clock);
            // Digests are compared: how far they agree says nothing of the token.
            let right = |code: &Open| code.token == sha256(token) && now < code.until_ms;
            if !live.code.as_ref().is_some_and(right) {
                return Err(Why::NoSuchCode);
            }
            live.code = None;
            let again = live.hosts.iter().any(|known| known.host == new.host);
            // One place is the hub's own.
            if !again && live.hosts.len() + 1 >= MAX_HOSTS {
                return Err(Why::Full);
            }
            live.hosts.retain(|known| known.host != new.host);
            live.hosts.push(new.clone());
            again
        };
        if self.save().is_err() {
            if !again {
                lock(&self.live)
                    .hosts
                    .retain(|known| known.host != new.host);
            }
            return Err(Why::Failed);
        }
        self.publish();
        self.joined.send_replace(Some(new));
        Ok(())
    }

    /// Takes a host out before it returns; its connection ends by itself. An
    /// error means that the host may be back after a restart. Blocks on the disk.
    pub(crate) fn remove(&self, host: &HostId) -> Result<()> {
        let before = {
            let mut live = lock(&self.live);
            let before = live.hosts.len();
            live.hosts.retain(|known| &known.host != host);
            before != live.hosts.len()
        };
        if !before {
            return Err(Error::NotFound("linked host"));
        }
        self.publish();
        self.save()
    }

    /// Keeps the name a host calls itself now. For lists only.
    pub(super) fn rename(&self, host: &HostId, name: &str) {
        let mut live = lock(&self.live);
        if let Some(known) = live.hosts.iter_mut().find(|known| &known.host == host) {
            known.name = plain(name);
        }
    }

    fn publish(&self) {
        let hosts = names(&lock(&self.live).hosts);
        self.hosts.send_replace(hosts);
    }

    fn save(&self) -> Result<()> {
        let _order = lock(&self.disk);
        let stored = Stored {
            v: 1,
            hosts: self.list(),
        };
        let bytes = serde_json::to_vec(&stored).map_err(|_| yebisu_bell_core::Error::Json)?;
        self.state.write_private(FILE, &bytes)
    }
}

fn unreadable(folder: &Path) -> Error {
    let source = io::Error::new(io::ErrorKind::InvalidData, "it is not a list of hosts");
    paths::failed("use", &folder.join(FILE))(source)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
