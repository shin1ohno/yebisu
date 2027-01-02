//! herdr-core ("Herdr 2"): JSON-RPC lines, and binary frames for a terminal's
//! screen and for typing. Its protocol is `schema/README.md` of
//! github.com/herdrdev/herdr-core.

pub mod attach;
pub(super) mod endpoint;
pub(super) mod follow;
mod frame;
pub mod link;
pub mod wire;
