//! The app's side of the EternalTerminal (ET) transport for Herdr 2
//! (docs/et-transport.md, units E2a and E3). SSH stays the default: a host
//! dials ET only when its owner chose ET for it, its ET destination (for a
//! host set to no limit without one, the address SSH connects to) resolves
//! to an address its limit allows (inside the tailnet's 100.64.0.0/10 by
//! default, and for a host set to no limit any IPv4 address except
//! 0.0.0.0/8, loopback, link-local, multicast and reserved), the host has no
//! jump, and the server side has not cut its ET link too often. Any other
//! case, and any failure to start ET, dials SSH with host-key pinning as
//! before.
//!
//! The ET client is the `yebisu-et` crate, reached only through
//! [`seam::Start`]. This module decides, keeps the per-host setting, and
//! holds what a link carried by ET needs after its dial: the control that
//! asks it whether it lives and ends its session ([`registry`]). A link
//! carried by ET outlives a Background ([`park`]).
pub(crate) mod client;
pub(crate) mod destination;
pub(crate) mod park;
pub(crate) mod pinning;
pub(crate) mod registry;
pub(crate) mod seam;
pub(crate) mod select;
pub(crate) mod settings;
pub(crate) mod transport;

// Host tests: the mutants (`hosts/mutants.rs`) are their negative controls.
#[cfg(all(test, not(target_os = "ios")))]
mod client_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod destination_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod park_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod pinning_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod refusal_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod registry_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod revocation_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod select_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod settings_tests;
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod test_support;
#[cfg(all(test, not(target_os = "ios")))]
mod transport_tests;
