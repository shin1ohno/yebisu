//! Packet crypto and handshake proofs, against ciphertexts and proofs that
//! libsodium produced under ET's nonce handling at et-v7.1.1.

#[path = "support/hex.rs"]
mod hex;
#[path = "support/pattern.rs"]
mod pattern;
#[path = "support/crypto_vectors.rs"]
mod vectors;

use std::collections::HashSet;

use hex::hex;
use pattern::pattern;
use yebisu_et::Error;
use yebisu_et::crypto::{
    CHALLENGE_LEN, Direction, Endpoint, NONCE_LEN, PROOF_LEN, ResetDecision, Role, SALT_LEN,
    keyed_hash, packet_nonce,
};
use yebisu_et::proto::{ConnectStatus, PacketType};
use yebisu_et::secret::{ClientId, PASSKEY_LEN, Passkey};
use yebisu_et::wire::SealedPacket;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn endpoint(role: Role) -> Result<Endpoint, Error> {
    Endpoint::new(Passkey::from_ascii(vectors::PASSKEY.as_bytes())?, role)
}

fn client_id() -> Result<ClientId, Error> {
    ClientId::from_ascii(vectors::CLIENT_ID.as_bytes())
}

fn challenge() -> Vec<u8> {
    (0..32).collect()
}

fn reset_salt() -> Vec<u8> {
    (100..132).collect()
}

/// A packet as it arrives: flag, type, then the ciphertext.
fn arrived(kind: PacketType, ciphertext: &[u8]) -> Result<SealedPacket, Error> {
    SealedPacket::parse(&[&[1, kind.byte()][..], ciphertext].concat())
}

/// CryptoHandler::incrementNonce (ET:src/base/CryptoHandler.cpp:216-225),
/// transcribed: a little-endian increment over all 24 bytes.
fn increment(nonce: &mut [u8; NONCE_LEN]) {
    for byte in nonce.iter_mut() {
        *byte = byte.wrapping_add(1);
        if *byte != 0 {
            break;
        }
    }
}

/// A deterministic xorshift64 stream.
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

#[test]
fn nonce_bytes_match_upstream() -> TestResult {
    assert_eq!(
        i32::from(Direction::ClientToServer.nonce_msb()),
        vectors::CLIENT_SERVER_MSB
    );
    assert_eq!(
        i32::from(Direction::ServerToClient.nonce_msb()),
        vectors::SERVER_CLIENT_MSB
    );
    assert_eq!(
        packet_nonce(Direction::ClientToServer, 1).to_vec(),
        hex(vectors::NONCE_C2S_1)?
    );
    assert_eq!(
        packet_nonce(Direction::ServerToClient, 256).to_vec(),
        hex(vectors::NONCE_S2C_256)?
    );
    Ok(())
}

/// The counter form equals ET's byte-carry increment, packet by packet,
/// across the carries into the second and third bytes.
#[test]
fn packet_nonce_follows_the_upstream_increment() {
    for direction in [Direction::ClientToServer, Direction::ServerToClient] {
        let mut nonce = [0; NONCE_LEN];
        nonce[NONCE_LEN - 1] = direction.nonce_msb();
        for counter in 1..=70_000 {
            increment(&mut nonce);
            assert_eq!(
                packet_nonce(direction, counter),
                nonce,
                "{direction:?} {counter}"
            );
        }
    }
}

#[test]
fn keyed_hash_matches_libsodium() -> TestResult {
    let key = <[u8; PASSKEY_LEN]>::try_from(vectors::PASSKEY.as_bytes())?;
    for (message, expected) in [
        (Vec::new(), vectors::HASH_EMPTY),
        (b"abc".to_vec(), vectors::HASH_ABC),
        (pattern(200), vectors::HASH_PATTERN),
    ] {
        assert_eq!(keyed_hash(&key, &message)?.to_vec(), hex(expected)?);
    }
    Ok(())
}

