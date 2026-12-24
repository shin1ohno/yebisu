//! Which run of a server answers a socket. The JSON interfaces of Herdr 1 and
//! herdr-core name no boot, and terminal names repeat after a restart, so the
//! process behind the socket is the name: its number and its start time.

use super::{Error, Result};
use std::{path::Path, time::Duration};
use tokio::net::UnixStream;

const TIMEOUT: Duration = Duration::from_secs(2);

/// One run of a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boot {
    /// Process number and start time; equal only for the same run.
    pub name: String,
    pub pid: i32,
}

/// The run of the server that answers `socket` now.
pub async fn of(socket: &Path) -> Result<Boot> {
    let stream = connect(socket).await?;
    let pid = peer(&stream)?;
    let start = match started(pid).await {
        Some(start) => start,
        None => bound(socket).await?,
    };
    Ok(Boot {
        name: format!("{pid}-{start}"),
        pid,
    })
}

pub(super) async fn connect(socket: &Path) -> Result<UnixStream> {
    tokio::time::timeout(TIMEOUT, UnixStream::connect(socket))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(Error::Io)
}

/// The process at the other end, which must belong to this user: a socket in a
/// shared directory could be anybody's.
pub(super) fn peer(stream: &UnixStream) -> Result<i32> {
    let theirs = stream.peer_cred()?;
    let (ours, _other) = UnixStream::pair()?;
    if theirs.uid() != ours.peer_cred()?.uid() {
        return Err(Error::Foreign);
    }
    Ok(theirs.pid().unwrap_or_default())
}

/// When process `pid` started, in the system's own units.
async fn started(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    if cfg!(target_os = "linux") {
        let stat = tokio::fs::read_to_string(format!("/proc/{pid}/stat"))
            .await
            .ok()?;
        return start_field(&stat).map(str::to_owned);
    }
    let output = tokio::process::Command::new("/bin/ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TIMEOUT, output).await.ok()?.ok()?;
    let text: String = String::from_utf8_lossy(&output.stdout)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// Field 22 of `/proc/PID/stat`. The program name before it is in parentheses
/// and may contain anything, so fields are counted after the last one.
fn start_field(stat: &str) -> Option<&str> {
    let (_, fields) = stat.rsplit_once(')')?;
    let start = fields.split_whitespace().nth(19)?;
    start
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(start)
}

/// Without a visible process (another PID namespace), the socket file itself:
/// a server makes a new one at every start.
async fn bound(socket: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt as _;
    let file = tokio::fs::metadata(socket).await?;
    Ok(format!(
        "f{}.{}.{}",
        file.ino(),
        file.mtime(),
        file.mtime_nsec()
    ))
}

#[cfg(test)]
#[path = "boot_tests.rs"]
mod tests;
