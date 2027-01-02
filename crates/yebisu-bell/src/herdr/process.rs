//! What the system itself says about a process. Linux tells it in `/proc`;
//! other systems are asked with `ps`, because their calls need `unsafe`.

use super::core::wire::Foreground;
use std::{collections::HashMap, io::Read as _, process::Stdio, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(2);
/// Bytes read of one file in `/proc`. Longer arguments lose their end.
const MAX_FILE: u64 = 64 * 1024;
/// Ancestors followed at most.
const MAX_ANCESTORS: usize = 64;

const LINUX: bool = cfg!(target_os = "linux");

/// The fields of `/proc/PID/stat` used here.
#[derive(Debug, PartialEq, Eq)]
struct Stat {
    name: String,
    state: char,
    parent: i32,
    /// Its process group, which has the number of the process that leads it.
    group: i32,
    /// The group in front of its terminal, -1 without a terminal.
    front: i32,
    /// When it started, in clock ticks since the system did.
    start: u64,
}

impl Stat {
    /// The program's name is in parentheses and may contain anything, so the
    /// fields after it are counted from the last one.
    fn parse(line: &str) -> Option<Self> {
        let (head, fields) = line.rsplit_once(')')?;
        let (_, name) = head.split_once('(')?;
        let fields: Vec<&str> = fields.split_whitespace().take(20).collect();
        let number = |at: usize| fields.get(at)?.parse().ok();
        Some(Self {
            name: name.to_owned(),
            state: fields.first()?.chars().next()?,
            parent: number(1)?,
            group: number(2)?,
            front: number(5)?,
            start: fields.get(19)?.parse().ok()?,
        })
    }

    fn of(pid: i32) -> Option<Self> {
        Self::parse(&String::from_utf8_lossy(&file(pid, "stat")?))
    }
}

fn file(pid: i32, name: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(format!("/proc/{pid}/{name}"))
        .ok()?
        .take(MAX_FILE)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// What `ps` prints about processes; nothing when it hangs.
pub(crate) async fn ps(arguments: &[&str]) -> Option<String> {
    let output = tokio::process::Command::new("/bin/ps")
        .args(arguments)
        .env_clear()
        // Times are part of a name, so they must not change with the place.
        .envs([("LC_ALL", "C"), ("TZ", "UTC0")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TIMEOUT, output).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// When process `pid` started, in the system's own words: together with the
/// number a name for one run of a program.
pub(super) async fn started(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    if LINUX {
        let stat = tokio::task::spawn_blocking(move || Stat::of(pid));
        return Some(stat.await.ok()??.start.to_string());
    }
    started_by_ps(pid).await
}

async fn started_by_ps(pid: i32) -> Option<String> {
    let text: String = ps(&["-o", "lstart=", "-p", &pid.to_string()])
        .await?
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// The arguments of process `pid`, each as it was given, and when it started.
/// Only Linux tells a program of the same user.
pub(crate) async fn arguments(pid: u32) -> Option<(Vec<String>, String)> {
    if !LINUX {
        return None;
    }
    let pid = i32::try_from(pid).ok()?;
    let look = tokio::task::spawn_blocking(move || {
        let line = file(pid, "cmdline")?;
        let start = Stat::of(pid)?.start.to_string();
        let words = line
            .strip_suffix(b"\0")
            .unwrap_or(&line)
            .split(|byte| *byte == 0);
        let words = words.map(|word| String::from_utf8_lossy(word).into_owned());
        Some((words.collect(), start))
    });
    look.await.ok()?
}

/// The program that leads `said`'s process group as it is at this moment, when
/// it still runs and its group is still in front of its terminal. herdr-core
/// looks only twice a second, and after an agent ended its shell is in front.
pub(crate) async fn in_front(said: &Foreground) -> Option<Foreground> {
    if said.pid <= 1 {
        return None;
    }
    if LINUX {
        let said = said.clone();
        let look = tokio::task::spawn_blocking(move || in_front_by_proc(&said));
        return look.await.ok()?;
    }
    in_front_by_ps(said).await
}

fn in_front_by_proc(said: &Foreground) -> Option<Foreground> {
    let arguments = file(said.pid, "cmdline")?;
    // Read last: this is what may change.
    let stat = Stat::of(said.pid)?;
    leads(stat.state, said.pid, stat.group, stat.front).then(|| Foreground {
        argv: arguments
            .split(|byte| *byte == 0)
            .filter(|word| !word.is_empty())
            .map(|word| String::from_utf8_lossy(word).into_owned())
            .collect(),
        name: stat.name,
        ..said.clone()
    })
}

async fn in_front_by_ps(said: &Foreground) -> Option<Foreground> {
    let columns = "pgid=,tpgid=,stat=,args=";
    let line = ps(&["-ww", "-o", columns, "-p", &said.pid.to_string()]).await?;
    let mut rest = line.trim();
    let mut word = || {
        let (word, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(word)
    };
    let (group, front) = (word()?.parse().ok()?, word()?.parse().ok()?);
    let state = word()?.chars().next()?;
    if !leads(state, said.pid, group, front) {
        return None;
    }
    // `ps` joins the arguments with spaces. Unchanged ones are known better.
    if rest == said.argv.join(" ") {
        return Some(said.clone());
    }
    Some(Foreground {
        argv: rest.split_whitespace().map(str::to_owned).collect(),
        name: String::new(),
        ..said.clone()
    })
}

/// A process that has ended (`Z`, `X`) or was stopped (`T`) still counts as in
/// front until its shell notices, but the shell is what reads next.
fn leads(state: char, pid: i32, group: i32, front: i32) -> bool {
    !matches!(state, 'T' | 'X' | 'x' | 'Z') && group == pid && front == pid
}

/// `pid` and its ancestors, nearest first, as far as they can be seen.
pub(super) async fn ancestors(pid: i32) -> Vec<i32> {
    if LINUX {
        let chain = tokio::task::spawn_blocking(move || {
            chain(pid, |pid| Stat::of(pid).map(|stat| stat.parent))
        });
        return chain.await.unwrap_or_default();
    }
    ancestors_by_ps(pid).await
}

async fn ancestors_by_ps(pid: i32) -> Vec<i32> {
    let list = ps(&["-A", "-o", "pid=,ppid="]).await.unwrap_or_default();
    let parents: HashMap<i32, i32> = list
        .lines()
        .filter_map(|line| {
            let mut numbers = line.split_whitespace().map(str::parse);
            Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
        })
        .collect();
    chain(pid, |pid| parents.get(&pid).copied())
}

fn chain(pid: i32, parent: impl Fn(i32) -> Option<i32>) -> Vec<i32> {
    std::iter::successors(Some(pid), |pid| parent(*pid))
        .take_while(|pid| *pid > 1)
        .take(MAX_ANCESTORS)
        .collect()
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
