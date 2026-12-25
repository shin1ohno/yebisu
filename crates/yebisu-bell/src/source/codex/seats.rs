//! Which terminals show Codex, as far as the system can tell.
//!
//! The app server runs a command that was allowed although the terminal which
//! showed the question is gone (measured with 0.180.0), and it tells nobody who
//! shows a thread. A question may therefore be answered only while the Codex
//! programs that could show it are still the same ones as when it was asked.
//! Any of them leaving ends the question for the devices; when another one had
//! it, it is still open there.

use crate::herdr::process;
use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    time::Duration,
};

/// One Codex program with a terminal of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    pub pid: u32,
    /// Its start, so that the number alone does not pass for the program.
    pub started: String,
    /// The folder it was started in, where the system tells.
    pub folder: Option<PathBuf>,
}

/// All of them now; `None` when the system did not tell.
pub type Look =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Vec<Seat>>> + Send>> + Send + Sync>;

/// Asks the system.
pub fn of_this_host() -> Look {
    Arc::new(|| Box::pin(all()))
}

/// The programs that may show a thread of `folder`: those started there, or
/// else all, because a thread can be opened from another folder.
pub(super) fn around(seats: Vec<Seat>, folder: &Path) -> Vec<Seat> {
    let (there, elsewhere): (Vec<_>, Vec<_>) = seats
        .into_iter()
        .partition(|seat| seat.folder.as_deref() == Some(folder));
    if there.is_empty() { elsewhere } else { there }
}

/// Whether every one of `watched` is still in `now`. Nobody shows a question
/// that had none to begin with.
pub(super) fn all_there(watched: &[Seat], now: &[Seat]) -> bool {
    let still = |seat: &Seat| {
        now.iter()
            .any(|other| other.pid == seat.pid && other.started == seat.started)
    };
    !watched.is_empty() && watched.iter().all(still)
}

const COLUMNS: &str = "pid=,uid=,tty=,stat=,lstart=,args=";
/// Words of `lstart`: `Fri Dec 25 08:53:26 2026`.
const START_WORDS: usize = 5;
const LSOF: Duration = Duration::from_secs(2);

async fn all() -> Option<Vec<Seat>> {
    let list = process::ps(&["-A", "-ww", "-o", COLUMNS]).await?;
    let ours = rustix::process::getuid().as_raw();
    let mut seats: Vec<Seat> = list.lines().filter_map(|line| seat(line, ours)).collect();
    // `ps` lists at least this program, so an empty list was no answer.
    if list.trim().is_empty() {
        return None;
    }
    let mut folders = folders(seats.iter().map(|seat| seat.pid).collect()).await;
    for seat in &mut seats {
        seat.folder = folders.remove(&seat.pid);
    }
    Some(seats)
}

fn seat(line: &str, ours: u32) -> Option<Seat> {
    let mut words = line.split_whitespace();
    let pid = words.next()?.parse().ok()?;
    let user: u32 = words.next()?.parse().ok()?;
    let terminal = words.next()?;
    let state = words.next()?;
    let started: Vec<&str> = words.by_ref().take(START_WORDS).collect();
    // Without a terminal, `ps` prints one or two question marks, or a dash.
    let shown = !terminal.starts_with(['?', '-']) && !state.starts_with(['Z', 'X']);
    (user == ours && shown && is_terminal_client(words)).then(|| Seat {
        pid,
        started: started.join(" "),
        folder: None,
    })
}

/// Commands of `codex` that show no thread of the app server.
const OTHER_COMMANDS: &[&str] = &[
    // keep-sorted start
    "app",
    "app-server",
    "apply",
    "archive",
    "completion",
    "debug",
    "delete",
    "doctor",
    "e",
    "exec",
    "exec-server",
    "features",
    "login",
    "logout",
    "mcp",
    "mcp-server",
    "migrate-nfs-db",
    "migrate-rollouts",
    "plugin",
    "queue",
    "remote-control",
    "review",
    "sandbox",
    "unarchive",
    "update",
    // keep-sorted end
];
/// Options that are followed by a value, which is no command.
const VALUED: &[&str] = &[
    // keep-sorted start
    "--add-dir",
    "--ask-for-approval",
    "--cd",
    "--config",
    "--disable",
    "--enable",
    "--image",
    "--model",
    "--profile",
    "--sandbox",
    "-C",
    "-a",
    "-c",
    "-i",
    "-m",
    "-p",
    "-s",
    // keep-sorted end
];

/// Whether a command line is Codex's own terminal client, which is the
/// program itself and not the Node script that some installations start first.
fn is_terminal_client<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    let program = words.next().and_then(|path| path.rsplit('/').next());
    // Releases carry the name of their system: `codex-aarch64-apple-darwin`.
    let named = program.is_some_and(|name| {
        name == "codex" || name.starts_with("codex-aarch64") || name.starts_with("codex-x86_64")
    });
    if !named {
        return false;
    }
    while let Some(word) = words.next() {
        if word == "--no-daemon" {
            return false;
        }
        if VALUED.contains(&word) {
            words.next();
        } else if !word.starts_with('-') {
            return !OTHER_COMMANDS.contains(&word);
        }
    }
    true
}

async fn folders(pids: Vec<u32>) -> HashMap<u32, PathBuf> {
    if pids.is_empty() {
        return HashMap::new();
    }
    if cfg!(target_os = "linux") {
        let mut folders = HashMap::new();
        for pid in pids {
            if let Ok(folder) = tokio::fs::read_link(format!("/proc/{pid}/cwd")).await {
                folders.insert(pid, folder);
            }
        }
        return folders;
    }
    folders_by_lsof(&pids).await.unwrap_or_default()
}

/// macOS tells the folder of a process only through calls that need `unsafe`,
/// or through this program, which is part of the system.
async fn folders_by_lsof(pids: &[u32]) -> Option<HashMap<u32, PathBuf>> {
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    let output = tokio::process::Command::new("/usr/sbin/lsof")
        .args(["-w", "-a", "-d", "cwd", "-F", "pn", "-p", &pids.join(",")])
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(LSOF, output).await.ok()?.ok()?;
    Some(folders_of(&String::from_utf8_lossy(&output.stdout)))
}

/// One field per line: `p` begins a process, `n` is the name of its folder.
fn folders_of(fields: &str) -> HashMap<u32, PathBuf> {
    let mut folders = HashMap::new();
    let mut process = None;
    for field in fields.lines() {
        if let Some(pid) = field.strip_prefix('p') {
            process = pid.parse().ok();
        } else if let (Some(pid), Some(folder)) = (process, field.strip_prefix('n'))
            && folder.starts_with('/')
        {
            folders.insert(pid, PathBuf::from(folder));
        }
    }
    folders
}

#[cfg(test)]
#[path = "seats_tests.rs"]
mod tests;