#[test]
fn sealed_packets_match_upstream() -> TestResult {
    let mut sealer = endpoint(Role::Client)?.sealer;
    let expected = [
        (1, vectors::SEAL_1),
        (2, vectors::SEAL_2),
        (3, vectors::SEAL_3),
        (256, vectors::SEAL_256),
        (257, vectors::SEAL_257),
        (65_536, vectors::SEAL_65536),
    ];
    let mut checked = 0;
    for counter in 1..=65_536_u64 {
        let plaintext = match counter {
            1 => Vec::new(),
            2 => b"ls\r".to_vec(),
            3 => pattern(300),
            _ => b"carry".to_vec(),
        };
        let packet = sealer.seal(PacketType::TerminalBuffer, &plaintext)?;
        assert_eq!(packet.kind(), PacketType::TerminalBuffer);
        if let Some((_, ciphertext)) = expected.iter().find(|(at, _)| *at == counter) {
            assert_eq!(packet.ciphertext(), hex(ciphertext)?, "packet {counter}");
            checked += 1;
        }
    }
    assert_eq!(checked, expected.len());
    assert_eq!(sealer.sealed(), 65_536);
    Ok(())
}

#[test]
fn opened_packets_match_upstream() -> TestResult {
    let mut opener = endpoint(Role::Client)?.opener;
    for (ciphertext, plaintext) in [
        (vectors::OPEN_1, &b""[..]),
        (vectors::OPEN_2, &b"hello\n"[..]),
        (vectors::OPEN_3, &b"ET_SESSION_KILLED_V1"[..]),
    ] {
        let packet = arrived(PacketType::KeepAlive, &hex(ciphertext)?)?;
        assert_eq!(opener.open(&packet)?, plaintext);
    }
    assert_eq!(opener.opened(), 3);
    Ok(())
}

#[test]
fn each_side_opens_what_the_other_seals() -> TestResult {
    let mut client = endpoint(Role::Client)?;
    let mut server = endpoint(Role::Server)?;
    for length in 0..200 {
        let up = pattern(length);
        let packet = client.sealer.seal(PacketType::TerminalBuffer, &up)?;
        assert_eq!(server.opener.open(&packet)?, up);
        let down = pattern(length * 3);
        let packet = server.sealer.seal(PacketType::TerminalBuffer, &down)?;
        assert_eq!(client.opener.open(&packet)?, down);
    }
    Ok(())
}

/// T4: a changed byte anywhere in the tag or the body of the packet the
/// opener expects next fails authentication, and the opener stays where it
/// was, so the genuine packet still opens afterwards.
#[test]
fn tampered_packets_fail_without_moving_the_opener() -> TestResult {
    let mut opener = endpoint(Role::Client)?.opener;
    let expected = [
        (vectors::OPEN_1, &b""[..]),
        (vectors::OPEN_2, &b"hello\n"[..]),
    ];
    for (opened, (ciphertext, plaintext)) in (0_u64..).zip(expected) {
        let genuine = hex(ciphertext)?;
        for index in 0..genuine.len() {
            let mut tampered = genuine.clone();
            tampered[index] ^= 0x01;
            let packet = arrived(PacketType::TerminalBuffer, &tampered)?;
            assert!(
                matches!(opener.open(&packet), Err(Error::Authentication)),
                "packet {} byte {index}",
                opened + 1
            );
            assert_eq!(opener.opened(), opened);
        }
        let packet = arrived(PacketType::TerminalBuffer, &genuine)?;
        assert_eq!(opener.open(&packet)?, plaintext);
    }
    assert_eq!(opener.opened(), 2);
    Ok(())
}

/// T5: a replayed or reordered packet fails, and the stream goes on.
#[test]
fn replayed_and_reordered_packets_fail() -> TestResult {
    let mut opener = endpoint(Role::Client)?.opener;
    let first = arrived(PacketType::KeepAlive, &hex(vectors::OPEN_1)?)?;
    let second = arrived(PacketType::TerminalBuffer, &hex(vectors::OPEN_2)?)?;
    let third = arrived(PacketType::KeepAlive, &hex(vectors::OPEN_3)?)?;
    opener.open(&first)?;
    assert!(matches!(opener.open(&first), Err(Error::Authentication)));
    assert!(matches!(opener.open(&third), Err(Error::Authentication)));
    assert_eq!(opener.open(&second)?, b"hello\n");
    assert_eq!(opener.open(&third)?, b"ET_SESSION_KILLED_V1");
    Ok(())
}

