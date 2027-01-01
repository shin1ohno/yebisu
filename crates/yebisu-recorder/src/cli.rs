//! The command line. It prints what a person asked for, one thing per line, and
//! never what a terminal showed.

mod ask;
mod background;
mod clock;
mod parse;
mod print;
mod run;

pub use parse::{Command, USAGE, parse};
pub use print::time;

use crate::{
    Error, Result, control, memory, serve, service,
    store::{reader::Reader, root::Root, verify::verify},
};
use std::{ffi::OsString, io::Write, path::Path, process::ExitCode};
use yebisu_recall::sync::Action;

/// Runs a command, without the program's own name in `arguments`.
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    let command = match parse(arguments) {
        Ok(command) => command,
        Err(why) => {
            complain(&format!("{why}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    match perform(command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            complain(&format!("yebisu-recorder: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn root() -> Result<Root> {
    Root::open(&Root::default_path())
}

/// False when it worked and found something wrong.
fn perform(command: Command) -> Result<bool> {
    match command {
        Command::Help => say(USAGE),
        Command::Version => say(env!("CARGO_PKG_VERSION")),
        Command::Run => {
            memory::one_heap();
            run::run(root()?)?;
        }
        Command::Serve => serve::run(root()?)?,
        Command::Install { dry_run } => service::install(dry_run)?,
        Command::Uninstall { forget_everything } => service::uninstall(forget_everything)?,
        Command::Status { json } => {
            let status = control::ask_status(&mut Reader::new(root()?))?;
            if json {
                say(&print::json(&status)?);
            } else {
                say(&print::status(&status, control::now()));
            }
            return Ok(status.health.recording);
        }
        Command::Act { action, terminal } => act(action, &terminal)?,
        Command::Verify { json } => return check(json),
        Command::Export { terminal, to } => export(&terminal, &to)?,
        Command::Report { from, to, json } => ask::report(from, to, json)?,
        Command::Search { words, limit, json } => ask::search(&words, limit, json)?,
        Command::Screen { terminal, at, seq } => return ask::screen(&terminal, at, seq),
        Command::Terminals { from, to, json } => ask::terminals(from, to, json)?,
        Command::Import { dry_run } => ask::import(dry_run)?,
    }
    Ok(true)
}

fn act(action: Action, terminal: &str) -> Result<()> {
    let reader = Reader::new(root()?);
    let uid = reader.find(terminal)?;
    // Only who has the right to write can tell that nothing of it is left.
    let changed = control::command(root()?, action, uid)?;
    if action == Action::Forget && changed && control::is_going(&reader, uid)? {
        say(&format!(
            "{uid} is forgotten: its key and files are gone, and its text goes within minutes"
        ));
        return Ok(());
    }
    say(&match (action, changed) {
        (Action::Pause, _) => format!("{uid} is paused; nothing it shows is recorded"),
        (Action::Resume, _) => format!("{uid} is recorded again, from what is on its screen now"),
        (Action::Forget, true) => format!("{uid} is forgotten: its key, files and text are gone"),
        (Action::Forget, false) => format!("{uid} was forgotten before; nothing of it is left"),
    });
    Ok(())
}

fn check(json: bool) -> Result<bool> {
    let mut reader = Reader::new(root()?);
    if !json {
        say(print::CHECKED);
    }
    let summary = verify(&mut reader, &mut |checked| {
        say(&if json {
            print::json(checked).unwrap_or_default()
        } else {
            print::checked(checked)
        });
    })?;
    say(&if json {
        print::json(&summary)?
    } else {
        print::summary(&summary)
    });
    Ok(summary.problems == 0)
}

fn export(terminal: &str, to: &Path) -> Result<()> {
    let reader = Reader::new(root()?);
    let uid = reader.find(terminal)?;
    let count = reader.export(uid, to)?;
    say(&format!("{count} segments of {uid} in {}", to.display()));
    complain("they are not encrypted there");
    Ok(())
}

/// A line for whoever asked. One who has stopped listening is no error.
pub(crate) fn say(text: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{text}");
}

/// A line for the log, or for the person at the terminal.
pub(crate) fn complain(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

impl From<parse::Wrong> for Error {
    fn from(wrong: parse::Wrong) -> Self {
        Self::refused(wrong.to_string())
    }
}

#[cfg(test)]
#[path = "cli/cli_tests.rs"]
mod tests;
