//! What herdr-core leaves on disk for those who look: its sessions, the owner's
//! settings, and the count of lines that audits a recording. Files are only
//! read; `core.lock` is never locked, or a starting core would give up.

use crate::{Error, Result};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Read},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use yebisu_recall::model::Moment;

const MAX_LOCK: u64 = 4096;
const MAX_CONFIG: u64 = 1 << 20;
/// 500 ended terminals and any number of live ones, a few kilobytes each.
const MAX_REGISTRY: u64 = 64 << 20;
/// Sessions of one account; test suites leave many behind.
const MAX_SESSIONS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Session {
    pub name: String,
    /// Its state directory.
    pub state: PathBuf,
    pub socket: PathBuf,
}

/// Every session that has ever run a core here, whether or not one answers.
pub(crate) fn sessions(state_home: &Path) -> Vec<Session> {
    let Ok(found) = fs::read_dir(state_home.join("herdr-core")) else {
        return Vec::new();
    };
    let mut sessions: Vec<_> = found
        .flatten()
        .take(MAX_SESSIONS)
        .filter_map(|entry| {
            let state = entry.path();
            let socket = read(&state.join("core.lock"), MAX_LOCK).ok().flatten()?;
            let socket = PathBuf::from(String::from_utf8(socket).ok()?);
            usable(&socket).then(|| Session {
                name: entry.file_name().to_string_lossy().into_owned(),
                state,
                socket,
            })
        })
        .collect();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    sessions
}

/// A greeting on a holder's socket would throw the core off it.
fn usable(socket: &Path) -> bool {
    let name = socket.file_name().map(|name| name.to_string_lossy());
    socket.is_absolute() && name.is_some_and(|name| !name.contains(".holder."))
}

/// Connects to a core that is already running; never starts one. It does not
/// wait either: a core that takes no more connections would hold up everything
/// else on this thread for as long as it hangs.
pub(crate) fn connect(session: &Session) -> Option<UnixStream> {
    let address = SocketAddrUnix::new(&session.socket).ok()?;
    let socket = rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).ok()?;
    rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC).ok()?;
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(true).ok()?;
    // A local socket is connected at once, or its queue is full.
    rustix::net::connect(&stream, &address).ok()?;
    stream.set_nonblocking(false).ok()?;
    Some(stream)
}

/// The owner's settings that decide what an attach does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    /// The size of a terminal nobody types in.
    pub headless: (u16, u16),
    /// Nothing about them has changed since; `None` when that is unknown.
    pub changed: Option<Moment>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            headless: (200, 120),
            changed: None,
        }
    }
}

/// All of the core's settings: one of another type than it wants makes it fall
/// back to the defaults for every one of them.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Config {
    headless: Option<String>,
    #[serde(rename = "detach_key")]
    _detach_key: Option<String>,
    #[serde(rename = "wait_timeout")]
    _wait_timeout: Option<f64>,
    #[serde(rename = "notes")]
    _notes: Option<bool>,
    #[serde(rename = "notes_quiet")]
    _notes_quiet: Option<f64>,
    #[serde(rename = "history_mb")]
    _history_mb: Option<f64>,
    #[serde(rename = "socket")]
    _socket: Option<String>,
    #[serde(rename = "machine_timeout")]
    _machine_timeout: Option<f64>,
}

impl Settings {
    /// As the core reads them, every time it needs them: a missing or broken
    /// file means the defaults.
    pub fn load(config: &Path) -> Self {
        let defaults = Self::default();
        let changed = changed(config);
        let config: Config = read(config, MAX_CONFIG)
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            headless: config
                .headless
                .as_deref()
                .and_then(size)
                .unwrap_or(defaults.headless),
            changed,
        }
    }
}

/// When the file at `path` was last written, moved there or taken away: its own
/// change and that of its folder, or of the nearest folder there is.
fn changed(path: &Path) -> Option<Moment> {
    let at = |path: &Path| {
        let found = fs::metadata(path).ok()?;
        let seconds = found.mtime().max(found.ctime());
        // A change late in the last second counts as one at its end.
        u64::try_from(seconds)
            .ok()
            .map(|s| Moment((s + 1).saturating_mul(1000)))
    };
    let folder = path.ancestors().skip(1).find_map(at)?;
    Some(at(path).map_or(folder, |file| file.max(folder)))
}

fn size(text: &str) -> Option<(u16, u16)> {
    let (cols, rows) = text.split_once('x')?;
    let (cols, rows) = (cols.trim().parse().ok()?, rows.trim().parse().ok()?);
    (cols > 0 && rows > 0).then_some((cols, rows))
}

/// What the core's private registry says about one terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counted {
    /// Line feeds its program printed, unless a core restarted meanwhile: what
    /// the new one replays is not counted.
    pub printed: u64,
    pub running: bool,
}

/// Looks a terminal up in `terminals.json`: `None` when it is not there. The
/// format is private to the core, so this only ever confirms or accuses.
pub(crate) fn counted(state: &Path, address: &str, created: Moment) -> Result<Option<Counted>> {
    #[derive(Deserialize)]
    struct Registry {
        terminals: BTreeMap<String, Terminal>,
    }
    #[derive(Deserialize)]
    struct Terminal {
        address: String,
        created_ms: u64,
        state: String,
        pid: Option<u32>,
        #[serde(default)]
        reason: Option<String>,
        /// Left out when it is zero.
        #[serde(default)]
        printed: u64,
    }
    let Some(bytes) = read(&state.join("terminals.json"), MAX_REGISTRY)? else {
        return Ok(None);
    };
    let registry: Registry =
        serde_json::from_slice(&bytes).map_err(|_| Error::Protocol("terminals.json"))?;
    Ok(registry
        .terminals
        .into_values()
        .find(|t| t.address == address && t.created_ms == created.0)
        .map(|t| Counted {
            printed: t.printed,
            running: t.state == "live" && (t.pid.is_some() || t.reason.is_none()),
        }))
}

/// When the host started, where the system says so.
pub(crate) fn booted() -> Option<Moment> {
    if cfg!(target_os = "macos") {
        let said = Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.boottime"])
            .stdin(Stdio::null())
            .output();
        // `{ sec = 1767225600, usec = 120000 } Thu Jan  1 00:00:00 2026`
        return started(&String::from_utf8_lossy(&said.ok()?.stdout), "{ sec = ");
    }
    let bytes = read(Path::new("/proc/stat"), 1 << 20).ok()??;
    started(&String::from_utf8_lossy(&bytes), "btime ")
}

/// The seconds behind `word` at the start of a line.
fn started(text: &str, word: &str) -> Option<Moment> {
    let said = text.lines().find_map(|line| line.strip_prefix(word))?;
    let end = said.find(|c: char| !c.is_ascii_digit());
    let seconds: u64 = said[..end.unwrap_or(said.len())].parse().ok()?;
    seconds.checked_mul(1000).map(Moment)
}

/// A file of at most `limit` bytes; `None` when there is none.
pub(crate) fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    const WHAT: &str = "herdr-core's files";
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::io(WHAT)(error)),
    };
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(Error::io(WHAT))?;
    if bytes.len() as u64 > limit {
        return Err(Error::Protocol("file size"));
    }
    Ok(Some(bytes))
}

#[cfg(test)]
#[path = "discover_tests.rs"]
mod tests;
