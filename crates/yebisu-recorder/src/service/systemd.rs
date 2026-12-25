//! Linux: a unit of the user's own systemd.

use super::{Places, call};
use crate::{Error, Result, cli::say};

pub const UNIT: &str = "yebisu-recorder.service";

pub fn text(places: &Places) -> String {
    let variables: String = places
        .variables
        .iter()
        .map(|(name, value)| format!("Environment={}\n", quoted(&format!("{name}={value}"))))
        .collect();
    format!(
        "[Unit]\n\
         Description=Records what the terminals of this account show, for yebisu\n\
         # Whatever happens, try again: every minute without it is a gap.\n\
         StartLimitIntervalSec=0\n\
         \n\
         [Service]\n\
         ExecStart={} run\n\
         {variables}\
         Restart=always\n\
         RestartSec=3\n\
         UMask=0077\n\
         NoNewPrivileges=true\n\
         # Gives the memory of a large segment back at once (glibc).\n\
         Environment=MALLOC_ARENA_MAX=2 MALLOC_MMAP_THRESHOLD_=262144\n\
         # An open terminal takes about 3 MB, so a host with 4 GB has room for\n\
         # some 300. The recorder must never take the host down.\n\
         MemoryMax=25%\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        quoted(&places.binary.display().to_string()),
    )
}

/// One word of a command for a shell.
pub(super) fn for_shell(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@".contains(c);
    if word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// One word of a unit file.
fn quoted(word: &str) -> String {
    let mut out = String::from("\"");
    for c in word.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '%' => out.push_str("%%"),
            // `$` stands for itself in the program's path and in `Environment=`.
            // No path that somebody made on purpose has one.
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn systemctl(arguments: &[&str]) -> Option<(bool, String)> {
    call(
        "systemctl",
        &[&["--user", "--no-ask-password"], arguments].concat(),
    )
}

pub fn start(places: &Places) -> Result<()> {
    let there = systemctl(&["show-environment"]);
    if !there.as_ref().is_some_and(|(works, _)| *works) {
        let run = for_shell(&places.binary.display().to_string());
        return Err(Error::refused(format!(
            "everything is in place, but this account has no running systemd to start it.\n\
             On a host with systemd, run this and then install again:\n  \
             sudo loginctl enable-linger {user}\n\
             Without systemd, start it yourself, and at every boot (crontab -e, @reboot):\n  \
             nohup {run} run >/dev/null 2>&1 &",
            user = user(),
        )));
    }
    linger();
    for arguments in [
        &["daemon-reload"][..],
        &["enable", UNIT],
        &["restart", UNIT],
    ] {
        match systemctl(arguments) {
            Some((true, _)) => {}
            Some((false, why)) => {
                return Err(Error::refused(format!(
                    "systemctl --user {} failed: {why}",
                    arguments.join(" ")
                )));
            }
            None => return Err(Error::refused("systemctl is gone")),
        }
    }
    Ok(())
}

/// Without this the user's services end with the last login, and the night is
/// when nobody is logged in.
fn linger() {
    let user = user();
    let lingers = || {
        let show = ["show-user", &user, "--property=Linger", "--value"];
        call("loginctl", &show).is_some_and(|(works, value)| works && value == "yes")
    };
    if lingers() {
        return;
    }
    call("loginctl", &["--no-ask-password", "enable-linger"]);
    if lingers() {
        say("lingering is on now: the recorder runs while you are logged out");
        say("  (to undo: loginctl disable-linger)");
    } else {
        say("WARNING: the recorder will stop when you log out. To prevent that, run:");
        say(&format!("  sudo loginctl enable-linger {user}"));
    }
}

/// The account, as `loginctl` takes it.
fn user() -> String {
    rustix::process::getuid().as_raw().to_string()
}

/// The error says why it may still run.
pub fn stop() -> std::result::Result<(), String> {
    match systemctl(&["disable", "--now", UNIT]) {
        Some((true, _)) => Ok(()),
        Some((false, why)) => Err(format!("systemctl --user disable --now failed: {why}")),
        None => Err("systemctl is not there".to_owned()),
    }
}

pub fn reload() {
    systemctl(&["daemon-reload"]);
}
