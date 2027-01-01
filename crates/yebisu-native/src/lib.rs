//! The photo picker, dictation and keyboards of the compose sheet, and copied
//! files.
//!
//! This crate has no GPUI and decides nothing: it shows Apple's picker and
//! runs Apple's recognizer, and hands bytes and words over through bounded
//! mailboxes. The app reads them on its timer. Every UIKit or Speech callback
//! only fills a mailbox. On other systems the crate is empty but for its
//! errors, so that the host tests build without it.
#[cfg(target_os = "ios")]
mod bindings;
#[cfg(target_os = "ios")]
pub mod copied;
mod error;
#[cfg(target_os = "ios")]
pub mod keyboard;
#[cfg(target_os = "ios")]
pub mod photos;
#[cfg(target_os = "ios")]
pub mod speech;

pub use error::{Error, Result};
