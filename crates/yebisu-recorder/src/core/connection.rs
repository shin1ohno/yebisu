//! The thread that reads one core's socket. It returns credit for everything as
//! soon as it is read, attaches new terminals itself (an `echo` lives for a
//! millisecond) and hands the rest on in arrival order. It never waits for the
//! worker.

use super::{
    discover::{self, Session},
    frame::{self, Splitter},
    hearing::{BEAT, Hearing},
    link::{ALL_HISTORY, Ask, Channel, Core, Link, Opening},
    queue::{Item, Queue},
    wire::{self, Attached, Change, Hello, Notice, Snapshot, Terminal, Waited},
};
use crate::{Error, Result, capture::Shared, limits};
use serde::de::DeserializeOwned;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    io::{ErrorKind, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

/// A greeting's answer: a list of methods and a few names.
const MAX_HELLO: usize = 1 << 20;
/// A line of the event stream: `missed` lists every terminal, up to 500 ended.
const MAX_LINE: usize = 16 << 20;
/// How long the greeting may take before the connection counts as dead.
const GREETING: Duration = Duration::from_secs(5);
/// After a restart the socket is back in 10 to 26 ms, after a crash in 3 s; the
/// history that proves nothing was lost is short at high rates.
const RETRY_FAST: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(10);
/// Before trying a core again that said something it should not have.
const CONFUSED: Duration = Duration::from_secs(2);

/// Credit is returned at once, but not for less than this: a stream starts with
/// 256 KiB, and small amounts would cost a message for every line printed.
const WORTH: u32 = 32 << 10;
/// A read that brings so much after so many milliseconds says that this thread
/// was held up: otherwise it would have come in small pieces meanwhile.
const PILED_UP: usize = 128 << 10;
const HELD_UP: u64 = 500;

/// Reads the connections of one session, one after the other.
pub(crate) struct Reader {
    pub session: Session,
    pub config: PathBuf,
    pub shared: Arc<Shared>,
    pub queue: Arc<Queue>,
    /// Counts connections, over all readers of this session.
    pub generation: u32,
    /// The wall clock at the last read, over all connections.
    pub wall: Cell<Moment>,
    /// The connection to end when the recorder stops.
    pub current: Arc<Mutex<Option<Arc<Core>>>>,
}

impl Reader {
    /// Reads until the core has been gone for a while. Returns the number of
    /// connections there were.
    pub fn run(mut self, first: UnixStream) -> u32 {
        let mut next = Some(first);
        while let Some(stream) = next.take() {
            self.generation += 1;
            let ended = self.serve(stream);
            self.keep(None);
            match ended {
                Err(Error::Disconnected | Error::Io { .. }) | Ok(()) => {}
                Err(_) => {
                    self.shared
                        .counters
                        .confused
                        .fetch_add(1, Ordering::Relaxed);
                    self.shared.sleep(CONFUSED);
                }
            }
            next = self.again();
        }
        self.generation
    }

    fn again(&self) -> Option<UnixStream> {
        let since = Instant::now();
        while !self.shared.stopping() && since.elapsed() < RETRY {
            if let Some(stream) = discover::connect(&self.session) {
                return Some(stream);
            }
            thread::sleep(if since.elapsed() < RETRY_FAST {
                Duration::from_millis(1)
            } else {
                Duration::from_millis(20)
            });
        }
        None
    }

    fn keep(&self, core: Option<Arc<Core>>) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = core;
    }

    /// One connection from the greeting to its end.
    fn serve(&self, mut stream: UnixStream) -> Result<()> {
        let mut split = Splitter::default();
        let hello = self.greet(&mut stream, &mut split)?;
        let link = Link::new(
            self.generation,
            stream.try_clone().map_err(Error::io("herdr-core socket"))?,
        )?;
        link.call("server.status", &serde_json::json!({}), Ask::Status)?;
        let mut open = Open {
            reader: self,
            greeting: Some((hello, link)),
            core: None,
            up: false,
            events: None,
            line: Vec::new(),
            dropped: HashSet::new(),
            credit: HashMap::new(),
            hearing: Hearing::new(WORTH as usize, Instant::now()),
            at: self.shared.now(),
        };
        let ended = open.read(&mut stream, &mut split);
        if let Some(link) = open.link() {
            // The worker may still hold the connection; nobody reads it any more.
            link.shut();
        }
        if open.up {
            self.queue.push(Item::Down { at: open.at }, 0)?;
        }
        ended
    }

    fn greet(&self, stream: &mut UnixStream, split: &mut Splitter) -> Result<Hello> {
        const SOCKET: &str = "herdr-core socket";
        limits::read(stream, GREETING).map_err(Error::io(SOCKET))?;
        limits::write(stream, GREETING).map_err(Error::io(SOCKET))?;
        let params = serde_json::json!({"generation": wire::GENERATION, "framed": true});
        let mut greeting = wire::call(0, "hello", &params);
        greeting.push(b'\n');
        stream.write_all(&greeting).map_err(Error::io(SOCKET))?;
        let line = loop {
            if let Some(line) = split.line(MAX_HELLO)? {
                break line;
            }
            if split.fill(stream).map_err(Error::io(SOCKET))? == 0 {
                return Err(Error::Disconnected);
            }
        };
        let hello: Hello = match wire::reply(&line)?.map(|reply| reply.result) {
            Some(Ok(result)) => wire::parse(result.get().as_bytes(), "greeting")?,
            _ => return Err(Error::Protocol("greeting")),
        };
        if hello.generation != wire::GENERATION {
            return Err(Error::Generation(hello.generation));
        }
        if !hello.framed {
            return Err(Error::Protocol("greeting"));
        }
        // In a quiet one the next question has to be asked all the same.
        limits::read(stream, BEAT).map_err(Error::io(SOCKET))?;
        Ok(hello)
    }
}

