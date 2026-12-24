//! Whether somebody sits at the terminal of an agent.
//!
//! Claude Code draws a subagent's question only after its hooks have ended, so
//! such a hook may wait only while nobody is there to see the dialog. A
//! terminal device remembers when its program last read from it, which is what
//! `w` shows as idle time. A key pressed in a Herdr pane counts as well: the
//! pane's program reads it from a terminal device of its own.

use std::{
    fs,
    os::unix::fs::FileTypeExt as _,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime},
};
use tokio::{process::Command, time::timeout};

/// Without a key for this long, the terminal counts as left.
pub const AWAY: Duration = Duration::from_secs(60);
const PS: Duration = Duration::from_secs(1);

/// The terminal an agent reads its keys from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terminal(PathBuf);

impl Terminal {
    /// The terminal of the process `pid`.
    pub async fn of(pid: u32) -> Option<Self> {
        let path = if cfg!(target_os = "linux") {
            fs::read_link(format!("/proc/{pid}/fd/0")).ok()?
        } else {
            let name = ps("tty=", pid).await?;
            Path::new("/dev").join(name.trim())
        };
        Self::at(path)
    }

    pub fn at(path: PathBuf) -> Option<Self> {
        let device = path.starts_with("/dev")
            && path != Path::new("/dev/null")
            && fs::metadata(&path).is_ok_and(|file| file.file_type().is_char_device());
        device.then_some(Self(path))
    }

    /// Time since the last key. The system rounds it to about 8 seconds.
    pub fn idle(&self) -> Option<Duration> {
        let read = fs::metadata(&self.0).ok()?.accessed().ok()?;
        // A clock that was set back must not make a busy terminal look left.
        Some(SystemTime::now().duration_since(read).unwrap_or_default())
    }

    pub fn is_left(&self) -> bool {
        self.idle().is_some_and(|idle| idle >= AWAY)
    }
}

/// What keeps a hook waiting while its question's dialog is not drawn.
#[derive(Clone, Debug)]
pub struct Hidden {
    /// The dialog must appear once somebody is here; `None` when the owner
    /// wants to answer on a device in any case.
    pub until_back: Option<Terminal>,
}

impl Hidden {
    pub fn is_over(&self) -> bool {
        self.until_back
            .as_ref()
            .is_some_and(|terminal| !terminal.is_left())
    }
}

/// One column of `ps` for one process.
pub(super) async fn ps(column: &str, pid: u32) -> Option<String> {
    let mut ps = Command::new("ps");
    ps.args(["-o", column, "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(PS, ps.output()).await.ok()?.ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}
