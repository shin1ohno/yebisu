//! EternalTerminal (ET) 7.1.1 client layers for yebisu, free of GPUI and iOS.
//! The contract and the trust design are in docs/et-transport.md.
//!
//! Bottom up:
//! - [`secret`]: the passkey and the client id, in memory only;
//! - [`wire`]: frame lengths and the serialized packet, for untrusted bytes;
//! - [`proto`]: ET's messages and the packets this client sends and accepts;
//! - [`crypto`]: per-direction XSalsa20-Poly1305 and the handshake proofs;
//! - [`handshake`]: the challenge handshake, one verdict per message;
//! - [`backed`]: sequence and catchup recovery, with this client's bounds;
//! - [`keepalive`]: the liveness clock;
//! - [`session`]: one session without IO, with the clock passed in;
//! - `wake`, `bell`: what the stream's worker and its reader wait on;
//! - [`stream`]: `EtStream` for Herdr 2's `Core::over`, and its worker;
//! - [`bootstrap`]: the start-up over an SSH exec channel.

pub mod backed;
mod bell;
pub mod bootstrap;
pub mod crypto;
mod error;
pub mod handshake;
pub mod keepalive;
pub mod proto;
pub mod secret;
pub mod session;
pub mod stream;
mod wake;
pub mod wire;

pub use error::{Error, Result};
