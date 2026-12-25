//! The connection to a host's `yebisu-modhost attach`, over the in-process SSH
//! client: the same device key, route table and pinned host keys as every other
//! connection of yebisu. All of it blocks and runs on the link's own threads.
use super::command;
use herdr_ssh::{Failure, JumpFailure, TunnelExit};
use yebisu_scene_client::Fault;

/// Why the tunnel ended, for the person. `None` where it says no more than the
/// end of the stream did.
pub(crate) fn fault_of(exit: &TunnelExit) -> Option<Fault> {
    match exit {
        TunnelExit::Remote {
            exit_status: Some(command::NOT_FOUND),
            ..
        } => Some(Fault::NotInstalled),
        TunnelExit::Remote {
            exit_status: None | Some(0),
            ..
        } => None,
        TunnelExit::Remote { stderr_tail, .. } if is_another_version(stderr_tail) => {
            Some(Fault::Version)
        }
        TunnelExit::Remote { .. } => Some(Fault::Other {
            text: "yebisu-modhost ended with an error on this host.",
            retry: true,
        }),
        TunnelExit::Ssh(failure) => fault_of_ssh(*failure),
        TunnelExit::Jump {
            failure: JumpFailure::Session(failure),
            ..
        } => fault_of_ssh(*failure),
        TunnelExit::Jump { failure, .. } => Some(Fault::Other {
            text: match failure {
                JumpFailure::Prohibited => "The jump host does not allow the connection.",
                _ => "The jump host did not reach the host.",
            },
            retry: *failure != JumpFailure::Prohibited,
        }),
    }
}

/// Whether the program's last words are that it does not speak the protocol it
/// was asked for. They decide only which sentence of yebisu is shown.
fn is_another_version(stderr: &[u8]) -> bool {
    let words = String::from_utf8_lossy(stderr);
    words.contains("speak") && words.contains("protocol")
}

fn fault_of_ssh(failure: Failure) -> Option<Fault> {
    match failure {
        Failure::Auth => Some(Fault::Refused),
        Failure::HostKeyChanged | Failure::HostKeyUnknown => Some(Fault::Untrusted),
        Failure::Timeout | Failure::Unreachable => Some(Fault::Unreachable),
        Failure::Protocol => Some(Fault::Lost),
        // yebisu ended it.
        Failure::Cancelled => None,
    }
}

/// Why the check before a connection refused, for the person.
pub(crate) fn fault_of_check(error: &crate::Error) -> Fault {
    match error {
        crate::Error::UntrustedHost => Fault::Untrusted,
        crate::Error::Ssh(_) | crate::Error::RouteFailed { .. } => Fault::Unreachable,
        _ => Fault::Other {
            text: "yebisu could not read the saved host.",
            retry: false,
        },
    }
}

#[cfg(target_os = "ios")]
mod ssh {
    use super::{command, fault_of, fault_of_check};
    use crate::{remote_scene::Dial, tunnel_end};
    use std::time::Duration;
    use yebisu_scene_client::{Fault, Halves};

    /// The exit of the remote command follows the end of the stream.
    const EXIT: Duration = Duration::from_millis(1500);

    /// Dials `target`, a saved host, every time it is called.
    pub(crate) fn dial(target: String) -> Dial {
        Box::new(move || {
            crate::shell::hosts_sheet::connect_scan::check(&target)
                .map_err(|error| fault_of_check(&error))?;
            let (stream, tunnel) = sheprd_client::exec_ssh_stream(&target, &command::attach())
                .map_err(|error| {
                    // Fixed classes only: the text may name the host.
                    tracing::warn!(kind = ?error.kind(), "remote window not dialled");
                    Fault::Unreachable
                })?;
            Halves::from_stream(stream, move || {
                let exit = tunnel.wait_exit(EXIT);
                let ended = tunnel_end::end(&tunnel);
                tracing::info!(?ended, "remote window tunnel ended");
                exit.as_ref().and_then(fault_of)
            })
            .map_err(|_| Fault::Lost)
        })
    }
}
#[cfg(target_os = "ios")]
pub(crate) use ssh::dial;

#[cfg(test)]
#[path = "dial_tests.rs"]
mod tests;
