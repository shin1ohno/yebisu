//! Passive, bounded accounting at the Core::over byte-stream boundary.
use sheprd_core_client::frame::{HEADER, Kind, MAX_PAYLOAD};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_HELLO: usize = 64 * 1024;
const MAX_CONTROL: usize = 1024 * 1024;
const MAX_TRACKED: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Attachment {
    pub(super) request_id: u64,
    pub(super) terminal: String,
    pub(super) history: u64,
    pub(super) columns: u64,
    pub(super) rows: u64,
    pub(super) channel: Option<u32>,
    pub(super) inbound_payload: u64,
    pub(super) inbound_wire: u64,
    pub(super) outbound_wire: u64,
    pub(super) closed: bool,
    pub(super) refused: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Snapshot {
    pub(super) attachments: Vec<Attachment>,
    pub(super) inbound_wire: u64,
    pub(super) outbound_wire: u64,
    pub(super) other_wire: u64,
    pub(super) incomplete: bool,
}

#[derive(Clone, Debug)]
enum Pending {
    Attach(usize),
    Other,
}

#[derive(Clone, Debug)]
enum Route {
    Attach(usize),
    Other,
}

#[derive(Default)]
struct Decoder {
    hello: bool,
    hello_line: Vec<u8>,
    header: Vec<u8>,
    channel: u32,
    kind: Option<Kind>,
    remaining: usize,
    control: Vec<u8>,
}

enum Event {
    Header {
        channel: u32,
        kind: Kind,
    },
    Payload {
        channel: u32,
        kind: Kind,
        bytes: usize,
    },
    Control(Vec<u8>),
    End {
        channel: u32,
        kind: Kind,
    },
}

impl Decoder {
    fn feed(&mut self, mut input: &[u8]) -> Result<Vec<Event>, ()> {
        let mut events = Vec::new();
        if !self.hello {
            if let Some(end) = input.iter().position(|byte| *byte == b'\n') {
                if self.hello_line.len() + end > MAX_HELLO {
                    return Err(());
                }
                self.hello_line.extend_from_slice(&input[..end]);
                let value: serde_json::Value =
                    serde_json::from_slice(&self.hello_line).map_err(|_| ())?;
                if !value.is_object() {
                    return Err(());
                }
                self.hello_line.clear();
                self.hello = true;
                input = &input[end + 1..];
            } else {
                if self.hello_line.len() + input.len() > MAX_HELLO {
                    return Err(());
                }
                self.hello_line.extend_from_slice(input);
                return Ok(events);
            }
        }
        while !input.is_empty() {
            if self.kind.is_none() {
                let take = (HEADER - self.header.len()).min(input.len());
                self.header.extend_from_slice(&input[..take]);
                input = &input[take..];
                if self.header.len() != HEADER {
                    continue;
                }
                self.channel = u32::from_le_bytes([
                    self.header[0],
                    self.header[1],
                    self.header[2],
                    self.header[3],
                ]);
                let kind = Kind::try_from(self.header[4]).map_err(|_| ())?;
                self.remaining = u32::from_le_bytes([
                    self.header[5],
                    self.header[6],
                    self.header[7],
                    self.header[8],
                ]) as usize;
                if self.remaining > MAX_PAYLOAD
                    || (self.channel == 0 && kind == Kind::Data && self.remaining > MAX_CONTROL)
                {
                    return Err(());
                }
                self.kind = Some(kind);
                self.header.clear();
                events.push(Event::Header {
                    channel: self.channel,
                    kind,
                });
                if self.remaining == 0 {
                    if self.channel == 0 && kind == Kind::Data {
                        events.push(Event::Control(Vec::new()));
                    }
                    events.push(Event::End {
                        channel: self.channel,
                        kind,
                    });
                    self.kind = None;
                }
                continue;
            }
            let Some(kind) = self.kind else {
                return Err(());
            };
            let take = self.remaining.min(input.len());
            if self.channel == 0 && kind == Kind::Data {
                self.control.extend_from_slice(&input[..take]);
            }
            events.push(Event::Payload {
                channel: self.channel,
                kind,
                bytes: take,
            });
            input = &input[take..];
            self.remaining -= take;
            if self.remaining == 0 {
                if self.channel == 0 && kind == Kind::Data {
                    events.push(Event::Control(std::mem::take(&mut self.control)));
                }
                events.push(Event::End {
                    channel: self.channel,
                    kind,
                });
                self.kind = None;
            }
        }
        Ok(events)
    }

    fn incomplete(&self) -> bool {
        !self.hello || !self.header.is_empty() || self.kind.is_some() || !self.control.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Accounting {
    inbound: Decoder,
    outbound: Decoder,
    pending: BTreeMap<u64, Pending>,
    routes: BTreeMap<u32, Route>,
    closing: BTreeMap<u32, (Route, bool)>,
    snapshot: Snapshot,
}

impl Accounting {
    pub(super) fn feed(&mut self, inbound: bool, bytes: &[u8]) {
        if self.snapshot.incomplete {
            return;
        }
        for chunk in bytes.chunks(64 * 1024) {
            let decoded = if inbound {
                self.inbound.feed(chunk)
            } else {
                self.outbound.feed(chunk)
            };
            let Ok(events) = decoded else {
                self.snapshot.incomplete = true;
                return;
            };
            for event in events {
                if self.event(inbound, event).is_err() {
                    self.snapshot.incomplete = true;
                    return;
                }
            }
        }
    }

    fn event(&mut self, inbound: bool, event: Event) -> Result<(), ()> {
        match event {
            Event::Header { channel, kind } => self.count(inbound, channel, kind, HEADER, false)?,
            Event::Payload {
                channel,
                kind,
                bytes,
            } => self.count(inbound, channel, kind, bytes, true)?,
            Event::Control(raw) => self.control(inbound, &raw)?,
            Event::End { channel, kind } if channel != 0 && kind == Kind::Close => {
                if let Some(route) = self.routes.remove(&channel) {
                    if let Route::Attach(index) = &route {
                        self.snapshot.attachments.get_mut(*index).ok_or(())?.closed = true;
                    }
                    self.closing.insert(channel, (route, inbound));
                } else {
                    let (_, first_inbound) = self.closing.remove(&channel).ok_or(())?;
                    if first_inbound == inbound {
                        return Err(());
                    }
                }
            }
            Event::End { .. } => {}
        }
        Ok(())
    }

    fn count(
        &mut self,
        inbound: bool,
        channel: u32,
        kind: Kind,
        bytes: usize,
        payload: bool,
    ) -> Result<(), ()> {
        let bytes = u64::try_from(bytes).map_err(|_| ())?;
        let total = if inbound {
            &mut self.snapshot.inbound_wire
        } else {
            &mut self.snapshot.outbound_wire
        };
        *total = total.checked_add(bytes).ok_or(())?;
        match self
            .routes
            .get(&channel)
            .or_else(|| self.closing.get(&channel).map(|(route, _)| route))
        {
            Some(Route::Attach(index)) if channel != 0 => {
                let attachment = self.snapshot.attachments.get_mut(*index).ok_or(())?;
                let wire = if inbound {
                    &mut attachment.inbound_wire
                } else {
                    &mut attachment.outbound_wire
                };
                *wire = wire.checked_add(bytes).ok_or(())?;
                // Header and payload arrive as separate events.
                if inbound && kind == Kind::Data && payload {
                    attachment.inbound_payload =
                        attachment.inbound_payload.checked_add(bytes).ok_or(())?;
                }
            }
            Some(Route::Other) => {
                self.snapshot.other_wire = self.snapshot.other_wire.checked_add(bytes).ok_or(())?;
            }
            None if channel == 0 => {
                self.snapshot.other_wire = self.snapshot.other_wire.checked_add(bytes).ok_or(())?;
            }
            None => return Err(()),
            _ => return Err(()),
        }
        Ok(())
    }

    fn control(&mut self, inbound: bool, raw: &[u8]) -> Result<(), ()> {
        let value: serde_json::Value = serde_json::from_slice(raw).map_err(|_| ())?;
        let Some(id) = value.get("id").and_then(serde_json::Value::as_u64) else {
            return Ok(());
        };
        if !inbound {
            if self.pending.len() >= MAX_TRACKED || self.pending.contains_key(&id) {
                return Err(());
            }
            let pending = if value.get("method").and_then(serde_json::Value::as_str)
                == Some("terminal.attach")
            {
                let params = value
                    .get("params")
                    .and_then(serde_json::Value::as_object)
                    .ok_or(())?;
                let terminal = params
                    .get("terminal")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty() && s.len() <= 256)
                    .ok_or(())?;
                let history = params
                    .get("history")
                    .map_or(Some(0), serde_json::Value::as_u64)
                    .ok_or(())?;
                let columns = params
                    .get("cols")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or(())?;
                let rows = params
                    .get("rows")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or(())?;
                if self.snapshot.attachments.len() >= MAX_TRACKED {
                    return Err(());
                }
                let index = self.snapshot.attachments.len();
                self.snapshot.attachments.push(Attachment {
                    request_id: id,
                    terminal: terminal.to_owned(),
                    history,
                    columns,
                    rows,
                    channel: None,
                    inbound_payload: 0,
                    inbound_wire: 0,
                    outbound_wire: 0,
                    closed: false,
                    refused: false,
                });
                Pending::Attach(index)
            } else {
                Pending::Other
            };
            self.pending.insert(id, pending);
        } else {
            let Some(pending) = self.pending.remove(&id) else {
                return Err(());
            };
            if value.get("error").is_some() {
                if let Pending::Attach(index) = pending {
                    self.snapshot.attachments.get_mut(index).ok_or(())?.refused = true;
                }
                return Ok(());
            }
            let result = value.get("result").unwrap_or(&serde_json::Value::Null);
            let channel = result
                .get("channel")
                .and_then(serde_json::Value::as_u64)
                .map(u32::try_from)
                .transpose()
                .map_err(|_| ())?;
            if channel.is_some() && self.routes.len() + self.closing.len() >= MAX_TRACKED {
                return Err(());
            }
            if let Pending::Attach(index) = pending {
                let channel = channel.filter(|channel| *channel != 0).ok_or(())?;
                let terminal = result
                    .get("terminal")
                    .and_then(|v| v.get("address"))
                    .and_then(serde_json::Value::as_str)
                    .ok_or(())?;
                let attachment = self.snapshot.attachments.get_mut(index).ok_or(())?;
                if attachment.terminal != terminal
                    || self.routes.contains_key(&channel)
                    || self.closing.contains_key(&channel)
                {
                    return Err(());
                }
                attachment.channel = Some(channel);
                self.routes.insert(channel, Route::Attach(index));
            } else if let Some(channel) = channel
                && (channel == 0
                    || self.closing.contains_key(&channel)
                    || self.routes.insert(channel, Route::Other).is_some())
            {
                return Err(());
            }
        }
        Ok(())
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let mut result = self.snapshot.clone();
        result.incomplete |= self.inbound.incomplete()
            || self.outbound.incomplete()
            || !self.pending.is_empty()
            || !self.closing.is_empty();
        result
    }
}

pub(super) struct Observed<S> {
    inner: S,
    accounting: Arc<Mutex<Accounting>>,
    lost: Arc<AtomicBool>,
}

#[cfg(test)]
thread_local! {
    static OBSERVED_CREATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn observed_created() -> usize {
    OBSERVED_CREATED.with(std::cell::Cell::get)
}

impl<S> Observed<S> {
    pub(super) fn new(inner: S) -> (Self, Arc<Mutex<Accounting>>, Arc<AtomicBool>) {
        #[cfg(test)]
        OBSERVED_CREATED.with(|count| count.set(count.get() + 1));
        let accounting = Arc::new(Mutex::new(Accounting::default()));
        let lost = Arc::new(AtomicBool::new(false));
        (
            Self {
                inner,
                accounting: accounting.clone(),
                lost: lost.clone(),
            },
            accounting,
            lost,
        )
    }

    fn observe(&self, inbound: bool, bytes: &[u8]) {
        match self.accounting.try_lock() {
            Ok(mut accounting) => accounting.feed(inbound, bytes),
            Err(_) => self.lost.store(true, Ordering::Release),
        }
    }
}

/// The Herdr 2 client over `stream`, observed for a history QA run when
/// `enabled`.
pub(super) fn connect_history_stream<S: Read + Write + Send + 'static>(
    stream: S,
    enabled: bool,
) -> crate::Result<sheprd_core_client::CoreBackend> {
    if enabled {
        let (stream, accounting, lost) = Observed::new(stream);
        register(accounting, lost)?;
        return super::clipboard::over(stream);
    }
    super::clipboard::over(stream)
}

impl<S: Read> Read for Observed<S> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = match self.inner.read(buffer) {
            Ok(count) => count,
            Err(error) => {
                if !matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) {
                    self.lost.store(true, Ordering::Release);
                }
                return Err(error);
            }
        };
        if count == 0 && !buffer.is_empty() {
            self.lost.store(true, Ordering::Release);
        }
        self.observe(true, &buffer[..count]);
        Ok(count)
    }
}

