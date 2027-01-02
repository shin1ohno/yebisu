//! U1: the texts of a Herdr 1 connect to a saved host (plan 3.3, C1.6),
//! for `terminal_view.rs`. A failure at a jump, a shared key and an unknown
//! route get their C1.6 text from the typed failure and the route's saved
//! targets; any other failure keeps today's text, followed by the last jump
//! the route went through. The Hosts sheet and the sidebar status show the
//! same `crate::Error`.
use crate::{
    Error,
    hosts::{key_refused, reach, route_messages},
    setup::ScanStop,
    setup::Setup,
};

use sheprd_client::ssh::SshFailure;

/// `target`'s jumps as saved, first contacted first; empty for a direct
/// host or a route that does not resolve. Read before the connect starts.
pub(crate) fn saved_chain(setup: &Setup, target: &str) -> Vec<String> {
    let saved = super::options_summary::saved_hosts(setup);
    crate::hosts::routes::chain(&saved, target).unwrap_or_default()
}

/// The error a failed scan or connect of `target` through `hops` shows.
pub(crate) fn connect_error(error: sheprd_client::Error, hops: &[String], target: &str) -> Error {
    #[cfg(target_os = "ios")]
    let stop = ScanStop::from(error);
    // The SDK's route errors exist only on iOS; elsewhere every failure is
    // the destination's.
    #[cfg(not(target_os = "ios"))]
    let stop = ScanStop::Other(Error::Ssh(error.to_string()));
    stop_error(stop, hops, target)
}

/// `target`'s jumps as `saved_chain` gives them, read from the file for a
/// background worker's failure text; none when it cannot be read.
#[cfg(target_os = "ios")]
pub(crate) fn stored_chain(target: &str) -> Vec<String> {
    crate::setup::store()
        .and_then(|store| store.load_hosts())
        .ok()
        .and_then(|saved| crate::hosts::routes::chain(&saved, target).ok())
        .unwrap_or_default()
}

/// The error a Herdr 2 dial's own SSH failure shows, from its typed class.
pub(crate) fn tunnel_error(error: herdr_ssh::Error, hops: &[String], target: &str) -> Error {
    use herdr_ssh::{Error as Ssh, Failure};
    let stop = match error {
        Ssh::Jump { leg, failure } => ScanStop::Jump { leg, failure },
        Ssh::Failure(Failure::HostKeyChanged | Failure::HostKeyUnknown) => {
            ScanStop::Other(Error::UntrustedHost)
        }
        other => ScanStop::Other(Error::Ssh(other.to_string())),
    };
    stop_error(stop, hops, target)
}

/// `stop`'s error: the C1.6 text for a route failure, else today's text
/// with " (through {last jump})" when the route has jumps, or with what to
/// check when a direct host did not answer.
pub(crate) fn stop_error(stop: ScanStop, hops: &[String], target: &str) -> Error {
    match stop {
        ScanStop::Other(Error::Ssh(text)) => Error::Ssh(told(&text, hops, target)),
        stop => stop.into_error(hops, target),
    }
}

/// A scan's own failure for the Add host notice.
pub(super) fn scan_text(failure: SshFailure, hops: &[String], target: &str) -> String {
    told(&reach::scan_failure(failure), hops, target)
}

/// The destination's failure `text`: a direct one says what to check, a
/// routed one names the last jump.
fn told(text: &str, hops: &[String], target: &str) -> String {
    let text = &key_refused::explain(text, target);
    if hops.is_empty() {
        reach::explain(text, target)
    } else {
        route_messages::through(text, hops)
    }
}

#[cfg(test)]
#[path = "connect_errors_tests.rs"]
mod tests;
