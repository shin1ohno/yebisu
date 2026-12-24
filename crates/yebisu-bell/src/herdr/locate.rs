//! Names the terminal a program runs in. The sources that hear an agent
//! directly know only its environment; [`Locator`] turns that into the
//! [`AgentKey`] this program uses for the same terminal, so one agent is never
//! listed or asked twice.

use super::{
    Result,
    api::Api,
    boot,
    core::{endpoint, link::Link},
    directory::{Directory, Kind, key},
    discover::{MAX_EXTRA, Place, Speaks, session_of},
};
use crate::source::AgentKey;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf, sync::Arc};
use tokio::sync::watch;

/// What a terminal server puts into the environment of its programs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Whereabouts {
    /// `HERDR_SOCKET_PATH`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub herdr_socket: Option<PathBuf>,
    /// `HERDR_PANE_ID`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub herdr_pane: Option<String>,
    /// `HC_TERMINAL_SOCKET`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_socket: Option<PathBuf>,
    /// `HC_TERMINAL_ID`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_terminal: Option<String>,
}

impl Whereabouts {
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let word = |name: &str| set(name).and_then(|value| value.into_string().ok());
        Self {
            herdr_socket: set("HERDR_SOCKET_PATH").map(PathBuf::from),
            herdr_pane: word("HERDR_PANE_ID"),
            core_socket: set("HC_TERMINAL_SOCKET").map(PathBuf::from),
            core_terminal: word("HC_TERMINAL_ID"),
        }
    }
}

/// Asks the servers which of their terminals a program runs in.
#[derive(Clone, Debug)]
pub struct Locator {
    directory: Directory,
    extra: Arc<watch::Sender<BTreeMap<PathBuf, Place>>>,
}

impl Locator {
    pub(crate) fn new(directory: Directory) -> (Self, watch::Receiver<BTreeMap<PathBuf, Place>>) {
        let (extra, places) = watch::channel(BTreeMap::new());
        let extra = Arc::new(extra);
        (Self { directory, extra }, places)
    }

    /// The terminal at `whereabouts`, or nothing when it is in no server that
    /// answers. A server found this way is followed from now on.
    pub async fn locate(&self, whereabouts: &Whereabouts) -> Option<AgentKey> {
        // A Herdr pane may run inside a herdr-core terminal and inherit its
        // variables; herdr-core terminals started in a pane inherit the pane's
        // too. The outer one cannot be told from here, and Herdr 1 is the one
        // that finds agents by itself, so it is asked first.
        if let (Some(socket), Some(pane)) = (&whereabouts.herdr_socket, &whereabouts.herdr_pane)
            && let Ok(key) = self.herdr(socket.clone(), pane).await
        {
            return Some(key);
        }
        if let (Some(socket), Some(terminal)) =
            (&whereabouts.core_socket, &whereabouts.core_terminal)
        {
            return self.core(socket.clone(), terminal).await.ok();
        }
        None
    }

    async fn herdr(&self, socket: PathBuf, pane: &str) -> Result<AgentKey> {
        let socket = tokio::fs::canonicalize(socket).await?;
        let session = self
            .directory
            .at(&socket)
            .map_or_else(|| session_of(&socket), |server| server.session.clone());
        let boot = boot::of(&socket).await?;
        let api = Api {
            socket: &socket,
            pid: boot.pid,
        };
        // A pane that moved keeps its old name as an alias; the current one is
        // what the server lists.
        let pane = api.pane(pane).await?.pane_id;
        self.follow(Speaks::Herdr, &session, socket);
        Ok(key(&Kind::Herdr, &session, &boot, &pane))
    }

    async fn core(&self, socket: PathBuf, terminal: &str) -> Result<AgentKey> {
        let socket = tokio::fs::canonicalize(socket).await?;
        let boot = boot::of(&socket).await?;
        if let Some(server) = self.directory.at(&socket)
            && server.boot == boot
        {
            return Ok(server.key(terminal));
        }
        let link = Link {
            socket: &socket,
            pid: boot.pid,
        };
        let kind = Kind::Core(link.hello().await?.core.id);
        let session = endpoint::session_of(&socket);
        self.follow(Speaks::Core, &session, socket);
        Ok(key(&kind, &session, &boot, terminal))
    }

    fn follow(&self, speaks: Speaks, session: &str, socket: PathBuf) {
        if self.directory.at(&socket).is_some() {
            return;
        }
        self.extra.send_if_modified(|places| {
            if places.contains_key(&socket) {
                return false;
            }
            if places.len() >= MAX_EXTRA {
                // The ones without a server now were for a session that ended.
                places.retain(|known, _| self.directory.at(known).is_some());
            }
            if places.len() >= MAX_EXTRA {
                return false;
            }
            let place = Place {
                speaks,
                session: session.to_owned(),
                socket: socket.clone(),
            };
            places.insert(socket, place);
            true
        });
    }
}
