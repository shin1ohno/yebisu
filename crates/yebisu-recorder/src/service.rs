//! Running as a service of the owner's account: started with the host, started
//! again after a crash, no root anywhere.

mod launchd;
mod systemd;

use crate::{
    Error, Result,
    cli::say,
    config::{self, Config},
    control::{self, Status},
    mask::Rules,
    store::{
        disk,
        reader::Reader,
        root::{self, Root},
    },
};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const BINARY: &str = "yebisu-recorder";
/// How long a new service gets to find the terminals.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a recorder may take to end: it lets the masks go and closes its files.
const ENDS: Duration = Duration::from_secs(20);
/// A service manager starts a recorder that has ended again after three seconds.
const AGAIN: Duration = Duration::from_secs(5);
/// Settings of this shell without which the service would look elsewhere.
const VARIABLES: [&str; 3] = ["XDG_STATE_HOME", "XDG_CONFIG_HOME", "CODEX_HOME"];

/// Where everything goes.
struct Places {
    root: PathBuf,
    binary: PathBuf,
    /// The description of the service.
    unit: PathBuf,
    variables: BTreeMap<&'static str, String>,
}

impl Places {
    fn find() -> Result<Self> {
        let home = root::home();
        if !home.is_absolute() {
            return Err(Error::refused(
                "HOME is not set, so there is no place to install to",
            ));
        }
        let variables = VARIABLES.into_iter().filter_map(|name| {
            let value = std::env::var(name).ok()?;
            Path::new(&value).is_absolute().then_some((name, value))
        });
        Ok(Self {
            root: Root::default_path(),
            binary: home.join(".local/bin").join(BINARY),
            unit: if cfg!(target_os = "macos") {
                home.join("Library/LaunchAgents")
                    .join(launchd::LABEL.to_owned() + ".plist")
            } else {
                root::config_home().join("systemd/user").join(systemd::UNIT)
            },
            variables: variables.collect(),
        })
    }

    fn text(&self) -> String {
        if cfg!(target_os = "macos") {
            launchd::text(self)
        } else {
            systemd::text(self)
        }
    }
}

/// Sets everything up and starts recording. Doing it again brings a new version
/// in; keys, settings and recordings stay.
pub fn install(dry_run: bool) -> Result<()> {
    let places = Places::find()?;
    let steps = [
        format!("copy this program to {}", places.binary.display()),
        format!(
            "keep keys, settings and recordings in {}",
            places.root.display()
        ),
        format!("describe the service in {}", places.unit.display()),
        "start it, now and with the host".to_owned(),
    ];
    if dry_run {
        say("install would:");
        steps.iter().for_each(|step| say(&format!("  - {step}")));
        say(&format!(
            "\n{}:\n\n{}",
            places.unit.display(),
            places.text()
        ));
        return Ok(());
    }
    let running = std::env::current_exe().map_err(Error::io("this program's own file"))?;
    copy_binary(&running, &places.binary)?;
    let root = Root::create(&places.root)?;
    let settings = root.file("config.toml");
    if !settings.exists() {
        root::put(&settings, config::DEFAULT.as_bytes())?;
    }
    // What would stop the service is said here, where somebody reads it.
    let settings = Config::load(&root)?;
    Rules::load(root.mask_key())?;
    write_unit(&places)?;
    say(&format!("program     {}", places.binary.display()));
    say(&format!("recordings  {}", places.root.display()));
    say(&format!(
        "settings    config.toml there: {} days of text, {} days of replay, at most {} GB",
        settings.text_days, settings.replay_days, settings.max_gb
    ));
    say(if settings.import {
        "sessions    past and new records of Claude Code and Codex become searchable, masked"
    } else {
        "sessions    records of Claude Code and Codex are not read; `import = true` in config.toml \
         makes them searchable, masked, and `yebisu-recorder import --dry-run` says how much it is"
    });
    let since = control::now();
    if cfg!(target_os = "macos") {
        launchd::start(&places)?;
    } else {
        systemd::start(&places)?;
    }
    let status = wait(Reader::new(root), since)?;
    found(&status);
    Ok(())
}

/// Stops the service and removes it. Recordings stay unless they are to go too.
pub fn uninstall(forget_everything: bool) -> Result<()> {
    let places = Places::find()?;
    let stopped = match (places.unit.exists(), cfg!(target_os = "macos")) {
        (false, _) => Err("it is not installed as a service".to_owned()),
        (true, true) => launchd::stop(),
        (true, false) => systemd::stop(),
    };
    // Before anything is removed that helps to stop it.
    end_recorder(&places.root, stopped, AGAIN)?;
    if places.unit.exists() {
        disk::remove(&places.unit).map_err(Error::io("the service"))?;
        if !cfg!(target_os = "macos") {
            systemd::reload();
        }
    }
    disk::remove(&places.binary).map_err(Error::io("the program"))?;
    if !places.root.exists() {
        say("removed; there are no recordings");
        return Ok(());
    }
    if !forget_everything {
        say(&format!(
            "removed; the recordings stay in {}",
            places.root.display()
        ));
        return Ok(());
    }
    if Root::exists(&places.root) {
        // Nobody may write while everything goes.
        let _lock = Root::open(&places.root)?.lock_soon()?;
        destroy(&places.root)?;
    } else {
        destroy(&places.root)?;
    }
    say("removed, and every recording with it");
    Ok(())
}

