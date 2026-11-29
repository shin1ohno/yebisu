//! Ending a tunnel with the SDK's teardown receipt, never by dropping it alone.
//!
//! The receipt shows that the tunnel's LOCAL SSH work ended (session task
//! joined, stdin forwarder ended, signing closures done, key and pins
//! dropped). It says nothing about the remote program: that is observed by the
//! receiving side (docs/p15-readonly-model/README.md, receiving proof).
use herdr_ssh::{Teardown, Tunnel};
use std::time::Duration;

/// The SDK's own bounds are 5 s for the session and 5 s for signing closures.
pub(crate) const WAIT: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The receipt names this very tunnel.
    Complete,
    /// No receipt in time, or one that does not name this tunnel.
    Unproven,
}

/// Stops `tunnel`, then waits for its receipt. Blocks: never call it on the UI
/// thread.
pub(crate) fn end(tunnel: &Tunnel) -> Ended {
    end_within(tunnel, WAIT)
}

pub(crate) fn end_within(tunnel: &Tunnel, wait: Duration) -> Ended {
    tunnel.stop();
    match tunnel.wait_teardown(wait) {
        Some(Teardown::Complete(receipt)) if receipt.tunnel() == tunnel.id() => Ended::Complete,
        Some(Teardown::Complete(_) | Teardown::Unproven) | None => Ended::Unproven,
    }
}
