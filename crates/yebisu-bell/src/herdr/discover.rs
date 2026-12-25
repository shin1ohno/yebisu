//! Finds every running server of this user and keeps one follower on each. A
//! socket file outlives its server, so only an answer proves that one runs.

use super::{
    Error,
    core::{self, endpoint},
    directory::Directory,
    follow,
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    convert::Infallible,
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{sync::watch, task::JoinSet, time::Instant};
use yebisu_bell_core::{card, text};

/// The session Herdr keeps in its configuration directory itself.
pub(super) const DEFAULT: &str = "default";
/// Between two looks for new servers.
const SCAN: Duration = Duration::from_secs(2);
/// Before asking again a server that this program cannot use.
const REFUSED: Duration = Duration::from_secs(60);
/// How long a silent server keeps its agents. A restarted one is back sooner;
/// after that, what it said about its agents is no longer worth showing.
const PATIENCE: Duration = Duration::from_secs(3);
const FIRST_RETRY: Duration = Duration::from_millis(50);
const LAST_RETRY: Duration = Duration::from_millis(800);
/// Servers followed, or tried, at once.
const MAX_SERVERS: usize = 32;
/// Names read from one directory; herdr-core keeps a socket per terminal there.
const MAX_ENTRIES: usize = 4_096;
/// Places named by programs that run in them ([`super::locate`]).
pub(super) const MAX_EXTRA: usize = 16;

/// Which interface a socket speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Speaks {
    Herdr,
    Core,
}

/// Where a server may listen.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub speaks: Speaks,
    pub session: String,
    pub socket: PathBuf,
}

/// Where to look for servers. A user service may see another environment than
/// the shell that started them, so the owner can add directories and sockets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// Herdr 1 configuration directories, such as `~/.config/herdr`.
    pub herdr: Vec<PathBuf>,
    /// Directories with `SESSION.sock` of herdr-core.
    pub core: Vec<PathBuf>,
    /// Directories with `SESSION/SESSION.sock` of herdr-core.
    pub core_state: Vec<PathBuf>,
    /// Exact sockets.
    pub sockets: Vec<Place>,
}

impl Places {
    /// The places Herdr 1 and herdr-core use for an environment read through
    /// `var`. Reads herdr-core's configuration, so it blocks for a moment.
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let mut places = Self::default();
        let home = set("HOME").map(PathBuf::from);
        let config = set("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        places
            .herdr
            .extend(config.iter().map(|config| config.join("herdr")));
        if let Some(socket) = set("HERDR_SOCKET_PATH").map(PathBuf::from) {
            places.sockets.push(Place {
                speaks: Speaks::Herdr,
                session: session_of(&socket),
                socket,
            });
        }
        endpoint::add(&mut places, &set, home.as_deref(), config.as_deref());
        places
    }

    /// The places of this process's own environment.
    pub fn of_this_process() -> Self {
        Self::from_env(|name| std::env::var_os(name))
    }

    /// Every socket that may have a server now. Reads directories.
    fn scan(&self) -> Vec<Place> {
        let mut found = self.sockets.clone();
        for directory in &self.herdr {
            let named = names(&directory.join("sessions"))
                .into_iter()
                .filter(|name| valid_session(name))
                .map(|name| (directory.join("sessions").join(&name), name));
            let root = (directory.clone(), DEFAULT.to_owned());
            for (directory, session) in std::iter::once(root).chain(named) {
                found.push(Place {
                    speaks: Speaks::Herdr,
                    session,
                    socket: directory.join("herdr.sock"),
                });
            }
        }
        for directory in &self.core {
            found.extend(names(directory).into_iter().filter_map(|name| {
                Some(Place {
                    speaks: Speaks::Core,
                    session: endpoint::session(&name)?.to_owned(),
                    socket: directory.join(name),
                })
            }));
        }
        for directory in &self.core_state {
            found.extend(names(directory).into_iter().filter_map(|session| {
                let file = format!("{session}.sock");
                endpoint::session(&file)?;
                Some(Place {
                    speaks: Speaks::Core,
                    socket: directory.join(&session).join(file),
                    session,
                })
            }));
        }
        found
    }
}

/// The session a Herdr 1 socket belongs to: `sessions/NAME/herdr.sock`.
pub(super) fn session_of(socket: &Path) -> String {
    let name = |path: Option<&Path>| Some(path?.file_name()?.to_str()?.to_owned());
    let folder = socket.parent();
    let above = folder.and_then(Path::parent);
    match (name(folder), name(above).as_deref()) {
        (Some(session), Some("sessions")) if valid_session(&session) => session,
        _ => DEFAULT.to_owned(),
    }
}

