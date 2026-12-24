//! One EternalTerminal session from the client's side, without IO: the caller
//! moves bytes between a socket and the session and passes the time in, so the
//! tests can stall a link for 600 s without waiting for it.
//!
//! The session runs, per connection, the challenge handshake
//! ([`crate::handshake`]), then on a first connection the start-up and on a
//! later one the sequence and catchup recovery ([`crate::backed`]), and then
//! the data packets with the keep-alive clock ([`crate::keepalive`]).
//!
//! Start order (docs/et-transport.md, C-ET): the first packet sealed is the
//! INITIAL_PAYLOAD and the first one accepted is etserver's INITIAL_RESPONSE.
//! Input, KEEP_ALIVE and probes wait until a connection is confirmed by an
//! authenticated packet that arrived on it; catchup entries do not count,
//! because a recorded handshake and catchup can be replayed (T3).
//!
//! A fault either loses the connection, after which the caller dials again and
//! the session resumes, or ends the session. Every fault before etserver's
//! INITIAL_RESPONSE ends it, so a passkey that has sealed an INITIAL_PAYLOAD
//! never starts a second session (T16). After it, a refusal, a proven reset or
//! NEW_CLIENT, a recovery etserver cannot serve, or a bound this client sets
//! ends it too; socket faults, timeouts and packets that do not authenticate
//! or decode only lose the connection.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::backed::{self, Backup, CATCHUP_BUDGET, MAX_DATA_PACKET, Receiver};
use crate::crypto::{CHALLENGE_LEN, Endpoint, Prover, Role, Sealer};
use crate::handshake::{self, Attempt};
use crate::keepalive::{Due, KEEP_ALIVE_INTERVAL, KeepAlive};
use crate::proto::{ClientPacket, InitialPayload, ServerPacket};
use crate::secret::{ClientId, Passkey};
use crate::wire::{Limit, MESSAGE_PREFIX_LEN, PACKET_PREFIX_LEN, Split, split_message};
use crate::{Error, Result};

/// Input held before a write must wait: the bounded resend buffer of C-ET.
pub const INPUT_LIMIT: usize = 256 * 1024;
/// Standard output held before the session stops reading the socket.
pub const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
/// Standard error kept for a loss's detail; the oldest bytes go first (C-ET).
pub const STDERR_LIMIT: usize = 64 * 1024;
/// Input bytes per TERMINAL_BUFFER, the size etterminal reads in.
pub const INPUT_CHUNK: usize = 16 * 1024;
/// RETRY_LATER answers in a row before the session ends (review of W0, 2).
pub const RETRY_LATER_LIMIT: u32 = 30;

/// The clocks of a session and of its stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Between KEEP_ALIVE probes (ET:src/base/Headers.hpp:225).
    pub keep_alive: Duration,
    /// How long `check_now()` waits for an authenticated reply.
    pub check: Duration,
    /// How long one step of a handshake or recovery may take, and how long a
    /// new connection may go without an authenticated packet.
    pub handshake: Duration,
    /// Between dials (ET:src/base/ClientConnection.cpp:274-277).
    pub retry: Duration,
    /// How long a write waits for room in the resend buffer
    /// (F:sheprd-core-client/src/connection.rs:32).
    pub write_wait: Duration,
    /// How long a read without data waits before it returns `TimedOut` while
    /// the stream's caller has never nudged it, or holds it lively
    /// (F:sheprd-core-client/src/connection.rs:30).
    pub poll: Duration,
    /// The same for a caller that nudges ([`crate::stream::EtHandle::nudge`]):
    /// only how late a nudge it forgot is made good.
    pub idle: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            keep_alive: KEEP_ALIVE_INTERVAL,
            check: Duration::from_secs(3),
            handshake: Duration::from_secs(5),
            retry: Duration::from_secs(1),
            write_wait: Duration::from_secs(5),
            poll: Duration::from_millis(10),
            idle: Duration::from_secs(1),
        }
    }
}

