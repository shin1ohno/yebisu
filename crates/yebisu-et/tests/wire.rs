//! Framing of untrusted bytes, against frames generated from ET's reader and
//! writer at et-v7.1.1 and libsodium.

#[path = "support/hex.rs"]
mod hex;
#[path = "support/wire_vectors.rs"]
mod vectors;

use hex::hex;
use yebisu_et::Error;
use yebisu_et::crypto::{Endpoint, Role};
use yebisu_et::proto::{PacketType, ServerPacket};
use yebisu_et::secret::Passkey;
use yebisu_et::wire::{
    Limit, MAX_PACKET_LEN, MESSAGE_PREFIX_LEN, PACKET_HEADER_LEN, PACKET_PREFIX_LEN, SealedPacket,
    Split, TAG_LEN, frame_message, split_message, split_packet,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn client() -> Result<Endpoint, Error> {
    Endpoint::new(
        Passkey::from_ascii(vectors::PASSKEY.as_bytes())?,
        Role::Client,
    )
}

fn message_prefix(length: i64) -> Vec<u8> {
    length.to_le_bytes().to_vec()
}

fn packet_prefix(length: u32) -> Vec<u8> {
    length.to_be_bytes().to_vec()
}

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
fn limits_match_upstream() {
    assert_eq!(Limit::Handshake.max(), vectors::MAX_HANDSHAKE);
    assert_eq!(Limit::Catchup.max(), vectors::MAX_CATCHUP);
    assert_eq!(MAX_PACKET_LEN, vectors::MAX_PACKET);
    assert_eq!(PACKET_HEADER_LEN, vectors::PACKET_HEADER);
}

#[test]
fn message_frame_matches_upstream() -> TestResult {
    let body = hex(vectors::CONNECT_REQUEST)?;
    let frame = frame_message(&body, Limit::Handshake)?;
    assert_eq!(frame, hex(vectors::MESSAGE_FRAME)?);
    assert_eq!(
        split_message(&frame, Limit::Handshake)?,
        Split::Frame {
            body: &body,
            used: frame.len()
        }
    );
    Ok(())
}

#[test]
fn split_message_waits_for_the_whole_frame() -> TestResult {
    let frame = hex(vectors::MESSAGE_FRAME)?;
    for cut in 0..frame.len() {
        assert_eq!(
            split_message(&frame[..cut], Limit::Handshake)?,
            Split::Incomplete,
            "cut {cut}"
        );
    }
    let mut stream = frame.clone();
    stream.extend_from_slice(&frame);
    assert_eq!(
        split_message(&stream, Limit::Handshake)?,
        Split::Frame {
            body: &frame[MESSAGE_PREFIX_LEN..],
            used: frame.len()
        }
    );
    Ok(())
}

#[test]
fn empty_message_is_a_frame() -> TestResult {
    assert_eq!(
        split_message(&message_prefix(0), Limit::Handshake)?,
        Split::Frame {
            body: &[],
            used: MESSAGE_PREFIX_LEN
        }
    );
    Ok(())
}

/// A declared length outside the limit fails on the prefix alone, so a peer
/// cannot make the reader wait for, or buffer, a body it will refuse (T12).
#[test]
fn message_lengths_outside_the_limit_are_refused_at_once() -> TestResult {
    for (limit, length) in [
        (Limit::Handshake, -1),
        (Limit::Handshake, i64::MIN),
        (Limit::Handshake, i64::MAX),
        (Limit::Handshake, 4097),
        (Limit::Catchup, -1),
        (Limit::Catchup, 144 * 1024 * 1024 + 1),
    ] {
        assert!(
            matches!(
                split_message(&message_prefix(length), limit),
                Err(Error::MessageLength { length: refused, max }) if refused == length && max == limit.max()
            ),
            "{limit:?} {length}"
        );
    }
    for (limit, length) in [
        (Limit::Handshake, 4096),
        (Limit::Catchup, 144 * 1024 * 1024),
    ] {
        assert_eq!(
            split_message(&message_prefix(length), limit)?,
            Split::Incomplete,
            "{limit:?} {length}"
        );
    }
    Ok(())
}

#[test]
fn frame_message_refuses_oversize() -> TestResult {
    assert_eq!(
        frame_message(&[0; 4096], Limit::Handshake)?.len(),
        MESSAGE_PREFIX_LEN + 4096
    );
    assert!(matches!(
        frame_message(&[0; 4097], Limit::Handshake),
        Err(Error::Oversize {
            length: 4097,
            max: 4096
        })
    ));
    Ok(())
}

#[test]
fn packet_frame_matches_upstream() -> TestResult {
    let sealed = client()?.sealer.seal(PacketType::KeepAlive, &[])?;
    assert_eq!(sealed.frame()?, hex(vectors::PACKET_FRAME)?);
    Ok(())
}

/// A server frame, end to end: split, parse, open, decode.
#[test]
fn server_frame_opens_to_terminal_output() -> TestResult {
    let frame = hex(vectors::SERVER_FRAME)?;
    let Split::Frame { body, used } = split_packet(&frame)? else {
        return Err("the whole frame did not split".into());
    };
    assert_eq!(used, frame.len());
    let packet = SealedPacket::parse(body)?;
    assert_eq!(packet.kind(), PacketType::TerminalBuffer);
    assert_eq!(packet.ciphertext(), &body[PACKET_HEADER_LEN..]);
    assert_eq!(packet.serialize(), body);
    assert_eq!(packet.frame()?, frame);
    let payload = client()?.opener.open(&packet)?;
    assert_eq!(
        ServerPacket::decode(packet.kind(), &payload)?,
        ServerPacket::Stdout(b"hello\n".to_vec())
    );
    Ok(())
}

#[test]
fn split_packet_waits_for_the_whole_frame() -> TestResult {
    let frame = hex(vectors::SERVER_FRAME)?;
    for cut in 0..frame.len() {
        assert_eq!(split_packet(&frame[..cut])?, Split::Incomplete, "cut {cut}");
    }
    Ok(())
}

/// ET's reader refuses a length below the header or above 128 MiB
/// (ET:src/base/BackedReader.cpp:74-81); so does this one, on the prefix.
#[test]
fn packet_lengths_outside_the_bounds_are_refused_at_once() -> TestResult {
    let over = u32::try_from(MAX_PACKET_LEN + 1)?;
    for length in [0, 1, over, u32::MAX] {
        assert!(
            matches!(
                split_packet(&packet_prefix(length)),
                Err(Error::PacketLength(refused)) if refused == length
            ),
            "length {length}"
        );
    }
    let max = u32::try_from(MAX_PACKET_LEN)?;
    for length in [2, max] {
        assert_eq!(
            split_packet(&packet_prefix(length))?,
            Split::Incomplete,
            "length {length}"
        );
    }
    Ok(())
}

#[test]
fn parse_refuses_malformed_packets() -> TestResult {
    let tag = [0x5a; TAG_LEN];
    let packet = |flag: u8, kind: u8, ciphertext: &[u8]| [&[flag, kind][..], ciphertext].concat();
    assert!(matches!(
        SealedPacket::parse(&[]),
        Err(Error::ShortPacket(0))
    ));
    assert!(matches!(
        SealedPacket::parse(&[1]),
        Err(Error::ShortPacket(1))
    ));
    for flag in [0, 2, 0xff] {
        assert!(
            matches!(
                SealedPacket::parse(&packet(flag, 1, &tag[..])),
                Err(Error::EncryptionFlag(refused)) if refused == flag
            ),
            "flag {flag}"
        );
    }
    assert!(matches!(
        SealedPacket::parse(&packet(1, 3, &tag[..])),
        Err(Error::UnknownPacketType(3))
    ));
    assert!(matches!(
        SealedPacket::parse(&packet(1, 1, &tag[1..])),
        Err(Error::ShortCiphertext(15))
    ));
    let parsed = SealedPacket::parse(&packet(1, 1, &tag[..]))?;
    assert_eq!(parsed.kind(), PacketType::TerminalBuffer);
    assert_eq!(parsed.ciphertext(), &tag[..]);
    Ok(())
}

/// Any bytes: no panic, and a frame never reaches past its buffer.
#[test]
fn random_input_never_panics() {
    let mut state = 0x2545_f491_4f6c_dd1d;
    for round in 0..20_000 {
        let mut buf = random_bytes(&mut state, round % 64);
        // Small declared lengths, so whole frames turn up too.
        if round % 3 == 0 && buf.len() > MESSAGE_PREFIX_LEN {
            buf[1..MESSAGE_PREFIX_LEN].fill(0);
        }
        if round % 3 == 1 && buf.len() > PACKET_PREFIX_LEN {
            buf[..PACKET_PREFIX_LEN - 1].fill(0);
        }
        for limit in [Limit::Handshake, Limit::Catchup] {
            if let Ok(Split::Frame { body, used }) = split_message(&buf, limit) {
                assert!(used <= buf.len());
                assert_eq!(body, &buf[MESSAGE_PREFIX_LEN..used]);
            }
        }
        if let Ok(Split::Frame { body, used }) = split_packet(&buf) {
            assert!(used <= buf.len());
            assert_eq!(body, &buf[PACKET_PREFIX_LEN..used]);
            // Any result is fine; reaching the next iteration is the check.
            let _ = SealedPacket::parse(body);
        }
        let _ = SealedPacket::parse(&buf);
    }
}