/// Herdr's own rule for a session name.
fn valid_session(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !matches!(name, "." | ".." | DEFAULT)
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn names(directory: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .take(MAX_ENTRIES)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// Where an agent runs, for a person: workspace or folder, after the session
/// when that is not the usual one.
pub(super) fn shown_place(session: &str, label: &str, folder: Option<&Path>) -> String {
    let folder = folder
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned());
    let here = if label.trim().is_empty() {
        folder.unwrap_or_default()
    } else {
        label.to_owned()
    };
    let place = if session == DEFAULT {
        here
    } else {
        format!("{session}: {here}")
    };
    text::cut(&text::clean_line(&place), card::MAX_NAME).0
}

/// When a server last answered its follower.
#[derive(Debug, Default)]
pub(super) struct Contact(Option<Instant>);

impl Contact {
    pub(super) fn made(&mut self) {
        self.0 = Some(Instant::now());
    }
}

/// Finds and follows servers for as long as it is polled. `extra` adds places
/// that programs in them named.
pub(crate) async fn run(
    places: Places,
    directory: Directory,
    mut extra: watch::Receiver<BTreeMap<PathBuf, Place>>,
) -> Infallible {
    let mut followers = JoinSet::new();
    let mut sockets = HashMap::new();
    // Followed sockets, and when a socket without a follower is tried again.
    let mut known: HashMap<PathBuf, Option<Instant>> = HashMap::new();
    // Not yet tried, the longest waiting first. A socket without a server gives
    // its place back at once, so the ones behind it have their turn too.
    let mut waiting: VecDeque<Place> = VecDeque::new();
    let mut named = true;
    loop {
        let mut candidates = {
            let places = places.clone();
            tokio::task::spawn_blocking(move || resolved(places.scan()))
                .await
                .unwrap_or_default()
        };
        for (socket, place) in &*extra.borrow_and_update() {
            candidates
                .entry(socket.clone())
                .or_insert_with(|| place.clone());
        }
        directory.keep_unreadable(|socket| candidates.contains_key(socket));
        let now = Instant::now();
        known.retain(|_, again| again.is_none_or(|again| again > now));
        waiting.retain(|place| candidates.remove(&place.socket).is_some());
        waiting.extend(
            candidates
                .into_values()
                .filter(|place| !known.contains_key(&place.socket)),
        );
        let scan = tokio::time::sleep(SCAN);
        tokio::pin!(scan);
        loop {
            while followers.len() < MAX_SERVERS
                && let Some(place) = waiting.pop_front()
            {
                known.insert(place.socket.clone(), None);
                let socket = place.socket.clone();
                let task = followers.spawn(follow(place, directory.clone()));
                sockets.insert(task.id(), socket);
            }
            tokio::select! {
                () = &mut scan => break,
                changed = extra.changed(), if named => {
                    named = changed.is_ok();
                    break;
                }
                Some(ended) = followers.join_next_with_id(), if !followers.is_empty() => {
                    let (id, pause) = match ended {
                        Ok(ended) => ended,
                        Err(broken) => (broken.id(), REFUSED),
                    };
                    if let Some(socket) = sockets.remove(&id) {
                        directory.remove(&socket);
                        known.insert(socket, Some(Instant::now() + pause));
                    }
                }
            }
        }
    }
}

/// Real paths, each once: two ways to one socket are one server.
fn resolved(places: Vec<Place>) -> BTreeMap<PathBuf, Place> {
    let mut seen = BTreeMap::new();
    for mut place in places {
        if let Ok(real) = std::fs::canonicalize(&place.socket) {
            place.socket = real.clone();
            seen.entry(real).or_insert(place);
        }
    }
    seen
}

/// Notes whether a server is there that cannot be read. One that has ended, or
/// that is just being replaced, is no trouble, and one of another user is none
/// of this program's business.
fn note(place: &Place, directory: &Directory, error: &Error, followed: bool) {
    match error {
        Error::Refused(_) | Error::Response(_) | Error::Timeout | Error::Unsupported => {
            directory.cannot_read(&place.socket, &place.session, error, followed);
        }
        error if error.nobody_home() => directory.is_readable(&place.socket),
        Error::Closed | Error::Foreign | Error::Io(_) | Error::Replaced => {}
    }
}

/// Follows one server until it is gone for good. Returns how long to leave its
/// socket alone.
async fn follow(place: Place, directory: Directory) -> Duration {
    let mut contact = Contact::default();
    let mut lost: Option<Instant> = None;
    let mut retry = FIRST_RETRY;
    loop {
        let before = contact.0;
        let started = Instant::now();
        let ended = match place.speaks {
            Speaks::Herdr => follow::run(&place, &directory, &mut contact).await,
            Speaks::Core => core::follow::run(&place, &directory, &mut contact).await,
        };
        let Err(error) = ended;
        if contact.0 != before {
            lost = Some(Instant::now());
        }
        note(&place, &directory, &error, lost.is_some());
        if matches!(error, Error::Foreign | Error::Unsupported) {
            return REFUSED;
        }
        // One that answers and then fails at once is not asked in a hurry.
        if started.elapsed() > PATIENCE {
            retry = FIRST_RETRY;
        }
        // Never answered at all, or silent for too long.
        if lost.is_none_or(|lost| lost.elapsed() > PATIENCE) {
            return SCAN / 2;
        }
        tokio::time::sleep(retry).await;
        retry = (retry * 2).min(LAST_RETRY);
    }
}

#[cfg(test)]
#[path = "discover_tests.rs"]
mod tests;
