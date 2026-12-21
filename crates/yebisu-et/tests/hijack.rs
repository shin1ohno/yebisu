//! E1d, T9 (docs/et-transport.md, "Reconnection takeover"): etserver 7.1.1
//! lets a ConnectRequest without `supportsChallenge` take a live session's
//! connection with the client id alone, no passkey proof
//! (ET:src/base/ServerConnection.cpp:105-116, :217-238). This records that
//! behavior against a real etserver, so an upstream fix that changes it fails
//! here and is noticed, and records what the attacker gets: ciphertext only.
//! The client takes the connection back with its challenge handshake, and its
//! session goes on with nothing lost.
//!
//! CI's et-interop job runs it through scripts/et-interop.sh; it is ignored
//! elsewhere.

#[path = "support/etserver.rs"]
mod etserver;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use etserver::{
    Failure, LIMIT, TestResult, bootstrap, contains, counter, dial_to, exact_count, lines_of, open,
    read_to_end, read_until,
};
use prost::Message;
use yebisu_et::backed::{self, Receiver};
use yebisu_et::crypto::{Endpoint, Role};
use yebisu_et::proto::{
    CatchupBuffer, ConnectRequest, ConnectResponse, ConnectStatus, PROTOCOL_VERSION,
    SequenceHeader, ServerPacket,
};
use yebisu_et::wire::{Limit, MESSAGE_PREFIX_LEN, SealedPacket, Split, frame_message};

const LABEL: &str = "yebisu-et-hijack";
const COUNT: u32 = 150;

/// What the attacker got.
struct Takeover {
    /// The final ConnectResponse to the legacy request.
    response: ConnectResponse,
    /// etserver's CatchupBuffer entries: serialized packets.
    catchup: Vec<Vec<u8>>,
    /// The data stream etserver sent while the attacker held the connection.
    live: Vec<u8>,
    /// etserver closed the attacker's socket.
    closed: bool,
}

impl Takeover {
    /// Every byte the attacker received after the handshake.
    fn bytes(&self) -> Vec<u8> {
        let mut bytes: Vec<u8> = self.catchup.concat();
        bytes.extend_from_slice(&self.live);
        bytes
    }
}

fn read_message<M: Message + Default>(socket: &mut TcpStream, limit: Limit) -> Result<M, Failure> {
    let mut prefix = [0_u8; MESSAGE_PREFIX_LEN];
    socket.read_exact(&mut prefix)?;
    let length = usize::try_from(i64::from_le_bytes(prefix))?;
    if length > limit.max() {
        return Err(format!("a {length}-byte message").into());
    }
    let mut body = vec![0_u8; length];
    socket.read_exact(&mut body)?;
    Ok(M::decode(body.as_slice())?)
}

fn send<M: Message>(socket: &mut TcpStream, message: &M, limit: Limit) -> Result<(), Failure> {
    socket.write_all(&frame_message(&message.encode_to_vec(), limit)?)?;
    Ok(())
}

/// A peer that knows only the client id: the legacy ConnectRequest, then the
/// recovery of ET:src/base/Connection.cpp:119-216 from sequence 0, so that
/// etserver's catchup holds every packet it has sent. It then holds the
/// connection and records what arrives until etserver closes it.
fn take_over(server: SocketAddr, client_id: &str) -> Result<Takeover, Failure> {
    let mut socket = TcpStream::connect(server)?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    let request = ConnectRequest {
        client_id: Some(client_id.to_owned()),
        version: Some(PROTOCOL_VERSION),
        reset_intent: None,
        supports_challenge: None,
    };
    send(&mut socket, &request, Limit::Handshake)?;
    let response: ConnectResponse = read_message(&mut socket, Limit::Handshake)?;
    if response.status != Some(ConnectStatus::ReturningClient.wire()) {
        return Ok(Takeover {
            response,
            catchup: Vec::new(),
            live: Vec::new(),
            closed: false,
        });
    }
    let _server_header: SequenceHeader = read_message(&mut socket, Limit::Handshake)?;
    let header = SequenceHeader {
        sequence_number: Some(0),
        reset: None,
        reset_salt: None,
    };
    send(&mut socket, &header, Limit::Handshake)?;
    let catchup: CatchupBuffer = read_message(&mut socket, Limit::Catchup)?;
    send(&mut socket, &CatchupBuffer::default(), Limit::Catchup)?;
    socket.set_read_timeout(Some(Duration::from_millis(100)))?;
    let deadline = Instant::now() + LIMIT;
    let mut live = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];
    let mut closed = false;
    while Instant::now() < deadline {
        match socket.read(&mut chunk) {
            Ok(0) => {
                closed = true;
                break;
            }
            Ok(count) => live.extend_from_slice(chunk.get(..count).unwrap_or_default()),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            // A reset is a close too.
            Err(_) => {
                closed = true;
                break;
            }
        }
    }
    Ok(Takeover {
        response,
        catchup: catchup.buffer,
        live,
        closed,
    })
}

