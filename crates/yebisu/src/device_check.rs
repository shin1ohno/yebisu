//! The guided device session inside the app (docs/device-session.md).
//!
//! Compiled with the `device-check` feature and in host tests only. The rest of
//! the app touches it through two things: `check_tap!`, which records an event,
//! and the hooks that ask [`practice`] for a host before dialing a real one.
pub(crate) mod practice;
pub(crate) mod recorder;
pub(crate) mod tap;
