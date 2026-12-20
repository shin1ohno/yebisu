//! EternalTerminal (ET) 7.1.1 client layers for yebisu, free of GPUI and iOS.
//! The contract and the trust design are in docs/et-transport.md.
//!
//! Bottom up:
//! - [`secret`]: the passkey and the client id, in memory only;
//! - [`wire`]: frame lengths and the serialized packet, for untrusted bytes;
//! - [`proto`]: ET's messages and the packets this client sends and accepts;
//! - [`crypto`]: per-direction XSalsa20-Poly1305 and the handshake proofs.

pub mod crypto;
mod error;
pub mod proto;
pub mod secret;
pub mod wire;

pub use error::{Error, Result};