/// Where a session stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No connection: the caller dials and calls [`Session::connect`].
    Disconnected,
    /// A connection is in its handshake or recovery.
    Connecting,
    /// The handshake is done, but no authenticated packet has arrived on this
    /// connection yet.
    Unconfirmed,
    /// An authenticated packet arrived on this connection.
    Connected,
    /// The session is over; [`Session::end_reason`] says why.
    Ended,
}

#[derive(Clone, Copy)]
enum Phase {
    Detached,
    /// ConnectRequest sent.
    Challenge,
    /// ConnectAuth sent.
    Final {
        challenge: [u8; CHALLENGE_LEN],
    },
    /// SequenceHeader sent.
    Sequence,
    /// Waiting for etserver's CatchupBuffer; ours is ready in `reply`.
    Catchup,
    /// Data packets flow.
    Live,
    Ended,
}

/// etserver's CatchupBuffer, opened one entry at a time.
struct Catchup {
    body: Vec<u8>,
    offset: usize,
}

/// A client session. No Debug: it holds the passkey and the client id.
pub struct Session {
    client_id: ClientId,
    sealer: Sealer,
    prover: Prover,
    receiver: Receiver,
    backup: Backup,
    payload: Option<InitialPayload>,
    keepalive: KeepAlive,
    timing: Timing,
    phase: Phase,
    /// When the current handshake step or confirmation times out.
    deadline: Option<Instant>,
    attempts: u32,
    retry_later: u32,
    /// An authenticated packet arrived on the current connection.
    live: bool,
    /// Authenticated packets that arrived on live connections.
    confirmed: u64,
    losses: u64,
    input: VecDeque<u8>,
    probe: bool,
    kill: bool,
    killed: bool,
    transmit: Vec<u8>,
    received: Vec<u8>,
    reply: Vec<u8>,
    catchup: Option<Catchup>,
    output: VecDeque<u8>,
    /// The reader made room in a full output since the clocks last ran.
    drained: bool,
    stderr: VecDeque<u8>,
    exit_status: Option<i32>,
    end: Option<Error>,
    loss: Option<Error>,
}

impl Session {
    /// A session for the id and passkey etterminal printed, which will start
    /// `payload`. The endpoint is always the client's: a server endpoint would
    /// seal with the key and nonce pairs etserver uses itself (review of
    /// W0, 3).
    pub fn new(
        client_id: ClientId,
        passkey: Passkey,
        payload: InitialPayload,
        timing: Timing,
    ) -> Result<Self> {
        let Endpoint {
            sealer,
            opener,
            prover,
        } = Endpoint::new(passkey, Role::Client)?;
        Ok(Self {
            client_id,
            sealer,
            prover,
            receiver: Receiver::new(opener),
            backup: Backup::default(),
            payload: Some(payload),
            keepalive: KeepAlive::new(timing.keep_alive),
            timing,
            phase: Phase::Detached,
            deadline: None,
            attempts: 0,
            retry_later: 0,
            live: false,
            confirmed: 0,
            losses: 0,
            input: VecDeque::new(),
            probe: false,
            kill: false,
            killed: false,
            transmit: Vec::new(),
            received: Vec::new(),
            reply: Vec::new(),
            catchup: None,
            output: VecDeque::new(),
            drained: false,
            stderr: VecDeque::new(),
            exit_status: None,
            end: None,
            loss: None,
        })
    }

    /// Where the session stands.
    pub fn status(&self) -> Status {
        match self.phase {
            Phase::Detached => Status::Disconnected,
            Phase::Ended => Status::Ended,
            Phase::Live if self.live => Status::Connected,
            Phase::Live => Status::Unconfirmed,
            Phase::Challenge | Phase::Final { .. } | Phase::Sequence | Phase::Catchup => {
                Status::Connecting
            }
        }
    }

