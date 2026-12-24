//! The one way a script reaches a host. sshd hands a command to the login
//! shell, which may be nushell, fish or csh: none of them reads a POSIX
//! script, and each quotes in its own way. So the command is one program
//! with plain single-quoted words, and /bin/sh turns the last word back into
//! the script. That word holds no quote, backslash pair, newline or `!`,
//! which are what those shells read differently inside single quotes.

/// `script` as a command any login shell can start.
pub(crate) fn command(script: &str) -> String {
    let mut word = String::with_capacity(script.len() + script.len() / 4);
    for ch in script.chars() {
        match ch {
            '\\' => word.push_str(r"\0134"),
            '\'' => word.push_str(r"\0047"),
            '!' => word.push_str(r"\0041"),
            '\n' => word.push_str(r"\0012"),
            ch => word.push(ch),
        }
    }
    format!(r#"/bin/sh -c 'eval "$(printf %b "$1")"' sh '{word}'"#)
}

/// Runs `script` on `host` with the SDK's bounds. Blocks: call it off the UI
/// thread.
#[cfg(target_os = "ios")]
pub(crate) fn run(
    host: &str,
    script: &str,
    timeout: std::time::Duration,
    output_limit: u64,
    cancelled: impl Fn() -> bool,
) -> sheprd_client::Result<(std::process::ExitStatus, Vec<u8>)> {
    sheprd_client::run_ssh_command(host, &command(script), timeout, output_limit, cancelled)
}

#[cfg(test)]
#[path = "remote_sh_tests.rs"]
mod tests;
