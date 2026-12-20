//! ET's messages and packet payloads, against encodings generated from
//! proto/ET.proto and proto/ETerminal.proto at et-v7.1.1.

#[path = "support/hex.rs"]
mod hex;
#[path = "support/pattern.rs"]
mod pattern;
#[path = "support/proto_vectors.rs"]
mod vectors;

use hex::hex;
use pattern::pattern;
use prost::Message;
use yebisu_et::Error;
use yebisu_et::proto::{
    CatchupBuffer, ClientPacket, ConnectAuth, ConnectRequest, ConnectResponse, ConnectStatus,
    InitialPayload, PROTOCOL_VERSION, PacketType, SESSION_KILL_ACK, SESSION_KILL_COMMAND_VERSION,
    SequenceHeader, ServerPacket,
};
use yebisu_et::secret::ClientId;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PACKET_TYPES: [PacketType; 6] = [
    PacketType::KeepAlive,
    PacketType::TerminalBuffer,
    PacketType::TerminalInfo,
    PacketType::TerminalExitStatus,
    PacketType::InitialResponse,
    PacketType::InitialPayload,
];

const CONNECT_STATUSES: [ConnectStatus; 5] = [
    ConnectStatus::NewClient,
    ConnectStatus::ReturningClient,
    ConnectStatus::InvalidKey,
    ConnectStatus::MismatchedProtocol,
    ConnectStatus::RetryLater,
];

