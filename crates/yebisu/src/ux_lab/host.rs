//! A simulated machine: the pinned herdr-core framing and hello over a
//! socket pair, so that the app's own client, worker, status poll and
//! document reader run as they are. Its thread runs in simulated time.
use super::fleet::{Agent, FleetSpec, Happened, HostSpec};
use serde_json::{Value, json};
use sheprd_core_client::{
    Core, CoreBackend, Method,
    frame::{Decoder, Frame, Kind, encode},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// How often a host looks at its agents and its connection.
const PERIOD: Duration = Duration::from_millis(10);
/// The document the official app and yebisu keep spaces and tabs in.
const DOCUMENT: &str = "herdr-app";

/// One line of the run's log: when, which agent, what.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Entry {
    pub(crate) at: f64,
    pub(crate) host: String,
    pub(crate) agent: String,
    #[serde(flatten)]
    pub(crate) what: Happened,
}

struct Machine {
    name: String,
    rtt: Duration,
    agents: BTreeMap<String, Agent>,
    order: Vec<String>,
    labels: BTreeMap<String, Value>,
    document: Value,
    version: u64,
    /// `doc` events so far: the version each one announced.
    events: Vec<u64>,
    down: bool,
}

struct State {
    start: Instant,
    machines: BTreeMap<String, Machine>,
    log: Vec<Entry>,
}

/// The fleet of one run, shared by every connection to it.
#[derive(Clone)]
pub(crate) struct World(Arc<Mutex<State>>);

fn machine(spec: &HostSpec, now: f64) -> Machine {
    let mut machine = Machine {
        name: spec.name.clone(),
        rtt: Duration::from_millis(spec.rtt_ms),
        agents: BTreeMap::new(),
        order: Vec::new(),
        labels: BTreeMap::new(),
        document: Value::Null,
        version: 1,
        events: Vec::new(),
        down: false,
    };
    let mut spaces = Vec::new();
    let mut serial = 0;
    for (s, space) in spec.spaces.iter().enumerate() {
        let mut tabs = Vec::new();
        for (t, agents) in space.tabs.iter().enumerate() {
            let id = format!("tb{:030}", s * 100 + t + 1);
            let mut blocks = Vec::new();
            for agent in agents {
                serial += 1;
                let address = format!("t{serial}");
                blocks.push(json!({"id": format!("p{serial:031}"), "type": "block",
                    "content": {"terminal": address}}));
                machine.order.push(address.clone());
                machine
                    .agents
                    .insert(address, Agent::new(agent.clone(), now));
            }
            tabs.push(json!({"id": id, "name": "",
                "root": {"id": id, "type": "row", "children": blocks}}));
        }
        spaces.push(json!({"id": format!("sp{:030}", s + 1), "name": space.name,
            "folder": space.folder, "tabs": tabs}));
    }
    machine.document = json!({ "spaces": spaces });
    machine
}

