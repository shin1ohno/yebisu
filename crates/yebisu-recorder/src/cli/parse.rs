//! Words into a command.

use std::{ffi::OsString, fmt, path::PathBuf};
use yebisu_recall::sync::Action;

pub const USAGE: &str = "\
yebisu-recorder records what every terminal of this account shows.

  install [--dry-run]              set it up and start it; run again to update
  uninstall [--forget-everything]  remove the service; recordings stay without the flag
  status [--json]                  what is recorded, how much is stored, what was lost
  pause <terminal>                 record nothing of a terminal for now
  resume <terminal>                record it again
  forget <terminal>                destroy its recording, and never record it again
  verify [--json]                  read everything and say what is damaged or missing
  export <terminal> <folder>       write its segments, not encrypted
  run                              record (the service does this)
  serve                            answer an iPad on standard input and output

<terminal> is an address (t1), session:address (default:t1), a name, or a uid.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Run,
    Serve,
    Install { dry_run: bool },
    Uninstall { forget_everything: bool },
    Status { json: bool },
    Act { action: Action, terminal: String },
    Verify { json: bool },
    Export { terminal: String, to: PathBuf },
}

/// Why the words are no command.
#[derive(Debug, PartialEq, Eq)]
pub enum Wrong {
    NoCommand,
    Unknown(String),
    Missing(&'static str),
    TooMany(String),
}

impl fmt::Display for Wrong {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCommand => write!(out, "a command is missing"),
            Self::Unknown(word) => write!(out, "unknown command: {word}"),
            Self::Missing(what) => write!(out, "{what} is missing"),
            Self::TooMany(word) => write!(out, "nothing is known about: {word}"),
        }
    }
}

pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, Wrong> {
    let mut words: Vec<OsString> = arguments.into_iter().collect();
    if words.is_empty() {
        return Err(Wrong::NoCommand);
    }
    let first = words.remove(0).to_string_lossy().into_owned();
    let mut flag = |name: &str| {
        let at = words.iter().position(|word| word == name);
        at.map(|at| words.remove(at)).is_some()
    };
    let command = match first.as_str() {
        "help" | "--help" | "-h" => Command::Help,
        "version" | "--version" | "-V" => Command::Version,
        "run" => Command::Run,
        "serve" => Command::Serve,
        "install" => Command::Install {
            dry_run: flag("--dry-run"),
        },
        "uninstall" => Command::Uninstall {
            forget_everything: flag("--forget-everything"),
        },
        "status" => Command::Status {
            json: flag("--json"),
        },
        "verify" => Command::Verify {
            json: flag("--json"),
        },
        "pause" | "resume" | "forget" => Command::Act {
            action: match first.as_str() {
                "pause" => Action::Pause,
                "resume" => Action::Resume,
                _ => Action::Forget,
            },
            terminal: text(&mut words, "the terminal")?,
        },
        "export" => Command::Export {
            terminal: text(&mut words, "the terminal")?,
            to: next(&mut words, "the folder")?.into(),
        },
        _ => return Err(Wrong::Unknown(first)),
    };
    match words.first() {
        None => Ok(command),
        Some(word) => Err(Wrong::TooMany(word.to_string_lossy().into_owned())),
    }
}

fn next(words: &mut Vec<OsString>, what: &'static str) -> Result<OsString, Wrong> {
    // A flag in this place is a mistake, not a name.
    let there = words
        .first()
        .is_some_and(|word| !word.to_string_lossy().starts_with("--"));
    if there {
        Ok(words.remove(0))
    } else {
        Err(Wrong::Missing(what))
    }
}

fn text(words: &mut Vec<OsString>, what: &'static str) -> Result<String, Wrong> {
    next(words, what)?
        .into_string()
        .map_err(|_| Wrong::Missing(what))
}
