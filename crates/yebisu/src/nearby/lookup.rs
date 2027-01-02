//! What a saved computer knows about other machines, asked for once by a tap:
//! its SSH config, its tailnet and the list of its Herdr. `lookup.py` reads
//! them there and sends only the lines that say where a machine is. The text
//! is parsed as untrusted, never logged and not kept.
use serde_json::Value;
use yebisu_parity::machines::{
    Blocked, Candidate, ConfigReport, SshTarget, known_to_herdr, read_pasted_config,
    read_ssh_config, read_tailscale_status,
};

use std::{sync::Arc, time::Duration};

pub(in crate::shell::hosts_sheet) const COMMAND: &str = concat!(
    "command -v python3 >/dev/null 2>&1 || exit 41\nexec python3 -I - <<'YEBISU_LOOKUP'\n",
    include_str!("lookup.py"),
    "\nYEBISU_LOOKUP\n",
);
/// `COMMAND`'s exit status without python3 (its `exit 41`).
const NO_PYTHON: i32 = 41;
const TIMEOUT: Duration = Duration::from_secs(12);
/// The client's own limit for a command's output.
const MAX_OUTPUT: u64 = 64 << 10;
/// Entries named in the line of what was left out.
const MAX_REFUSED: usize = 3;

/// Asks a host. The app asks over SSH; tests give their own answer.
pub(in crate::shell::hosts_sheet) type Run =
    Arc<dyn Fn(&str, &dyn Fn() -> bool) -> crate::Result<Vec<u8>> + Send + Sync>;

/// The lookup over the in-process SSH client, for a trusted saved host only.
pub(in crate::shell::hosts_sheet) fn ssh() -> Run {
    Arc::new(|host, cancelled| {
        let (exit, output) =
            crate::core::remote::run_ssh_command(host, COMMAND, TIMEOUT, MAX_OUTPUT, cancelled)
                .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        match exit.code() {
            Some(0) => Ok(output),
            Some(NO_PYTHON) => Err(crate::Error::Ssh("python3 is needed there".into())),
            _ => Err(crate::Error::Ssh("the lookup did not finish".into())),
        }
    })
}

/// Machines one source named, and what the sheet says about them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::shell::hosts_sheet) struct Found {
    pub(in crate::shell::hosts_sheet) candidates: Vec<Candidate>,
    /// Short lines: what was found, and what was left out and why.
    pub(in crate::shell::hosts_sheet) notes: Vec<String>,
    /// A host's answer was read; its first note counts the machines.
    pub(in crate::shell::hosts_sheet) read: bool,
}

/// The machines in a config a person pasted.
pub(in crate::shell::hosts_sheet) fn pasted(text: &str) -> Found {
    let report = match read_pasted_config(text) {
        Ok(report) => report,
        Err(error) => return failed(format!("Could not read the clipboard: {error}")),
    };
    if report.candidates.is_empty() && report.refused.is_empty() {
        return failed("The clipboard has no SSH config with Host entries.".into());
    }
    let mut found = Found::default();
    found.notes.push(format!(
        "Pasted SSH config: {}.",
        machines(report.candidates.len())
    ));
    found.take_config(report);
    found
}

/// The machines in the answer of the saved host `host`, called `name`.
pub(in crate::shell::hosts_sheet) fn answered(host: &str, name: &str, output: &[u8]) -> Found {
    let unreadable = || failed(format!("{name} gave an answer that cannot be read."));
    let Ok(report) = serde_json::from_slice::<Value>(output) else {
        return unreadable();
    };
    let Ok(computer) = SshTarget::parse(host) else {
        return unreadable();
    };
    let mut found = Found::default();
    if let Some(text) = report["config"].as_str() {
        let mut include = |argument: &str| {
            let mut files = report["includes"].as_array()?.iter();
            let files = files.find(|file| file[0] == argument)?[1].as_array()?;
            let texts = files.iter().map(|text| text.as_str().map(str::to_owned));
            texts.collect::<Option<Vec<_>>>()
        };
        match read_ssh_config(text, Some(&computer), &mut include) {
            Ok(config) => found.take_config(config),
            Err(error) => found.notes.push(format!("SSH config not read: {error}")),
        }
    }
    let known = report["machines"].as_array().into_iter().flatten();
    let known: Vec<String> = known.filter_map(Value::as_str).map(str::to_owned).collect();
    found
        .candidates
        .extend(known_to_herdr(&known, Some(&computer)));
    if report["tailscale"].is_object() {
        let status = report["tailscale"].to_string();
        match read_tailscale_status(status.as_bytes(), Some(&computer)) {
            Ok(tailnet) if tailnet.running => found.candidates.extend(tailnet.candidates),
            Ok(_) => found.notes.push(format!("Tailscale is off on {name}.")),
            Err(error) => found.notes.push(format!("Tailscale not read: {error}")),
        }
    }
    if report["cut"] == true {
        found
            .notes
            .push("The list was too long; some machines are missing.".into());
    }
    found.read = true;
    let count = machines(found.candidates.len());
    found.notes.insert(0, format!("Looked on {name}: {count}."));
    found
}

pub(in crate::shell::hosts_sheet) fn failed(note: String) -> Found {
    Found {
        notes: vec![note],
        ..Found::default()
    }
}

impl Found {
    fn take_config(&mut self, report: ConfigReport) {
        // Code hosting services are in most configs and are no machines.
        let refused = report.refused.iter();
        let refused: Vec<_> = refused.filter(|r| r.why != Blocked::CodeHost).collect();
        for entry in refused.iter().take(MAX_REFUSED) {
            let why = entry.why.text();
            self.notes.push(format!("Left out {}: {why}.", entry.name));
        }
        let more = refused.len().saturating_sub(MAX_REFUSED) + report.left_out;
        if more > 0 {
            self.notes.push(format!("Left out {more} more."));
        }
        if !report.unread_includes.is_empty() {
            let count = report.unread_includes.len();
            let files = if count == 1 { "file" } else { "files" };
            self.notes
                .push(format!("Did not read {count} included {files}."));
        }
        if report.skipped_matches > 0 {
            self.notes.push("Match rules were skipped.".into());
        }
        self.candidates.extend(report.candidates);
    }
}

fn machines(count: usize) -> String {
    match count {
        0 => "no machines".into(),
        1 => "1 machine".into(),
        _ => format!("{count} machines"),
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "lookup_tests.rs"]
mod tests;
