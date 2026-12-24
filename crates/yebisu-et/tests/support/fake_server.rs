//! A fake etserver for the handshake, session and stream tests: the server
//! side of ET:src/base/ServerConnection.cpp:60-267, ET:src/base/Connection.cpp
//! :119-216 and ET:src/terminal/TerminalServer.cpp, without IO. Its proofs are
//! built here from CryptoHandler.cpp's message layout, apart from the crate's
//! Prover. [`serve`] runs it on a localhost TCP listener for the stream tests.

#![allow(dead_code)]

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use prost::Message;
use yebisu_et::Error;
use yebisu_et::backed::Backup;
use yebisu_et::crypto::{CHALLENGE_LEN, Endpoint, Opener, Role, SALT_LEN, Sealer, keyed_hash};
use yebisu_et::proto::{
    CatchupBuffer, ConnectAuth, ConnectRequest, ConnectResponse, ConnectStatus, InitialPayload,
    InitialResponse, PROTOCOL_VERSION, PacketType, SESSION_KILL_ACK, SequenceHeader,
    TerminalBuffer, TerminalExitStatus, TerminalInfo,
};
use yebisu_et::secret::{ClientId, PASSKEY_LEN, Passkey};
use yebisu_et::session::{Session, Status, Timing};
use yebisu_et::wire::{Limit, SealedPacket, Split, frame_message, split_message, split_packet};

pub const PASSKEY: &[u8; PASSKEY_LEN] = b"Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Ya";
pub const CLIENT_ID: &[u8; 16] = b"Ab3dE5gH7jK9mN1p";
/// TerminalInfo.Command.KILL_SESSION (ET:proto/ETerminal.proto:36-39).
const KILL_SESSION: i32 = 1;

/// How the fake answers the next handshakes, for the hostile cases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answer {
    #[default]
    Honest,
    /// The first answer carries this status, if any, and no challenge.
    NoChallenge(Option<i32>),
    /// The final answer carries this status, proven.
    Status(ConnectStatus),
    /// The final answer requires a reset, proven, with a salt.
    Reset,
    /// The final answer's proof has one bit flipped.
    BadProof,
    /// The SequenceHeader asks for a reset.
    SequenceReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Closed,
    Request,
    Auth,
    Sequence,
    Catchup,
    Live,
}

pub struct FakeServer {
    sealer: Sealer,
    opener: Opener,
    backup: Backup,
    phase: Phase,
    challenge: [u8; CHALLENGE_LEN],
    known: bool,
    started: bool,
    received: Vec<u8>,
    transmit: Vec<u8>,
    deferred: Vec<(PacketType, Vec<u8>)>,
    pub connections: usize,
    pub answer: Answer,
    pub echo: bool,
    pub input: Vec<u8>,
    pub keep_alives: usize,
    pub killed: bool,
    pub payload: Option<InitialPayload>,
    pub first_kind: Option<PacketType>,
    pub refusals: Vec<String>,
}

impl FakeServer {
    pub fn new() -> Result<Self, Error> {
        let Endpoint { sealer, opener, .. } =
            Endpoint::new(Passkey::from_ascii(PASSKEY)?, Role::Server)?;
        Ok(Self {
            sealer,
            opener,
            backup: Backup::default(),
            phase: Phase::Closed,
            challenge: [0; CHALLENGE_LEN],
            known: false,
            started: false,
            received: Vec::new(),
            transmit: Vec::new(),
            deferred: Vec::new(),
            connections: 0,
            answer: Answer::Honest,
            echo: true,
            input: Vec::new(),
            keep_alives: 0,
            killed: false,
            payload: None,
            first_kind: None,
            refusals: Vec::new(),
        })
    }

    /// A new connection replaces the current one, as a recovery does
    /// (ET:src/base/ServerClientConnection.cpp:71-78).
    pub fn accept(&mut self) {
        self.close();
        self.connections += 1;
        // A fresh challenge per connection, as randombytes_buf gives.
        self.challenge = [u8::try_from(self.connections % 251).unwrap_or(0); CHALLENGE_LEN];
        self.challenge[0] = 0xc5;
        self.phase = Phase::Request;
    }

    /// The connection is gone. Output sealed meanwhile waits for a catchup.
    pub fn close(&mut self) {
        self.phase = Phase::Closed;
        self.received.clear();
        self.transmit.clear();
        let deferred = std::mem::take(&mut self.deferred);
        for (kind, plaintext) in deferred {
            self.refuse_on_error(|server| server.seal(kind, &plaintext));
        }
    }

