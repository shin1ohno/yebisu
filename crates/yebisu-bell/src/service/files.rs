//! The service definitions as text: a systemd user unit and a launch agent.
//! Pure, so both are tested on every host. Adapted from the pinned fork's
//! remote control (see PROVENANCE.tsv).

use super::{LABEL, Plan};
use crate::{Error, Result};
use std::path::Path;

/// File descriptors. launchd's own limit is 256. The program raises its limit
/// itself, too, for services that were installed before.
const DESCRIPTORS: u32 = 4_096;
/// What the program prints under launchd, beside its state.
const LOG: &str = "serve.log";

/// A service file holds text, so a path that is no text, or that holds a line
/// break, is refused rather than changed.
fn text(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|text| is_one_line(text))
        .ok_or(Error::Unsupported(
            "a service needs paths of plain text on one line",
        ))
}

fn is_one_line(text: &str) -> bool {
    !text.contains(['\n', '\r', '\0'])
}

fn variables(plan: &Plan) -> impl Iterator<Item = (&str, &str)> {
    plan.variables
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .filter(|(_, value)| is_one_line(value))
}

/// One word of a systemd line: quoted, with backslashes and quotes escaped, and
/// `%` doubled so that it is no specifier.
fn quoted(word: &str) -> String {
    let mut quoted = String::with_capacity(word.len() + 2);
    quoted.push('"');
    for character in word.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '%' => quoted.push_str("%%"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// A systemd user unit. It restarts only after a failure, so a stopped program
/// stays stopped.
pub fn systemd_unit(plan: &Plan) -> Result<String> {
    // `$` is a variable in a command line, but not in `Environment=`.
    let program = quoted(text(&plan.program)?).replace('$', "$$");
    let environment: String = variables(plan)
        .map(|(name, value)| format!("Environment={}\n", quoted(&format!("{name}={value}"))))
        .collect();
    Ok(format!(
        "[Unit]\n\
         Description=yebisu-bell: agents' questions on the owner's devices\n\
         \n\
         [Service]\n\
         ExecStart={program} serve\n\
         {environment}\
         Restart=on-failure\n\
         RestartSec=5\n\
         TimeoutStopSec=15\n\
         LimitNOFILE={DESCRIPTORS}\n\
         UMask=0077\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    ))
}

/// Escapes text for the content of an XML element.
fn xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// A macOS launch agent, started at login and after a crash, and left alone
/// after a clean end. `Interactive` keeps launchd from slowing it down: it has
/// to notice a question within seconds, also while the machine is busy.
pub fn launch_agent(plan: &Plan) -> Result<String> {
    let program = xml(text(&plan.program)?);
    let log = xml(text(&plan.state.join(LOG))?);
    let variables: String = variables(plan)
        .map(|(name, value)| {
            let (name, value) = (xml(name), xml(value));
            format!("\t\t<key>{name}</key>\n\t\t<string>{value}</string>\n")
        })
        .collect();
    let environment = if variables.is_empty() {
        String::new()
    } else {
        format!("\t<key>EnvironmentVariables</key>\n\t<dict>\n{variables}\t</dict>\n")
    };
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{program}</string>\n\
         \t\t<string>serve</string>\n\
         \t</array>\n\
         {environment}\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<dict>\n\
         \t\t<key>SuccessfulExit</key>\n\
         \t\t<false/>\n\
         \t</dict>\n\
         \t<key>ProcessType</key>\n\
         \t<string>Interactive</string>\n\
         \t<key>ExitTimeOut</key>\n\
         \t<integer>15</integer>\n\
         \t<key>SoftResourceLimits</key>\n\
         \t<dict>\n\
         \t\t<key>NumberOfFiles</key>\n\
         \t\t<integer>{DESCRIPTORS}</integer>\n\
         \t</dict>\n\
         \t<key>Umask</key>\n\
         \t<integer>63</integer>\n\
         \t<key>StandardOutPath</key>\n\
         \t<string>{log}</string>\n\
         \t<key>StandardErrorPath</key>\n\
         \t<string>{log}</string>\n\
         </dict>\n\
         </plist>\n"
    ))
}
