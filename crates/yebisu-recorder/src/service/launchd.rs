//! macOS: a LaunchAgent of the user.

use super::{Places, call};
use crate::{Error, Result};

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

pub fn start(places: &Places) -> Result<()> {
    stop(places);
    let unit = places.unit.display().to_string();
    let mut why = String::new();
    for domain in domains() {
        match call("launchctl", &["bootstrap", &domain, &unit]) {
            Some((true, _)) => return Ok(()),
            Some((false, said)) => why = said,
            None => return Err(Error::refused("launchctl is not there")),
        }
    }
    Err(Error::refused(format!("launchctl bootstrap failed: {why}")))
}

/// Errors only mean that it was not running.
pub fn stop(_: &Places) {
    for domain in domains() {
        call("launchctl", &["bootout", &format!("{domain}/{LABEL}")]);
    }
}
