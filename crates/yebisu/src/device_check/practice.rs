//! Hosts inside the app that the session types into: a Herdr 1 and a Herdr 2
//! server end on a socket pair, behind the same client crates as a real host.
//!
//! A practice host has a reserved address, so every path of the app (the host
//! list, reconnect, host switch, launch restore) treats it as a saved host and
//! only the last step, the dial, ends here.

/// The reserved domain; `.invalid` never resolves (RFC 2606).
const DOMAIN: &str = "@practice.invalid";

/// The practice host behind an address, or `None` for a real one.
pub(crate) fn name(address: &str) -> Option<&str> {
    address.strip_suffix(DOMAIN)
}

/// The address the app saves and shows for the practice host `name`.
pub(crate) fn address(name: &str) -> String {
    format!("{name}{DOMAIN}")
}
