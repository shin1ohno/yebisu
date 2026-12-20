//! Sequence and catchup recovery: this client's bounds, the backup's answers,
//! and a receiver that counts only packets that authenticate, decode as their
//! type and fit the session's order (T13, T15).

use prost::Message;
use yebisu_et::Error;
use yebisu_et::backed::{
    BACKUP_LIMIT, Backup, CATCHUP_BUDGET, MAX_DATA_PACKET, Receiver, catchup_entry,
    read_sequence_header, sequence_header, split_catchup, split_data_packet,
};
use yebisu_et::crypto::{Endpoint, Role, Sealer};
use yebisu_et::proto::{
    CatchupBuffer, InitialResponse, PacketType, SequenceHeader, ServerPacket, TerminalBuffer,
};
use yebisu_et::secret::Passkey;
use yebisu_et::wire::{Limit, PACKET_HEADER_LEN, Split, split_message};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PASSKEY: &[u8] = b"Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Ya";

/// etserver's sealer and this client's receiver, keyed alike.
fn pair() -> Result<(Sealer, Receiver), Error> {
    let server = Endpoint::new(Passkey::from_ascii(PASSKEY)?, Role::Server)?;
    let client = Endpoint::new(Passkey::from_ascii(PASSKEY)?, Role::Client)?;
    Ok((server.sealer, Receiver::new(client.opener)))
}

fn stdout(bytes: &[u8]) -> Vec<u8> {
    TerminalBuffer {
        buffer: Some(bytes.to_vec()),
        is_stderr: None,
    }
    .encode_to_vec()
}

/// A started receiver, and the sealer whose next packet it expects.
fn started() -> Result<(Sealer, Receiver), Box<dyn std::error::Error>> {
    let (mut sealer, mut receiver) = pair()?;
    let initial = InitialResponse { error: None }.encode_to_vec();
    let packet = sealer.seal(PacketType::InitialResponse, &initial)?;
    assert!(matches!(
        receiver.open(&packet.serialize())?,
        ServerPacket::InitialResponse { error: None }
    ));
    assert!(receiver.started());
    Ok((sealer, receiver))
}

#[test]
fn data_packets_above_the_cap_are_refused_at_once() -> TestResult {
    let at_cap = u32::try_from(MAX_DATA_PACKET)?.to_be_bytes();
    assert_eq!(split_data_packet(&at_cap)?, Split::Incomplete);
    let above = u32::try_from(MAX_DATA_PACKET + 1)?.to_be_bytes();
    assert!(matches!(
        split_data_packet(&above),
        Err(Error::DataPacketTooLarge { length, max })
            if length == MAX_DATA_PACKET + 1 && max == MAX_DATA_PACKET
    ));
    // ET's own limits still hold below the cap.
    assert!(matches!(
        split_data_packet(&1_u32.to_be_bytes()),
        Err(Error::PacketLength(1))
    ));
    Ok(())
}

#[test]
fn catchups_above_the_budget_are_refused_at_once() -> TestResult {
    let at_budget = i64::try_from(CATCHUP_BUDGET)?.to_le_bytes();
    assert_eq!(split_catchup(&at_budget)?, Split::Incomplete);
    let above = i64::try_from(CATCHUP_BUDGET + 1)?.to_le_bytes();
    assert!(matches!(
        split_catchup(&above),
        Err(Error::CatchupTooLarge { length, budget })
            if length == CATCHUP_BUDGET + 1 && budget == CATCHUP_BUDGET
    ));
    assert!(matches!(
        split_catchup(&(-1_i64).to_le_bytes()),
        Err(Error::MessageLength { length: -1, .. })
    ));
    Ok(())
}

#[test]
fn catchup_entries_are_read_one_at_a_time() -> TestResult {
    let entries = vec![vec![1, 1, 7], Vec::new(), vec![2; 300]];
    let body = CatchupBuffer {
        buffer: entries.clone(),
    }
    .encode_to_vec();
    let mut offset = 0;
    let mut read = Vec::new();
    while let Some((entry, next)) = catchup_entry(&body, offset)? {
        read.push(entry.to_vec());
        offset = next;
    }
    assert_eq!(read, entries);
    assert_eq!(offset, body.len());
    assert!(catchup_entry(&[], 0)?.is_none());
    Ok(())
}

