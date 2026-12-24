//! A simulated machine on a wire: the pinned herdr-core framing and hello
//! over a socket pair, so that the app's own client, worker, status poll and
//! document reader run as they are. Its thread runs in simulated time.
use super::world::{DOCUMENT, World, refusal};
use serde_json::{Value, json};
use sheprd_core_client::{
    Core, CoreBackend, Method,
    frame::{Decoder, Frame, Kind, encode},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

/// How often a host looks at its agents.
const PERIOD: Duration = Duration::from_millis(10);
/// The shortest wait a socket can be asked for.
const SHORTEST: Duration = Duration::from_micros(50);

type Failure = Box<dyn std::error::Error>;

impl World {
    /// The app's connection to `host`, as its SSH dial would give it.
    pub(crate) fn dial(&self, host: &str) -> crate::Result<CoreBackend> {
        if self.is_down(host) {
            std::thread::sleep(Duration::from_millis(400));
            return Err(crate::Error::Ssh(format!("{host}: network is unreachable")));
        }
        let (client, server) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_millis(10)))?;
        client.set_write_timeout(Some(Duration::from_secs(5)))?;
        server.set_read_timeout(Some(PERIOD))?;
        let world = self.clone();
        let name = host.to_owned();
        std::thread::Builder::new()
            .name("lab-host".into())
            .spawn(move || {
                let mut link = Link::new(world, name, server);
                if let Err(error) = link.serve() {
                    tracing::debug!(%error, "simulated host link ended");
                }
            })?;
        Ok(crate::core::history::backend(Core::over(client)?))
    }
}

/// One connection of the app to a machine. What travels takes half a round
/// trip each way.
struct Link {
    world: World,
    host: String,
    stream: UnixStream,
    decoder: Decoder,
    /// Received frames and when they arrive at the host.
    inbox: VecDeque<(Instant, Frame)>,
    /// Encoded frames and when they arrive at the app.
    outbox: VecDeque<(Instant, Vec<u8>)>,
    /// The viewer of each terminal channel, with its terminal.
    channels: BTreeMap<u32, (u64, String)>,
    subscriptions: BTreeSet<u32>,
    /// Document events this connection was told of.
    seen: usize,
    next: u32,
    half: Duration,
}

impl Drop for Link {
    fn drop(&mut self) {
        let viewers: Vec<u64> = self.channels.values().map(|(viewer, _)| *viewer).collect();
        self.world.with(&self.host, |machine, _| {
            for viewer in viewers {
                machine.detach(viewer);
            }
        });
    }
}

impl Link {
    fn new(world: World, host: String, stream: UnixStream) -> Self {
        let rtt = world
            .with(&host, |machine, _| machine.rtt)
            .unwrap_or_default();
        Self {
            world,
            host,
            stream,
            decoder: Decoder::default(),
            inbox: VecDeque::new(),
            outbox: VecDeque::new(),
            channels: BTreeMap::new(),
            subscriptions: BTreeSet::new(),
            seen: 0,
            next: 1,
            half: rtt / 2,
        }
    }

    fn send(&mut self, channel: u32, kind: Kind, payload: &[u8]) -> Result<(), Failure> {
        let due = Instant::now() + self.half;
        self.outbox
            .push_back((due, encode(channel, kind, payload)?));
        Ok(())
    }

