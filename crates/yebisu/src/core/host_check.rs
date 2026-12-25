//! Whether a host has Herdr 2, for the New space chooser. It looks for the
//! program only: running it could start a core. The places are those the
//! connection starts it from (`remote_core.rs`).
#[cfg(any(target_os = "ios", test))]
use super::remote_core;
#[cfg(target_os = "ios")]
use super::remote_env;
use crate::{Error, Result, host_text::excerpt};

/// What the check's exit code and output say: installed or not, or why it
/// could not tell. A login shell may print before the answer.
pub(super) fn outcome(code: Option<i32>, output: &[u8]) -> Result<bool> {
    if code == Some(0) {
        return Ok(output.ends_with(b"installed\0"));
    }
    Err(refused(code, output))
}

/// The error of a check that ended with `code`: the host did not run it, which
/// says nothing about what is installed.
pub(crate) fn refused(code: Option<i32>, output: &[u8]) -> Error {
    let code = code.map_or_else(|| "a signal".into(), |code| format!("exit {code}"));
    Error::HerdrCheck(match excerpt(output) {
        said if said.is_empty() => code,
        said => format!("{code}: {said}"),
    })
}

/// Whether `host` has Herdr 2. Blocks: call it off the UI thread.
#[cfg(target_os = "ios")]
pub(crate) fn installed(host: &str) -> Result<bool> {
    check(host, &remote_core::installed_script())
}

/// `remote_core::installed_script` for Herdr 1, in the places its bridge looks in most.
pub(crate) const HERDR1_CHECK: &str = r#"mise=${MISE_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/mise}
for bin in "$(command -v herdr 2>/dev/null || true)" "$HOME/.local/bin/herdr" /opt/homebrew/bin/herdr /usr/local/bin/herdr /home/linuxbrew/.linuxbrew/bin/herdr "$HOME/.nix-profile/bin/herdr" /run/current-system/sw/bin/herdr "$mise"/installs/*herdr*/latest/bin/herdr "$mise"/installs/*herdr*/latest/herdr; do
    [ -n "$bin" ] && [ -f "$bin" ] && [ -x "$bin" ] || continue
    printf 'installed\000'
    exit 0
done
"#;

/// The Herdr programs that are on a host, whether or not they answer.
#[cfg(any(target_os = "ios", test))]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) herdr1: bool,
    pub(crate) herdr2: bool,
}

/// What is installed on `host`. Blocks: call it off the UI thread.
#[cfg(target_os = "ios")]
pub(crate) fn found(host: &str) -> Result<Found> {
    found_by(installed(host), || check(host, HERDR1_CHECK))
}

/// The same from the check for Herdr 2 and the one for Herdr 1, which runs
/// only when it is needed.
#[cfg(any(target_os = "ios", test))]
fn found_by(herdr2: Result<bool>, herdr1: impl FnOnce() -> Result<bool>) -> Result<Found> {
    let herdr2 = herdr2?;
    Ok(Found {
        // Herdr 2 opens without it, so its failure hides no Herdr 2.
        herdr1: !herdr2 && herdr1()?,
        herdr2,
    })
}

#[cfg(target_os = "ios")]
fn check(host: &str, script: &str) -> Result<bool> {
    use crate::shell::hosts_sheet::{connect_error, stored_chain};
    let timeout = remote_env::with_shell(std::time::Duration::from_secs(3));
    let (exit, output) = super::remote::run_ssh_command(host, script, timeout, 16_384, || false)
        .map_err(|error| connect_error(error, &stored_chain(host), host))?;
    outcome(exit.code(), &output)
}

#[cfg(test)]
#[path = "host_check_tests.rs"]
mod tests;