impl World {
    pub(crate) fn new(spec: &FleetSpec) -> Self {
        let machines = spec
            .hosts
            .iter()
            .map(|host| (host.name.clone(), machine(host, 0.0)))
            .collect();
        Self(Arc::new(Mutex::new(State {
            start: Instant::now(),
            machines,
            log: Vec::new(),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Simulated seconds since the fleet was made.
    pub(crate) fn now(&self) -> f64 {
        self.lock().start.elapsed().as_secs_f64()
    }

    pub(crate) fn log(&self) -> Vec<Entry> {
        self.lock().log.clone()
    }

    /// Looks at one agent, named by host and terminal address.
    pub(crate) fn agent<R>(
        &self,
        host: &str,
        address: &str,
        look: impl FnOnce(&Agent) -> R,
    ) -> Option<R> {
        let state = self.lock();
        let agent = state.machines.get(host)?.agents.get(address)?;
        Some(look(agent))
    }

    /// Every agent of the fleet as (host, address), in the hosts' order.
    pub(crate) fn addresses(&self) -> Vec<(String, String)> {
        let state = self.lock();
        let of = |m: &Machine| {
            let name = m.name.clone();
            m.order
                .iter()
                .map(move |a| (name.clone(), a.clone()))
                .collect::<Vec<_>>()
        };
        state.machines.values().flat_map(of).collect()
    }

    /// Types to an agent at its own machine, past the app.
    pub(crate) fn type_to(&self, host: &str, address: &str, bytes: &[u8]) {
        self.with(host, |machine, now, log| {
            if let Some(agent) = machine.agents.get_mut(address) {
                let mut news = Vec::new();
                agent.input(bytes, now, &mut news);
                log.add(address, news);
            }
        });
    }

    /// Ends a terminal at its own machine, past the app.
    pub(crate) fn close(&self, host: &str, address: &str) {
        self.with(host, |machine, now, _| {
            machine.call("terminal.kill", &json!({"terminal": address}), now)
        });
    }

    /// A host that is down ends its connections and refuses new ones.
    pub(crate) fn set_down(&self, host: &str, down: bool) {
        if let Some(machine) = self.lock().machines.get_mut(host) {
            machine.down = down;
        }
    }

    pub(crate) fn dial(&self, host: &str) -> crate::Result<CoreBackend> {
        let refused = || crate::Error::Ssh(format!("{host}: connection refused"));
        let down = self.lock().machines.get(host).is_none_or(|m| m.down);
        if down {
            std::thread::sleep(Duration::from_millis(400));
            return Err(refused());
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

    /// Moves `host` to now and gives `work` its machine and the log.
    fn with<R>(
        &self,
        host: &str,
        work: impl FnOnce(&mut Machine, f64, &mut Log) -> R,
    ) -> Option<R> {
        let mut state = self.lock();
        let now = state.start.elapsed().as_secs_f64();
        let State { machines, log, .. } = &mut *state;
        let machine = machines.get_mut(host)?;
        let mut log = Log { to: log, host, now };
        for (address, agent) in &mut machine.agents {
            let mut news = Vec::new();
            agent.advance(now, &mut news);
            log.add(address, news);
        }
        Some(work(machine, now, &mut log))
    }
}

struct Log<'a> {
    to: &'a mut Vec<Entry>,
    host: &'a str,
    now: f64,
}

impl Log<'_> {
    fn add(&mut self, address: &str, news: Vec<Happened>) {
        for what in news {
            self.to.push(Entry {
                at: self.now,
                host: self.host.to_owned(),
                agent: address.to_owned(),
                what,
            });
        }
    }
}

type Failure = Box<dyn std::error::Error>;

/// One connection of the app to a machine.
struct Link {
    world: World,
    host: String,
    stream: UnixStream,
    decoder: Decoder,
    /// Received frames, due half a round trip later.
    inbox: VecDeque<(Instant, Frame)>,
    channels: BTreeMap<u32, String>,
    /// Output a channel has seen, by terminal: each viewer gets all of it.
    subscriptions: BTreeSet<u32>,
    seen: usize,
    next: u32,
}

impl Link {
    fn new(world: World, host: String, stream: UnixStream) -> Self {
        Self {
            world,
            host,
            stream,
            decoder: Decoder::default(),
            inbox: VecDeque::new(),
            channels: BTreeMap::new(),
            subscriptions: BTreeSet::new(),
            seen: 0,
            next: 1,
        }
    }

    fn send(&mut self, channel: u32, kind: Kind, payload: &[u8]) -> Result<(), Failure> {
        self.stream.write_all(&encode(channel, kind, payload)?)?;
        Ok(())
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
        // SSH and the hello take a few round trips.
        let rtt = self
            .world
            .with(&self.host, |m, _, _| m.rtt)
            .unwrap_or_default();
        std::thread::sleep(rtt * 4);
        self.stream.write_all(format!("{reply}\n").as_bytes())?;
        Ok(())
    }

    fn serve(&mut self) -> Result<(), Failure> {
        self.hello()?;
        let mut buffer = [0; 16384];
        loop {
            let Some((down, rtt)) = self.world.with(&self.host, |m, _, _| (m.down, m.rtt)) else {
                return Ok(());
            };
            if down {
                return Ok(()); // dropping the stream ends the app's link
            }
            self.output()?;
            match self.stream.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => {
                    self.decoder.push(&buffer[..count]);
                    while let Some(frame) = self.decoder.next_frame()? {
                        self.inbox.push_back((Instant::now() + rtt, frame));
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e.into()),
            }
            while self
                .inbox
                .front()
                .is_some_and(|(due, _)| *due <= Instant::now())
            {
                if let Some((_, frame)) = self.inbox.pop_front() {
                    self.receive(frame)?;
                }
            }
        }
    }

    /// Terminal output and document events for this connection.
    fn output(&mut self) -> Result<(), Failure> {
        let channels = self.channels.clone();
        let mut seen = self.seen;
        let Some((texts, events)) = self.world.with(&self.host, |machine, _, _| {
            let mut texts = Vec::new();
            for address in channels.values().collect::<BTreeSet<_>>() {
                if let Some(agent) = machine.agents.get_mut(address) {
                    texts.push((address.clone(), agent.take_output()));
                }
            }
            let events = machine.events[seen.min(machine.events.len())..].to_vec();
            seen = machine.events.len();
            (texts, events)
        }) else {
            return Ok(());
        };
        let first = self.seen;
        self.seen = seen;
        for (address, text) in texts.iter().filter(|(_, text)| !text.is_empty()) {
            for (channel, _) in channels.iter().filter(|(_, a)| *a == address) {
                self.send(*channel, Kind::Data, text.as_bytes())?;
            }
        }
        for (index, version) in events.iter().enumerate() {
            let line = json!({"jsonrpc": "2.0", "method": "event", "params": {
                "seq": first + index + 1, "type": "doc",
                "data": {"name": DOCUMENT, "version": version}}});
            for channel in self.subscriptions.clone() {
                self.send(channel, Kind::Data, format!("{line}\n").as_bytes())?;
            }
        }
        Ok(())
    }

    fn receive(&mut self, frame: Frame) -> Result<(), Failure> {
        if frame.channel != 0 {
            match frame.kind {
                Kind::Close => {
                    self.subscriptions.remove(&frame.channel);
                    self.channels.remove(&frame.channel);
                }
                Kind::Data => {
                    if let Some(address) = self.channels.get(&frame.channel).cloned() {
                        self.world.with(&self.host, |machine, now, log| {
                            if let Some(agent) = machine.agents.get_mut(&address) {
                                let mut news = Vec::new();
                                agent.input(&frame.payload, now, &mut news);
                                log.add(&address, news);
                            }
                        });
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if frame.kind != Kind::Data {
            return Ok(());
        }
        let request: Value = serde_json::from_slice(&frame.payload)?;
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        let mut paint = None;
        let answer = match method {
            "terminal.attach" => self.attach(params).map(|(result, text)| {
                paint = Some(text);
                result
            }),
            "events.subscribe" => {
                let channel = self.next;
                self.next += 1;
                self.subscriptions.insert(channel);
                let listed = self.world.with(&self.host, |machine, _, _| {
                    (machine.events.len(), machine.list())
                });
                let (seen, terminals) = listed.unwrap_or_default();
                self.seen = seen;
                Ok(json!({"channel": channel, "seq": seen, "terminals": terminals}))
            }
            _ => self
                .world
                .with(&self.host, |machine, now, _| {
                    machine.call(method, params, now)
                })
                .unwrap_or_else(|| Err(refusal("unavailable", "the host is gone"))),
        };
        let reply = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": request["id"], "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": request["id"], "error": error}),
        };
        self.send(0, Kind::Data, reply.to_string().as_bytes())?;
        if let Some((channel, text)) = paint {
            self.send(channel, Kind::Data, text.as_bytes())?;
        }
        Ok(())
    }

    #[allow(clippy::type_complexity)]
    fn attach(&mut self, params: &Value) -> Result<(Value, (u32, String)), Value> {
        let address = params["terminal"].as_str().unwrap_or_default().to_owned();
        let rows = params["rows"].as_u64().unwrap_or(24) as usize;
        let found = self.world.with(&self.host, |machine, _, _| {
            let mut terminal = machine.terminal(&address)?;
            terminal["cols"] = params["cols"].clone();
            terminal["rows"] = params["rows"].clone();
            let agent = machine.agents.get_mut(&address)?;
            agent.take_output();
            Some((terminal, agent.paint(rows)))
        });
        let Some((terminal, text)) = found.flatten() else {
            return Err(refusal("not_found", &format!("no terminal {address}")));
        };
        let channel = self.next;
        self.next += 1;
        self.channels.insert(channel, address);
        Ok((
            json!({"channel": channel, "terminal": terminal}),
            (channel, text),
        ))
    }
}

fn refusal(kind: &str, message: &str) -> Value {
    json!({"code": -32000, "message": message, "data": {"kind": kind}})
}

impl Machine {
    fn terminal(&self, address: &str) -> Option<Value> {
        let agent = self.agents.get(address)?;
        let command = if agent.spec.app.is_empty() {
            "zsh"
        } else {
            &agent.spec.app
        };
        let mut terminal = json!({"address": address,
            "labels": self.labels.get(address).cloned().unwrap_or_else(|| json!({})),
            "argv": [command], "cwd": "/home/owner", "state": "live", "created_ms": 1,
            "pid": 100, "screen": "", "cols": 80, "rows": 24, "title": agent.spec.title,
            "foreground": {"argv": [command], "cwd": "/home/owner", "name": command, "pid": 101}});
        if let Some(status) = agent.status() {
            terminal["status"] = status;
        }
        Some(terminal)
    }

    fn list(&self) -> Vec<Value> {
        self.order.iter().filter_map(|a| self.terminal(a)).collect()
    }

    fn call(&mut self, method: &str, params: &Value, now: f64) -> Result<Value, Value> {
        let address = params["terminal"].as_str().unwrap_or_default();
        match method {
            "terminal.list" => Ok(json!({"terminals": self.list()})),
            "terminal.get" => self
                .terminal(address)
                .ok_or_else(|| refusal("not_found", &format!("no terminal {address}"))),
            "terminal.run" => {
                let address = format!("t{}", self.order.len() + 1);
                self.order.push(address.clone());
                self.labels
                    .insert(address.clone(), params["labels"].clone());
                let app = params["argv"][0].as_str().unwrap_or_default();
                let app = if matches!(app, "claude" | "codex" | "gemini") {
                    app
                } else {
                    ""
                };
                let spec = super::fleet::AgentSpec {
                    app: app.into(),
                    ..Default::default()
                };
                self.agents.insert(address.clone(), Agent::new(spec, now));
                Ok(self.terminal(&address).unwrap_or_default())
            }
            "terminal.kill" => {
                let mut ended = self
                    .terminal(address)
                    .ok_or_else(|| refusal("not_found", "no such terminal"))?;
                self.agents.remove(address);
                self.order.retain(|a| a != address);
                ended["state"] = json!("finished");
                Ok(ended)
            }
            "terminal.put" => {
                let name = params["name"].as_str().unwrap_or("image.png");
                let bytes = params["data"].as_str().map_or(0, |d| d.len() / 4 * 3);
                Ok(json!({"path": format!("/tmp/herdr/{name}"), "bytes": bytes}))
            }
            "doc.get" if params["name"] == DOCUMENT => {
                Ok(json!({"value": self.document, "version": self.version}))
            }
            "doc.get" => Ok(json!({"value": null, "version": 0})),
            "doc.set" if params["name"] == DOCUMENT => {
                if params["version"].as_u64() != Some(self.version) {
                    return Err(refusal("conflict", "the document changed"));
                }
                self.document = params["value"].clone();
                self.version += 1;
                self.events.push(self.version);
                Ok(json!({"version": self.version}))
            }
            _ => Ok(json!({})),
        }
    }
}