    /// Starts a connection on a new socket: queues the ConnectRequest.
    pub fn connect(&mut self, now: Instant) -> Result<()> {
        if matches!(self.phase, Phase::Ended) {
            return Err(Error::Ended);
        }
        if self.attempts > 0 && !self.receiver.started() {
            // A first connection that failed is never tried again (T16).
            self.finish(Some(Error::Ended));
            return Err(Error::Ended);
        }
        self.detach();
        self.transmit = handshake::request(&self.client_id)?;
        self.phase = Phase::Challenge;
        self.deadline = Some(now + self.timing.handshake);
        self.attempts += 1;
        Ok(())
    }

    /// Bytes that arrived on the current socket.
    pub fn receive(&mut self, now: Instant, bytes: &[u8]) {
        if !self.attached() {
            return;
        }
        self.received.extend_from_slice(bytes);
        if !bytes.is_empty() && !self.live && self.deadline.is_some() {
            // Bytes arriving are progress: a large catchup on a slow link
            // may take longer than one step's clock (review 7d32a9f0, item 1).
            self.deadline = Some(now + self.timing.handshake);
        }
        if let Err(error) = self.advance(now) {
            self.lose(error);
        }
    }

    /// The socket failed or closed, or the caller could not dial.
    pub fn fail(&mut self, error: Error) {
        self.lose(error);
    }

    /// Runs the clocks and seals what is waiting. Call it at
    /// [`Session::next_deadline`] at the latest, and after anything that
    /// gives the session work: bytes received, input written, a probe, a
    /// kill, or a read that [`Session::drained`] a full output. It needs no
    /// other calls: between those, nothing changes.
    pub fn poll(&mut self, now: Instant) {
        if let Err(error) = self.tick(now) {
            self.lose(error);
        }
    }

