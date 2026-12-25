//! Words into a command.

use super::clock;
use std::{ffi::OsString, fmt, path::PathBuf};
use yebisu_recall::{model::Moment, sync::Action};

pub const USAGE: &str = "\
yebisu-recorder records what every terminal of this account shows.

  install [--dry-run]              set it up and start it; run again to update
  uninstall [--forget-everything]  remove the service; recordings stay without the flag
  status [--json]                  what is recorded, how much is stored, what was lost
  pause <terminal>                 record nothing of a terminal for now
  resume <terminal>                record it again
  forget <terminal>                destroy its recording, and never record it again
  report --from T --to T [--json]  what happened in that time, with its evidence
  search [--limit N] [--json] [--] <words>
                                   where these words were shown, the newest first
  screen <uid> <T> [<number>]      the screen at that place, as text
  terminals [--from T] [--to T] [--json]
                                   everything that was recorded in that time
  import [--dry-run]               take in the records of Claude Code and Codex now
  verify [--json]                  read everything and say what is damaged or missing
  export <terminal> <folder>       write its segments, not encrypted
  run                              record (the service does this)
  serve                            answer an iPad on standard input and output

<terminal> is an address (t1), session:address (default:t1), a name, or a uid.
T is 2026-12-25T07:30 in local time, or milliseconds since 1970.";
/// Lines of a search that nobody limited.
const LIMIT: usize = 100;
const MOST: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Run,
    Serve,
    Install {
        dry_run: bool,
    },
    Uninstall {
        forget_everything: bool,
    },
    Status {
        json: bool,
    },
    Act {
        action: Action,
        terminal: String,
    },
    Verify {
        json: bool,
    },
    Export {
        terminal: String,
        to: PathBuf,
    },
    Report {
        from: Moment,
        to: Moment,
        json: bool,
    },
    Search {
        words: String,
        limit: usize,
        json: bool,
    },
    Screen {
        terminal: String,
        at: Moment,
        seq: Option<u64>,
    },
    Terminals {
        from: Option<Moment>,
        to: Option<Moment>,
        json: bool,
    },
    Import {
        dry_run: bool,
    },
}

/// Why the words are no command.
#[derive(Debug, PartialEq, Eq)]
pub enum Wrong {
    NoCommand,
    Unknown(String),
    Missing(&'static str),
    TooMany(String),
    /// What it is, and the word that is none.
    Invalid(&'static str, String),
}

impl fmt::Display for Wrong {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCommand => write!(out, "a command is missing"),
            Self::Unknown(word) => write!(out, "unknown command: {word}"),
            Self::Missing(what) => write!(out, "{what} is missing"),
            Self::Invalid(what, word) => write!(out, "{word} is not {what}"),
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
    // Behind `--` everything is what somebody looks for.
    let behind = words.iter().position(|word| word == "--");
    let mut sought = behind.map(|at| words.split_off(at)).unwrap_or_default();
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
        "report" => {
            let json = flag("--json");
            let from = time(&mut words, "--from")?.ok_or(Wrong::Missing("--from"))?;
            let to = time(&mut words, "--to")?.ok_or(Wrong::Missing("--to"))?;
            Command::Report { from, to, json }
        }
        "terminals" => {
            let json = flag("--json");
            let (from, to) = (time(&mut words, "--from")?, time(&mut words, "--to")?);
            Command::Terminals { from, to, json }
        }
        "screen" => {
            let terminal = text(&mut words, "the terminal")?;
            let at = moment(text(&mut words, "the time")?)?;
            let seq = match words.is_empty() {
                true => None,
                false => Some(number(text(&mut words, "the number")?)?),
            };
            Command::Screen { terminal, at, seq }
        }
        "search" => {
            let json = flag("--json");
            let limit = match value(&mut words, "--limit")? {
                Some(limit) => usize::try_from(number(limit)?).unwrap_or(MOST).min(MOST),
                None => LIMIT,
            };
            let mut said = std::mem::take(&mut words);
            said.extend(sought.drain(..).skip(1));
            let said: Option<Vec<String>> = said
                .into_iter()
                .map(|word| word.into_string().ok())
                .collect();
            let words = said.ok_or(Wrong::Missing("text"))?.join(" ");
            if words.is_empty() {
                return Err(Wrong::Missing("what to look for"));
            }
            Command::Search { words, limit, json }
        }
        "import" => Command::Import {
            dry_run: flag("--dry-run"),
        },
        "export" => Command::Export {
            terminal: text(&mut words, "the terminal")?,
            to: next(&mut words, "the folder")?.into(),
        },
        _ => return Err(Wrong::Unknown(first)),
    };
    match words.first().or(sought.first()) {
        None => Ok(command),
        Some(word) => Err(Wrong::TooMany(word.to_string_lossy().into_owned())),
    }
}

/// The word after the flag `name`, both taken out.
fn value(words: &mut Vec<OsString>, name: &'static str) -> Result<Option<String>, Wrong> {
    let Some(at) = words.iter().position(|word| word == name) else {
        return Ok(None);
    };
    words.remove(at);
    if at == words.len() {
        return Err(Wrong::Missing(name));
    }
    let value = words.remove(at).into_string();
    value.map(Some).map_err(|_| Wrong::Missing(name))
}

fn time(words: &mut Vec<OsString>, name: &'static str) -> Result<Option<Moment>, Wrong> {
    value(words, name)?.map(moment).transpose()
}

fn moment(word: String) -> Result<Moment, Wrong> {
    clock::moment(&word).ok_or(Wrong::Invalid("a time like 2026-12-25T07:30", word))
}

fn number(word: String) -> Result<u64, Wrong> {
    word.parse().map_err(|_| Wrong::Invalid("a number", word))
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
