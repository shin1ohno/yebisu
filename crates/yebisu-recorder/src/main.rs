//! `yebisu-recorder`: see docs/night-replay.md.

#[cfg(target_os = "ios")]
fn main() {}

#[cfg(not(target_os = "ios"))]
fn main() {}
