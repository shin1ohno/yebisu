//! Which run of a server answers a socket. The JSON interfaces of Herdr 1 and
//! herdr-core name no boot, and terminal names repeat after a restart, so the
//! process behind the socket is the name: its number and its start time.

use super::{Error, Result, process};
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
    let start = match process::started(pid).await {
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
