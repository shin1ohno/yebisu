//! A herdr-core of a few lines for tests of the connection itself: it
//! answers at once, reports every frame it read in order, sends exactly the
//! bytes a test hands it, and never polls, so a latency measured against it
//! is the client's own.
use super::Backend;
use crate::et::seam::Duplex;
use serde_json::{Value, json};
use sheprd_core_client::{
    Method,
    frame::{Decoder, Frame, Kind, encode},
};
use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

/// Far longer than any test: what needs the fallback never happens in time.
pub(super) const NEVER: Duration = Duration::from_secs(60);
/// Longer than any answer takes on a loaded host, far shorter than `NEVER`.
pub(super) const SOON: Duration = Duration::from_secs(10);

/// One frame the core read, or `None` at the end of the stream.
pub(super) type Seen = Option<(Instant, Frame)>;

/// What a test may do from its own thread.
pub(super) struct FakeCore {
    pub(super) seen: Receiver<Seen>,
    socket: UnixStream,
    out: Arc<Mutex<UnixStream>>,
    silent: Arc<Mutex<BTreeSet<&'static str>>>,
    /// The channel opened last, 0 before the first.
    channel: Arc<AtomicU32>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn terminal(address: &str) -> Value {
    json!({"address": address, "argv": ["sh"], "cwd": "/tmp", "state": "live",
        "pid": 100, "cols": 80, "rows": 24})
}

impl FakeCore {
    /// The core, and a client whose reads fall back after `idle`.
    pub(super) fn start(idle: Duration) -> (Backend, Self) {
        Self::layered(idle, (1000, 0), |stream| stream)
    }

    /// `start` with a history policy and a layer below the client.
    pub(super) fn layered<T: Read + Write + Send + 'static>(
        idle: Duration,
        policy: (usize, u32),
        layer: impl FnOnce(Box<dyn Duplex>) -> T,
    ) -> (Backend, Self) {
        let (client, core) = Self::pair();
        let backend =
            Backend::layered(client, idle, policy, layer).unwrap_or_else(|e| panic!("hello: {e}"));
        (backend, core)
    }

    /// The core, and the client's end of its socket.
    pub(super) fn pair() -> (UnixStream, Self) {
        Self::offering(Method::ALL)
    }

    pub(super) fn offering(methods: &[Method]) -> (UnixStream, Self) {
        let (client, server) = UnixStream::pair().unwrap_or_else(|e| panic!("pair: {e}"));
        let clone = |stream: &UnixStream| stream.try_clone().unwrap_or_else(|e| panic!("{e}"));
        let (send, seen) = channel();
        let core = Self {
            seen,
            socket: clone(&server),
            out: Arc::new(Mutex::new(clone(&server))),
            silent: Arc::default(),
            channel: Arc::default(),
        };
        let (out, silent) = (Arc::clone(&core.out), Arc::clone(&core.silent));
        let opened = Arc::clone(&core.channel);
        let methods = methods.iter().map(|m| m.as_str()).collect::<Vec<_>>();
        std::thread::spawn(move || {
            let _ = serve(server, &out, &silent, &opened, &methods, &send);
            let _ = send.send(None);
        });
        (client, core)
    }

    /// Requests of `method` get no answer from now on; the test answers.
    pub(super) fn silence(&self, method: Method) {
        locked(&self.silent).insert(method.as_str());
    }

    pub(super) fn answer(&self, request: &Value, result: Value) {
        let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": result});
        self.send(0, Kind::Data, reply.to_string().as_bytes());
    }

    pub(super) fn refuse(&self, request: &Value, kind: &str) {
        let reply = json!({"jsonrpc": "2.0", "id": request["id"],
            "error": {"code": -32000, "message": kind, "data": {"kind": kind}}});
        self.send(0, Kind::Data, reply.to_string().as_bytes());
    }

    pub(super) fn send(&self, channel: u32, kind: Kind, payload: &[u8]) {
        self.out().send(channel, kind, payload);
    }

    /// `send` for another thread.
    pub(super) fn out(&self) -> Out {
        Out(Arc::clone(&self.out))
    }

    /// An event line on a subscription's channel.
    pub(super) fn event(&self, channel: u32, seq: u64, terminal: &str, kind: &str, data: Value) {
        let line = json!({"jsonrpc": "2.0", "method": "event", "params":
            {"seq": seq, "terminal": terminal, "type": kind, "data": data}});
        self.send(channel, Kind::Data, format!("{line}\n").as_bytes());
    }

