//! The one place that runs a script on a host over SSH, once or as a stream, wrapped so that any
//! login shell can start it (`remote_sh.rs`). The demo herd's host is refused
//! here, so nothing that asks a host something, now or later, can reach for
//! the network while the demo is open.
use std::time::Duration;

/// The demo's host is no computer: nothing is ever sent to it.
pub(crate) fn refuse_demo(host: &str) -> sheprd_client::Result<()> {
    if crate::shell::demo::is(host) {
        return Err(sheprd_client::ssh::Error::InvalidTarget.into());
    }
    Ok(())
}

/// Runs `script` with `run_ssh_command` of the SSH client on a real host, for
/// its bounds. Blocks: call it from a worker only.
pub(crate) fn run_ssh_command(
    host: &str,
    script: &str,
    timeout: Duration,
    output_limit: u64,
    cancelled: impl Fn() -> bool,
) -> sheprd_client::Result<(std::process::ExitStatus, Vec<u8>)> {
    refuse_demo(host)?;
    #[cfg(target_os = "ios")]
    {
        let command = crate::remote_sh::command(script);
        sheprd_client::run_ssh_command(host, &command, timeout, output_limit, cancelled)
    }
    // Host tests never reach a network.
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (script, timeout, output_limit, cancelled);
        Err(sheprd_client::ssh::Error::Timeout.into())
    }
}

/// A script's standard streams on a host, and the connection that carries
/// them.
#[cfg(all(target_os = "ios", not(test)))]
pub(super) struct Opened {
    stream: std::os::unix::net::UnixStream,
    tunnel: herdr_ssh::Tunnel,
}

/// Starts `script` on a real host, whose key must be trusted, for a caller
/// that reads as it prints. A read or write that has to wait ends soon. Blocks
/// on the Keychain: call it from a worker only.
#[cfg(all(target_os = "ios", not(test)))]
pub(super) fn open(host: &str, script: &str) -> crate::Result<Opened> {
    let ssh = |error: sheprd_client::Error| crate::Error::Ssh(error.to_string());
    refuse_demo(host).map_err(ssh)?;
    let command = crate::remote_sh::command(script);
    let (stream, tunnel) = sheprd_client::exec_ssh_stream(host, &command).map_err(ssh)?;
    let opened = Opened { stream, tunnel };
    let read = Some(Duration::from_millis(100));
    opened.stream.set_read_timeout(read)?;
    opened
        .stream
        .set_write_timeout(Some(Duration::from_secs(1)))?;
    Ok(opened)
}

#[cfg(all(target_os = "ios", not(test)))]
impl std::io::Read for Opened {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.stream.read(bytes)
    }
}

#[cfg(all(target_os = "ios", not(test)))]
impl std::io::Write for Opened {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// Waits, within the SDK's bounds, for the connection to end.
#[cfg(all(target_os = "ios", not(test)))]
impl Drop for Opened {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        let _ = crate::tunnel_end::end(&self.tunnel);
    }
}