/// A deterministic xorshift64 stream for the no-panic sweep.
fn random_bytes(state: &mut u64, length: usize) -> Vec<u8> {
    (0..length)
        .map(|_| {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[test]
fn constants_match_upstream() {
    assert_eq!(PROTOCOL_VERSION, vectors::PROTOCOL_VERSION);
    assert_eq!(SESSION_KILL_COMMAND_VERSION, vectors::KILL_COMMAND_VERSION);
    assert_eq!(SESSION_KILL_ACK, vectors::KILL_ACK.as_bytes());
}

#[test]
fn packet_types_match_upstream() -> TestResult {
    for (kind, byte) in PACKET_TYPES.into_iter().zip(vectors::PACKET_TYPE_BYTES) {
        assert_eq!(kind.byte(), byte, "{kind:?}");
        assert_eq!(PacketType::from_byte(byte)?, kind, "byte {byte}");
    }
    Ok(())
}

#[test]
fn every_other_type_byte_is_refused() {
    for byte in (0..=u8::MAX).filter(|byte| !vectors::PACKET_TYPE_BYTES.contains(byte)) {
        assert!(
            matches!(PacketType::from_byte(byte), Err(Error::UnknownPacketType(refused)) if refused == byte),
            "byte {byte}"
        );
    }
}

#[test]
fn connect_statuses_match_upstream() -> TestResult {
    for (status, value) in CONNECT_STATUSES.into_iter().zip(vectors::CONNECT_STATUSES) {
        assert_eq!(status.wire(), value, "{status:?}");
        assert_eq!(ConnectStatus::from_wire(value)?, status, "value {value}");
    }
    for value in [i32::MIN, -1, 0, 6, i32::MAX] {
        assert!(
            matches!(ConnectStatus::from_wire(value), Err(Error::UnknownConnectStatus(refused)) if refused == value),
            "value {value}"
        );
    }
    Ok(())
}

#[test]
fn connect_request_encodes_as_upstream() -> TestResult {
    let client_id = ClientId::from_ascii(vectors::CLIENT_ID.as_bytes())?;
    let request = ConnectRequest::new(&client_id);
    assert_eq!(request.encode_to_vec(), hex(vectors::CONNECT_REQUEST)?);
    assert_eq!(
        ConnectRequest::decode(hex(vectors::CONNECT_REQUEST)?.as_slice())?,
        request
    );
    Ok(())
}

/// T9: the client id is the material of a takeover, so Debug leaves it out.
#[test]
fn connect_request_debug_hides_the_client_id() -> TestResult {
    let client_id = ClientId::from_ascii(vectors::CLIENT_ID.as_bytes())?;
    let shown = format!("{:?}", ConnectRequest::new(&client_id));
    assert!(!shown.contains(vectors::CLIENT_ID), "{shown}");
    assert!(shown.contains("version: Some(6)"), "{shown}");
    Ok(())
}

#[test]
fn connect_responses_decode() -> TestResult {
    let challenge = ConnectResponse::decode(hex(vectors::CHALLENGE_RESPONSE)?.as_slice())?;
    assert_eq!(challenge.auth_challenge, Some((0..32).collect::<Vec<u8>>()));
    assert_eq!(challenge.status, None);
    assert_eq!(challenge.reset_required, None);
    assert_eq!(challenge.reset_proof, None);

    let accepted = ConnectResponse::decode(hex(vectors::FINAL_RESPONSE)?.as_slice())?;
    let status = accepted.status.ok_or("no status")?;
    assert_eq!(ConnectStatus::from_wire(status)?, ConnectStatus::NewClient);
    assert_eq!(accepted.reset_required, Some(false));
    assert_eq!(accepted.reset_proof, Some((32..64).collect::<Vec<u8>>()));
    assert_eq!(accepted.reset_salt, Some(Vec::<u8>::new()));
    assert_eq!(accepted.auth_challenge, None);

    let refused = ConnectResponse::decode(hex(vectors::INVALID_RESPONSE)?.as_slice())?;
    let status = refused.status.ok_or("no status")?;
    assert_eq!(ConnectStatus::from_wire(status)?, ConnectStatus::InvalidKey);
    assert_eq!(refused.error.as_deref(), Some("Client is not registered"));
    Ok(())
}

#[test]
fn connect_auth_encodes_as_upstream() -> TestResult {
    let auth = ConnectAuth {
        proof: Some((32..64).collect()),
    };
    assert_eq!(auth.encode_to_vec(), hex(vectors::CONNECT_AUTH)?);
    Ok(())
}

#[test]
fn recovery_messages_decode() -> TestResult {
    let header = SequenceHeader::decode(hex(vectors::SEQUENCE_HEADER)?.as_slice())?;
    assert_eq!(header.sequence_number, Some(42));
    assert_eq!(header.reset, None);

    let catchup = CatchupBuffer::decode(hex(vectors::CATCHUP_BUFFER)?.as_slice())?;
    assert_eq!(catchup.buffer, vec![pattern(18), pattern(40)]);
    assert_eq!(catchup.encode_to_vec(), hex(vectors::CATCHUP_BUFFER)?);
    Ok(())
}

#[test]
fn initial_payload_encodes_as_upstream() -> TestResult {
    let payload = InitialPayload::pipe(vectors::PIPE_COMMAND.to_owned(), 3600);
    assert_eq!(payload.encode_to_vec(), hex(vectors::INITIAL_PAYLOAD)?);
    let packet = ClientPacket::InitialPayload(&payload);
    assert_eq!(packet.kind(), PacketType::InitialPayload);
    assert_eq!(packet.encode(), hex(vectors::INITIAL_PAYLOAD)?);
    Ok(())
}

#[test]
fn client_packets_encode_as_upstream() -> TestResult {
    let input = ClientPacket::Input(b"ls\r");
    assert_eq!(input.kind(), PacketType::TerminalBuffer);
    assert_eq!(input.encode(), hex(vectors::INPUT)?);

    let kill = ClientPacket::KillSession;
    assert_eq!(kill.kind(), PacketType::TerminalInfo);
    assert_eq!(kill.encode(), hex(vectors::KILL)?);

    let keep_alive = ClientPacket::KeepAlive;
    assert_eq!(keep_alive.kind(), PacketType::KeepAlive);
    assert_eq!(keep_alive.encode(), Vec::<u8>::new());
    Ok(())
}

#[test]
fn server_packets_decode() -> TestResult {
    let cases = [
        (PacketType::KeepAlive, Vec::new(), ServerPacket::KeepAlive),
        (
            PacketType::KeepAlive,
            vectors::KILL_ACK.as_bytes().to_vec(),
            ServerPacket::SessionKilled,
        ),
        (
            PacketType::TerminalBuffer,
            hex(vectors::INPUT)?,
            ServerPacket::Stdout(b"ls\r".to_vec()),
        ),
        (
            PacketType::TerminalBuffer,
            hex(vectors::STDERR)?,
            ServerPacket::Stderr(b"warn\n".to_vec()),
        ),
        (
            PacketType::TerminalExitStatus,
            hex(vectors::EXIT_STATUS)?,
            ServerPacket::ExitStatus(130),
        ),
        (
            PacketType::InitialResponse,
            hex(vectors::INITIAL_RESPONSE_ERROR)?,
            ServerPacket::InitialResponse {
                error: Some(String::from("no_pty requires a non-empty command")),
            },
        ),
        (
            PacketType::InitialResponse,
            Vec::new(),
            ServerPacket::InitialResponse { error: None },
        ),
    ];
    for (kind, payload, expected) in cases {
        assert_eq!(ServerPacket::decode(kind, &payload)?, expected, "{kind:?}");
    }
    Ok(())
}

/// The type byte is not authenticated (T15): a keep-alive that carries
/// anything but nothing or the kill ack is refused, not read as either.
#[test]
fn keep_alive_with_other_payload_is_refused() {
    let ack = vectors::KILL_ACK.as_bytes();
    let longer = [ack, &b"!"[..]].concat();
    for payload in [
        &b"x"[..],
        &ack[..ack.len() - 1],
        longer.as_slice(),
        &[0u8][..],
    ] {
        assert!(
            matches!(
                ServerPacket::decode(PacketType::KeepAlive, payload),
                Err(Error::KeepAlivePayload(length)) if length == payload.len()
            ),
            "{} bytes",
            payload.len()
        );
    }
}

#[test]
fn payloads_without_their_field_are_refused() {
    let cases: [(PacketType, &[u8], &str); 3] = [
        (PacketType::TerminalBuffer, &[][..], "buffer"),
        (PacketType::TerminalBuffer, &[0x10, 0x01][..], "buffer"),
        (PacketType::TerminalExitStatus, &[][..], "exitcode"),
    ];
    for (kind, payload, field) in cases {
        assert!(
            matches!(
                ServerPacket::decode(kind, payload),
                Err(Error::MissingField { field: missing, .. }) if missing == field
            ),
            "{kind:?} {payload:?}"
        );
    }
}

#[test]
fn client_only_types_from_the_server_are_refused() -> TestResult {
    for (kind, payload) in [
        (PacketType::TerminalInfo, hex(vectors::KILL)?),
        (PacketType::InitialPayload, hex(vectors::INITIAL_PAYLOAD)?),
    ] {
        assert!(
            matches!(
                ServerPacket::decode(kind, &payload),
                Err(Error::UnexpectedPacket(byte)) if byte == kind.byte()
            ),
            "{kind:?}"
        );
    }
    Ok(())
}

#[test]
fn malformed_protobuf_is_refused() -> TestResult {
    let input = hex(vectors::INPUT)?;
    let exit_status = hex(vectors::EXIT_STATUS)?;
    let stderr = hex(vectors::STDERR)?;
    let mut cases = Vec::new();
    // Cut inside a field: a tag without its value, a short length, a varint
    // missing its last byte.
    for cut in 1..input.len() {
        cases.push((PacketType::TerminalBuffer, input[..cut].to_vec()));
    }
    for cut in 1..exit_status.len() {
        cases.push((PacketType::TerminalExitStatus, exit_status[..cut].to_vec()));
    }
    cases.push((
        PacketType::TerminalBuffer,
        stderr[..stderr.len() - 1].to_vec(),
    ));
    // Field 1 with the group wire type, and an error string that is not UTF-8.
    cases.push((PacketType::TerminalBuffer, vec![0x0b]));
    cases.push((PacketType::InitialResponse, vec![0x0a, 0x01, 0xff]));
    for (kind, payload) in cases {
        assert!(
            matches!(ServerPacket::decode(kind, &payload), Err(Error::Decode(_))),
            "{kind:?} {payload:02x?}"
        );
    }
    Ok(())
}

#[test]
fn random_payloads_never_panic() {
    let mut state = 0x9e37_79b9_7f4a_7c15;
    for round in 0..4000 {
        let payload = random_bytes(&mut state, round % 48);
        for kind in PACKET_TYPES {
            // Any result is fine; reaching the next iteration is the check.
            let _ = ServerPacket::decode(kind, &payload);
        }
    }
}

/// Terminal bytes and error text stay out of Debug output.
#[test]
fn server_packet_debug_shows_lengths_only() {
    assert_eq!(
        format!("{:?}", ServerPacket::Stdout(b"hunter2".to_vec())),
        "Stdout(7 bytes)"
    );
    assert_eq!(
        format!("{:?}", ServerPacket::Stderr(b"hunter2\n".to_vec())),
        "Stderr(8 bytes)"
    );
    let shown = format!(
        "{:?}",
        ServerPacket::InitialResponse {
            error: Some(String::from("hunter2")),
        }
    );
    assert!(!shown.contains("hunter2"), "{shown}");
}