/// Makes sure that no recorder runs. One that went on would record what its owner
/// believes to be over. `stopped` is what the service manager said; it may start
/// the recorder `again` after that time.
fn end_recorder(
    root: &Path,
    stopped: std::result::Result<(), String>,
    again: Duration,
) -> Result<()> {
    if stopped.is_ok() {
        ends(root, ENDS);
    }
    if !root::is_locked(root) {
        return Ok(());
    }
    // It was started by hand, or its service did not stop it.
    let asked = control::ask_to_stop(root);
    if matches!(asked, Ok(true)) && ends(root, ENDS) && !starts(root, again) {
        return Ok(());
    }
    let why = stopped.err().or(asked.err().map(|error| error.to_string()));
    let why = why.map_or(String::new(), |why| format!(" ({why})"));
    Err(Error::refused(format!(
        "a recorder still runs, and it goes on recording{why}. Nothing was removed.\n\
         End it and uninstall once more:\n  pkill -f '{BINARY} run'"
    )))
}

/// Waits for the end of the recorder. False when it does not come.
fn ends(root: &Path, patience: Duration) -> bool {
    let start = Instant::now();
    while root::is_locked(root) {
        if start.elapsed() > patience {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Whether a recorder starts within this time.
fn starts(root: &Path, patience: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < patience {
        if root::is_locked(root) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The keys first: without them the rest cannot be read, however far this gets.
fn destroy(root: &Path) -> Result<()> {
    const WHAT: &str = "the recordings";
    if fs::symlink_metadata(root)
        .map_err(Error::io(WHAT))?
        .is_symlink()
    {
        return Err(Error::refused(
            "the recorder's folder is a link; remove it by hand",
        ));
    }
    for name in ["key", "mask.key"] {
        disk::remove(&root.join(name)).map_err(Error::io(WHAT))?;
    }
    fs::remove_dir_all(root).map_err(Error::io(WHAT))
}

/// Puts a copy of this program where the service finds it. A running one keeps
/// its own file.
fn copy_binary(from: &Path, to: &Path) -> Result<()> {
    const WHAT: &str = "the program";
    let same = |a: &Path, b: &Path| {
        let real = |path: &Path| fs::canonicalize(path).ok();
        real(a).is_some() && real(a) == real(b)
    };
    if same(from, to) {
        return Ok(());
    }
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).map_err(Error::io(WHAT))?;
    }
    let new = disk::unfinished(to);
    let copied = fs::copy(from, &new)
        .and_then(|_| fs::set_permissions(&new, fs::Permissions::from_mode(0o755)))
        .and_then(|()| fs::rename(&new, to));
    copied.map_err(|error| {
        let _ = fs::remove_file(&new);
        Error::io(WHAT)(error)
    })
}

fn write_unit(places: &Places) -> Result<()> {
    const WHAT: &str = "the service";
    if let Some(folder) = places.unit.parent() {
        fs::create_dir_all(folder).map_err(Error::io(WHAT))?;
    }
    fs::write(&places.unit, places.text()).map_err(Error::io(WHAT))
}

/// Waits until the new recorder answers and has looked for terminals.
fn wait(mut reader: Reader, since: yebisu_recall::model::Moment) -> Result<Status> {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        thread::sleep(Duration::from_millis(250));
        // It may just be starting.
        let Ok(status) = control::ask_status(&mut reader) else {
            continue;
        };
        let looked = control::now().since(status.since) > 3_000;
        if status.health.recording && status.since >= since && looked {
            return Ok(status);
        }
    }
    let log = if cfg!(target_os = "macos") {
        launchd::LOG
    } else {
        "journalctl --user -u yebisu-recorder -n 20"
    };
    Err(Error::refused(format!(
        "the service was started but does not record yet; see: {log}"
    )))
}

fn found(status: &Status) {
    let mut sessions: BTreeMap<&str, u32> = BTreeMap::new();
    for terminal in &status.open {
        *sessions.entry(&terminal.session).or_default() += 1;
    }
    if sessions.is_empty() {
        say("recording: no terminal runs now; new ones are found within two seconds");
    }
    for (session, terminals) in sessions {
        say(&format!(
            "recording: {terminals} terminals in session {session}"
        ));
    }
    for (server, problem) in &status.herdr1 {
        if let Some(problem) = problem {
            say(&format!("not recorded: {server}: {problem}"));
        }
    }
    say("see: yebisu-recorder status");
}

/// Runs a program of the system without asking anything. `None` when it is not
/// there.
fn call(program: &str, arguments: &[&str]) -> Option<(bool, String)> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        // Over SSH this may be missing though the user's systemd runs.
        let folder = format!("/run/user/{}", rustix::process::getuid().as_raw());
        if Path::new(&folder).is_dir() {
            command.env("XDG_RUNTIME_DIR", folder);
        }
    }
    match command.output() {
        Ok(output) => {
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&output.stderr));
            Some((output.status.success(), text.trim().to_owned()))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => Some((false, error.to_string())),
    }
}

#[cfg(test)]
#[path = "service/service_tests.rs"]
mod tests;