/// A packet sealed for the other direction, or under another key, fails.
#[test]
fn wrong_direction_and_wrong_key_fail() -> TestResult {
    let reflected = arrived(PacketType::KeepAlive, &hex(vectors::SEAL_1)?)?;
    let mut client = endpoint(Role::Client)?;
    assert!(matches!(
        client.opener.open(&reflected),
        Err(Error::Authentication)
    ));
    // The same bytes open on the side they were sealed for.
    assert_eq!(endpoint(Role::Server)?.opener.open(&reflected)?, b"");

    let other = Passkey::from_ascii(b"0123456789abcdefghijklmnopqrstuv")?;
    let mut stranger = Endpoint::new(other, Role::Client)?;
    let packet = arrived(PacketType::KeepAlive, &hex(vectors::OPEN_1)?)?;
    assert!(matches!(
        stranger.opener.open(&packet),
        Err(Error::Authentication)
    ));
    Ok(())
}

/// No key and nonce pair is used twice: the same plaintext sealed many times
/// in both directions under one passkey gives distinct nonces and distinct
/// ciphertexts.
#[test]
fn nonces_are_never_reused() -> TestResult {
    let mut client = endpoint(Role::Client)?;
    let mut server = endpoint(Role::Server)?;
    let mut ciphertexts = HashSet::new();
    let rounds = 4096;
    for _ in 0..rounds {
        for sealer in [&mut client.sealer, &mut server.sealer] {
            let packet = sealer.seal(PacketType::KeepAlive, b"same")?;
            assert!(
                ciphertexts.insert(packet.ciphertext().to_vec()),
                "a ciphertext repeated after {} packets",
                ciphertexts.len()
            );
        }
    }
    assert_eq!(ciphertexts.len(), 2 * rounds);
    assert_eq!(client.sealer.sealed(), 4096);
    assert_eq!(server.sealer.sealed(), 4096);
    Ok(())
}

/// The nonce is injective over counters and directions: sampled counters,
/// including the carry and boundary values, never meet.
#[test]
fn packet_nonce_is_injective() {
    let mut state = 0x853c_49e6_748f_ea9b;
    let mut counters: Vec<u64> = (0..20_000).map(|_| next(&mut state)).collect();
    counters.extend([
        1,
        255,
        256,
        257,
        65_535,
        65_536,
        u64::from(u32::MAX),
        u64::MAX,
    ]);
    counters.sort_unstable();
    counters.dedup();
    let mut nonces = HashSet::new();
    for counter in &counters {
        for direction in [Direction::ClientToServer, Direction::ServerToClient] {
            let nonce = packet_nonce(direction, *counter);
            assert!(nonces.insert(nonce), "{direction:?} {counter}");
            assert_eq!(nonce[NONCE_LEN - 1], direction.nonce_msb());
            assert!(nonce[8..NONCE_LEN - 1].iter().all(|byte| *byte == 0));
        }
    }
    assert_eq!(nonces.len(), 2 * counters.len());
}

#[test]
fn connection_proof_matches_upstream() -> TestResult {
    let prover = endpoint(Role::Client)?.prover;
    let proof = prover.connection_proof(&client_id()?, &challenge())?;
    assert_eq!(proof.len(), PROOF_LEN);
    assert_eq!(proof.to_vec(), hex(vectors::CONNECT_PROOF)?);
    Ok(())
}

#[test]
fn reset_decision_proofs_verify() -> TestResult {
    let prover = endpoint(Role::Client)?.prover;
    let id = client_id()?;
    let salt = reset_salt();
    for (status, reset_required, reset_salt, proof) in [
        (
            ConnectStatus::NewClient,
            false,
            &[][..],
            vectors::RESET_PROOF_NEW,
        ),
        (
            ConnectStatus::ReturningClient,
            false,
            &[][..],
            vectors::RESET_PROOF_RETURNING,
        ),
        (
            ConnectStatus::ReturningClient,
            true,
            salt.as_slice(),
            vectors::RESET_PROOF_RESET,
        ),
    ] {
        let decision = ResetDecision {
            status,
            reset_required,
            reset_salt,
        };
        prover.verify_reset_decision(&id, &challenge(), &decision, &hex(proof)?)?;
    }
    Ok(())
}

