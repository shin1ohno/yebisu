//! What a client can tell about itself and its ancestors, without `unsafe` and
//! without starting a program.

use super::wire::Parent;
use std::collections::BTreeMap;

/// Ancestors reported at most.
const MAX_PARENTS: usize = 8;
const MAX_VALUE: usize = 1_024;
const MAX_VARIABLES: usize = 32;

/// Variables of the agent that say what kind of session asks and where its
/// files are. `CLAUDE_CODE_MESSAGING_TOKEN` and the like never leave the client.
const NAMES: [&str; 5] = [
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_JOB_DIR",
    "CLAUDE_PID",
    "HOME",
];

/// The variables worth reporting: [`NAMES`] and those that name the terminal
/// in Herdr 1 (`HERDR_`) or Herdr 2 (`HC_`).
pub fn variables() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, value)| wanted(name) && value.len() <= MAX_VALUE)
        .take(MAX_VARIABLES)
        .collect()
}

fn wanted(name: &str) -> bool {
    let secret = ["TOKEN", "SECRET", "KEY", "PASS"]
        .iter()
        .any(|word| name.contains(word));
    !secret && (NAMES.contains(&name) || name.starts_with("HERDR_") || name.starts_with("HC_"))
}

/// Whether these arguments (without the program's name) ask Claude Code to
/// print one result and exit.
pub fn prints<'a>(arguments: impl IntoIterator<Item = &'a str>) -> bool {
    arguments
        .into_iter()
        .take_while(|argument| *argument != "--")
        .any(|argument| matches!(argument, "-p" | "--print" | "-cp" | "-pc"))
}

/// The start of a process on the kernel's clock.
pub fn started(pid: u32) -> Option<u64> {
    stat(pid).map(|(_, started)| started)
}

/// The chain of ancestors from `pid` upwards, nearest first.
pub fn parents(pid: u32) -> Vec<Parent> {
    let mut chain = Vec::new();
    let mut next = Some(pid);
    while let Some(pid) = next.filter(|pid| *pid > 1 && chain.len() < MAX_PARENTS) {
        let known = stat(pid);
        let arguments = arguments(pid);
        chain.push(Parent {
            pid,
            started: known.map(|(_, started)| started),
            name: arguments
                .as_ref()
                .and_then(|all| all.first())
                .map(|program| short_name(program))
                .unwrap_or_default(),
            print: arguments
                .as_ref()
                .map(|all| prints(all.iter().skip(1).map(String::as_str))),
        });
        next = known.map(|(parent, _)| parent);
    }
    chain
}

fn short_name(program: &str) -> String {
    let name = program.rsplit('/').next().unwrap_or_default();
    name.chars().take(64).collect()
}

/// Parent and start time from `/proc`. The program's name in that line is in
/// parentheses and may itself contain any character, so the fields are counted
/// from the last one.
#[cfg(target_os = "linux")]
fn stat(pid: u32) -> Option<(u32, u64)> {
    let line = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = line.rsplit_once(')')?.1.split_ascii_whitespace();
    let parent = fields.nth(1)?.parse().ok()?;
    let started = fields.nth(17)?.parse().ok()?;
    Some((parent, started))
}

#[cfg(target_os = "linux")]
fn arguments(pid: u32) -> Option<Vec<String>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(format!("/proc/{pid}/cmdline"))
        .ok()?
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let all: Vec<String> = text.split_terminator('\0').map(str::to_owned).collect();
    (!all.is_empty()).then_some(all)
}

/// Without `/proc` only the nearest ancestor's number is known. The listener
/// asks `ps` when it needs more.
#[cfg(not(target_os = "linux"))]
fn stat(_: u32) -> Option<(u32, u64)> {
    None
}

#[cfg(not(target_os = "linux"))]
fn arguments(_: u32) -> Option<Vec<String>> {
    None
}
