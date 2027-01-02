//! The diagnostics log, read back: this launch is in it, in order and in time,
//! and nothing but the codes and the fields of docs/logging.md.
use super::{Finding, Label, found, judged, native, refuse};
use crate::{Error, Result, app::Smoke, device_check::tap};
use gpui::Context;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The log's writer is a thread of its own; a code is in the file well within
/// this time.
pub(super) const LOG_WAIT: Duration = Duration::from_millis(1500);
/// `time` in the log is written in whole milliseconds.
const ROUNDED: f64 = 0.01;

/// One line of the diagnostics log.
#[derive(Clone)]
struct Line {
    code: String,
    time: f64,
    pid: u64,
}

/// The fields of docs/logging.md.
const LOG_FIELDS: [&str; 4] = ["event", "time", "pid", "ms"];

/// Whether a code can be one an older build wrote: the file outlives builds.
fn is_static_code(code: &str) -> bool {
    (1..=40).contains(&code.len())
        && code
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// Reads the log's lines, those of the rotated file first, and refuses any
/// other field and, from the process `pid`, any code this build does not
/// list, so no typed, received or copied text can hide in it.
fn log_lines(path: &Path, own: u32) -> Result<Vec<Line>> {
    // The current file first: one that is rotated in between is then read
    // twice and not missed.
    let current = std::fs::read_to_string(path);
    let rotated = match std::fs::read_to_string(crate::diagnostics::rotated(path)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        rotated => rotated?,
    };
    let current = match current {
        // In the moment of the rotation there is no current one.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !rotated.is_empty() => {
            String::new()
        }
        current => current?,
    };
    let mut lines = Vec::new();
    for (index, text) in rotated.lines().chain(current.lines()).enumerate() {
        let line: Value = serde_json::from_str(text).map_err(yebisu_check::Error::from)?;
        let documented = line.as_object().is_some_and(|line| {
            line.keys()
                .all(|field| LOG_FIELDS.contains(&field.as_str()))
        });
        let (true, Some(code), Some(time), Some(pid)) = (
            documented,
            line["event"].as_str(),
            line["time"].as_f64(),
            line["pid"].as_u64(),
        ) else {
            return refuse(format!("line {} has other fields", index + 1));
        };
        let known = if pid == u64::from(own) {
            crate::diagnostics::is_code(code)
        } else {
            is_static_code(code)
        };
        if !known {
            return refuse(format!("line {} has an unknown code", index + 1));
        }
        lines.push(Line {
            code: code.to_owned(),
            time,
            pid,
        });
    }
    Ok(lines)
}

/// The lines of the process `pid`, which writes now: those behind the last one of
/// another process. iPadOS gives a number again after a restart, and the file is
/// older than that.
fn of_this_launch(lines: &[Line], pid: u32) -> &[Line] {
    let other = lines.iter().rposition(|line| line.pid != u64::from(pid));
    &lines[other.map_or(0, |other| other + 1)..]
}

/// The log holds this launch's start and its window, and static codes only.
pub(super) fn log(path: &Path, pid: u32) -> Result<String> {
    let lines = log_lines(path, pid)?;
    let own = of_this_launch(&lines, pid);
    for code in ["startup", "window_opened"] {
        if !own.iter().any(|line| line.code == code) {
            return refuse(format!("no {code} of this launch"));
        }
    }
    if own.iter().any(|line| line.code == "panic") {
        return refuse("this launch recorded a panic");
    }
    Ok(format!(
        "{} lines, {} of this launch",
        lines.len(),
        own.len()
    ))
}

/// Codes this process logged since `since`.
pub(super) fn codes_since(path: &Path, pid: u32, since: SystemTime) -> Result<Vec<String>> {
    let since = since
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    Ok(log_lines(path, pid)?
        .into_iter()
        .filter(|line| line.pid == u64::from(pid) && line.time >= since)
        .map(|line| line.code)
        .collect())
}

/// Whether the line's code is `wanted`, which may end with a `*` for any ending.
fn is_code(wanted: &str, found: &str) -> bool {
    match wanted.strip_suffix('*') {
        Some(kind) => found.starts_with(kind),
        None => found == wanted,
    }
}