    pub fn connected(&self) -> bool {
        self.phase != Phase::Closed
    }

    pub fn live(&self) -> bool {
        self.phase == Phase::Live
    }

    /// Packets the fake has sealed so far.
    pub fn sealed(&self) -> u64 {
        self.backup.sent()
    }

    /// Client packets the fake has opened so far.
    pub fn opened(&self) -> u64 {
        self.opener.opened()
    }

    pub fn take_transmit(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.transmit)
    }

    pub fn receive(&mut self, bytes: &[u8]) {
        if self.phase == Phase::Closed {
            return;
        }
        self.received.extend_from_slice(bytes);
        loop {
            match self.step() {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    self.refusals.push(error.to_string());
                    self.close();
                    break;
                }
            }
        }
    }

    pub fn send_stdout(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.send_buffer(bytes, false)
    }

    pub fn send_stderr(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.send_buffer(bytes, true)
    }

    pub fn send_exit(&mut self, code: i32) -> Result<(), Error> {
        let status = TerminalExitStatus {
            exitcode: Some(code),
        };
        self.send(PacketType::TerminalExitStatus, status.encode_to_vec())
    }

    fn send_buffer(&mut self, bytes: &[u8], is_stderr: bool) -> Result<(), Error> {
        let buffer = TerminalBuffer {
            buffer: Some(bytes.to_vec()),
            is_stderr: Some(is_stderr),
        };
        self.send(PacketType::TerminalBuffer, buffer.encode_to_vec())
    }

    /// Output written during a handshake or recovery waits until the
    /// recovery is done, as BackedWriter::write waits for the recover mutex.
    fn send(&mut self, kind: PacketType, plaintext: Vec<u8>) -> Result<(), Error> {
        match self.phase {
            Phase::Live | Phase::Closed => self.seal(kind, &plaintext),
            _ => {
                self.deferred.push((kind, plaintext));
                Ok(())
            }
        }
    }

    fn seal(&mut self, kind: PacketType, plaintext: &[u8]) -> Result<(), Error> {
        let packet = self.sealer.seal(kind, plaintext)?;
        self.backup.push(&packet);
        if self.phase == Phase::Live {
            self.transmit.extend_from_slice(&packet.frame()?);
        }
        Ok(())
    }

    fn refuse_on_error(&mut self, action: impl FnOnce(&mut Self) -> Result<(), Error>) {
        if let Err(error) = action(self) {
            self.refusals.push(error.to_string());
        }
    }

    fn go_live(&mut self) -> Result<(), Error> {
        self.phase = Phase::Live;
        for (kind, plaintext) in std::mem::take(&mut self.deferred) {
            self.seal(kind, &plaintext)?;
        }
        Ok(())
    }

    fn message(&mut self, limit: Limit) -> Result<Option<Vec<u8>>, Error> {
        let (body, used) = match split_message(&self.received, limit)? {
            Split::Incomplete => return Ok(None),
            Split::Frame { body, used } => (body.to_vec(), used),
        };
        self.received.drain(..used);
        Ok(Some(body))
    }

    fn send_message(&mut self, message: &impl Message, limit: Limit) -> Result<(), Error> {
        let frame = frame_message(&message.encode_to_vec(), limit)?;
        self.transmit.extend_from_slice(&frame);
        Ok(())
    }

    fn step(&mut self) -> Result<bool, Error> {
        match self.phase {
            Phase::Closed => Ok(false),
            Phase::Request => {
                let Some(body) = self.message(Limit::Handshake)? else {
                    return Ok(false);
                };
                self.on_request(&body)?;
                Ok(true)
            }
            Phase::Auth => {
                let Some(body) = self.message(Limit::Handshake)? else {
                    return Ok(false);
                };
                self.on_auth(&body)?;
                Ok(true)
            }
            Phase::Sequence => {
                let Some(body) = self.message(Limit::Handshake)? else {
                    return Ok(false);
                };
                let header = SequenceHeader::decode(body.as_slice())?;
                let claimed = u64::try_from(header.sequence_number.unwrap_or(-1))
                    .map_err(|_| Error::NegativeSequence(-1))?;
                let catchup = self.backup.catchup(claimed)?;
                self.transmit.extend_from_slice(&catchup);
                self.phase = Phase::Catchup;
                Ok(true)
            }
            Phase::Catchup => {
                let Some(body) = self.message(Limit::Catchup)? else {
                    return Ok(false);
                };
                let catchup = CatchupBuffer::decode(body.as_slice())?;
                self.go_live()?;
                for entry in catchup.buffer {
                    self.open(&entry)?;
                }
                Ok(true)
            }
            Phase::Live => {
                let (serialized, used) = match split_packet(&self.received)? {
                    Split::Incomplete => return Ok(false),
                    Split::Frame { body, used } => (body.to_vec(), used),
                };
                self.received.drain(..used);
                self.open(&serialized)?;
                Ok(true)
            }
        }
    }

    fn on_request(&mut self, body: &[u8]) -> Result<(), Error> {
        let request = ConnectRequest::decode(body)?;
        let expected_id = std::str::from_utf8(CLIENT_ID).map_err(|_| Error::ClientId)?;
        if request.client_id.as_deref() != Some(expected_id)
            || request.version != Some(PROTOCOL_VERSION)
            || request.supports_challenge != Some(true)
            || request.reset_intent != Some(false)
        {
            self.refusals.push("unexpected ConnectRequest".to_owned());
        }
        if let Answer::NoChallenge(status) = self.answer {
            let response = ConnectResponse {
                status,
                ..ConnectResponse::default()
            };
            self.send_message(&response, Limit::Handshake)?;
            self.phase = Phase::Closed;
            return Ok(());
        }
        let response = ConnectResponse {
            auth_challenge: Some(self.challenge.to_vec()),
            ..ConnectResponse::default()
        };
        self.send_message(&response, Limit::Handshake)?;
        self.phase = Phase::Auth;
        Ok(())
    }

    fn on_auth(&mut self, body: &[u8]) -> Result<(), Error> {
        let auth = ConnectAuth::decode(body)?;
        let expected = self.connection_proof()?;
        if auth.proof.as_deref() != Some(expected.as_slice()) {
            // ET:src/base/ServerConnection.cpp:154-160.
            let response = ConnectResponse {
                status: Some(ConnectStatus::InvalidKey.wire()),
                error: Some("Client authentication failed".to_owned()),
                ..ConnectResponse::default()
            };
            self.send_message(&response, Limit::Handshake)?;
            self.refusals.push("bad connection proof".to_owned());
            self.phase = Phase::Closed;
            return Ok(());
        }
        let returning = self.known;
        let mut status = if returning {
            ConnectStatus::ReturningClient
        } else {
            ConnectStatus::NewClient
        };
        let mut reset = false;
        let mut salt = Vec::new();
        match self.answer {
            Answer::Status(forced) => status = forced,
            Answer::Reset => {
                reset = true;
                salt = vec![7; SALT_LEN];
            }
            _ => {}
        }
        let mut proof = self.reset_proof(status, reset, &salt)?;
        if self.answer == Answer::BadProof {
            proof[0] ^= 1;
        }
        let response = ConnectResponse {
            status: Some(status.wire()),
            reset_required: Some(reset),
            reset_proof: Some(proof.to_vec()),
            reset_salt: (!salt.is_empty()).then_some(salt),
            ..ConnectResponse::default()
        };
        self.send_message(&response, Limit::Handshake)?;
        if !matches!(self.answer, Answer::Honest | Answer::SequenceReset) {
            // A client must stop after a hostile final answer.
            self.phase = Phase::Closed;
            return Ok(());
        }
        if returning {
            // Both sides write their SequenceHeader first
            // (ET:src/base/Connection.cpp:141-151).
            let opened =
                i32::try_from(self.opener.opened()).map_err(|_| Error::CounterExhausted)?;
            let header = SequenceHeader {
                sequence_number: Some(opened),
                reset: (self.answer == Answer::SequenceReset).then_some(true),
                reset_salt: None,
            };
            self.send_message(&header, Limit::Handshake)?;
            self.phase = Phase::Sequence;
        } else {
            self.known = true;
            self.go_live()?;
        }
        Ok(())
    }

    fn open(&mut self, serialized: &[u8]) -> Result<(), Error> {
        let packet = SealedPacket::parse(serialized)?;
        let plaintext = self.opener.open(&packet)?;
        if self.first_kind.is_none() {
            self.first_kind = Some(packet.kind());
        }
        if !self.started {
            // ET:src/terminal/TerminalServer.cpp:796-799.
            if packet.kind() != PacketType::InitialPayload {
                self.refusals
                    .push("first packet is not INITIAL_PAYLOAD".to_owned());
                self.close();
                return Ok(());
            }
            self.payload = Some(InitialPayload::decode(plaintext.as_slice())?);
            self.started = true;
            let response = InitialResponse { error: None };
            return self.seal(PacketType::InitialResponse, &response.encode_to_vec());
        }
        match packet.kind() {
            PacketType::KeepAlive => {
                self.keep_alives += 1;
                if self.echo {
                    self.seal(PacketType::KeepAlive, &[])?;
                }
            }
            PacketType::TerminalBuffer => {
                let buffer = TerminalBuffer::decode(plaintext.as_slice())?;
                self.input.extend(buffer.buffer.unwrap_or_default());
            }
            PacketType::TerminalInfo => {
                let info = TerminalInfo::decode(plaintext.as_slice())?;
                if info.command == Some(KILL_SESSION) {
                    self.killed = true;
                    self.seal(PacketType::KeepAlive, SESSION_KILL_ACK)?;
                }
            }
            other => self.refusals.push(format!("unexpected packet {other:?}")),
        }
        Ok(())
    }

    fn connection_proof(&self) -> Result<[u8; 32], Error> {
        connection_proof(&self.challenge)
    }

    fn reset_proof(
        &self,
        status: ConnectStatus,
        reset: bool,
        salt: &[u8],
    ) -> Result<[u8; 32], Error> {
        reset_proof(&self.challenge, status, reset, salt)
    }
}

