//! The line to a host: one SSH exec channel that runs `yebisu-recorder serve`.
//! Tests give their own.
use std::{io, time::Duration};

/// How long one read waits, and so how soon a session sees that it must end.
pub(crate) const SLICE: Duration = Duration::from_millis(50);
/// A shell's exit code for a program that is not there; ours says the same.
const NOT_FOUND: u32 = 127;

/// Why a line ended or never came to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Broken {
    Unreachable,
    NotInstalled,
    Auth,
    Untrusted,
}

pub(crate) trait Connector: Send + Sync {
    /// Changes when the iPad's key or the pinned host keys do. A line made
    /// before a change must not go on.
    fn revisions(&self) -> Option<(u64, u64)>;
    /// The saved hosts as they are on the disk, or `None` when that cannot be
    /// read. Only this may lead to deleting a host's recordings.
    fn saved(&self) -> Option<Vec<String>>;
    /// Blocks on the network, the Keychain and the known hosts.
    fn connect(&self, target: &str) -> Result<Box<dyn Link>, Broken>;
}

pub(crate) trait Link: Send {
    /// Waits for at most [`SLICE`]; then the error is `WouldBlock` or
    /// `TimedOut`. 0 is the end.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Why the other side ended, after a read said so.
    fn broken(&mut self) -> Broken;
    /// Ends the line without waiting. [`Self::end`] follows.
    fn stop(&mut self);
    /// Waits until its local work is over.
    fn end(self: Box<Self>);
}

/// What the host runs. Its shell is not a login shell, so the usual places are
/// tried besides `PATH`.
#[cfg_attr(not(target_os = "ios"), allow(dead_code, reason = "the iPad's line"))]
pub(crate) fn command() -> String {
    let script = format!(
        "for path in \"$(command -v yebisu-recorder 2>/dev/null || true)\" \
         \"$HOME/.local/bin/yebisu-recorder\" \"$HOME/.cargo/bin/yebisu-recorder\" \
         \"/opt/homebrew/bin/yebisu-recorder\" \"/usr/local/bin/yebisu-recorder\"; do \
         if [ -n \"$path\" ] && [ -f \"$path\" ] && [ -x \"$path\" ]; then \
         exec \"$path\" serve; fi; done; exit {NOT_FOUND}"
    );
    // The script has no single quote.
    format!("/bin/sh -c '{script}'")
}

/// What an exit code of the remote command means here.
#[cfg_attr(not(target_os = "ios"), allow(dead_code, reason = "the iPad's line"))]
pub(crate) fn exited(code: Option<u32>) -> Broken {
    if code == Some(NOT_FOUND) {
        Broken::NotInstalled
    } else {
        Broken::Unreachable
    }
}

/// Builds other than for iOS connect with nothing.
#[cfg(not(target_os = "ios"))]
pub(crate) struct Unavailable;

#[cfg(not(target_os = "ios"))]
impl Connector for Unavailable {
    fn revisions(&self) -> Option<(u64, u64)> {
        None
    }

    fn saved(&self) -> Option<Vec<String>> {
        None
    }

    fn connect(&self, _: &str) -> Result<Box<dyn Link>, Broken> {
        Err(Broken::Unreachable)
    }
}

#[cfg(target_os = "ios")]
pub(crate) use ssh::Ssh;

#[cfg(target_os = "ios")]
mod ssh {
    use super::{Broken, Connector, Link, SLICE};
    use herdr_ssh::{Failure, Tunnel, TunnelExit};
    use sheprd_client::ssh::{Error as SshError, SshFailure};
    use std::{
        io::{self, Read as _, Write as _},
        os::unix::net::UnixStream,
        time::Duration,
    };

    /// How long the host may leave a request unread.
    const WRITE: Duration = Duration::from_secs(5);
    /// How long an ended line may take to say why.
    const EXIT: Duration = Duration::from_secs(2);

    /// The app's SSH, with the gate every connection passes.
    pub(crate) struct Ssh;

    impl Connector for Ssh {
        fn revisions(&self) -> Option<(u64, u64)> {
            crate::host_settings::authority::owner().revisions().ok()
        }

        fn saved(&self) -> Option<Vec<String>> {
            let store = crate::setup::store().ok()?;
            store.load_hosts().ok().map(|saved| saved.targets)
        }

        fn connect(&self, target: &str) -> Result<Box<dyn Link>, Broken> {
            crate::shell::hosts_sheet::connect_scan::check(target).map_err(
                |error| match error {
                    crate::Error::UntrustedHost => Broken::Untrusted,
                    _ => Broken::Unreachable,
                },
            )?;
            let (stream, tunnel) = sheprd_client::exec_ssh_stream(target, &super::command())
                .map_err(|error| match error {
                    sheprd_client::Error::Ssh(SshError::Refused(SshFailure::HostKey)) => {
                        Broken::Untrusted
                    }
                    sheprd_client::Error::Ssh(SshError::Refused(SshFailure::Auth)) => Broken::Auth,
                    _ => Broken::Unreachable,
                })?;
            let ready = stream
                .set_read_timeout(Some(SLICE))
                .and_then(|()| stream.set_write_timeout(Some(WRITE)));
            let line = Box::new(Line { stream, tunnel });
            if ready.is_err() {
                line.end();
                return Err(Broken::Unreachable);
            }
            Ok(line)
        }
    }

    struct Line {
        stream: UnixStream,
        tunnel: Tunnel,
    }

    impl Link for Line {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.stream.read(buffer)
        }

        fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.stream.write_all(bytes)
        }

        fn broken(&mut self) -> Broken {
            match self.tunnel.wait_exit(EXIT) {
                Some(TunnelExit::Remote { exit_status, .. }) => super::exited(exit_status),
                Some(TunnelExit::Ssh(Failure::Auth)) => Broken::Auth,
                Some(TunnelExit::Ssh(Failure::HostKeyChanged | Failure::HostKeyUnknown)) => {
                    Broken::Untrusted
                }
                Some(TunnelExit::Ssh(_) | TunnelExit::Jump { .. }) | None => Broken::Unreachable,
            }
        }

        fn stop(&mut self) {
            self.tunnel.stop();
        }

        fn end(self: Box<Self>) {
            drop(self.stream);
            crate::tunnel_end::end(&self.tunnel);
        }
    }
}