impl<S: Write> Write for Observed<S> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let count = match self.inner.write(buffer) {
            Ok(count) => count,
            Err(error) => {
                if !matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) {
                    self.lost.store(true, Ordering::Release);
                }
                return Err(error);
            }
        };
        if count == 0 && !buffer.is_empty() {
            self.lost.store(true, Ordering::Release);
        }
        self.observe(false, &buffer[..count]);
        Ok(count)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

// The connect closure and the owning core worker run on the same thread.
// Each worker therefore has its own connection-scoped accounting handle.
type Handle = (Arc<Mutex<Accounting>>, Arc<AtomicBool>);
thread_local! {
    static CURRENT: std::cell::RefCell<Option<Handle>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn register(
    accounting: Arc<Mutex<Accounting>>,
    lost: Arc<AtomicBool>,
) -> crate::Result<()> {
    CURRENT.with(|current| {
        let mut current = current.borrow_mut();
        if current.is_some() {
            return Err(crate::Error::HistoryObservation(
                "duplicate transport observer",
            ));
        }
        *current = Some((accounting, lost));
        Ok(())
    })
}

pub(super) fn current_snapshot() -> crate::Result<Option<Snapshot>> {
    CURRENT.with(|current| {
        let current = current.borrow();
        let (accounting, lost) = current.as_ref().ok_or(crate::Error::HistoryObservation(
            "transport observer missing",
        ))?;
        if lost.load(Ordering::Acquire) {
            return Err(crate::Error::HistoryObservation(
                "transport observations dropped",
            ));
        }
        match accounting.try_lock() {
            Ok(accounting) => Ok(Some(accounting.snapshot())),
            Err(std::sync::TryLockError::WouldBlock) => Ok(None),
            Err(std::sync::TryLockError::Poisoned(_)) => Err(crate::Error::HistoryObservation(
                "transport observer poisoned",
            )),
        }
    })
}

#[cfg(test)]
#[path = "history_transport_tests.rs"]
mod tests;