/// T7: every field the proof covers is bound by it.
#[test]
fn reset_decision_proof_binds_every_field() -> TestResult {
    let prover = endpoint(Role::Client)?.prover;
    let id = client_id()?;
    let proof = hex(vectors::RESET_PROOF_NEW)?;
    let salt = reset_salt();
    let new_client = ResetDecision {
        status: ConnectStatus::NewClient,
        reset_required: false,
        reset_salt: &[],
    };
    let refused = |result: Result<(), Error>| matches!(result, Err(Error::ResetProof));

    let returning = ResetDecision {
        status: ConnectStatus::ReturningClient,
        ..new_client
    };
    assert!(refused(prover.verify_reset_decision(
        &id,
        &challenge(),
        &returning,
        &proof
    )));
    let reset = ResetDecision {
        status: ConnectStatus::NewClient,
        reset_required: true,
        reset_salt: &salt,
    };
    assert!(refused(prover.verify_reset_decision(
        &id,
        &challenge(),
        &reset,
        &proof
    )));
    let other_id = ClientId::from_ascii(b"Ab3dE5gH7jK9mN1q")?;
    assert!(refused(prover.verify_reset_decision(
        &other_id,
        &challenge(),
        &new_client,
        &proof
    )));
    let mut other_challenge = challenge();
    other_challenge[CHALLENGE_LEN - 1] ^= 0x80;
    assert!(refused(prover.verify_reset_decision(
        &id,
        &other_challenge,
        &new_client,
        &proof
    )));
    for index in 0..proof.len() {
        let mut flipped = proof.clone();
        flipped[index] ^= 0x01;
        assert!(
            refused(prover.verify_reset_decision(&id, &challenge(), &new_client, &flipped)),
            "byte {index}"
        );
    }
    for cut in [0, 1, PROOF_LEN - 1] {
        assert!(
            refused(prover.verify_reset_decision(&id, &challenge(), &new_client, &proof[..cut])),
            "{cut} bytes"
        );
    }
    let longer = [&proof[..], &[0][..]].concat();
    assert!(refused(prover.verify_reset_decision(
        &id,
        &challenge(),
        &new_client,
        &longer
    )));
    Ok(())
}

/// The salt is 32 bytes exactly when a reset is required, and empty
/// otherwise (ET:src/base/CryptoHandler.cpp:92-95).
#[test]
fn reset_salt_must_fit_the_decision() -> TestResult {
    let prover = endpoint(Role::Client)?.prover;
    let id = client_id()?;
    let proof = hex(vectors::RESET_PROOF_RESET)?;
    let salt = reset_salt();
    for (reset_required, reset_salt) in [
        (false, salt.as_slice()),
        (true, &[][..]),
        (true, &salt[..SALT_LEN - 1]),
        (true, &[salt.as_slice(), &[0][..]].concat()),
    ] {
        let decision = ResetDecision {
            status: ConnectStatus::ReturningClient,
            reset_required,
            reset_salt,
        };
        assert!(
            matches!(
                prover.verify_reset_decision(&id, &challenge(), &decision, &proof),
                Err(Error::ResetSalt(length)) if length == reset_salt.len()
            ),
            "{reset_required} {} bytes",
            reset_salt.len()
        );
    }
    Ok(())
}

#[test]
fn challenges_must_be_32_bytes() -> TestResult {
    let prover = endpoint(Role::Client)?.prover;
    let id = client_id()?;
    let decision = ResetDecision {
        status: ConnectStatus::NewClient,
        reset_required: false,
        reset_salt: &[],
    };
    let proof = hex(vectors::RESET_PROOF_NEW)?;
    for length in [0, 1, CHALLENGE_LEN - 1, CHALLENGE_LEN + 1, 64] {
        let challenge = vec![7; length];
        assert!(
            matches!(
                prover.connection_proof(&id, &challenge),
                Err(Error::ChallengeLength(refused)) if refused == length
            ),
            "{length} bytes"
        );
        assert!(
            matches!(
                prover.verify_reset_decision(&id, &challenge, &decision, &proof),
                Err(Error::ChallengeLength(refused)) if refused == length
            ),
            "{length} bytes"
        );
    }
    Ok(())
}
