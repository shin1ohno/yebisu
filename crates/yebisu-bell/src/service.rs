//! `yebisu-bell service`: the program as a service of this user, started at
//! login and again after a crash. Everything here blocks.
//!
//! - Linux: a systemd user unit;
//! - macOS: a launch agent in the user's graphical session.
//!
//! `files` makes the texts. The service manager's own commands go through
//! [`Run`], so tests see them without running any.

pub mod files;

use crate::{Error, Result, paths, paths::StateDir};
use serde::Serialize;
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// The launch agent's label.
pub const LABEL: &str = "com.shin1ohno.yebisu-bell";
/// The systemd unit's name.
pub const UNIT: &str = "yebisu-bell.service";
/// What decides where the state and the terminal servers are. A service does not
/// see the shell's variables, so those that are set are written down.
const VARIABLES: &[&str] = &[
    // keep-sorted start
    "HERDR_SOCKET_PATH",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "YEBISU_BELL_STATE",
    // keep-sorted end
];
/// launchd forgets an agent only some time after it was told to.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(500);
/// As much of a failed command's own words as is passed on.
const WORDS: usize = 300;

/// What the service runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub program: PathBuf,
    pub state: PathBuf,
    pub variables: Vec<(String, String)>,
}

impl Plan {
    /// This program as it runs now, with this state directory.
    pub fn of_this_process(state: &StateDir) -> Result<Self> {
        let variables = VARIABLES
            .iter()
            .filter_map(|name| Some(((*name).to_owned(), std::env::var(name).ok()?)))
            .filter(|(_, value)| !value.is_empty())
            .collect();
        Ok(Self {
            program: program()?,
            state: state.path().to_owned(),
            variables,
        })
    }
}

/// The path under which this program is called: the one of `PATH` if there is
/// one, because it stays the same when a package manager puts a newer version
/// behind it.
pub fn program() -> Result<PathBuf> {
    let here = Path::new("yebisu-bell");
    let running = std::env::current_exe().map_err(paths::failed("find", here))?;
    let same = fs::canonicalize(&running).ok();
    let called = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(here))
            .find(|path| same.is_some() && fs::canonicalize(path).ok() == same)
    });
    Ok(called.unwrap_or(running))
}

/// How a service manager is asked. A refusal is an error with its own words.
pub trait Run {
    fn run(&self, program: &'static str, arguments: &[OsString]) -> Result<()>;
}

/// Runs the commands of this host.
#[derive(Clone, Copy, Debug)]
pub struct Really;

impl Run for Really {
    fn run(&self, program: &'static str, arguments: &[OsString]) -> Result<()> {
        let failed = |reason: String| Error::Command { program, reason };
        let output = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| failed(error.to_string()))?;
        if output.status.success() {
            return Ok(());
        }
        let words: String = String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(WORDS)
            .collect();
        Err(failed(if words.is_empty() {
            output.status.to_string()
        } else {
            words
        }))
    }
}

/// Who runs the service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Manager {
    /// `units` is the user's unit directory.
    Systemd {
        units: PathBuf,
    },
    LaunchAgent {
        agents: PathBuf,
        uid: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The file was already as it should be. The service runs.
    Unchanged,
    Installed,
    Removed,
    /// There was nothing to remove.
    Absent,
}

fn words<const N: usize>(words: [&str; N]) -> Vec<OsString> {
    words.into_iter().map(OsString::from).collect()
}

