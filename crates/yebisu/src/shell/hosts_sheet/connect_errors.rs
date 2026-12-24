//! U1: the texts of a Herdr 1 connect to a saved host (plan 3.3, C1.6),
//! for `terminal_view.rs`. A failure at a jump, a shared key and an unknown
//! route get their C1.6 text from the typed failure and the route's saved
//! targets; any other failure keeps today's text, followed by the last jump
//! the route went through. The Hosts sheet and the sidebar status show the
//! same `crate::Error`.
use crate::{
    Error,
    hosts::{key_refused, route_messages},
    setup::ScanStop,
    setup::Setup,
};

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

/// `stop`'s error: the C1.6 text for a route failure, else today's text
/// with " (through {last jump})" when the route has jumps. A refused key says
/// what to do about it on an iPad.
pub(crate) fn stop_error(stop: ScanStop, hops: &[String], target: &str) -> Error {
    match stop {
        ScanStop::Other(Error::Ssh(text)) => Error::Ssh(route_messages::through(
            &key_refused::explain(&text, target),
            hops,
        )),
        stop => stop.into_error(hops, target),
    }
}

#[cfg(test)]
#[path = "connect_errors_tests.rs"]
mod tests;