/// ConnectAuth.proof for `challenge` (ET:src/base/CryptoHandler.cpp:34-50),
/// with resetIntent false.
pub fn connection_proof(challenge: &[u8; CHALLENGE_LEN]) -> Result<[u8; 32], Error> {
    let version = PROTOCOL_VERSION.to_string();
    let message = joined(
        b"EternalTerminal connect auth v2",
        &[version.as_bytes(), b"16", CLIENT_ID, b"32", challenge, b"0"],
    );
    keyed_hash(PASSKEY, &message)
}

/// ConnectResponse.resetProof (ET:src/base/CryptoHandler.cpp:11-32).
pub fn reset_proof(
    challenge: &[u8; CHALLENGE_LEN],
    status: ConnectStatus,
    reset: bool,
    salt: &[u8],
) -> Result<[u8; 32], Error> {
    let version = PROTOCOL_VERSION.to_string();
    let status = status.wire().to_string();
    let salt_len = salt.len().to_string();
    let reset: &[u8] = if reset { b"1" } else { b"0" };
    let message = joined(
        b"EternalTerminal reset decision v3",
        &[
            version.as_bytes(),
            CLIENT_ID,
            b"32",
            challenge,
            status.as_bytes(),
            reset,
            salt_len.as_bytes(),
            salt,
        ],
    );
    keyed_hash(PASSKEY, &message)
}