    /// The channel opened last.
    pub(super) fn channel(&self) -> u32 {
        self.channel.load(Ordering::Acquire)
    }

    /// The next frame the core reads, within `SOON`.
    #[track_caller]
    pub(super) fn next(&self) -> (Instant, Frame) {
        match self.seen.recv_timeout(SOON) {
            Ok(Some(seen)) => seen,
            Ok(None) => panic!("the client hung up"),
            Err(e) => panic!("no frame within {SOON:?}: {e}"),
        }
    }

    /// The next stream frame of `kind`, past anything else.
    #[track_caller]
    pub(super) fn stream(&self, kind: Kind) -> (Instant, Frame) {
        loop {
            let seen = self.next();
            if seen.1.channel != 0 && seen.1.kind == kind {
                return seen;
            }
        }
    }

    /// The next request of `method`, past anything else.
    #[track_caller]
    pub(super) fn request(&self, method: Method) -> Value {
        loop {
            let (_, frame) = self.next();
            if let Some(request) = request(&frame)
                && request["method"] == method.as_str()
            {
                return request;
            }
        }
    }

    /// Waits for the client's end of the stream.
    #[track_caller]
    pub(super) fn ended(&self) -> Instant {
        loop {
            match self.seen.recv_timeout(SOON) {
                Ok(Some(_)) => {}
                Ok(None) => return Instant::now(),
                Err(e) => panic!("the client did not hang up within {SOON:?}: {e}"),
            }
        }
    }

    pub(super) fn hang_up(&self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

/// The writing half of a `FakeCore`.
pub(super) struct Out(Arc<Mutex<UnixStream>>);

impl Out {
    pub(super) fn send(&self, channel: u32, kind: Kind, payload: &[u8]) {
        write(&self.0, channel, kind, payload).unwrap_or_else(|e| panic!("send: {e}"));
    }
}

impl Drop for FakeCore {
    fn drop(&mut self) {
        self.hang_up();
    }
}

/// The request in `frame`, when it is one.
pub(super) fn request(frame: &Frame) -> Option<Value> {
    (frame.channel == 0 && frame.kind == Kind::Data)
        .then(|| serde_json::from_slice(&frame.payload).ok())
        .flatten()
}

fn write(
    out: &Mutex<UnixStream>,
    channel: u32,
    kind: Kind,
    payload: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    locked(out).write_all(&encode(channel, kind, payload)?)?;
    Ok(())
}

fn serve(
    server: UnixStream,
    out: &Mutex<UnixStream>,
    silent: &Mutex<BTreeSet<&'static str>>,
    opened: &AtomicU32,
    methods: &[&str],
    seen: &Sender<Seen>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = BufReader::new(server);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let hello: Value = serde_json::from_str(&line)?;
    let reply = json!({"jsonrpc": "2.0", "id": hello["id"], "result": {
        "generation": 1, "version": "0.1.13", "framed": true, "features": [],
        "core": {"id": "fa4e", "name": "fake"}, "methods": methods}});
    locked(out).write_all(format!("{reply}\n").as_bytes())?;
    let mut decoder = Decoder::default();
    let mut buffer = vec![0; 64 << 10];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        let at = Instant::now();
        decoder.push(&buffer[..count]);
        while let Some(frame) = decoder.next_frame()? {
            let asked = request(&frame);
            let _ = seen.send(Some((at, frame)));
            let Some(asked) = asked else { continue };
            let method = asked["method"].as_str().unwrap_or_default();
            if locked(silent).contains(method) {
                continue;
            }
            let address = asked["params"]["terminal"].as_str().unwrap_or("t1");
            let channel = || opened.fetch_add(1, Ordering::AcqRel) + 1;
            let result = match method {
                "terminal.list" => json!({"terminals": [terminal("t1")]}),
                "terminal.attach" => json!({"channel": channel(), "terminal": terminal(address)}),
                "events.subscribe" => {
                    json!({"channel": channel(), "seq": 0, "terminals": [terminal("t1")]})
                }
                "terminal.put" => json!({"path": "/tmp/paste.png", "bytes": 3}),
                "doc.get" => json!({"value": null, "version": 0}),
                "doc.set" => json!({"version": 1}),
                _ => terminal(address),
            };
            let reply = json!({"jsonrpc": "2.0", "id": asked["id"], "result": result});
            write(out, 0, Kind::Data, reply.to_string().as_bytes())?;
        }
    }
}