/// One connection after the greeting.
struct Open<'a> {
    reader: &'a Reader,
    /// Until the core has said how long it runs.
    greeting: Option<(Hello, Link)>,
    core: Option<Arc<Core>>,
    /// The worker knows of this connection.
    up: bool,
    /// The channel of the event stream.
    events: Option<u32>,
    line: Vec<u8>,
    /// Streams given up for want of room; what still comes on them is ignored.
    dropped: HashSet<u32>,
    /// What each stream has brought since it was last given credit.
    credit: HashMap<u32, u32>,
    hearing: Hearing,
    /// The moment of what is being worked through: when the core was last heard.
    at: Moment,
}

impl Open<'_> {
    fn read(&mut self, stream: &mut UnixStream, split: &mut Splitter) -> Result<()> {
        let mut brought = 0;
        loop {
            // What came with the last read, or behind the greeting, goes first.
            let from = self.at;
            self.stamp()?;
            if brought >= PILED_UP && self.at.since(from) >= HELD_UP {
                self.push(Item::Away { from }, 0)?;
            }
            while let Some(frame) = split.frame()? {
                match frame.kind {
                    frame::DATA if frame.channel == 0 => self.answer(frame.payload)?,
                    frame::DATA => {
                        self.hearing
                            .stream(frame.channel, Some(frame.payload.len()));
                        self.data(frame.channel, frame.payload)?;
                    }
                    frame::CLOSE => {
                        self.hearing.other();
                        self.close(frame.channel, frame.payload)?;
                    }
                    frame::SIZE_CONTROL => {
                        self.hearing.stream(frame.channel, None);
                        self.size(frame.channel, frame.payload)?;
                    }
                    _ => self.hearing.other(),
                }
            }
            self.give()?;
            self.hear()?;
            brought = match split.fill(stream) {
                Ok(0) => return Err(Error::Disconnected),
                Ok(brought) => brought,
                // Nothing came for a while.
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    0
                }
                Err(_) => return Err(Error::Disconnected),
            };
        }
    }

    /// Tells the worker until when streams were heard, and asks what tells more.
    /// Every credit that is due has been given.
    fn hear(&mut self) -> Result<()> {
        let streams = self.hearing.take();
        if !streams.is_empty() {
            let channel = |(number, until)| (self.channel(number), until);
            let streams = streams.into_iter().map(channel).collect();
            let at = self.at;
            // Without room for it the next one will do.
            let _ = self.push(Item::Heard { at, streams }, 0);
        }
        let Some(core) = self.core.as_ref().filter(|core| core.is_heard()) else {
            return Ok(());
        };
        let now = Instant::now();
        if self.hearing.is_due(now) {
            // The clock first: what is passed on in between counts as unheard.
            self.hearing.ask(now, self.reader.shared.now());
            let nothing = serde_json::json!({});
            core.link.call("server.status", &nothing, Ask::Word)?;
        }
        Ok(())
    }

    fn give(&mut self) -> Result<()> {
        if self.credit.values().all(|read| *read < WORTH) {
            return Ok(());
        }
        let mut frames = Vec::new();
        for (channel, read) in &mut self.credit {
            if *read >= WORTH {
                let read = std::mem::take(read).to_le_bytes();
                frames.extend(frame::encode(*channel, frame::CREDIT, &read)?);
            }
        }
        self.link().map_or(Ok(()), |link| link.send(&frames))
    }

    fn link(&self) -> Option<&Link> {
        match (&self.core, &self.greeting) {
            (Some(core), _) => Some(&core.link),
            (None, Some((_, link))) => Some(link),
            (None, None) => None,
        }
    }

    /// The moment of everything one read brought. It never steps back; a wall
    /// clock that does is reported once.
    fn stamp(&mut self) -> Result<()> {
        let shared = &self.reader.shared;
        let wall = shared.wall();
        self.at = shared.now();
        if wall >= self.reader.wall.get() {
            self.reader.wall.set(wall);
        } else if self.up {
            self.reader.wall.set(wall);
            self.push(Item::Clock { at: self.at, wall }, 0)?;
        }
        Ok(())
    }

    fn push(&self, item: Item, size: usize) -> Result<()> {
        // Before the worker knows the connection there is nothing to tell it.
        if self.up {
            self.reader.queue.push(item, size)
        } else {
            Ok(())
        }
    }

    fn channel(&self, number: u32) -> Channel {
        Channel {
            generation: self.reader.generation,
            number,
        }
    }

    fn data(&mut self, number: u32, bytes: &[u8]) -> Result<()> {
        let len = u32::try_from(bytes.len()).map_err(|_| Error::Protocol("frame length"))?;
        let read = self.credit.entry(number).or_default();
        *read = read.saturating_add(len);
        if self.events == Some(number) {
            self.lines(bytes)?;
            if self.is_in_order() {
                self.reader.queue.settle_behind_events(self.at);
            }
            return Ok(());
        }
        let counters = &self.reader.shared.counters;
        counters.bytes.fetch_add(u64::from(len), Ordering::Relaxed);
        let channel = self.channel(number);
        if self.dropped.contains(&number) {
            counters
                .dropped
                .fetch_add(u64::from(len), Ordering::Relaxed);
        } else if !self
            .reader
            .queue
            .push_data(self.at, channel, bytes, self.is_in_order())
        {
            counters
                .dropped
                .fetch_add(u64::from(len), Ordering::Relaxed);
            // The worker leaves it, if that moves nothing.
            self.dropped.insert(number);
            self.push(
                Item::Dropped {
                    at: self.at,
                    channel,
                },
                0,
            )?;
        }
        Ok(())
    }

    /// Of a core whose way of sending I do not know, nothing can be said that would
    /// be worth waiting for.
    fn is_in_order(&self) -> bool {
        self.hearing.is_in_order() || self.core.as_ref().is_none_or(|core| !core.is_heard())
    }

    fn close(&mut self, number: u32, reason: &[u8]) -> Result<()> {
        if self.events == Some(number) {
            // Without events new terminals would go unseen.
            return Err(Error::Protocol("end of events"));
        }
        self.dropped.remove(&number);
        self.credit.remove(&number);
        self.hearing.close(number);
        let end = (!reason.is_empty())
            .then(|| wire::parse(reason, "end of a stream"))
            .transpose()?;
        let channel = self.channel(number);
        self.push(
            Item::Closed {
                at: self.at,
                channel,
                end,
            },
            reason.len(),
        )
    }

    fn size(&self, number: u32, payload: &[u8]) -> Result<()> {
        let Some(([c0, c1, r0, r1], _)) = payload.split_first_chunk::<4>() else {
            return Err(Error::Protocol("size"));
        };
        self.push(
            Item::Size {
                at: self.at,
                channel: self.channel(number),
                cols: u16::from_le_bytes([*c0, *c1]),
                rows: u16::from_le_bytes([*r0, *r1]),
            },
            0,
        )
    }

    fn lines(&mut self, bytes: &[u8]) -> Result<()> {
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (now, later) = rest.split_at(end + 1);
            self.line.extend_from_slice(now);
            rest = later;
            let line = std::mem::take(&mut self.line);
            if let Some(notice) = wire::notice(&line)? {
                self.notice(notice, line.len())?;
            }
        }
        self.line.extend_from_slice(rest);
        if self.line.len() > MAX_LINE {
            return Err(Error::Protocol("event length"));
        }
        Ok(())
    }

    fn notice(&mut self, notice: Notice, size: usize) -> Result<()> {
        let new = match &notice {
            Notice::Changed {
                change: Change::Created(terminal) | Change::Restarted(terminal),
                ..
            } if terminal.is_local() => Some(terminal.clone()),
            _ => None,
        };
        // The worker hears of the terminal before it hears of its stream.
        let notice = Box::new(notice);
        self.push(
            Item::Notice {
                at: self.at,
                notice,
            },
            size,
        )?;
        match (new, &self.core) {
            (Some(terminal), Some(core)) => self.attach(core, &terminal),
            _ => Ok(()),
        }
    }

    fn attach(&self, core: &Core, terminal: &Terminal) -> Result<()> {
        let record = terminal.record(&core.session.name, &core.id);
        if !(self.reader.shared.wanted)(&record) || !core.welcomes(terminal) {
            return Ok(());
        }
        core.attach(&terminal.address, ALL_HISTORY, Opening::First, self.at)
    }

    fn answer(&mut self, message: &[u8]) -> Result<()> {
        let reply = wire::reply(message)?;
        let ask = reply
            .as_ref()
            .and_then(|reply| self.link()?.answered(reply.id));
        if matches!(ask, Some(Ask::Word)) {
            self.hearing.answer();
            if self.is_in_order() {
                self.reader.queue.settle(self.at);
            }
            return Ok(());
        }
        self.hearing.other();
        let (Some(reply), Some(ask)) = (reply, ask) else {
            return Ok(());
        };
        let at = self.at;
        let result = reply.result;
        match ask {
            Ask::Status => {
                let status = required(result)?;
                let Some((hello, link)) = self.greeting.take() else {
                    return Err(Error::Protocol("status"));
                };
                let (session, config) = (&self.reader.session, &self.reader.config);
                let core = Core::new(hello, session.clone(), link, config.clone(), status, at);
                core.link
                    .call("events.subscribe", &serde_json::json!({}), Ask::Subscribe)?;
                let core = Arc::new(core);
                self.reader.keep(Some(core.clone()));
                self.core = Some(core);
            }
            Ask::Subscribe => {
                let snapshot: Snapshot = required(result)?;
                let (Some(events), Some(core)) = (snapshot.channel, self.core.clone()) else {
                    return Err(Error::Protocol("subscription"));
                };
                self.events = Some(events);
                self.hearing.open_events(events);
                self.up = true;
                let terminals: Vec<_> = snapshot
                    .terminals
                    .into_iter()
                    .filter(Terminal::is_local)
                    .collect();
                let running: Vec<_> = terminals
                    .iter()
                    .filter(|terminal| terminal.has_program())
                    .cloned()
                    .collect();
                let up = Item::Up {
                    at,
                    core: core.clone(),
                    terminals,
                };
                self.push(up, message.len())?;
                for terminal in &running {
                    self.attach(&core, terminal)?;
                }
            }
            Ask::Attach {
                address,
                opening,
                asked,
            } => {
                let result: Result<Box<Attached>, _> = read(result, "attach")?;
                // The one that only compares is over in a moment.
                if let (Ok(attached), Opening::First | Opening::Again) = (&result, opening) {
                    self.hearing.open(attached.channel, attached.size_control);
                }
                let item = Item::Attached {
                    at,
                    address,
                    opening,
                    asked,
                    result,
                };
                self.push(item, message.len())?;
            }
            Ask::Read { address, reading } => {
                let result = read(result, "text")?;
                let item = Item::Read {
                    at,
                    address,
                    reading,
                    result,
                };
                self.push(item, message.len())?;
            }
            Ask::Stir { address } => {
                let waited: Result<Waited, _> = read(result, "wait")?;
                let item = Item::Stirred {
                    at,
                    address,
                    printed: waited.is_ok_and(|waited| waited.reason == "output"),
                };
                self.push(item, 0)?;
            }
            Ask::Word => {}
        }
        Ok(())
    }
}

type Answer<'a> = Result<&'a serde_json::value::RawValue, wire::Refusal>;

fn read<T: DeserializeOwned>(
    result: Answer<'_>,
    what: &'static str,
) -> Result<Result<T, wire::Refusal>> {
    match result {
        Ok(value) => wire::parse(value.get().as_bytes(), what).map(Ok),
        Err(refusal) => Ok(Err(refusal)),
    }
}

fn required<T: DeserializeOwned>(result: Answer<'_>) -> Result<T> {
    const WHAT: &str = "answer";
    read(result, WHAT)?.map_err(|_| Error::Protocol(WHAT))
}