fn joined(label: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut message = label.to_vec();
    for part in parts {
        message.push(0);
        message.extend_from_slice(part);
    }
    message
}

/// Switches of a served fake.
#[derive(Default)]
pub struct Control {
    pub stop: AtomicBool,
    /// Drops the current connection once.
    pub cut: AtomicBool,
    /// Drops the current connection once, in the middle of the next bytes
    /// that cross it, whichever way they go.
    pub tear: AtomicBool,
    /// Neither reads nor writes: a half-open link.
    pub stall: AtomicBool,
    pub accepted: AtomicUsize,
    /// When the client's input last arrived at the socket.
    pub arrived: Mutex<Option<Instant>>,
    /// When the fake last wrote to the socket.
    pub wrote: Mutex<Option<Instant>>,
}

impl Control {
    /// How many of `count` bytes cross, and whether the link then breaks.
    fn torn(&self, count: usize) -> (usize, bool) {
        let torn = count > 1 && self.tear.swap(false, Ordering::SeqCst);
        (if torn { count / 2 } else { count }, torn)
    }
}

fn stamp(cell: &Mutex<Option<Instant>>) {
    if let Ok(mut at) = cell.lock() {
        *at = Some(Instant::now());
    }
}

/// A fake served on a localhost port.
pub struct Served {
    pub server: Arc<Mutex<FakeServer>>,
    pub control: Arc<Control>,
    pub address: SocketAddr,
    thread: Option<JoinHandle<()>>,
}

