//! The command line, read by hand: a dozen commands and four options.

use std::ffi::OsString;

pub const HELP: &str = "\
yebisu-bell - answer waiting agents from the iPhone, the iPad and the Apple Watch

  serve                       run in the foreground
  service install|uninstall   run at login: systemd user unit or launch agent
  hooks install|uninstall|status
                              the entries in Claude Code's user settings
  pair [--address URL]        show a QR code, then confirm the six digits
  devices                     list the paired devices
  revoke DEVICE               remove one; DEVICE is an identifier or a name
  link new                    let another host join this hub
  links                       list the hosts that joined this hub
  unlink HOST                 take one out; HOST is an identifier or a name
  join -|CODE                 connect this host to a hub; with - it reads the code
                              from its input, where no other user can see it
  devices accept DEVICE       on a joined host: a device that was paired after it
                              joined may answer here, too; DEVICE is best the 16
                              digits that it shows
  unlink                      on a joined host: forget the hub
  apns check                  ask Apple whether the push key is accepted
  ask-test                    send a harmless question through the whole path
  status                      health of the running program
  report [--since DATE]       compare the questions with what the devices got;
                              DATE is 2026-12-31 or 2026-12-31T18:00

Every command that prints for people prints JSON with --json.
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Install,
    Uninstall,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hooks {
    Change(Change),
    Status,
}

/// A moment in this host's own time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Serve,
    Service(Change),
    Hooks(Hooks),
    Pair {
        address: Option<String>,
    },
    Devices,
    Revoke {
        device: String,
    },
    LinkNew,
    Links,
    Unlink {
        host: Option<String>,
    },
    /// Without a code it comes from the standard input.
    Join {
        code: Option<String>,
    },
    Accept {
        device: String,
    },
    ApnsCheck,
    AskTest,
    Status,
    Report {
        since: Option<Moment>,
    },
}

/// A command and whether it prints JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub command: Command,
    pub json: bool,
}

/// What is wrong, for the person who typed it.
pub type Wrong = String;

pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Line, Wrong> {
    let mut words = Vec::new();
    let (mut json, mut address, mut since) = (false, None, None);
    let mut rest = arguments.into_iter();
    while let Some(argument) = rest.next() {
        let word = argument
            .into_string()
            .map_err(|_| "an argument is not UTF-8 text".to_owned())?;
        let (name, attached) = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
            _ => (word.as_str(), None),
        };
        let mut value = || {
            attached
                .clone()
                .or_else(|| rest.next()?.into_string().ok())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match name {
            "--json" if attached.is_none() => json = true,
            "--address" => address = Some(value()?),
            "--since" => {
                let text = value()?;
                since = Some(moment(&text).ok_or_else(|| {
                    format!("--since {text}: write 2026-12-31 or 2026-12-31T18:00")
                })?);
            }
            "--help" | "-h" => return Ok(Command::Help.plain()),
            "--version" | "-V" => return Ok(Command::Version.plain()),
            _ if word.starts_with('-') && word != "-" => {
                return Err(format!("unknown option {name}"));
            }
            _ => words.push(word),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        [] | ["help"] => Command::Help,
        ["serve"] => Command::Serve,
        ["service", "install"] => Command::Service(Change::Install),
        ["service", "uninstall"] => Command::Service(Change::Uninstall),
        ["hooks", "install"] => Command::Hooks(Hooks::Change(Change::Install)),
        ["hooks", "uninstall"] => Command::Hooks(Hooks::Change(Change::Uninstall)),
        ["hooks", "status"] => Command::Hooks(Hooks::Status),
        ["pair"] => Command::Pair {
            address: address.take(),
        },
        ["devices"] => Command::Devices,
        ["revoke", device] => Command::Revoke {
            device: (*device).to_owned(),
        },
        ["revoke"] => return Err("revoke needs a device; `yebisu-bell devices` lists them".into()),
        ["link", "new"] => Command::LinkNew,
        ["links"] => Command::Links,
        ["unlink"] => Command::Unlink { host: None },
        ["unlink", host] => Command::Unlink {
            host: Some((*host).to_owned()),
        },
        ["devices", "accept", device] => Command::Accept {
            device: (*device).to_owned(),
        },
        // The digits as the device shows them.
        ["devices", "accept", a, b, c, d] => Command::Accept {
            device: format!("{a}{b}{c}{d}"),
        },
        ["devices", "accept"] => {
            return Err("accept needs a device; `yebisu-bell devices` lists them".into());
        }
        ["join", "-"] => Command::Join { code: None },
        ["join", code] => Command::Join {
            code: Some((*code).to_owned()),
        },
        ["join"] => return Err("join needs the code that `yebisu-bell link new` shows".into()),
        ["apns", "check"] => Command::ApnsCheck,
        ["ask-test"] => Command::AskTest,
        ["status"] => Command::Status,
        ["report"] => Command::Report {
            since: since.take(),
        },
        // The words may hold a pairing code of `join`, so they are not repeated.
        _ => return Err("unknown command".to_owned()),
    };
    // An option that would be ignored is a misunderstanding worth a word.
    if address.is_some() {
        return Err("--address belongs to `pair`".to_owned());
    }
    if since.is_some() {
        return Err("--since belongs to `report`".to_owned());
    }
    if json && command == Command::Serve {
        return Err("serve has no --json; use `yebisu-bell status --json`".to_owned());
    }
    Ok(Line { command, json })
}

impl Command {
    fn plain(self) -> Line {
        Line {
            command: self,
            json: false,
        }
    }
}

/// `2026-12-31` or `2026-12-31T18:00`, also with a space in place of the `T`.
fn moment(text: &str) -> Option<Moment> {
    let (date, time) = match text.split_once(['T', ' ']) {
        Some((date, time)) => (date, time),
        None => (text, "00:00"),
    };
    let number = |text: &str, digits: usize| -> Option<u16> {
        (text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())?
    };
    let mut date = date.split('-');
    let (year, month, day) = (date.next()?, date.next()?, date.next()?);
    let (hour, minute) = time.split_once(':')?;
    if date.next().is_some() {
        return None;
    }
    let small = |text, most: u16| {
        number(text, 2)
            .filter(|value| *value <= most)
            .and_then(|value| u8::try_from(value).ok())
    };
    Some(Moment {
        year: number(year, 4).filter(|year| *year >= 1970)?,
        month: small(month, 12).filter(|month| *month > 0)?,
        day: small(day, 31).filter(|day| *day > 0)?,
        hour: small(hour, 23)?,
        minute: small(minute, 59)?,
    })
}
