//! Which terminals show Codex, as far as the system can tell.
//!
//! The app server runs a command that was allowed although the terminal which
//! showed the question is gone (measured with 0.180.0), and it tells nobody who
//! shows a thread. A thread can be opened from any folder, also from within a
//! program that runs already. So a question may be answered only while every
//! Codex program with a terminal is still there that was there when it was
//! asked. Any of them leaving ends the question for the devices; `shown` decides
//! whether it comes back.

mod arguments;

use crate::herdr::process;
use arguments::Words;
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seat {
    pub pid: u32,
    /// Its start, so that the number alone does not pass for the program.
    pub started: String,
    /// The folder it works in, where the system tells: the one it was started
    /// in, or what `-C` says.
    pub folder: Option<PathBuf>,
    /// The conversation that its command line names.
    pub thread: Option<String>,
    /// Its command line leaves open which conversation it shows.
    pub loose: bool,
}

impl Seat {
    /// Whether both are the same run of the same program.
    pub(super) fn is(&self, other: &Self) -> bool {
        self.pid == other.pid && self.started == other.started
    }
}

/// All of them now; `None` when the system did not tell.
pub type Look =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Vec<Seat>>> + Send>> + Send + Sync>;

/// Asks the system.
pub fn of_this_host() -> Look {
    Arc::new(|| Box::pin(all()))
}

/// The programs that most likely show a thread of `folder`, or else all. This is
/// good enough to name a terminal, and no reason to answer anything.
pub(super) fn likely<'a>(seats: &'a [Seat], thread: &str, folder: &Path) -> Vec<&'a Seat> {
    let named = |seat: &&Seat| seat.thread.as_deref() == Some(thread);
    let there = |seat: &&Seat| seat.folder.as_deref() == Some(folder);
    for picked in [
        seats.iter().filter(named).collect::<Vec<_>>(),
        seats.iter().filter(there).collect(),
    ] {
        if !picked.is_empty() {
            return picked;
        }
    }
    seats.iter().collect()
}

/// Whether every one of `watched` is still in `now`. Nobody shows a question
/// that had none to begin with.
pub(super) fn all_there(watched: &[Seat], now: &[Seat]) -> bool {
    let still = |seat: &Seat| now.iter().any(|other| other.is(seat));
    !watched.is_empty() && watched.iter().all(still)
}

const COLUMNS: &str = "pid=,uid=,tty=,stat=,lstart=,args=";
/// Words of `lstart`: `Fri Dec 25 08:53:26 2026`.
const START_WORDS: usize = 5;
const LSOF: Duration = Duration::from_secs(2);

async fn all() -> Option<Vec<Seat>> {
    let list = process::ps(&["-A", "-ww", "-o", COLUMNS]).await?;
    let ours = rustix::process::getuid().as_raw();
    // `ps` lists at least this program, so an empty list was no answer.
    if list.trim().is_empty() {
        return None;
    }
    let found: Vec<(Seat, Words)> = list
        .lines()
        .filter_map(|line| program(line, ours))
        .collect();
    let mut folders = folders(found.iter().map(|(seat, _)| seat.pid).collect()).await;
    let mut seats = Vec::new();
    for (mut seat, mut words) in found {
        seat.folder = folders.remove(&seat.pid);
        if let Some((exact, started)) = process::arguments(seat.pid).await {
            words = Words::Exact(exact);
            seat.started = started;
        }
        let Some(mut seat) = arguments::read(words, seat) else {
            continue;
        };
        // The system resolves links, and a folder that is not there is none.
        if let Some(folder) = seat.folder.take() {
            seat.folder = tokio::fs::canonicalize(folder).await.ok();
        }
        seats.push(seat);
    }
    Some(seats)
}

/// A line about a program of this user that calls itself Codex and has a
/// terminal, with the words of its command line.
fn program(line: &str, ours: u32) -> Option<(Seat, Words)> {
    let mut words = line.split_whitespace();
    let pid = words.next()?.parse().ok()?;
    let user: u32 = words.next()?.parse().ok()?;
    let terminal = words.next()?;
    let state = words.next()?;
    let started: Vec<&str> = words.by_ref().take(START_WORDS).collect();
    let words: Vec<String> = words.map(str::to_owned).collect();
    // Without a terminal, `ps` prints one or two question marks, or a dash.
    let shown = !terminal.starts_with(['?', '-']) && !state.starts_with(['Z', 'X']);
    if user != ours || !shown || !arguments::is_codex(words.first()?) {
        return None;
    }
    let seat = Seat {
        pid,
        started: started.join(" "),
        ..Seat::default()
    };
    Some((seat, Words::Cut(words)))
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
