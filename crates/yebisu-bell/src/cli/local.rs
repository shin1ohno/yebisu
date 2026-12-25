//! Commands that only touch files and the service manager of this host.

use super::{Change, Hooks, Moment, Out, config, print};
use crate::{
    Error, Result,
    hooks_install::{self, Outcome as Edited},
    paths::StateDir,
    record,
    service::{self, LINGERING, Manager, Plan, Really},
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use yebisu_bell_core::report::{self, Options, Record, Role};

#[derive(Serialize)]
struct Serviced {
    result: service::Outcome,
    file: PathBuf,
    /// What is left for the owner to do.
    advice: Option<String>,
}

pub(super) fn service(state: &StateDir, change: Change, out: &Out) -> Result<bool> {
    let manager = Manager::of_this_host()?;
    let (result, advice) = match change {
        Change::Install => {
            // A program that cannot read its settings would only fail again and
            // again in the background.
            config(state)?;
            let plan = Plan::of_this_process(state)?;
            let result = manager.install(&plan, &Really)?;
            let user = std::env::var("USER").ok();
            let advice = manager.advice(user.as_deref(), Path::new(LINGERING));
            (result, advice)
        }
        Change::Uninstall => (manager.uninstall(&Really)?, None),
    };
    let done = Serviced {
        result,
        file: manager.file(),
        advice,
    };
    if !out.json(&done)? {
        out.text(&print::serviced(
            done.result,
            &done.file,
            done.advice.as_deref(),
        ))?;
    }
    Ok(true)
}

pub(super) fn hooks(state: &StateDir, what: Hooks, out: &Out) -> Result<bool> {
    let directory = hooks_install::claude_directory()?;
    let program = service::program()?;
    let hooks = hooks_install::Hooks::new(&directory, &program, state.path())?;
    let edited = match what {
        Hooks::Status => {
            let status = hooks.status()?;
            if !out.json(&status)? {
                out.text(&status.to_string())?;
            }
            return Ok(status.working());
        }
        Hooks::Change(Change::Install) => hooks.install()?,
        Hooks::Change(Change::Uninstall) => hooks.uninstall()?,
    };
    if !out.json(&edited)? {
        out.text(&match &edited {
            Edited::Unchanged => "Nothing to change.\n".to_owned(),
            Edited::Changed { backup: None } => "Done. New sessions use it.\n".to_owned(),
            Edited::Changed { backup: Some(file) } => format!(
                "Done. New sessions use it. The settings as they were: {}\n",
                file.display()
            ),
        })?;
    }
    Ok(true)
}

pub(super) fn report(state: &StateDir, since: Option<Moment>, out: &Out) -> Result<bool> {
    let config = config(state)?;
    let role = match config.role {
        crate::config::Role::Hub => Role::Hub,
        crate::config::Role::Satellite => Role::Satellite,
    };
    let mut record = Record::new(role, &config.name);
    for file in record::contents(state)? {
        record.read(&file?);
    }
    let utc_offset_minutes = utc_offset_minutes();
    let options = Options {
        since_ms: since.map(|since| wall_ms(since, utc_offset_minutes)),
        utc_offset_minutes,
        ..Options::default()
    };
    let report = report::compare(&[record], &options);
    if out.json {
        out.text(&format!("{}\n", report.to_json()?))?;
    } else {
        out.text(&report::text(&report))?;
    }
    Ok(true)
}

/// Minutes east of UTC. Rust's own library does not know them, and `date` is on
/// every host. A change of summer time inside the reported week is ignored.
fn utc_offset_minutes() -> i32 {
    Command::new("date")
        .arg("+%z")
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|output| offset(String::from_utf8(output.stdout).ok()?.trim()))
        .unwrap_or(0)
}

/// `+0930` as minutes.
pub(super) fn offset(text: &str) -> Option<i32> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let (hours, minutes) = digits.split_at_checked(2)?;
    let part = |text: &str| {
        (text.len() == 2)
            .then(|| text.parse::<u8>().ok())?
            .map(i32::from)
    };
    Some(sign * (part(hours)? * 60 + part(minutes)?))
}

/// Milliseconds since 1970 of a moment on a clock that far east of UTC.
pub(super) fn wall_ms(at: Moment, utc_offset_minutes: i32) -> u64 {
    // Days since 1970 (Howard Hinnant's algorithm): the year starts in March, so
    // the leap day is its last day.
    let (month, day) = (i64::from(at.month), i64::from(at.day));
    let year = i64::from(at.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let minutes = days * 1_440 + i64::from(at.hour) * 60 + i64::from(at.minute)
        - i64::from(utc_offset_minutes);
    u64::try_from(minutes * 60_000).unwrap_or(0)
}

/// The key check of a hub that does not run (yet).
pub(super) fn sender(state: &StateDir) -> Result<crate::apns::Sender> {
    crate::serve::sender(state, &config(state)?)?.ok_or(Error::Unsupported(
        "there is no push key: put AuthKey.p8 and config.json into apns/ of the state directory",
    ))
}
