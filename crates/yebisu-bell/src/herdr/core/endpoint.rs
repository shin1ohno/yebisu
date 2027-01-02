//! Where herdr-core sessions listen: `HC_SOCKET`, else `socket` in the
//! configuration, else `SESSION.sock` in the user's runtime directory, else
//! beside the session's state.

use crate::herdr::discover::{Place, Places, Speaks};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// More configuration than this is not herdr-core's.
const MAX_CONFIG: u64 = 256 * 1024;

/// The session of a socket named `SESSION.sock`. Holder sockets
/// (`SESSION.holder.sock`, `SESSION.holder.ID.sock`) are not for clients.
pub(in crate::herdr) fn session(file: &str) -> Option<&str> {
    let session = file.strip_suffix(".sock")?;
    let plain = !session.is_empty()
        && session.len() <= 64
        && !session.chars().any(char::is_control)
        && !session.contains(".holder");
    plain.then_some(session)
}

pub(in crate::herdr) fn session_of(socket: &Path) -> String {
    socket
        .file_name()
        .and_then(|name| session(name.to_str()?))
        .unwrap_or("default")
        .to_owned()
}

pub(in crate::herdr) fn add(
    places: &mut Places,
    set: &dyn Fn(&str) -> Option<OsString>,
    home: Option<&Path>,
    config: Option<&Path>,
) {
    let chosen = set("HC_SOCKET").map(PathBuf::from).or_else(|| {
        let file = config?.join("herdr-core").join("config.toml");
        configured(&file)
    });
    if let Some(socket) = chosen {
        places.sockets.push(Place {
            speaks: Speaks::Core,
            session: session_of(&socket),
            socket,
        });
    }
    // Every one of them: a login without XDG_RUNTIME_DIR starts its core
    // elsewhere than one with it.
    places
        .core
        .extend(set("XDG_RUNTIME_DIR").map(|run| PathBuf::from(run).join("herdr-core")));
    places
        .core
        .extend(run_user().map(|run| run.join("herdr-core")));
    let state = set("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(home?.join(".local").join("state")));
    places
        .core_state
        .extend(state.map(|state| state.join("herdr-core")));
}

fn configured(file: &Path) -> Option<PathBuf> {
    #[derive(serde::Deserialize)]
    struct Config {
        socket: Option<PathBuf>,
    }
    if std::fs::metadata(file).ok()?.len() > MAX_CONFIG {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    toml::from_str::<Config>(&text).ok()?.socket
}

/// `/run/user/UID` of this user, where it exists.
fn run_user() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let user = std::fs::metadata("/proc/self").ok()?.uid();
    let directory = PathBuf::from(format!("/run/user/{user}"));
    directory.is_dir().then_some(directory)
}
