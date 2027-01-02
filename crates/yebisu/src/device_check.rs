//! The guided device session inside the app (docs/device-session.md).
//!
//! Compiled with the `device-check` feature and in host tests only. The rest of
//! the app touches it through three things: `check_tap!`, which records an
//! event, the hooks that ask [`practice`] for a host before dialing a real one,
//! and in `app.rs` the field, launch, poll and draw of the session itself
//! ([`runner`], [`view`]).
mod acts;
mod acts_fill;
mod acts_run;
mod auto;
#[cfg(target_os = "ios")]
mod auto_native;
#[cfg(test)]
mod bench_tests;
#[cfg(test)]
mod catalog_tests;
pub(crate) mod guard;
#[cfg(test)]
mod hand_tests;
pub(crate) mod practice;
mod prepared;
pub(crate) mod recorder;
pub(crate) mod runner;
mod runner_catalog;
mod runner_step;
mod store;
pub(crate) mod tap;
pub(crate) mod view;
mod view_model;
mod view_words;