    /// When the clocks next need [`Session::poll`]; `None` without a
    /// connection. A connected session always has one.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.deadline
            .into_iter()
            .chain(self.keepalive.deadline())
            .min()
    }

    /// Bytes to write to the current socket.
    pub fn take_transmit(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.transmit)
    }

    /// Whether the caller should read the socket now. False while the output
    /// waits for its reader, so the session holds at most one data packet or
    /// one catchup beyond [`OUTPUT_LIMIT`].
    pub fn wants_bytes(&self) -> bool {
        let limit = match self.phase {
            Phase::Catchup => CATCHUP_BUDGET + MESSAGE_PREFIX_LEN,
            _ => MAX_DATA_PACKET + PACKET_PREFIX_LEN,
        };
        self.attached() && self.output.len() < OUTPUT_LIMIT && self.received.len() < limit
    }

    /// Queues input for the command; returns how many bytes fit.
    pub fn write_input(&mut self, bytes: &[u8]) -> usize {
        if matches!(self.phase, Phase::Ended) {
            return 0;
        }
        let count = bytes
            .len()
            .min(INPUT_LIMIT.saturating_sub(self.input.len()));
        self.input.extend(bytes.iter().take(count).copied());
        count
    }

    /// Moves standard output into `buf`; returns how many bytes it moved.
    pub fn read_output(&mut self, buf: &mut [u8]) -> usize {
        let full = self.output.len() >= OUTPUT_LIMIT;
        let count = buf.len().min(self.output.len());
        for (slot, byte) in buf.iter_mut().zip(self.output.drain(..count)) {
            *slot = byte;
        }
        self.drained |= full && self.output.len() < OUTPUT_LIMIT && self.attached();
        count
    }

    /// Whether the reader made room in a full output since the last
    /// [`Session::poll`], which reads the socket again.
    pub fn drained(&self) -> bool {
        self.drained
    }

    /// Sends one KEEP_ALIVE as soon as the connection is confirmed, for
    /// `check_now()`.
    pub fn probe(&mut self) {
        self.probe = true;
    }

    /// Sends KILL_SESSION as soon as the connection is confirmed
    /// (ET:src/terminal/TerminalClient.cpp:438-460).
    pub fn kill(&mut self) {
        self.kill = true;
    }

    /// Whether etserver acknowledged a kill.
    pub fn killed(&self) -> bool {
        self.killed
    }

    /// Authenticated packets that arrived on live connections so far.
    pub fn confirmed(&self) -> u64 {
        self.confirmed
    }

    /// Packets sealed so far.
    pub fn sealed(&self) -> u64 {
        self.backup.sent()
    }

    /// etserver's packets accepted so far.
    pub fn opened(&self) -> u64 {
        self.receiver.opened()
    }

    /// Connections lost so far.
    pub fn losses(&self) -> u64 {
        self.losses
    }

    /// Why the last connection was lost.
    pub fn last_loss(&self) -> Option<&Error> {
        self.loss.as_ref()
    }

    /// Why the session ended; `None` while it runs or after a clean end.
    pub fn end_reason(&self) -> Option<&Error> {
        self.end.as_ref()
    }

    /// The command's exit status, once etserver sent it.
    pub fn exit_status(&self) -> Option<i32> {
        self.exit_status
    }

    /// The last [`STDERR_LIMIT`] bytes of the command's standard error.
    pub fn stderr_tail(&self) -> Vec<u8> {
        self.stderr.iter().copied().collect()
    }

    /// Bytes of sent packets kept for recovery.
    pub fn backup_bytes(&self) -> usize {
        self.backup.kept_bytes()
    }

    /// Bytes of standard output waiting for the reader.
    pub fn output_len(&self) -> usize {
        self.output.len()
    }

    fn attached(&self) -> bool {
        !matches!(self.phase, Phase::Detached | Phase::Ended)
    }

    fn attempt(&self) -> Attempt {
        if self.receiver.started() {
            Attempt::Reconnect
        } else {
            Attempt::First
        }
    }

    fn advance(&mut self, now: Instant) -> Result<()> {
        loop {
            match self.phase {
                Phase::Detached | Phase::Ended => return Ok(()),
                Phase::Live => return self.read_packets(now),
                Phase::Challenge => {
                    let Some(body) = self.take_message()? else {
                        return Ok(());
                    };
                    let challenge = handshake::challenge(&body)?;
                    let auth = handshake::auth(&self.prover, &self.client_id, &challenge)?;
                    self.transmit.extend_from_slice(&auth);
                    self.phase = Phase::Final { challenge };
                }
                Phase::Final { challenge } => {
                    let Some(body) = self.take_message()? else {
                        return Ok(());
                    };
                    let attempt = self.attempt();
                    handshake::finish(&self.prover, &self.client_id, &challenge, attempt, &body)?;
                    match attempt {
                        Attempt::First => self.start()?,
                        Attempt::Reconnect => {
                            let header = backed::sequence_header(self.receiver.opened())?;
                            self.transmit.extend_from_slice(&header);
                            self.phase = Phase::Sequence;
                        }
                    }
                }
                Phase::Sequence => {
                    let Some(body) = self.take_message()? else {
                        return Ok(());
                    };
                    let claimed = backed::read_sequence_header(&body)?;
                    // Before any more IO, as etserver does
                    // (ET:src/base/Connection.cpp:183-188).
                    self.reply = self.backup.catchup(claimed)?;
                    self.phase = Phase::Catchup;
                }
                Phase::Catchup => {
                    let Some(body) = self.take_catchup()? else {
                        return Ok(());
                    };
                    let reply = std::mem::take(&mut self.reply);
                    self.transmit.extend_from_slice(&reply);
                    self.catchup = Some(Catchup { body, offset: 0 });
                    self.phase = Phase::Live;
                    // Only a packet etserver seals after this probe confirms
                    // the connection (T3).
                    self.seal(ClientPacket::KeepAlive)?;
                }
            }
            self.deadline = Some(now + self.timing.handshake);
        }
    }

    /// Seals the INITIAL_PAYLOAD, the first packet of a new session.
    fn start(&mut self) -> Result<()> {
        let payload = self.payload.take().ok_or(Error::Ended)?;
        self.seal(ClientPacket::InitialPayload(&payload))?;
        self.phase = Phase::Live;
        Ok(())
    }

    fn take_message(&mut self) -> Result<Option<Vec<u8>>> {
        let (body, used) = match split_message(&self.received, Limit::Handshake)? {
            Split::Incomplete => return Ok(None),
            Split::Frame { body, used } => (body.to_vec(), used),
        };
        self.received.drain(..used);
        Ok(Some(body))
    }

    /// Moves the CatchupBuffer frame out of the receive buffer instead of
    /// copying it, so a catchup costs its frame once.
    fn take_catchup(&mut self) -> Result<Option<Vec<u8>>> {
        let used = match backed::split_catchup(&self.received)? {
            Split::Incomplete => return Ok(None),
            Split::Frame { used, .. } => used,
        };
        let rest = self.received.split_off(used);
        let mut body = std::mem::replace(&mut self.received, rest);
        body.drain(..MESSAGE_PREFIX_LEN);
        Ok(Some(body))
    }

    fn read_packets(&mut self, now: Instant) -> Result<()> {
        while self.output.len() < OUTPUT_LIMIT && matches!(self.phase, Phase::Live) {
            let Some((packet, live)) = self.next_packet()? else {
                return Ok(());
            };
            if live {
                self.confirm(now);
            } else if !self.live {
                // Progress on the catchup is progress of the recovery.
                self.deadline = Some(now + self.timing.handshake);
            }
            self.deliver(packet)?;
        }
        Ok(())
    }

    /// The next packet: catchup entries first, then the socket's. The flag
    /// tells whether it arrived on the socket.
    fn next_packet(&mut self) -> Result<Option<(ServerPacket, bool)>> {
        if let Some(catchup) = self.catchup.as_mut()
            && let Some((entry, next)) = backed::catchup_entry(&catchup.body, catchup.offset)?
        {
            let packet = self.receiver.open(entry)?;
            catchup.offset = next;
            return Ok(Some((packet, false)));
        }
        self.catchup = None;
        let (packet, used) = match backed::split_data_packet(&self.received)? {
            Split::Incomplete => return Ok(None),
            Split::Frame { body, used } => (self.receiver.open(body)?, used),
        };
        self.received.drain(..used);
        Ok(Some((packet, true)))
    }

    /// An authenticated packet arrived on this connection.
    fn confirm(&mut self, now: Instant) {
        self.live = true;
        self.confirmed += 1;
        self.deadline = None;
        self.retry_later = 0;
        if !self.keepalive.running() {
            self.keepalive.start(now);
        }
        self.keepalive.received(now);
    }

    fn deliver(&mut self, packet: ServerPacket) -> Result<()> {
        match packet {
            ServerPacket::KeepAlive => {}
            ServerPacket::Stdout(bytes) => self.output.extend(bytes),
            ServerPacket::Stderr(bytes) => {
                self.stderr.extend(bytes);
                let excess = self.stderr.len().saturating_sub(STDERR_LIMIT);
                self.stderr.drain(..excess);
            }
            ServerPacket::ExitStatus(code) => {
                self.exit_status = Some(code);
                self.finish(None);
            }
            ServerPacket::SessionKilled => {
                self.killed = true;
                self.finish(None);
            }
            ServerPacket::InitialResponse { error } => {
                if error.is_some() {
                    return Err(Error::InitialResponse);
                }
            }
        }
        Ok(())
    }

    fn tick(&mut self, now: Instant) -> Result<()> {
        if matches!(self.phase, Phase::Live) {
            self.read_packets(now)?;
        }
        if !self.attached() {
            return Ok(());
        }
        let drained = std::mem::take(&mut self.drained);
        if self.output.len() >= OUTPUT_LIMIT {
            // The session waits on its reader, not on etserver, and does not
            // read the socket meanwhile, so neither clock may run out.
            self.restart_clocks(now);
            return Ok(());
        }
        if drained {
            // The reader held the output until just now: the clocks' deadlines
            // are from the last look, when it was still full.
            self.restart_clocks(now);
        }
        if let Some(deadline) = self.deadline
            && now >= deadline
        {
            return Err(Error::HandshakeTimeout);
        }
        if !self.live {
            return Ok(());
        }
        match self.keepalive.poll(now) {
            Due::Wait => {}
            Due::Send => self.seal(ClientPacket::KeepAlive)?,
            Due::Missed => return Err(Error::KeepAliveMissed),
        }
        if std::mem::take(&mut self.probe) {
            self.seal(ClientPacket::KeepAlive)?;
            self.keepalive.probed(now, self.timing.check);
        }
        while !self.input.is_empty() {
            let count = self.input.len().min(INPUT_CHUNK);
            let chunk: Vec<u8> = self.input.drain(..count).collect();
            self.seal(ClientPacket::Input(&chunk))?;
        }
        if std::mem::take(&mut self.kill) {
            self.seal(ClientPacket::KillSession)?;
        }
        Ok(())
    }

    /// Gives etserver its whole time again.
    fn restart_clocks(&mut self, now: Instant) {
        self.keepalive.received(now);
        if self.deadline.is_some() {
            self.deadline = Some(now + self.timing.handshake);
        }
    }

    fn seal(&mut self, packet: ClientPacket<'_>) -> Result<()> {
        let sealed = self.sealer.seal(packet.kind(), &packet.encode())?;
        self.transmit.extend_from_slice(&sealed.frame()?);
        self.backup.push(&sealed);
        Ok(())
    }

    fn lose(&mut self, error: Error) {
        if matches!(self.phase, Phase::Ended) {
            return;
        }
        if matches!(error, Error::RetryLater) {
            self.retry_later += 1;
            if self.retry_later >= RETRY_LATER_LIMIT {
                self.finish(Some(Error::RetryLimit(self.retry_later)));
                return;
            }
        }
        if !self.receiver.started() || ends_session(&error) {
            self.finish(Some(error));
            return;
        }
        self.losses += 1;
        self.loss = Some(error);
        self.detach();
    }

    /// Drops the current connection's state. The catchup entries not opened
    /// yet were not counted, so the next recovery asks for them again.
    fn detach(&mut self) {
        self.phase = Phase::Detached;
        self.deadline = None;
        self.live = false;
        self.drained = false;
        self.keepalive.stop();
        self.transmit.clear();
        self.received.clear();
        self.reply.clear();
        self.catchup = None;
    }

    fn finish(&mut self, error: Option<Error>) {
        self.detach();
        self.phase = Phase::Ended;
        self.input.clear();
        self.end = error;
    }
}

/// Faults that end the session even after it started: etserver refused or
/// proved a decision this client never takes, recovery cannot be served, or a
/// bound of this client was crossed.
fn ends_session(error: &Error) -> bool {
    matches!(
        error,
        Error::Refused(_)
            | Error::UnexpectedStatus { .. }
            | Error::ResetProof
            | Error::ResetSalt(_)
            | Error::MissingChallenge
            | Error::ChallengeLength(_)
            | Error::UnexpectedReset
            | Error::NegativeSequence(_)
            | Error::SequenceAhead { .. }
            | Error::CatchupUnavailable { .. }
            | Error::CatchupTooLarge { .. }
            | Error::DataPacketTooLarge { .. }
            | Error::InitialResponse
            | Error::CounterExhausted
            | Error::Primitive
            | Error::RetryLimit(_)
            | Error::Ended
    )
}
