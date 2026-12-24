//! A client with the rules of the pinned client: the hello line, whole
//! frames, credit for each stream, and answers matched by id.
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use yebisu_parity::demo::{DemoHerd, wire::Session};

/// `frame::MAX_PAYLOAD`.
pub const MAX_PAYLOAD: usize = 16 << 20;
/// The credit a core has for a new stream.
pub const WINDOW: usize = 256 << 10;

pub const DATA: u8 = 0;
pub const CREDIT: u8 = 1;
pub const CLOSE: u8 = 2;
pub const RESIZE: u8 = 3;

type Failure = Box<dyn std::error::Error>;

pub struct Frame {
    pub channel: u32,
    pub kind: u8,
    pub payload: Vec<u8>,
}

pub fn encode(channel: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = channel.to_le_bytes().to_vec();
    frame.push(kind);
    frame.extend((payload.len() as u32).to_le_bytes());
    frame.extend(payload);
    frame
}

/// One client on its own connection.
pub struct Peer {
    pub session: Session,
    bytes: Vec<u8>,
    pub frames: VecDeque<Frame>,
    unread: BTreeMap<u32, usize>,
    /// Give credit back as soon as bytes arrive, as a drawn pane does.
    pub reads: bool,
    next: u64,
}

impl Peer {
    /// Says hello and checks the answer as `Hello::check` does.
    pub fn connect(herd: &mut DemoHerd) -> Result<(Self, Value), Failure> {
        let mut session = Session::new();
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "hello",
            "params": {"framed": true, "generation": 1}});
        session.feed(herd, format!("{hello}\n").as_bytes())?;
        let mut bytes = session.take(usize::MAX);
        let end = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("no hello line")?;
        let rest = bytes.split_off(end + 1);
        let reply: Value = serde_json::from_slice(&bytes)?;
        let peer = Self {
            session,
            bytes: rest,
            frames: VecDeque::new(),
            unread: BTreeMap::new(),
            reads: true,
            next: 1,
        };
        Ok((peer, reply["result"].clone()))
    }

    /// Takes what the core sent, and gives credit when `reads`.
    pub fn pump(&mut self, herd: &mut DemoHerd) -> Result<(), Failure> {
        self.session.pump(herd);
        loop {
            let got = self.session.take(1000);
            if got.is_empty() {
                return Ok(());
            }
            self.bytes.extend(got);
            while let Some(frame) = self.decode()? {
                if frame.channel != 0 && frame.kind == DATA {
                    let unread = self.unread.entry(frame.channel).or_default();
                    *unread += frame.payload.len();
                    if *unread > WINDOW {
                        return Err("the core sent past its credit".into());
                    }
                }
                let (channel, len) = (frame.channel, frame.payload.len());
                let data = channel != 0 && frame.kind == DATA && len > 0;
                self.frames.push_back(frame);
                if data && self.reads {
                    self.credit(herd, channel, len)?;
                }
            }
        }
    }

    pub fn credit(&mut self, herd: &mut DemoHerd, channel: u32, len: usize) -> Result<(), Failure> {
        if let Some(unread) = self.unread.get_mut(&channel) {
            *unread = unread.saturating_sub(len);
        }
        let count = (len as u32).to_le_bytes();
        self.session.feed(herd, &encode(channel, CREDIT, &count))?;
        Ok(())
    }

    fn decode(&mut self) -> Result<Option<Frame>, Failure> {
        let Some(&[a, b, c, d, kind, e, f, g, h]) = self.bytes.first_chunk::<9>() else {
            return Ok(None);
        };
        let len = u32::from_le_bytes([e, f, g, h]) as usize;
        if kind > 5 || len > MAX_PAYLOAD {
            return Err(format!("frame kind {kind}, {len} bytes").into());
        }
        if self.bytes.len() < 9 + len {
            return Ok(None);
        }
        let rest = self.bytes.split_off(9 + len);
        let payload = self.bytes.split_off(9);
        self.bytes = rest;
        Ok(Some(Frame {
            channel: u32::from_le_bytes([a, b, c, d]),
            kind,
            payload,
        }))
    }

    /// The whole answer to one call: `result` or `error`.
    pub fn call(
        &mut self,
        herd: &mut DemoHerd,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        let id = self.next;
        self.next += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(herd, 0, DATA, request.to_string().as_bytes())?;
        let at = self
            .frames
            .iter()
            .position(|frame| {
                frame.channel == 0
                    && serde_json::from_slice::<Value>(&frame.payload)
                        .is_ok_and(|answer| answer["id"] == id)
            })
            .ok_or_else(|| format!("no answer to {method}"))?;
        let frame = self.frames.remove(at).ok_or("no frame")?;
        Ok(serde_json::from_slice(&frame.payload)?)
    }

    /// The result of a call that must work.
    pub fn ok(
        &mut self,
        herd: &mut DemoHerd,
        method: &str,
        params: Value,
    ) -> Result<Value, Failure> {
        let answer = self.call(herd, method, params)?;
        match answer.get("error") {
            Some(error) => Err(format!("{method}: {error}").into()),
            None => Ok(answer["result"].clone()),
        }
    }

    /// The refusal kind of a call that must fail.
    pub fn refused(
        &mut self,
        herd: &mut DemoHerd,
        method: &str,
        params: Value,
    ) -> Result<String, Failure> {
        let answer = self.call(herd, method, params)?;
        let kind = answer["error"]["data"]["kind"].as_str();
        Ok(kind.ok_or_else(|| format!("{method}: {answer}"))?.into())
    }

    pub fn send(
        &mut self,
        herd: &mut DemoHerd,
        channel: u32,
        kind: u8,
        payload: &[u8],
    ) -> Result<(), Failure> {
        self.session.feed(herd, &encode(channel, kind, payload))?;
        self.pump(herd)
    }

    /// Attaches and returns the channel.
    pub fn attach(
        &mut self,
        herd: &mut DemoHerd,
        terminal: &str,
        size: (u16, u16),
        observe: bool,
    ) -> Result<u32, Failure> {
        let mut params = json!({"terminal": terminal, "cols": size.0, "rows": size.1});
        if observe {
            params["observe"] = json!(true);
        }
        let result = self.ok(herd, "terminal.attach", params)?;
        let channel = result["channel"].as_u64().ok_or("no channel")?;
        Ok(u32::try_from(channel)?)
    }

    /// The bytes that arrived on `channel`, in order.
    pub fn stream(&mut self, channel: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.frames.retain(|frame| {
            let wanted = frame.channel == channel && frame.kind == DATA;
            if wanted {
                bytes.extend(&frame.payload);
            }
            !wanted
        });
        bytes
    }

    /// The JSON lines that arrived on a subscription.
    pub fn events(&mut self, channel: u32) -> Result<Vec<Value>, Failure> {
        String::from_utf8(self.stream(channel))?
            .lines()
            .map(|line| Ok(serde_json::from_str(line)?))
            .collect()
    }

    /// The reason in the CLOSE frame of `channel`, when one arrived.
    pub fn closed(&mut self, channel: u32) -> Option<Vec<u8>> {
        let at = self
            .frames
            .iter()
            .position(|frame| frame.channel == channel && frame.kind == CLOSE)?;
        self.frames.remove(at).map(|frame| frame.payload)
    }
}