    fn channel(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    fn hello(&mut self) -> Result<(), Failure> {
        let mut line = Vec::new();
        let mut byte = [0];
        while !line.ends_with(b"\n") {
            match self.stream.read_exact(&mut byte) {
                Ok(()) => line.push(byte[0]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let hello: Value = serde_json::from_slice(&line)?;
        let methods = Method::ALL.iter().map(|m| m.as_str()).collect::<Vec<_>>();
        let reply = json!({"jsonrpc": "2.0", "id": hello["id"], "result": {
            "generation": 1, "version": "0.1.13", "framed": true, "features": [],
            "core": {"id": format!("core-{}", self.host), "name": self.host},
            "methods": methods}});
        // SSH takes a few round trips, the hello one more.
        std::thread::sleep(self.half * 8);
        self.stream.write_all(format!("{reply}\n").as_bytes())?;
        Ok(())
    }

    fn serve(&mut self) -> Result<(), Failure> {
        self.hello()?;
        let mut buffer = [0; 16384];
        loop {
            if self.world.is_down(&self.host) {
                return Ok(()); // dropping the stream ends the app's link
            }
            self.output()?;
            let now = Instant::now();
            while let Some((_, bytes)) = self.outbox.pop_front_if(|(due, _)| *due <= now) {
                self.stream.write_all(&bytes)?;
            }
            // The socket wakes this thread for the next frame that is due.
            let due = [
                self.outbox.front().map(|f| f.0),
                self.inbox.front().map(|f| f.0),
            ];
            let due = due.into_iter().flatten().min();
            let wait = due.map_or(PERIOD, |due| due.saturating_duration_since(now).min(PERIOD));
            self.stream.set_read_timeout(Some(wait.max(SHORTEST)))?;
            match self.stream.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => {
                    self.decoder.push(&buffer[..count]);
                    while let Some(frame) = self.decoder.next_frame()? {
                        self.inbox.push_back((Instant::now() + self.half, frame));
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e.into()),
            }
            let now = Instant::now();
            while let Some((_, frame)) = self.inbox.pop_front_if(|(due, _)| *due <= now) {
                self.receive(&frame)?;
            }
        }
    }

    /// Terminal output and document events for this connection.
    fn output(&mut self) -> Result<(), Failure> {
        let channels = self.channels.clone();
        let from = self.seen;
        let Some((texts, events)) = self.world.with(&self.host, |machine, _| {
            let read = |(channel, (viewer, _)): (&u32, &(u64, String))| {
                (*channel, machine.output(*viewer))
            };
            let texts: Vec<_> = channels.iter().map(read).collect();
            let events = machine.events.get(from..).unwrap_or_default().to_vec();
            (texts, events)
        }) else {
            return Ok(());
        };
        for (channel, text) in texts {
            match text {
                Some(text) if text.is_empty() => {}
                Some(text) => self.send(channel, Kind::Data, text.as_bytes())?,
                None => {
                    self.close(channel);
                    let end = json!({"reason": "killed", "exit_code": null});
                    self.send(channel, Kind::Close, end.to_string().as_bytes())?;
                }
            }
        }
        for version in events {
            self.seen += 1;
            let line = json!({"jsonrpc": "2.0", "method": "event", "params": {
                "seq": self.seen, "type": "doc",
                "data": {"name": DOCUMENT, "version": version}}});
            for channel in self.subscriptions.clone() {
                self.send(channel, Kind::Data, format!("{line}\n").as_bytes())?;
            }
        }
        Ok(())
    }

    fn close(&mut self, channel: u32) {
        self.subscriptions.remove(&channel);
        if let Some((viewer, _)) = self.channels.remove(&channel) {
            self.world
                .with(&self.host, |machine, _| machine.detach(viewer));
        }
    }

    fn receive(&mut self, frame: &Frame) -> Result<(), Failure> {
        if frame.channel == 0 {
            return match frame.kind {
                Kind::Data => self.request(&frame.payload),
                _ => Ok(()),
            };
        }
        let Some((_, address)) = self.channels.get(&frame.channel).cloned() else {
            if frame.kind == Kind::Close {
                self.close(frame.channel);
            }
            return Ok(());
        };
        match frame.kind {
            Kind::Close => self.close(frame.channel),
            Kind::Data => {
                let keys = &frame.payload;
                self.world.with(&self.host, |machine, now| {
                    machine.input(&address, keys, now)
                });
            }
            Kind::Resize => {
                // `cols` and `rows`, each a little-endian u16.
                if let [a, b, c, d, ..] = frame.payload[..] {
                    let size = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
                    self.world
                        .with(&self.host, |machine, _| machine.resize(&address, size));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn request(&mut self, payload: &[u8]) -> Result<(), Failure> {
        let request: Value = serde_json::from_slice(payload)?;
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        let mut paint = None;
        let answer = match method {
            "terminal.attach" => match self.world.attach(&self.host, params) {
                Ok((viewer, terminal, text)) => {
                    let channel = self.channel();
                    let address = params["terminal"].as_str().unwrap_or_default();
                    self.channels.insert(channel, (viewer, address.to_owned()));
                    paint = Some((channel, text));
                    Ok(json!({"channel": channel, "terminal": terminal}))
                }
                Err(refused) => Err(refused),
            },
            "events.subscribe" => {
                let channel = self.channel();
                self.subscriptions.insert(channel);
                let listed =
                    |machine: &mut super::world::Machine, _| (machine.events.len(), machine.list());
                let (seen, terminals) = self.world.with(&self.host, listed).unwrap_or_default();
                self.seen = seen;
                Ok(json!({"channel": channel, "seq": seen, "terminals": terminals}))
            }
            _ => self
                .world
                .with(&self.host, |machine, now| machine.call(method, params, now))
                .unwrap_or_else(|| Err(refusal("unavailable", "the host is gone"))),
        };
        let reply = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": request["id"], "error": error}),
        };
        self.send(0, Kind::Data, reply.to_string().as_bytes())?;
        // The answer names the channel, so it goes first.
        if let Some((channel, text)) = paint {
            self.send(channel, Kind::Data, text.as_bytes())?;
        }
        Ok(())
    }
}
