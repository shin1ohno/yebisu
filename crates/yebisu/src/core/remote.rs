//! The one place that runs a command on a host over SSH. The demo herd's host
//! is refused here, so nothing that asks a host something, now or later, can
//! reach for the network while the demo is open.
use std::time::Duration;

/// `run_ssh_command` of the SSH client for a real host. Blocks: call it from a
/// worker only.
pub(crate) fn run_ssh_command(
    host: &str,
    command: &str,
    timeout: Duration,
    output_limit: u64,
    cancelled: impl Fn() -> bool,
) -> sheprd_client::Result<(std::process::ExitStatus, Vec<u8>)> {
    if crate::shell::demo::is(host) {
        return Err(sheprd_client::ssh::Error::InvalidTarget.into());
    }
    #[cfg(target_os = "ios")]
    {
        sheprd_client::run_ssh_command(host, command, timeout, output_limit, cancelled)
    }
    // Host tests never reach a network.
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (command, timeout, output_limit, cancelled);
        Err(sheprd_client::ssh::Error::Timeout.into())
    }
}
