//! The challenge handshake: each hostile answer of the plan (no challenge, a
//! wrong resetProof, NEW_CLIENT or resetRequired on a reconnection, a replayed
//! challenge) is refused, first step by step and then in a session.

#[path = "support/fake_server.rs"]
mod fake_server;

use fake_server::{Answer, CLIENT_ID, Link, PASSKEY, connection_proof, reset_proof};
use prost::Message;
use yebisu_et::Error;
use yebisu_et::crypto::{CHALLENGE_LEN, Endpoint, Prover, Role, SALT_LEN};
use yebisu_et::handshake::{self, Attempt};
use yebisu_et::proto::{ConnectAuth, ConnectRequest, ConnectResponse, ConnectStatus};
use yebisu_et::secret::{ClientId, Passkey};
use yebisu_et::session::Status;
use yebisu_et::wire::{Limit, Split, split_message};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CHALLENGE: [u8; CHALLENGE_LEN] = [0x5a; CHALLENGE_LEN];

fn prover() -> Result<Prover, Error> {
    Ok(Endpoint::new(Passkey::from_ascii(PASSKEY)?, Role::Client)?.prover)
}

fn client_id() -> Result<ClientId, Error> {
    ClientId::from_ascii(CLIENT_ID)
}

fn body(frame: &[u8]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    match split_message(frame, Limit::Handshake)? {
        Split::Frame { body, used } if used == frame.len() => Ok(body.to_vec()),
        _ => Err("not one whole frame".into()),
    }
}

/// A final answer with `status`, `reset_required` and its proof.
fn final_answer(status: ConnectStatus, reset_required: bool) -> Result<Vec<u8>, Error> {
    let salt = if reset_required {
        vec![9; SALT_LEN]
    } else {
        Vec::new()
    };
    let proof = reset_proof(&CHALLENGE, status, reset_required, &salt)?;
    Ok(ConnectResponse {
        status: Some(status.wire()),
        reset_required: Some(reset_required),
        reset_proof: Some(proof.to_vec()),
        reset_salt: (!salt.is_empty()).then_some(salt),
        ..ConnectResponse::default()
    }
    .encode_to_vec())
}

fn finish(attempt: Attempt, answer: &[u8]) -> Result<(), Error> {
    handshake::finish(&prover()?, &client_id()?, &CHALLENGE, attempt, answer)
}

#[test]
fn request_asks_for_the_challenge() -> TestResult {
    let request = ConnectRequest::decode(body(&handshake::request(&client_id()?)?)?.as_slice())?;
    assert_eq!(
        request.client_id.as_deref().map(str::as_bytes),
        Some(&CLIENT_ID[..])
    );
    assert_eq!(request.version, Some(6));
    assert_eq!(request.reset_intent, Some(false));
    assert_eq!(request.supports_challenge, Some(true));
    Ok(())
}

#[test]
fn a_challenge_is_answered_with_its_proof() -> TestResult {
    let first = ConnectResponse {
        auth_challenge: Some(CHALLENGE.to_vec()),
        ..ConnectResponse::default()
    };
    let challenge = handshake::challenge(&first.encode_to_vec())?;
    assert_eq!(challenge, CHALLENGE);
    let auth = handshake::auth(&prover()?, &client_id()?, &challenge)?;
    let auth = ConnectAuth::decode(body(&auth)?.as_slice())?;
    assert_eq!(auth.proof, Some(connection_proof(&CHALLENGE)?.to_vec()));
    Ok(())
}

/// ET:docs/protocol.md:99-101: an answer without a challenge carries no
/// proof, so it is a refusal or a server that skipped the challenge.
#[test]
fn answers_without_a_challenge_are_refused() -> TestResult {
    let answer = |status: Option<i32>| {
        handshake::challenge(
            &ConnectResponse {
                status,
                ..ConnectResponse::default()
            }
            .encode_to_vec(),
        )
    };
    assert!(matches!(answer(None), Err(Error::MissingChallenge)));
    assert!(matches!(answer(Some(1)), Err(Error::MissingChallenge)));
    assert!(matches!(answer(Some(2)), Err(Error::MissingChallenge)));
    assert!(matches!(
        answer(Some(3)),
        Err(Error::Refused(ConnectStatus::InvalidKey))
    ));
    assert!(matches!(
        answer(Some(4)),
        Err(Error::Refused(ConnectStatus::MismatchedProtocol))
    ));
    assert!(matches!(answer(Some(5)), Err(Error::RetryLater)));
    assert!(matches!(
        answer(Some(9)),
        Err(Error::UnknownConnectStatus(9))
    ));
    let short = ConnectResponse {
        auth_challenge: Some(vec![1; CHALLENGE_LEN - 1]),
        ..ConnectResponse::default()
    };
    assert!(matches!(
        handshake::challenge(&short.encode_to_vec()),
        Err(Error::ChallengeLength(31))
    ));
    Ok(())
}

