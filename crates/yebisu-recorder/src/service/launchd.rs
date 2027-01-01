//! macOS: a LaunchAgent of the user.

use super::{Places, call, systemd::for_shell};
use crate::{Error, Result};
use std::{thread, time::Duration};

pub const LABEL: &str = "com.shin1ohno.yebisu-recorder";
pub const LOG: &str = "~/Library/Logs/yebisu-recorder.log";

pub fn text(places: &Places) -> String {
    let variables: String = places
        .variables
        .iter()
        .map(|(name, value)| {
            format!(
                "    <key>{name}</key>\n    <string>{}</string>\n",
                escaped(value)
            )
        })
        .collect();
    let log = crate::store::root::home().join("Library/Logs/yebisu-recorder.log");
    // `Interactive` keeps the system from holding it back, and a recorder that
    // is held back loses output. It does next to nothing while nothing happens.
    // Every open terminal is an open file, and without a word an agent gets 256.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>run</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
{variables}  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>3</integer>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>SoftResourceLimits</key>
  <dict>
    <key>NumberOfFiles</key>
    <integer>4096</integer>
  </dict>
  <key>Umask</key>
  <integer>63</integer>
  <key>LimitLoadToSessionType</key>
  <array>
    <string>Aqua</string>
    <string>Background</string>
  </array>
  <key>StandardErrorPath</key>
  <string>{}</string>
</dict>
</plist>
"#,
        escaped(&places.binary.display().to_string()),
        escaped(&log.display().to_string()),
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The screen's session, and the one that exists without anybody at the screen.
fn domains() -> [String; 2] {
    let uid = rustix::process::getuid().as_raw();
    [format!("gui/{uid}"), format!("user/{uid}")]
}

/// `launchctl` with some arguments: whether it worked, and what it said; `None`
/// when it is not there.
pub(super) type Launchctl<'a> = &'a mut dyn FnMut(&[&str]) -> Option<(bool, String)>;

/// `launchctl` answers before the system has done what it was told, so it is asked
/// again and again for about this many times half a second.
const TRIES: u32 = 50;
const PAUSE: Duration = Duration::from_millis(500);

pub fn start(places: &Places) -> Result<()> {
    let unit = places.unit.display().to_string();
    start_with(&unit, &mut |arguments| call("launchctl", arguments), PAUSE)
        .map_err(|why| Error::refused(by_hand(places, &why)))
}

/// What to do on a Mac whose launchd does not take it.
pub(super) fn by_hand(places: &Places, why: &str) -> String {
    let run = for_shell(&places.binary.display().to_string());
    format!(
        "everything is in place, but the recorder does not run yet: {why}\n\
         It starts at your next login at the screen of this Mac. To start it now:\n  \
         nohup {run} run >/dev/null 2>&1 &"
    )
}

/// The error says why it does not run.
pub(super) fn start_with(
    unit: &str,
    launchctl: Launchctl<'_>,
    pause: Duration,
) -> std::result::Result<(), String> {
    // What stays loaded is said by what follows.
    let _ = stop_with(launchctl, pause);
    let mut why = String::new();
    for _ in 0..TRIES {
        for domain in domains() {
            match launchctl(&["bootstrap", &domain, unit]) {
                Some((true, _)) => return Ok(()),
                Some((false, said)) => why = said,
                None => return Err("launchctl is not there".to_owned()),
            }
        }
        // The old one may still be ending: "5: Input/output error" and "37:
        // Operation already in progress" say so.
        thread::sleep(pause);
    }
    Err(["launchctl bootstrap failed", &why]
        .join(" ")
        .trim_end()
        .to_owned())
}

/// The error says why it may still run.
pub fn stop() -> std::result::Result<(), String> {
    stop_with(&mut |arguments| call("launchctl", arguments), PAUSE)
}

pub(super) fn stop_with(
    launchctl: Launchctl<'_>,
    pause: Duration,
) -> std::result::Result<(), String> {
    for domain in domains() {
        // An error means that it is not loaded there.
        launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    }
    for _ in 0..TRIES {
        let loaded = domains().into_iter().any(|domain| {
            let print = launchctl(&["print", &format!("{domain}/{LABEL}")]);
            print.is_some_and(|(found, _)| found)
        });
        if !loaded {
            return Ok(());
        }
        thread::sleep(pause);
    }
    Err("launchctl bootout did not end it".to_owned())
}