/// Opens what the attacker captured with the session's real passkey: the
/// catchup entries from sequence 0, then the live frames. The stdout this
/// yields shows the capture was the session's own traffic, sealed.
fn open_capture(takeover: &Takeover, passkey: &[u8]) -> Result<Vec<u8>, Failure> {
    let passkey = yebisu_et::secret::Passkey::from_ascii(passkey)?;
    let Endpoint { opener, .. } = Endpoint::new(passkey, Role::Client)?;
    let mut receiver = Receiver::new(opener);
    let mut stdout = Vec::new();
    let mut packets: Vec<Vec<u8>> = takeover.catchup.clone();
    let mut rest = takeover.live.as_slice();
    while let Split::Frame { body, used } = backed::split_data_packet(rest)? {
        packets.push(body.to_vec());
        rest = rest.get(used..).unwrap_or_default();
    }
    for packet in &packets {
        // Every packet on the wire is sealed: flag 1, a known type.
        SealedPacket::parse(packet)?;
        if let ServerPacket::Stdout(bytes) = receiver.open(packet)? {
            stdout.extend(bytes);
        }
    }
    Ok(stdout)
}

#[test]
#[ignore = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI"]
fn a_legacy_request_takes_the_connection_and_the_client_takes_it_back() -> TestResult {
    let server = etserver::etserver()?;
    let credentials = bootstrap()?;
    let (mut stream, handle) = open(
        &credentials,
        credentials.passkey()?,
        &counter(LABEL, COUNT, "0.1"),
        dial_to(server),
    )?;
    let mut output = read_until(&mut stream, |read| lines_of(read) >= 20)?;
    assert_eq!(handle.losses(), 0);

    let id = credentials.id.clone();
    let attacker = thread::spawn(move || take_over(server, &id).map_err(|error| error.to_string()));
    output.extend(read_to_end(&mut stream)?);
    let takeover = attacker.join().map_err(|_| "the attacker panicked")??;

    // The takeover: no challenge, no proof, and the live session answered.
    assert_eq!(
        takeover.response.status,
        Some(ConnectStatus::ReturningClient.wire())
    );
    assert!(takeover.response.auth_challenge.is_none());
    assert!(takeover.response.reset_proof.is_none());
    assert!(
        takeover.catchup.len() >= 20,
        "the catchup held {} packets",
        takeover.catchup.len()
    );
    // etserver closed the genuine socket: the client lost the connection and
    // took it back with its challenge handshake, which closed the attacker's.
    assert!(handle.losses() >= 1, "the client never lost the connection");
    assert!(takeover.closed, "etserver never gave the connection back");

    // Nothing was lost, repeated or reordered across both swaps.
    exact_count(&output, LABEL, COUNT)?;
    assert_eq!(handle.exit_status(), Some(0));

    // The attacker's bytes do not hold the plaintext...
    let captured = takeover.bytes();
    assert!(
        contains(&output, LABEL.as_bytes()),
        "control: the plaintext holds the label"
    );
    assert!(
        !contains(&captured, LABEL.as_bytes()),
        "the attacker read plaintext"
    );
    for line in String::from_utf8_lossy(&output).lines() {
        assert!(
            !contains(&captured, line.as_bytes()),
            "the attacker read {line:?}"
        );
    }
    // ...but are the session's own traffic, sealed under its passkey.
    let opened = open_capture(&takeover, credentials.passkey.as_bytes())?;
    assert!(
        lines_of(&opened) >= 20 && output.starts_with(&opened),
        "the capture opened to {} bytes that are not the session's output",
        opened.len()
    );
    Ok(())
}
