//! Names the terminal a program runs in. The sources that hear an agent
//! directly know only its environment; [`Locator`] turns that into the
//! [`AgentKey`] this program uses for the same terminal, so one agent is never
//! listed or asked twice.

use super::{
    Result,
    api::Api,
    boot,
    core::{endpoint, link::Link, wire::Terminal},
    directory::{Directory, Kind, key},
    discover::{MAX_EXTRA, Place, Speaks, session_of},
    process,
};
use crate::source::AgentKey;
use serde::{Deserialize, Serialize};
use serde_json::json;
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

/// A terminal that a program may be in.
struct Found {
    key: AgentKey,
    /// Whether an agent runs there.
    agent: bool,
    /// The first process of the terminal, an ancestor of all others in it.
    root: Option<i32>,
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

    pub(crate) fn directory(&self) -> &Directory {
        &self.directory
    }

    /// The terminal at `whereabouts`, or nothing when it is in no server that
    /// answers or could be in either. A server found this way is followed from
    /// now on.
    pub async fn locate(&self, whereabouts: &Whereabouts) -> Option<AgentKey> {
        self.find(whereabouts, None).await
    }

    /// The same for a program whose process is known: `pid` is the agent, or
    /// anything it started. Its ancestors settle what variables leave open.
    pub async fn locate_process(&self, whereabouts: &Whereabouts, pid: u32) -> Option<AgentKey> {
        self.find(whereabouts, i32::try_from(pid).ok()).await
    }

    /// Variables are inherited: a herdr-core that was started in a pane gives
    /// that pane's name to all its terminals, and a Herdr started in a terminal
    /// of herdr-core does the same. So with both names, one of them is wrong,
    /// and a wrong name would silence an agent that waits in that terminal.
    async fn find(&self, whereabouts: &Whereabouts, pid: Option<i32>) -> Option<AgentKey> {
        let herdr = async {
            let (socket, pane) = (&whereabouts.herdr_socket, &whereabouts.herdr_pane);
            // Only two names need an ancestor to decide between them.
            let decide = pid.is_some() && whereabouts.core_terminal.is_some();
            self.herdr(socket.clone()?, pane.as_ref()?, decide)
                .await
                .ok()
        };
        let core = async {
            let (socket, terminal) = (&whereabouts.core_socket, &whereabouts.core_terminal);
            self.core(socket.clone()?, terminal.as_ref()?).await.ok()
        };
        let (herdr, core) = match tokio::join!(herdr, core) {
            (Some(herdr), Some(core)) => (herdr, core),
            (one, other) => return Some(one.or(other)?.key),
        };
        if let Some(pid) = pid {
            let ancestors = process::ancestors(pid).await;
            // How far above the program the terminal's first process is.
            let above = |found: &Found| ancestors.iter().position(|pid| found.root == Some(*pid));
            match (above(&herdr), above(&core)) {
                (Some(near), Some(far)) if near < far => return Some(herdr.key),
                (Some(_), None) => return Some(herdr.key),
                (_, Some(_)) => return Some(core.key),
                (None, None) => {}
            }
        }
        match (herdr.agent, core.agent) {
            (true, false) => Some(herdr.key),
            (false, true) => Some(core.key),
            _ => None,
        }
    }

    async fn herdr(&self, socket: PathBuf, pane: &str, root: bool) -> Result<Found> {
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
        let found = api.pane(pane).await?;
        let root = if root {
            api.root(pane).await.ok()
        } else {
            None
        };
        self.follow(Speaks::Herdr, &session, socket.clone());
        Ok(Found {
            // A pane that moved keeps its old name as an alias; the current
            // one is what the server lists.
            key: key(&Kind::Herdr, &session, &boot, &found.pane_id),
            agent: found.agent.is_some(),
            root,
        })
    }

    async fn core(&self, socket: PathBuf, terminal: &str) -> Result<Found> {
        let socket = tokio::fs::canonicalize(socket).await?;
        let boot = boot::of(&socket).await?;
        let link = Link {
            socket: &socket,
            pid: boot.pid,
        };
        let known = self.directory.at(&socket);
        let key = match known.filter(|server| server.boot == boot) {
            Some(server) => server.key(terminal),
            None => {
                let kind = Kind::Core(link.hello().await?.core.id);
                let session = endpoint::session_of(&socket);
                self.follow(Speaks::Core, &session, socket.clone());
                key(&kind, &session, &boot, terminal)
            }
        };
        let found: Terminal = link
            .call("terminal.get", json!({"terminal": terminal}))
            .await?;
        Ok(Found {
            key,
            agent: found.agent().is_some(),
            root: found.pid,
        })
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
