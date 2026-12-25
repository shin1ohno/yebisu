//! What the Changes view runs on the host, and how: one fixed, read-only
//! Python program (`changes.py`) over a connection of its own, as the forward
//! sheet's port scan runs its command. It never touches a terminal.
//!
//! The folder and the paths are host text. They reach the program as hex
//! arguments, so no shell ever reads them.
use super::Error;
use std::sync::Arc;

const PROGRAM: &str = include_str!("changes.py");
/// What the shell prints when the host has no Python.
pub(super) const NO_PYTHON: &[u8] = b"yebisu-changes-no-python";
/// The longest command sent, as for the settings file reader.
pub(super) const MAX_COMMAND: usize = 16_384;
/// The program stops by itself after 8 s and about 512 KiB; these are the
/// app's own bounds around it.
#[cfg(target_os = "ios")]
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);
#[cfg(target_os = "ios")]
const OUTPUT_LIMIT: u64 = 640 * 1024;

/// One file to show, as the listing named it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// The checkout's top folder on the host.
    pub(crate) top: Vec<u8>,
    pub(crate) path: Vec<u8>,
    /// Its name before a rename.
    pub(crate) old: Option<Vec<u8>>,
    pub(crate) untracked: bool,
}

/// The command that lists the changes in `folder`.
pub(crate) fn list_command(folder: &str) -> Result<String, Error> {
    command("list", &[folder.as_bytes()])
}

/// The command that prints one file's difference from the last commit.
pub(crate) fn diff_command(file: &Wanted) -> Result<String, Error> {
    let kind: &[u8] = if file.untracked { b"new" } else { b"" };
    let old = file.old.as_deref().unwrap_or_default();
    command("diff", &[&file.top, &file.path, old, kind])
}

fn command(mode: &str, values: &[&[u8]]) -> Result<String, Error> {
    let values = values
        .iter()
        .map(|value| {
            let hex: String = value.iter().map(|byte| format!("{byte:02x}")).collect();
            format!(" '{hex}'")
        })
        .collect::<String>();
    let missing = String::from_utf8_lossy(NO_PYTHON);
    let command = format!(
        "exec /bin/sh -c 'command -v python3 >/dev/null 2>&1 || {{ echo {missing}; exit 0; }}; exec python3 -I -S -B -c \"$0\" \"$@\"' '{PROGRAM}' {mode}{values}"
    );
    // As `core::remote` sends it, for any login shell.
    if crate::remote_sh::command(&command).len() > MAX_COMMAND {
        return Err(Error::PathTooLong);
    }
    Ok(command)
}

/// Runs a command on a host; the closure reports that nobody waits for the
/// answer any more. The app's runs it over SSH; tests inject their own.
pub(crate) type Run =
    Arc<dyn Fn(&str, &str, &dyn Fn() -> bool) -> Result<Vec<u8>, Error> + Send + Sync>;

/// The app's runner: the in-process SSH client with the host's saved route
/// and pinned keys.
pub(crate) fn ssh() -> Option<Run> {
    #[cfg(target_os = "ios")]
    {
        Some(Arc::new(|host, command, cancelled| {
            let (exit, output) = crate::core::remote::run_ssh_command(
                host,
                command,
                TIMEOUT,
                OUTPUT_LIMIT,
                cancelled,
            )
            .map_err(|error| Error::Ssh(super::text::line(&error.to_string())))?;
            if exit.success() {
                Ok(output)
            } else {
                Err(Error::Answer)
            }
        }))
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}