#[test]
fn honest_final_answers_are_accepted() -> TestResult {
    finish(
        Attempt::First,
        &final_answer(ConnectStatus::NewClient, false)?,
    )?;
    finish(
        Attempt::Reconnect,
        &final_answer(ConnectStatus::ReturningClient, false)?,
    )?;
    Ok(())
}

#[test]
fn a_wrong_reset_proof_is_refused() -> TestResult {
    let mut answer =
        ConnectResponse::decode(final_answer(ConnectStatus::ReturningClient, false)?.as_slice())?;
    let honest = answer.clone();
    if let Some(proof) = answer.reset_proof.as_mut()
        && let Some(byte) = proof.get_mut(31)
    {
        *byte ^= 0x80;
    }
    assert!(matches!(
        finish(Attempt::Reconnect, &answer.encode_to_vec()),
        Err(Error::ResetProof)
    ));
    answer.reset_proof = None;
    assert!(matches!(
        finish(Attempt::Reconnect, &answer.encode_to_vec()),
        Err(Error::ResetProof)
    ));
    // The proof of another challenge does not carry over.
    let other = reset_proof(
        &[1; CHALLENGE_LEN],
        ConnectStatus::ReturningClient,
        false,
        &[],
    )?;
    answer.reset_proof = Some(other.to_vec());
    assert!(matches!(
        finish(Attempt::Reconnect, &answer.encode_to_vec()),
        Err(Error::ResetProof)
    ));
    finish(Attempt::Reconnect, &honest.encode_to_vec())?;
    Ok(())
}

/// T16: a reconnection answered with NEW_CLIENT would rekey nothing on this
/// side and restart etserver's nonces, so it is refused even when proven.
#[test]
fn new_client_on_reconnect_is_refused() -> TestResult {
    assert!(matches!(
        finish(
            Attempt::Reconnect,
            &final_answer(ConnectStatus::NewClient, false)?
        ),
        Err(Error::UnexpectedStatus {
            status: ConnectStatus::NewClient,
            reset_required: false
        })
    ));
    assert!(matches!(
        finish(
            Attempt::First,
            &final_answer(ConnectStatus::ReturningClient, false)?
        ),
        Err(Error::UnexpectedStatus {
            status: ConnectStatus::ReturningClient,
            reset_required: false
        })
    ));
    Ok(())
}

/// T5, T16: this client never resets, so a proven resetRequired is refused.
#[test]
fn reset_on_reconnect_is_refused() -> TestResult {
    assert!(matches!(
        finish(
            Attempt::Reconnect,
            &final_answer(ConnectStatus::ReturningClient, true)?
        ),
        Err(Error::UnexpectedStatus {
            status: ConnectStatus::ReturningClient,
            reset_required: true
        })
    ));
    Ok(())
}

#[test]
fn final_answers_without_a_proof_are_refused() -> TestResult {
    let refusal = |status: ConnectStatus| {
        ConnectResponse {
            status: Some(status.wire()),
            error: Some("Client authentication failed".to_owned()),
            ..ConnectResponse::default()
        }
        .encode_to_vec()
    };
    assert!(matches!(
        finish(Attempt::Reconnect, &refusal(ConnectStatus::InvalidKey)),
        Err(Error::Refused(ConnectStatus::InvalidKey))
    ));
    assert!(matches!(
        finish(Attempt::Reconnect, &refusal(ConnectStatus::RetryLater)),
        Err(Error::RetryLater)
    ));
    assert!(matches!(
        finish(
            Attempt::Reconnect,
            &ConnectResponse::default().encode_to_vec()
        ),
        Err(Error::MissingField { .. })
    ));
    Ok(())
}

/// Reconnects a started link with the fake answering `answer`, and returns
/// the link and the packets the session had sealed before.
fn reconnect_with(answer: Answer) -> Result<(Link, u64), Error> {
    let mut link = Link::started()?;
    link.server.send_stdout(b"before")?;
    link.pump();
    link.cut();
    let sealed = link.session.sealed();
    link.server.answer = answer;
    link.dial()?;
    link.pump();
    Ok((link, sealed))
}

#[test]
fn a_missing_challenge_on_reconnect_ends_the_session() -> TestResult {
    let (link, sealed) = reconnect_with(Answer::NoChallenge(None))?;
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(
        link.session.end_reason(),
        Some(Error::MissingChallenge)
    ));
    assert_eq!(link.session.sealed(), sealed);
    Ok(())
}