/// Looks for `code` until it is there or the writer had its time. A code that
/// must be missing is judged only at the end.
pub(super) fn code(
    label: Label,
    path: PathBuf,
    code: String,
    wanted: bool,
    cx: &mut Context<Smoke>,
) {
    let since = label.turn.since;
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let end = tap::now() + LOG_WAIT;
            loop {
                let found = codes_since(&path, std::process::id(), since)
                    .map(|codes| codes.into_iter().find(|found| is_code(&code, found)));
                match found {
                    Ok(Some(found)) => {
                        return label.record(judged(wanted, format!("{found} is there")));
                    }
                    Ok(None) if tap::now() >= end => {
                        return label.record(judged(!wanted, format!("{code} is not there")));
                    }
                    Err(error) if tap::now() >= end => {
                        return label.record(Finding::Bad(error.to_string()));
                    }
                    _ => executor.timer(Duration::from_millis(100)).await,
                }
            }
        })
        .detach();
}

/// Starts one of the checks about this launch. The window is there when the
/// session runs, but its line may still be on the way.
pub(super) fn start(label: Label, cx: &mut Context<Smoke>) -> Result<()> {
    let path = path()?;
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let end = tap::now() + LOG_WAIT;
            loop {
                let found = look(
                    &label.name,
                    &path,
                    std::process::id(),
                    native::process_started(),
                );
                if found.is_good() || tap::now() >= end {
                    return label.record(found);
                }
                executor.timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    Ok(())
}

/// The check `name` on the log at `path`, for the process `pid` that began at
/// `started`.
pub(super) fn look(name: &str, path: &Path, pid: u32, started: Option<SystemTime>) -> Finding {
    match name {
        "log" => found(log(path, pid)),
        "log_pid" => found(has_pid(path, pid)),
        "log_startup" => found(startup(path, pid)),
        "log_window" => found(window(path, pid)),
        "log_times" => match started {
            Some(started) => found(times(path, pid, started, SystemTime::now())),
            None => Finding::Open("nobody knows when this process began".into()),
        },
        name => Finding::Bad(format!("no check {name}")),
    }
}

fn own(path: &Path, pid: u32) -> Result<Vec<Line>> {
    let lines = log_lines(path, pid)?;
    Ok(of_this_launch(&lines, pid).to_vec())
}

/// Lines of this process, which is a real one.
fn has_pid(path: &Path, pid: u32) -> Result<String> {
    let count = own(path, pid)?.len();
    if pid == 0 || count == 0 {
        return refuse(format!("{count} lines of process {pid}"));
    }
    Ok(format!("{count} lines of process {pid}"))
}

/// It says once that it began, and before anything else.
fn startup(path: &Path, pid: u32) -> Result<String> {
    let lines = own(path, pid)?;
    let count = lines.iter().filter(|line| line.code == "startup").count();
    match lines.first() {
        Some(first) if first.code == "startup" && count == 1 => {
            Ok(format!("startup is the first of {} lines", lines.len()))
        }
        Some(first) => refuse(format!(
            "{count} times startup, and {} is first",
            first.code
        )),
        None => refuse("no line of this process"),
    }
}

fn window(path: &Path, pid: u32) -> Result<String> {
    let lines = own(path, pid)?;
    let has = |code: &str| lines.iter().any(|line| line.code == code);
    if has("window_error") {
        return refuse("the window could not be opened");
    }
    if !has("window_opened") {
        return refuse("no window_opened of this launch");
    }
    Ok("window_opened, and no window_error".to_owned())
}

/// Both lines are from after the moment iPadOS started the process, and not from
/// the future.
fn times(path: &Path, pid: u32, started: SystemTime, now: SystemTime) -> Result<String> {
    let seconds = |at: SystemTime| {
        at.duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
    };
    let (started, now) = (seconds(started), seconds(now));
    let lines = own(path, pid)?;
    let mut said = Vec::new();
    for code in ["startup", "window_opened"] {
        let Some(line) = lines.iter().find(|line| line.code == code) else {
            return refuse(format!("no {code} of this launch"));
        };
        let after = line.time - started;
        if after < -ROUNDED || line.time > now + ROUNDED {
            return refuse(format!(
                "{code} is {after:.2} s after the start of the process"
            ));
        }
        said.push(format!("{code} {after:.2} s"));
    }
    Ok(format!(
        "{} after the start of the process",
        said.join(", ")
    ))
}

pub(super) fn path() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or(Error::LogHome)?;
    Ok(PathBuf::from(home).join(crate::diagnostics::LOG_LOCATION.trim()))
}

#[cfg(test)]
#[path = "auto_log_tests.rs"]
mod tests;
