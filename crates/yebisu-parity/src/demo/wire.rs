//! One client's connection to the demo herd: the Herdr 2 core protocol,
//! generation 1, as the pinned `sheprd-core-client` speaks it. Bytes go in and
//! come out; the caller moves them, and passes the time to the herd.
//!
//! ```text
//! loop {
//!     herd.advance(now_ms);
//!     session.pump(&herd);
//!     write(session.take(limit));
//!     session.feed(&mut herd, read_for_a_moment());
//! }
//! ```
use super::{
    DemoHerd,
    frame::{Decoder, Frame, Kind, encode},
    rpc::{self, Answer, GENERATION, Params, Refusal},
};
use crate::{Error, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

/// The longest hello line.
const MAX_HELLO: usize = 64 << 10;
/// The credit of a new stream, as herdr-core grants it, and its most.
const WINDOW: usize = 256 << 10;
/// The most stream bytes in one frame.
const MAX_PIECE: usize = 16 << 10;
/// The most event bytes taken from the herd at once.
const MAX_BATCH: usize = 64 << 10;
/// Streams open at once.
const MAX_STREAMS: usize = 64;
/// Bytes that may wait for the client. One that reads nothing is let go.
const MAX_WAITING: usize = 24 << 20;

#[derive(Debug)]
enum State {
    /// Reading the hello line.
    Hello(Vec<u8>),
    Framed(Decoder),
    Ended,
}

/// What a stream carries.
#[derive(Debug)]
enum Source {
    /// Changes after this number.
    Events(u64),
    /// Output of a terminal after this position; none before the first paint.
    Output {
        terminal: String,
        seen: Option<u64>,
        history: u32,
        observe: bool,
    },
}

#[derive(Debug)]
struct Stream {
    source: Source,
    /// Bytes the client still has room for.
    credit: usize,
    /// Bytes on their way, from `sent` on.
    bytes: Vec<u8>,
    sent: usize,
}

/// What a stream has to send next.
enum More {
    Bytes(Vec<u8>),
    Close(Value),
    Nothing,
}

impl Stream {
    fn new(source: Source) -> Self {
        Self {
            source,
            credit: WINDOW,
            bytes: Vec::new(),
            sent: 0,
        }
    }

    fn more(&mut self, herd: &DemoHerd) -> More {
        match &mut self.source {
            Source::Events(seen) => {
                let mut bytes = Vec::new();
                match herd.events(*seen) {
                    Some(lines) => {
                        for line in lines {
                            bytes.extend(line.bytes());
                            bytes.push(b'\n');
                            *seen += 1;
                            if bytes.len() >= MAX_BATCH {
                                break;
                            }
                        }
                    }
                    None => {
                        *seen = herd.seq();
                        let params = json!({"seq": seen, "terminals": rpc::records(herd, false)});
                        let missed =
                            json!({"jsonrpc": "2.0", "method": "missed", "params": params});
                        bytes = format!("{missed}\n").into_bytes();
                    }
                }
                if bytes.is_empty() {
                    More::Nothing
                } else {
                    More::Bytes(bytes)
                }
            }
            Source::Output {
                terminal,
                seen,
                history,
                ..
            } => {
                let output = herd.output(terminal, *seen, *history);
                let (Ok(output), Ok(record)) = (output, herd.terminal(terminal)) else {
                    return More::Close(json!({}));
                };
                *seen = Some(output.seen);
                if !output.bytes.is_empty() {
                    More::Bytes(output.bytes)
                } else if record.live() {
                    More::Nothing
                } else {
                    More::Close(json!({"reason": record.reason, "exit_code": record.exit_code}))
                }
            }
        }
    }
}

/// The core's side of one connection.
#[derive(Debug)]
pub struct Session {
    state: State,
    streams: BTreeMap<u32, Stream>,
    /// The number of the next channel. A number is never used twice.
    next: u32,
    out: VecDeque<u8>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// A connection that waits for the client's hello.
    pub fn new() -> Self {
        Self {
            state: State::Hello(Vec::new()),
            streams: BTreeMap::new(),
            next: 1,
            out: VecDeque::new(),
        }
    }

    /// Takes bytes from the client, in pieces of any size. An error ends the
    /// connection: close it, as a core does.
    pub fn feed(&mut self, herd: &mut DemoHerd, bytes: &[u8]) -> Result<()> {
        let fed = bytes
            .chunks(MAX_BATCH)
            .try_for_each(|bytes| self.take_in(herd, bytes));
        if fed.is_err() {
            self.state = State::Ended;
            self.streams.clear();
            self.out.clear();
        } else {
            self.pump(herd);
        }
        fed
    }

    fn take_in(&mut self, herd: &mut DemoHerd, bytes: &[u8]) -> Result<()> {
        let rest = match &mut self.state {
            State::Ended => return Err(Error::NotReady("connection")),
            State::Framed(_) => bytes.to_vec(),
            State::Hello(line) => {
                let end = bytes.iter().position(|byte| *byte == b'\n');
                let end = end.map(|end| line.len() + end);
                line.extend_from_slice(bytes);
                let Some(end) = end else {
                    return (line.len() <= MAX_HELLO)
                        .then_some(())
                        .ok_or(Error::Invalid("hello"));
                };
                let rest = line.split_off(end + 1);
                let id = greeted(line)?;
                let reply = json!({"jsonrpc": "2.0", "id": id, "result": rpc::hello()});
                self.out.extend(format!("{reply}\n").bytes());
                self.state = State::Framed(Decoder::default());
                rest
            }
        };
        if let State::Framed(decoder) = &mut self.state {
            decoder.push(&rest);
        }
        while let State::Framed(decoder) = &mut self.state
            && let Some(frame) = decoder.next_frame()?
        {
            self.frame(herd, &frame)?;
        }
        Ok(())
    }

    /// Queues what the herd has for the client now: output and changes, as
    /// far as each stream has credit.
    pub fn pump(&mut self, herd: &DemoHerd) {
        let mut closed = Vec::new();
        for (channel, stream) in &mut self.streams {
            while stream.credit > 0 {
                if stream.sent == stream.bytes.len() {
                    stream.sent = 0;
                    stream.bytes = match stream.more(herd) {
                        More::Bytes(bytes) => bytes,
                        More::Nothing => {
                            stream.bytes = Vec::new();
                            break;
                        }
                        More::Close(reason) => {
                            closed.push((*channel, reason));
                            break;
                        }
                    };
                }
                let left = &stream.bytes[stream.sent..];
                let piece = &left[..left.len().min(MAX_PIECE).min(stream.credit)];
                // A piece is far below the largest payload.
                if encode(*channel, Kind::Data, piece, &mut self.out).is_err() {
                    break;
                }
                stream.credit -= piece.len();
                stream.sent += piece.len();
            }
        }
        for (channel, reason) in closed {
            self.streams.remove(&channel);
            self.close(channel, reason.to_string().as_bytes());
        }
    }

    /// Up to `limit` bytes for the client, in order; empty when there is
    /// nothing to send.
    pub fn take(&mut self, limit: usize) -> Vec<u8> {
        let len = self.out.len().min(limit);
        self.out.drain(..len).collect()
    }

    fn close(&mut self, channel: u32, reason: &[u8]) {
        // Reasons are short, so encoding one cannot fail.
        let _ = encode(channel, Kind::Close, reason, &mut self.out);
    }

    fn frame(&mut self, herd: &mut DemoHerd, frame: &Frame) -> Result<()> {
        if self.out.len() > MAX_WAITING {
            return Err(Error::Full("connection"));
        }
        if frame.channel == 0 {
            return match frame.kind {
                Kind::Data => self.request(herd, &frame.payload),
                _ => Ok(()),
            };
        }
        // A channel that is over still gets what was on its way.
        let Some(stream) = self.streams.get_mut(&frame.channel) else {
            return Ok(());
        };
        let types = match &stream.source {
            Source::Output {
                terminal,
                observe: false,
                ..
            } => Some(terminal.as_str()),
            _ => None,
        };
        match (frame.kind, frame.payload.as_slice()) {
            (Kind::Data, bytes) => {
                // The program may have ended: its Close is on the way.
                let _ = types.map(|terminal| herd.input(terminal, bytes));
            }
            (Kind::Credit, &[a, b, c, d]) => {
                let read = usize::try_from(u32::from_le_bytes([a, b, c, d]));
                let credit = stream.credit.saturating_add(read.unwrap_or(WINDOW));
                stream.credit = credit.min(WINDOW);
            }
            (Kind::Resize, &[a, b, c, d]) => {
                let size = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
                let _ = types.map(|terminal| resize(herd, terminal, size));
            }
            (Kind::Close, _) => {
                self.streams.remove(&frame.channel);
                self.close(frame.channel, b"");
            }
            // The demo's programs ask neither for the focus nor for colours.
            (Kind::Focus | Kind::Facts | Kind::Credit | Kind::Resize, _) => {}
        }
        Ok(())
    }

    fn request(&mut self, herd: &mut DemoHerd, payload: &[u8]) -> Result<()> {
        let request: Value = match serde_json::from_slice(payload) {
            Ok(request) => request,
            Err(_) => {
                let refusal = Refusal::new("invalid_request", "this is not JSON");
                return self.reply(&Value::Null, Err(refusal));
            }
        };
        // Only a call that can be answered does something: a stream nobody
        // heard of could never be closed.
        let id = match &request["id"] {
            Value::Null => return Ok(()),
            id @ Value::Number(_) => id,
            _ => {
                let refusal = Refusal::new("invalid_request", "an id is a number");
                return self.reply(&Value::Null, Err(refusal));
            }
        };
        let method = request["method"].as_str().unwrap_or_default();
        let params = Params::new(&request);
        let answer = match method {
            "events.subscribe" => self.subscribe(herd),
            "terminal.attach" => self.attach(herd, &params),
            _ => rpc::call(herd, method, &params),
        };
        self.reply(id, answer)
    }

    fn reply(&mut self, id: &Value, answer: Answer) -> Result<()> {
        let reply = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(refusal) => json!({"jsonrpc": "2.0", "id": id, "error": refusal.to_json()}),
        };
        encode(0, Kind::Data, reply.to_string().as_bytes(), &mut self.out)
    }

    fn open(&mut self, source: Source) -> std::result::Result<u32, Refusal> {
        if self.streams.len() >= MAX_STREAMS {
            return Err(Error::Full("connection").into());
        }
        let channel = self.next;
        self.next = channel
            .checked_add(1)
            .ok_or_else(|| Refusal::from(Error::Full("connection")))?;
        self.streams.insert(channel, Stream::new(source));
        Ok(channel)
    }

    fn subscribe(&mut self, herd: &DemoHerd) -> Answer {
        let channel = self.open(Source::Events(herd.seq()))?;
        let terminals = rpc::records(herd, false);
        Ok(json!({"channel": channel, "seq": herd.seq(), "terminals": terminals}))
    }

    /// Opens a view of a terminal. One that only watches never sets its size.
    fn attach(&mut self, herd: &mut DemoHerd, params: &Params<'_>) -> Answer {
        let terminal = params.terminal()?;
        let size = (params.number("cols")?, params.number("rows")?);
        let history = params.number("history")?;
        let observe = params.flag("observe")?;
        if !herd.terminal(terminal)?.live() {
            return Err(Error::NotReady("terminal").into());
        }
        let channel = self.open(Source::Output {
            terminal: terminal.to_owned(),
            seen: None,
            history,
            observe,
        })?;
        if !observe {
            resize(herd, terminal, size);
        }
        let record = herd.terminal(terminal)?.to_json();
        Ok(json!({"channel": channel, "terminal": record}))
    }
}

/// Sets a viewer's size; a side of zero says nothing.
fn resize(herd: &mut DemoHerd, terminal: &str, (cols, rows): (u16, u16)) {
    if cols > 0 && rows > 0 {
        // An ended terminal keeps the size it had.
        let _ = herd.resize(terminal, cols, rows);
    }
}

/// Checks the hello `line`, and returns its id.
fn greeted(line: &[u8]) -> Result<Value> {
    let hello: Value = serde_json::from_slice(line).map_err(|_| Error::Invalid("hello"))?;
    let params = &hello["params"];
    let known = hello["method"] == "hello"
        && params["framed"] == true
        && params["generation"] == GENERATION
        && hello["id"].is_number();
    known
        .then(|| hello["id"].clone())
        .ok_or(Error::Invalid("hello"))
}