#[test]
fn malformed_catchups_are_refused() {
    // Another field, a varint that never ends, an entry past the end.
    assert!(matches!(
        catchup_entry(&[0x12, 0x00], 0),
        Err(Error::CatchupEncoding)
    ));
    assert!(matches!(
        catchup_entry(&[0x0a, 0x80, 0x80], 0),
        Err(Error::CatchupEncoding)
    ));
    assert!(matches!(
        catchup_entry(&[0x0a, 0x05, 1, 2], 0),
        Err(Error::CatchupEncoding)
    ));
    assert!(matches!(
        catchup_entry(&[0x0a, 0x00], 3),
        Err(Error::CatchupEncoding)
    ));
    // An entry declared above the data packet cap, before its bytes arrive.
    let mut declared = vec![0x0a];
    let mut length = MAX_DATA_PACKET + 1;
    while length >= 0x80 {
        declared.push(u8::try_from(length & 0x7f).unwrap_or(0) | 0x80);
        length >>= 7;
    }
    declared.push(u8::try_from(length).unwrap_or(0));
    assert!(matches!(
        catchup_entry(&declared, 0),
        Err(Error::DataPacketTooLarge { .. })
    ));
}

#[test]
fn sequence_headers_round_trip_and_refuse_resets() -> TestResult {
    let frame = sequence_header(5)?;
    let Split::Frame { body, .. } = split_message(&frame, Limit::Handshake)? else {
        return Err("incomplete header".into());
    };
    assert_eq!(read_sequence_header(body)?, 5);
    let header = |reset: Option<bool>, salt: Option<Vec<u8>>, sequence: Option<i32>| {
        SequenceHeader {
            sequence_number: sequence,
            reset,
            reset_salt: salt,
        }
        .encode_to_vec()
    };
    assert_eq!(
        read_sequence_header(&header(Some(false), Some(Vec::new()), Some(3)))?,
        3
    );
    assert!(matches!(
        read_sequence_header(&header(Some(true), None, Some(0))),
        Err(Error::UnexpectedReset)
    ));
    assert!(matches!(
        read_sequence_header(&header(None, Some(vec![1; 32]), Some(0))),
        Err(Error::UnexpectedReset)
    ));
    assert!(matches!(
        read_sequence_header(&header(None, None, Some(-2))),
        Err(Error::NegativeSequence(-2))
    ));
    assert!(matches!(
        read_sequence_header(&header(None, None, None)),
        Err(Error::MissingField { .. })
    ));
    Ok(())
}

fn catchup_of(backup: &Backup, claimed: u64) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    let frame = backup.catchup(claimed)?;
    let Split::Frame { body, .. } = split_message(&frame, Limit::Catchup)? else {
        return Err("incomplete catchup".into());
    };
    Ok(CatchupBuffer::decode(body)?.buffer)
}

#[test]
fn the_backup_serves_exactly_what_the_peer_misses() -> TestResult {
    let (mut sealer, _) = pair()?;
    let mut backup = Backup::default();
    let mut sent = Vec::new();
    for index in 0..5_u8 {
        let packet = sealer.seal(PacketType::TerminalBuffer, &stdout(&[index]))?;
        backup.push(&packet);
        sent.push(packet.serialize());
    }
    assert_eq!(backup.sent(), 5);
    assert_eq!(catchup_of(&backup, 2)?, sent.get(2..).unwrap_or_default());
    assert_eq!(catchup_of(&backup, 0)?, sent);
    assert!(catchup_of(&backup, 5)?.is_empty());
    Ok(())
}

#[test]
fn a_peer_ahead_is_refused() -> TestResult {
    let (mut sealer, _) = pair()?;
    let mut backup = Backup::default();
    backup.push(&sealer.seal(PacketType::KeepAlive, &[])?);
    assert!(matches!(
        backup.catchup(2),
        Err(Error::SequenceAhead {
            claimed: 2,
            sent: 1
        })
    ));
    Ok(())
}

#[test]
fn the_backup_stays_bounded() -> TestResult {
    let (mut sealer, _) = pair()?;
    let mut backup = Backup::default();
    let chunk = vec![0x41; 64 * 1024];
    let packets = BACKUP_LIMIT / chunk.len() + 8;
    for _ in 0..packets {
        backup.push(&sealer.seal(PacketType::TerminalBuffer, &stdout(&chunk))?);
        assert!(backup.kept_bytes() <= BACKUP_LIMIT);
    }
    assert!(backup.kept_bytes() > BACKUP_LIMIT - 2 * chunk.len());
    // The trimmed packets cannot be served any more.
    assert!(matches!(
        backup.catchup(0),
        Err(Error::CatchupUnavailable { wanted: 1, .. })
    ));
    assert_eq!(catchup_of(&backup, backup.sent() - 1)?.len(), 1);
    Ok(())
}