#[test]
fn a_wrong_reset_proof_on_reconnect_ends_the_session() -> TestResult {
    let (link, sealed) = reconnect_with(Answer::BadProof)?;
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(link.session.end_reason(), Some(Error::ResetProof)));
    assert_eq!(link.session.sealed(), sealed);
    Ok(())
}

/// T16: nothing is sealed after a NEW_CLIENT or reset answer, so no key and
/// nonce pair can repeat against a restarted etserver.
#[test]
fn new_client_on_reconnect_ends_before_anything_is_sealed() -> TestResult {
    let (link, sealed) = reconnect_with(Answer::Status(ConnectStatus::NewClient))?;
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(
        link.session.end_reason(),
        Some(Error::UnexpectedStatus {
            status: ConnectStatus::NewClient,
            ..
        })
    ));
    assert_eq!(link.session.sealed(), sealed);
    Ok(())
}

#[test]
fn reset_on_reconnect_ends_before_anything_is_sealed() -> TestResult {
    let (link, sealed) = reconnect_with(Answer::Reset)?;
    assert_eq!(link.session.status(), Status::Ended);
    assert!(matches!(
        link.session.end_reason(),
        Some(Error::UnexpectedStatus {
            reset_required: true,
            ..
        })
    ));
    assert_eq!(link.session.sealed(), sealed);
    Ok(())
}

#[test]
fn an_honest_reconnect_resumes() -> TestResult {
    let (mut link, _) = reconnect_with(Answer::Honest)?;
    assert_eq!(link.session.status(), Status::Connected);
    link.server.send_stdout(b" after")?;
    link.pump();
    assert_eq!(link.output, b"before after");
    Ok(())
}

/// T3: ConnectRequest carries no client nonce, so a recorded challenge and
/// its answers pass the handshake again. The session must not count itself
/// connected: no packet sealed for its current position arrives.
#[test]
fn a_replayed_handshake_never_counts_as_connected() -> TestResult {
    let mut link = Link::started()?;
    link.server.send_stdout(b"one")?;
    link.pump();
    // A genuine reconnection, whose answers an attacker records.
    link.cut();
    link.dial()?;
    let mut recorded = Vec::new();
    for _ in 0..8 {
        link.session.poll(link.now);
        let up = link.session.take_transmit();
        link.server.receive(&up);
        let down = link.server.take_transmit();
        recorded.extend_from_slice(&down);
        link.session.receive(link.now, &down);
    }
    assert_eq!(link.session.status(), Status::Connected);
    link.server.send_stdout(b"two")?;
    link.pump();
    assert_eq!(link.output, b"onetwo");
    // The challenge, the final answer, the SequenceHeader and the catchup;
    // the rest is the echo of the recorded probe.
    let mut handshake_len = 0;
    for limit in [
        Limit::Handshake,
        Limit::Handshake,
        Limit::Handshake,
        Limit::Catchup,
    ] {
        let rest = recorded.get(handshake_len..).unwrap_or_default();
        match split_message(rest, limit)? {
            Split::Frame { used, .. } => handshake_len += used,
            Split::Incomplete => return Err("the recording ends early".into()),
        }
    }
    let (replayed, stale) = recorded
        .split_at_checked(handshake_len)
        .ok_or("the recording ends early")?;
    assert!(!stale.is_empty());

    // The attacker answers the next connection with the recording: the
    // handshake passes, but the connection stays unconfirmed and times out.
    link.cut();
    let confirmed = link.session.confirmed();
    let opened = link.session.opened();
    link.session.connect(link.now)?;
    link.session.receive(link.now, replayed);
    assert_eq!(link.session.status(), Status::Unconfirmed);
    assert_eq!(link.session.confirmed(), confirmed);
    for _ in 0..12 {
        link.now += fake_server::STEP;
        link.session.poll(link.now);
        assert_ne!(link.session.status(), Status::Connected);
    }
    assert_eq!(link.session.status(), Status::Disconnected);
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::HandshakeTimeout)
    ));

    // Replaying the recorded packets too: they were sealed for an earlier
    // position, so none opens and the connection is lost unconfirmed.
    link.session.connect(link.now)?;
    link.session.receive(link.now, replayed);
    link.session.receive(link.now, stale);
    assert_ne!(link.session.status(), Status::Connected);
    assert_eq!(link.session.confirmed(), confirmed);
    assert_eq!(link.session.opened(), opened);
    assert!(matches!(
        link.session.last_loss(),
        Some(Error::Authentication)
    ));
    assert_eq!(link.output, b"onetwo");
    Ok(())
}