impl Served {
    pub fn lock(&self) -> Result<MutexGuard<'_, FakeServer>, String> {
        self.server
            .lock()
            .map_err(|_| "fake server lock poisoned".to_owned())
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Serves a fake on 127.0.0.1, one connection at a time; a new connection
/// replaces the current one.
pub fn serve(server: FakeServer) -> io::Result<Served> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let server = Arc::new(Mutex::new(server));
    let control = Arc::new(Control::default());
    let thread = {
        let server = Arc::clone(&server);
        let control = Arc::clone(&control);
        thread::Builder::new()
            .name("fake-etserver".to_owned())
            .spawn(move || serve_loop(&listener, &server, &control))?
    };
    Ok(Served {
        server,
        control,
        address,
        thread: Some(thread),
    })
}

fn serve_loop(listener: &TcpListener, server: &Mutex<FakeServer>, control: &Control) {
    let mut socket: Option<TcpStream> = None;
    let mut chunk = vec![0_u8; 64 * 1024];
    while !control.stop.load(Ordering::SeqCst) {
        if let Ok((stream, _)) = listener.accept()
            && stream.set_nonblocking(false).is_ok()
            && stream.set_nodelay(true).is_ok()
            && stream
                .set_read_timeout(Some(Duration::from_millis(5)))
                .is_ok()
            && stream
                .set_write_timeout(Some(Duration::from_secs(1)))
                .is_ok()
        {
            let Ok(mut fake) = server.lock() else {
                return;
            };
            fake.accept();
            socket = Some(stream);
            control.accepted.fetch_add(1, Ordering::SeqCst);
        }
        let Ok(mut fake) = server.lock() else {
            return;
        };
        if control.cut.swap(false, Ordering::SeqCst) {
            socket = None;
            fake.close();
        }
        let Some(stream) = socket.as_mut() else {
            drop(fake);
            thread::sleep(Duration::from_millis(2));
            continue;
        };
        if control.stall.load(Ordering::SeqCst) {
            drop(fake);
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        let outgoing = fake.take_transmit();
        // A fake that refused closes after its last answer is written.
        let refused = !fake.connected();
        drop(fake);
        let mut alive = true;
        if !outgoing.is_empty() {
            let (count, torn) = control.torn(outgoing.len());
            stamp(&control.wrote);
            alive = stream
                .write_all(outgoing.get(..count).unwrap_or_default())
                .is_ok()
                && !torn;
        }
        alive &= !refused;
        if alive {
            match stream.read(&mut chunk) {
                Ok(0) => alive = false,
                Ok(count) => {
                    let at = Instant::now();
                    let (count, torn) = control.torn(count);
                    let Ok(mut fake) = server.lock() else {
                        return;
                    };
                    let before = fake.input.len();
                    fake.receive(chunk.get(..count).unwrap_or_default());
                    if fake.input.len() > before
                        && let Ok(mut arrived) = control.arrived.lock()
                    {
                        *arrived = Some(at);
                    }
                    alive = !torn;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => alive = false,
            }
        }
        if !alive {
            socket = None;
            let Ok(mut fake) = server.lock() else {
                return;
            };
            fake.close();
        }
    }
}

/// Simulated time between two looks at a link.
pub const STEP: Duration = Duration::from_millis(500);
/// Bytes the link hands the session at a time, as a socket read would.
const LINK_CHUNK: usize = 64 * 1024;

/// A session wired to a fake, with simulated time: bytes cross only when
/// `pump` or `step` runs, so a test can stall the link for 600 s at once.
pub struct Link {
    pub session: Session,
    pub server: FakeServer,
    pub now: Instant,
    /// Standard output read from the session, as Core would read it.
    pub output: Vec<u8>,
    /// Whether the link reads the session's output.
    pub reading: bool,
    /// At most this many of etserver's bytes reach the session per `pump`,
    /// as on a slow link; `None` is no limit.
    pub down_rate: Option<usize>,
    /// etserver's bytes the session has not read yet, as TCP holds them.
    down: Vec<u8>,
    next_dial: Instant,
}

impl Link {
    pub fn new() -> Result<Self, Error> {
        let session = Session::new(
            ClientId::from_ascii(CLIENT_ID)?,
            Passkey::from_ascii(PASSKEY)?,
            InitialPayload::pipe("hc connect".to_owned(), 3600),
            Timing::default(),
        )?;
        let now = Instant::now();
        Ok(Self {
            session,
            server: FakeServer::new()?,
            now,
            output: Vec::new(),
            reading: true,
            down_rate: None,
            down: Vec::new(),
            next_dial: now,
        })
    }

    /// A link whose session has started: INITIAL_RESPONSE arrived.
    pub fn started() -> Result<Self, Error> {
        let mut link = Self::new()?;
        link.dial()?;
        link.pump();
        if link.session.status() == Status::Connected {
            Ok(link)
        } else {
            Err(Error::Closed)
        }
    }

    /// A new connection on both sides.
    pub fn dial(&mut self) -> Result<(), Error> {
        self.down.clear();
        self.server.accept();
        self.session.connect(self.now)
    }

    /// Loses the connection on both sides, with whatever was in flight.
    pub fn cut(&mut self) {
        drop(self.session.take_transmit());
        drop(self.server.take_transmit());
        self.down.clear();
        self.server.close();
        self.session.fail(Error::Closed);
    }

    /// Moves bytes both ways until neither side has more to say.
    pub fn pump(&mut self) {
        let mut budget = self.down_rate.unwrap_or(usize::MAX);
        for _ in 0..10_000 {
            self.session.poll(self.now);
            let up = self.session.take_transmit();
            self.server.receive(&up);
            self.down.extend(self.server.take_transmit());
            let mut moved = !up.is_empty();
            while !self.down.is_empty() && self.session.wants_bytes() && budget > 0 {
                let count = self.down.len().min(LINK_CHUNK).min(budget);
                budget -= count;
                let chunk: Vec<u8> = self.down.drain(..count).collect();
                self.session.receive(self.now, &chunk);
                moved = true;
            }
            if self.reading {
                moved |= self.drain_output();
            }
            if !moved {
                break;
            }
        }
    }

    /// Reads the session's output; whether there was any.
    pub fn drain_output(&mut self) -> bool {
        let mut buf = vec![0_u8; LINK_CHUNK];
        let mut any = false;
        loop {
            let count = self.session.read_output(&mut buf);
            if count == 0 {
                return any;
            }
            any = true;
            self.output
                .extend_from_slice(buf.get(..count).unwrap_or_default());
        }
    }

    /// Lets `by` pass in steps of [`STEP`].
    pub fn run(&mut self, by: Duration, stalled: bool) -> Result<(), Error> {
        let end = self.now + by;
        while self.now < end {
            self.step(stalled)?;
        }
        Ok(())
    }

    /// One [`STEP`].
    pub fn step(&mut self, stalled: bool) -> Result<(), Error> {
        self.now += STEP;
        self.turn(stalled)
    }

    /// Lets `by` pass as the stream's worker does: the session is looked at
    /// only when its next deadline or the next dial is due. Returns how often
    /// it was; a deadline that a look does not move is an error, because the
    /// worker would spin on it.
    pub fn sleep(&mut self, by: Duration, stalled: bool) -> Result<usize, Error> {
        let end = self.now + by;
        let mut looks = 0;
        let mut still = 0;
        loop {
            let due = match self.session.status() {
                Status::Ended => return Err(Error::Ended),
                Status::Disconnected => Some(self.next_dial),
                _ => self.session.next_deadline(),
            };
            let Some(due) = due.filter(|due| *due <= end) else {
                self.now = end;
                return Ok(looks);
            };
            still = if due > self.now { 0 } else { still + 1 };
            if still > 4 {
                return Err(Error::Io(io::Error::other("the deadline does not move")));
            }
            self.now = self.now.max(due);
            self.turn(stalled)?;
            looks += 1;
        }
    }

    /// One turn of the clocks and the link. While `stalled`, nothing crosses
    /// the link and what either side sent is lost, as on a half-open TCP
    /// connection. A lost connection is dialed again after 1 s, as the
    /// stream's worker does.
    pub fn turn(&mut self, stalled: bool) -> Result<(), Error> {
        self.session.poll(self.now);
        match self.session.status() {
            Status::Ended => return Err(Error::Ended),
            Status::Disconnected if self.now >= self.next_dial => {
                self.next_dial = self.now + Duration::from_secs(1);
                self.dial()?;
            }
            _ => {}
        }
        if stalled {
            drop(self.session.take_transmit());
            drop(self.server.take_transmit());
            self.down.clear();
        } else {
            self.pump();
        }
        Ok(())
    }
}