/// ET:src/terminal/TerminalServer.cpp:417-418: INITIAL_RESPONSE comes first.
/// An empty payload decodes both as KEEP_ALIVE and as INITIAL_RESPONSE, so a
/// rewritten type byte must not start the session or count.
#[test]
fn the_first_packet_must_be_the_initial_response() -> TestResult {
    let (mut sealer, mut receiver) = pair()?;
    let initial = sealer.seal(PacketType::InitialResponse, &[])?;
    let mut rewritten = initial.serialize();
    if let Some(kind) = rewritten.get_mut(1) {
        *kind = PacketType::KeepAlive.byte();
    }
    assert!(matches!(
        receiver.open(&rewritten),
        Err(Error::OutOfOrder(0))
    ));
    assert_eq!(receiver.opened(), 0);
    assert!(!receiver.started());
    assert!(matches!(
        receiver.open(&initial.serialize())?,
        ServerPacket::InitialResponse { error: None }
    ));
    assert_eq!(receiver.opened(), 1);
    Ok(())
}

#[test]
fn a_second_initial_response_is_out_of_order() -> TestResult {
    let (mut sealer, mut receiver) = started()?;
    let echo = sealer.seal(PacketType::KeepAlive, &[])?;
    let mut rewritten = echo.serialize();
    if let Some(kind) = rewritten.get_mut(1) {
        *kind = PacketType::InitialResponse.byte();
    }
    assert!(matches!(
        receiver.open(&rewritten),
        Err(Error::OutOfOrder(252))
    ));
    assert_eq!(receiver.opened(), 1);
    assert_eq!(receiver.open(&echo.serialize())?, ServerPacket::KeepAlive);
    assert_eq!(receiver.opened(), 2);
    Ok(())
}

/// T15: the type byte has no MAC. A packet whose type was rewritten decrypts
/// but does not decode as its new type; it leaves the count where it was, so
/// the next recovery asks for the genuine packet again.
#[test]
fn a_rewritten_type_leaves_the_count() -> TestResult {
    let (mut sealer, mut receiver) = started()?;
    let packet = sealer.seal(PacketType::TerminalBuffer, &stdout(b"hello"))?;
    for kind in [PacketType::KeepAlive, PacketType::TerminalExitStatus] {
        let mut rewritten = packet.serialize();
        if let Some(byte) = rewritten.get_mut(1) {
            *byte = kind.byte();
        }
        assert!(receiver.open(&rewritten).is_err());
        assert_eq!(receiver.opened(), 1);
    }
    assert_eq!(
        receiver.open(&packet.serialize())?,
        ServerPacket::Stdout(b"hello".to_vec())
    );
    assert_eq!(receiver.opened(), 2);
    Ok(())
}

#[test]
fn a_rewritten_flag_leaves_the_count() -> TestResult {
    let (mut sealer, mut receiver) = started()?;
    let packet = sealer.seal(PacketType::TerminalBuffer, &stdout(b"hello"))?;
    let mut rewritten = packet.serialize();
    if let Some(flag) = rewritten.first_mut() {
        *flag = 0;
    }
    assert!(matches!(
        receiver.open(&rewritten),
        Err(Error::EncryptionFlag(0))
    ));
    assert_eq!(receiver.opened(), 1);
    assert_eq!(
        receiver.open(&packet.serialize())?,
        ServerPacket::Stdout(b"hello".to_vec())
    );
    Ok(())
}

#[test]
fn a_forged_packet_leaves_the_count() -> TestResult {
    let (mut sealer, mut receiver) = started()?;
    let packet = sealer.seal(PacketType::TerminalBuffer, &stdout(b"hello"))?;
    let mut forged = packet.serialize();
    if let Some(byte) = forged.get_mut(PACKET_HEADER_LEN + 20) {
        *byte ^= 1;
    }
    assert!(matches!(receiver.open(&forged), Err(Error::Authentication)));
    assert_eq!(receiver.opened(), 1);
    assert_eq!(
        receiver.open(&packet.serialize())?,
        ServerPacket::Stdout(b"hello".to_vec())
    );
    Ok(())
}
