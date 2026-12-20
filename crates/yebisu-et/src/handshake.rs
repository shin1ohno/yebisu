//! The challenge handshake of EternalTerminal 7.1.1 from the client's side,
//! as ET:src/base/ClientConnection.cpp:140-208 runs it, without IO: each step
//! turns etserver's message body into this client's next frame or a verdict.
//!
//! 1. The client sends a ConnectRequest that asks for a challenge.
//! 2. etserver answers a known client with a 32-byte authChallenge
//!    (ET:src/base/ServerConnection.cpp:262-267). An unknown client, a wrong
//!    version or a server in its restart grace window gets a final answer
//!    without a challenge or a proof instead (:64-81, :135-153).
//! 3. The client proves the passkey over the challenge (ConnectAuth).
//! 4. etserver's final answer carries the status and the reset decision with
//!    its proof (:154-238), which the client verifies before it uses either.
//!
//! This client never resets and never reattaches a saved session, so it takes
//! exactly one outcome per attempt: NEW_CLIENT for the first connection and
//! RETURNING_CLIENT for a reconnection, both without `resetRequired`. Every
//! other answer is an error and nothing is encrypted after it (T5, T16).

use prost::Message;

use crate::crypto::{CHALLENGE_LEN, Prover, ResetDecision};
use crate::proto::{ConnectAuth, ConnectRequest, ConnectResponse, ConnectStatus};
use crate::secret::ClientId;
use crate::wire::{Limit, frame_message};
use crate::{Error, Result};

/// Which connection of a session a handshake opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    /// The session's first connection: only NEW_CLIENT starts it.
    First,
    /// A later connection: only RETURNING_CLIENT resumes the session.
    Reconnect,
}

impl Attempt {
    /// The only status this attempt accepts.
    pub const fn expected(self) -> ConnectStatus {
        match self {
            Self::First => ConnectStatus::NewClient,
            Self::Reconnect => ConnectStatus::ReturningClient,
        }
    }
}

/// The framed ConnectRequest (ET:src/base/ClientConnection.cpp:141-147).
pub fn request(client_id: &ClientId) -> Result<Vec<u8>> {
    frame_message(
        &ConnectRequest::new(client_id).encode_to_vec(),
        Limit::Handshake,
    )
}

/// The auth challenge in etserver's first answer. An answer without one is
/// refused: a final status carries no proof, so it is either a refusal or a
/// server that skipped the challenge (ET:docs/protocol.md:99-101).
pub fn challenge(body: &[u8]) -> Result<[u8; CHALLENGE_LEN]> {
    let response = ConnectResponse::decode(body)?;
    let Some(challenge) = response.auth_challenge else {
        return Err(unproven(response.status));
    };
    <[u8; CHALLENGE_LEN]>::try_from(challenge.as_slice())
        .map_err(|_| Error::ChallengeLength(challenge.len()))
}

/// The framed ConnectAuth that proves the passkey over `challenge`
/// (ET:src/base/ClientConnection.cpp:186-191).
pub fn auth(
    prover: &Prover,
    client_id: &ClientId,
    challenge: &[u8; CHALLENGE_LEN],
) -> Result<Vec<u8>> {
    let proof = prover.connection_proof(client_id, challenge)?;
    let auth = ConnectAuth {
        proof: Some(proof.to_vec()),
    };
    frame_message(&auth.encode_to_vec(), Limit::Handshake)
}

/// Checks etserver's final answer: its proof first, in constant time, then
/// that the proven decision is the one `attempt` can use
/// (ET:src/base/ClientConnection.cpp:193-207).
pub fn finish(
    prover: &Prover,
    client_id: &ClientId,
    challenge: &[u8; CHALLENGE_LEN],
    attempt: Attempt,
    body: &[u8],
) -> Result<()> {
    let response = ConnectResponse::decode(body)?;
    let status = match response.status {
        Some(value) => ConnectStatus::from_wire(value)?,
        None => {
            return Err(Error::MissingField {
                message: "ConnectResponse",
                field: "status",
            });
        }
    };
    if !matches!(
        status,
        ConnectStatus::NewClient | ConnectStatus::ReturningClient
    ) {
        return Err(unproven(Some(status.wire())));
    }
    let reset_required = response.reset_required.unwrap_or(false);
    let reset_salt = response.reset_salt.unwrap_or_default();
    let proof = response.reset_proof.ok_or(Error::ResetProof)?;
    let decision = ResetDecision {
        status,
        reset_required,
        reset_salt: &reset_salt,
    };
    prover.verify_reset_decision(client_id, challenge, &decision, &proof)?;
    if status != attempt.expected() || reset_required {
        return Err(Error::UnexpectedStatus {
            status,
            reset_required,
        });
    }
    Ok(())
}

/// The error for an answer that carries neither a challenge nor a proof.
fn unproven(status: Option<i32>) -> Error {
    let Some(value) = status else {
        return Error::MissingChallenge;
    };
    match ConnectStatus::from_wire(value) {
        Ok(ConnectStatus::RetryLater) => Error::RetryLater,
        Ok(status @ (ConnectStatus::InvalidKey | ConnectStatus::MismatchedProtocol)) => {
            Error::Refused(status)
        }
        Ok(ConnectStatus::NewClient | ConnectStatus::ReturningClient) => Error::MissingChallenge,
        Err(error) => error,
    }
}