impl Manager {
    pub fn of_this_host() -> Result<Self> {
        let variable = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = variable("HOME").ok_or(Error::NotFound("home directory"))?;
        if cfg!(target_os = "macos") {
            Ok(Self::LaunchAgent {
                agents: home.join("Library/LaunchAgents"),
                uid: rustix::process::getuid().as_raw(),
            })
        } else {
            let config = variable("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            Ok(Self::Systemd {
                units: config.join("systemd/user"),
            })
        }
    }

    /// The file this service manager reads.
    pub fn file(&self) -> PathBuf {
        match self {
            Self::Systemd { units } => units.join(UNIT),
            Self::LaunchAgent { agents, .. } => agents.join(format!("{LABEL}.plist")),
        }
    }

    /// Makes the service run `plan`, now and from now on. Doing it again changes
    /// nothing.
    pub fn install(&self, plan: &Plan, run: &impl Run) -> Result<Outcome> {
        let file = self.file();
        let text = match self {
            Self::Systemd { .. } => files::systemd_unit(plan)?,
            Self::LaunchAgent { .. } => files::launch_agent(plan)?,
        };
        let same = fs::read(&file).is_ok_and(|found| found == text.as_bytes());
        if !same {
            write(&file, &text)?;
        }
        match self {
            Self::Systemd { .. } => {
                // Also when the file is the same: an earlier try may have failed
                // after writing it.
                run.run("systemctl", &words(["--user", "daemon-reload"]))?;
                run.run("systemctl", &words(["--user", "enable", UNIT]))?;
                let begin = if same { "start" } else { "restart" };
                run.run("systemctl", &words(["--user", begin, UNIT]))?;
            }
            Self::LaunchAgent { uid, .. } => {
                let target = format!("gui/{uid}/{LABEL}");
                let loaded = run.run("launchctl", &words(["print", &target])).is_ok();
                if same && loaded {
                    return Ok(Outcome::Unchanged);
                }
                if loaded {
                    run.run("launchctl", &words(["bootout", &target]))?;
                }
                let load = [
                    "bootstrap".into(),
                    format!("gui/{uid}").into(),
                    file.into_os_string(),
                ];
                again(loaded, || run.run("launchctl", &load))?;
            }
        }
        Ok(if same {
            Outcome::Unchanged
        } else {
            Outcome::Installed
        })
    }

    /// Stops the service and removes its file.
    pub fn uninstall(&self, run: &impl Run) -> Result<Outcome> {
        let file = self.file();
        if fs::symlink_metadata(&file).is_err() {
            return Ok(Outcome::Absent);
        }
        match self {
            Self::Systemd { .. } => {
                run.run("systemctl", &words(["--user", "disable", "--now", UNIT]))?;
            }
            Self::LaunchAgent { uid, .. } => {
                let target = format!("gui/{uid}/{LABEL}");
                if run.run("launchctl", &words(["print", &target])).is_ok() {
                    run.run("launchctl", &words(["bootout", &target]))?;
                }
            }
        }
        fs::remove_file(&file).map_err(paths::failed("remove", &file))?;
        if matches!(self, Self::Systemd { .. }) {
            run.run("systemctl", &words(["--user", "daemon-reload"]))?;
        }
        Ok(Outcome::Removed)
    }

    /// What the owner still has to do so that it runs while nobody is logged in.
    /// `lingering` is the directory where systemd notes the users for whom it
    /// does.
    pub fn advice(&self, user: Option<&str>, lingering: &Path) -> Option<String> {
        let Self::Systemd { .. } = self else {
            return None;
        };
        let lingers = user.is_some_and(|user| lingering.join(user).exists());
        (!lingers).then(|| {
            "This host stops the service when you log out, and does not start it before you \
             log in.\nTo let it run all the time, enter once: loginctl enable-linger"
                .to_owned()
        })
    }
}

/// Where systemd notes the users whose services run without a login.
pub const LINGERING: &str = "/var/lib/systemd/linger";

fn again(patient: bool, mut work: impl FnMut() -> Result<()>) -> Result<()> {
    let mut left = if patient { TRIES } else { 1 };
    loop {
        left -= 1;
        match work() {
            Err(_) if left > 0 => thread::sleep(PAUSE),
            result => return result,
        }
    }
}

/// Replaces the file as a whole.
fn write(file: &Path, text: &str) -> Result<()> {
    let failed = || paths::failed("write", file);
    let folder = file.parent().ok_or(Error::NotFound("service directory"))?;
    fs::create_dir_all(folder).map_err(failed())?;
    let draft = file.with_extension("new");
    let written = fs::write(&draft, text).and_then(|()| fs::rename(&draft, file));
    written
        .inspect_err(|_: &io::Error| {
            let _ = fs::remove_file(&draft);
        })
        .map_err(failed())
}
